# Read-only sampler for an existing pair of Windows sessions. Run in PowerShell 7.
param(
  [Parameter(Mandatory)] [int]$Rusterino,
  [Parameter(Mandatory)] [int]$Chatterino,
  [string]$Output = './live-sessions.csv'
)
$ErrorActionPreference = 'Stop'
function Get-ChatMembers {
  $all = Get-CimInstance Win32_Process -Property Name,ProcessId,ParentProcessId,CreationDate
  $r = @($all | Where-Object ProcessId -eq $Rusterino)
  $c = @($all | Where-Object ProcessId -eq $Chatterino)
  if ($r.Count -ne 1 -or $r[0].Name -ne 'Rusterino.exe' -or $c.Count -ne 1 -or $c[0].Name -ne 'chatterino.exe') {
    throw 'Choose one running process ID for each client.'
  }
  $children = @($all | Where-Object { ($_.ParentProcessId -eq $Rusterino -and $_.CreationDate -ge $r[0].CreationDate) -or ($_.ParentProcessId -eq $Chatterino -and $_.CreationDate -ge $c[0].CreationDate) })
  if ($children.Count -ne 1 -or $children[0].Name -ne 'crashpad-handler.exe' -or $children[0].ParentProcessId -ne $Chatterino) {
    throw 'Expected a single Chatterino crash handler and no other app children.'
  }
  @($r[0],$c[0],$children[0])
}
$members = Get-ChatMembers
$labels = 'Rusterino','Chatterino','Crashpad'
$clock = [Diagnostics.Stopwatch]::StartNew()
$rows = foreach ($second in 1..180) {
  Start-Sleep -Milliseconds ([Math]::Max(0, 1000 * $second - $clock.ElapsedMilliseconds))
  $data = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property IDProcess,WorkingSetPrivate,WorkingSet -Filter ("IDProcess=" + ($members.ProcessId -join " OR IDProcess="))
  $ms = $clock.ElapsedMilliseconds
  foreach ($i in 0..2) {
    $sample = @($data | Where-Object IDProcess -eq $members[$i].ProcessId)
    if ($sample.Count -ne 1 -or !$sample[0].WorkingSetPrivate) { throw "Missing sample at $second" }
    [pscustomobject]@{
      Second = $second
      ElapsedMs = $ms
      Process = $labels[$i]
      PrivateWorkingSetBytes = $sample[0].WorkingSetPrivate
      WorkingSetBytes = $sample[0].WorkingSet
    }
  }
}
$end = Get-ChatMembers
if (Compare-Object $members $end -Property ProcessId,CreationDate) { throw 'Session changed' }
$rows | Export-Csv -Path $Output
