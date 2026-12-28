param([Parameter(Mandatory)] [string]$Rusterino, [Parameter(Mandatory)] [string]$ChatterinoZip, [string]$Output="./memory.csv")
$ErrorActionPreference="Stop"
$root=Join-Path ([IO.Path]::GetTempPath()) ("chat-bench-"+[guid]::NewGuid())
New-Item -Type Directory $root | Out-Null
$rows=@()
foreach($n in 1,3) {
  $dir="$root/$n"
  Expand-Archive $ChatterinoZip -DestinationPath $dir
  $exe="$dir/Chatterino2/chatterino.exe"
  if ((Get-Content "$dir/Chatterino2/modes" -Raw).Trim() -ne 'portable') { throw 'Expected Chatterino portable' }
  New-Item -Type Directory -Force "$dir/Chatterino2/Settings" | Out-Null
  '{"windows":[{"type":"main","x":24,"y":24,"width":740,"height":800,"tabs":[]}]}' | Set-Content "$dir/Chatterino2/Settings/window-layout.json" -Encoding ascii
  $names=@('xqc','caseoh_','summit1g') | Select-Object -First $n
  $rArgs=($names | ForEach-Object {"twitch:$_"}) -join " "
  $cArgs=($names | ForEach-Object {"t:$_"}) -join ";"
  $profile=New-Item -ItemType Directory "$dir/local"
  $apps=@{}
  try {
    $apps['Chatterino']=Start-Process $exe -ArgumentList "--channels $cArgs" -WorkingDirectory "$dir/Chatterino2" -PassThru
    $apps['Rusterino']=Start-Process $Rusterino -ArgumentList "$rArgs active=0" -Environment @{LOCALAPPDATA=$profile.FullName} -PassThru
    $clock=[Diagnostics.Stopwatch]::StartNew()
    Write-Host "Guest windows ($n channels) $($apps['Chatterino'].Id) $($apps['Rusterino'].Id)"
    foreach($s in 31..120) {
      Start-Sleep -Milliseconds ([Math]::Max(0,1000*$s-$clock.ElapsedMilliseconds))
      foreach($name in 'Chatterino','Rusterino') {
        $p=$apps[$name]
        $p.Refresh()
        if($p.HasExited -or !$p.MainWindowHandle -or !$p.MainWindowTitle.StartsWith($name)){throw "$name missing at $s (exited $($p.HasExited), handle $($p.MainWindowHandle), title $($p.MainWindowTitle))"}
        $rows+=[pscustomobject]@{Channels=$n;Second=$s;App=$name;WorkingSetBytes=$p.WorkingSet64;PrivateBytes=$p.PrivateMemorySize64}
      }
    }
    $rows | Export-Csv $Output -NoTypeInformation
  } finally {
    foreach($p in $apps.Values) {if(!$p.HasExited){[void]$p.CloseMainWindow();if(!$p.WaitForExit(3500)){$p.Kill()}}}
  }
}
