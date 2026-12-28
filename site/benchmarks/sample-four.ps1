# Attach only to the four windows you have already set up and verified.
# The CSV records counters only. No application settings are read or changed.
param(
    [Parameter(Mandatory)] [int]$Rusterino,
    [Parameter(Mandatory)] [int]$Chatterino,
    [Parameter(Mandatory)] [int]$RusterinoGuest,
    [Parameter(Mandatory)] [int]$ChatterinoGuest,
    [string]$Output = './four-tabs.csv'
)
$ErrorActionPreference = 'Stop'
$apps = [ordered]@{}
$ids = @($Rusterino, $Chatterino, $RusterinoGuest, $ChatterinoGuest)
if (($ids | Sort-Object -Unique).Count -ne 4) { throw 'Use four different process IDs.' }
foreach ($key in 'Chatterino', 'Rusterino', 'ChatterinoGuest', 'RusterinoGuest') {
    $process = Get-Process -Id $PSBoundParameters[$key]
    if ($process.ProcessName -ne ($key -replace 'Guest$', '')) { throw "Unexpected process for $key" }
    $apps[$key] = $process
}
$clock = [Diagnostics.Stopwatch]::StartNew()
$rows = foreach ($second in 31..210) {
    Start-Sleep -Milliseconds ([Math]::Max(0, 1000 * $second - $clock.ElapsedMilliseconds))
    foreach ($key in $apps.Keys) {
        $p = $apps[$key]
        $p.Refresh()
        if ($p.HasExited -or !$p.MainWindowHandle -or !$p.MainWindowTitle.StartsWith($p.ProcessName, [StringComparison]::OrdinalIgnoreCase)) {
            throw "$key unavailable at second $second"
        }
        [pscustomobject]@{
            Channels = 4
            Second = $second
            App = $key
            WorkingSetBytes = $p.WorkingSet64
            PrivateBytes = $p.PrivateMemorySize64
        }
    }
}
$rows | Export-Csv $Output -NoTypeInformation
