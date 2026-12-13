<#
  The build loop: verify -> read the failures -> fix -> verify again, until the gate passes or progress stalls.

    powershell -File harness\loop.ps1 -Full -Gui                         # one verify, prints what to fix
    powershell -File harness\loop.ps1 -Full -Gui -MaxRounds 6 -FixCommand 'claude -p "Fix everything in harness\FAILURES.md, then stop."'

  Without -FixCommand it runs a single round (a person or an agent fixes, then runs it again).
  Stops early with exit code 2 when the same gates fail two rounds in a row (no progress), so a stuck builder
  cannot spin forever. Exit codes: 0 gate passed, 1 still failing, 2 stalled.
#>
param([int]$MaxRounds = 5, [string]$FixCommand, [switch]$Full, [switch]$Gui, [string]$ExtraCases, [string]$Exe)

$verify = Join-Path $PSScriptRoot 'verify.ps1'
$latest = Join-Path $PSScriptRoot 'runs\latest.json'
$prev = $null; $stalled = 0

for ($round = 1; $round -le $MaxRounds; $round++) {
  Write-Host "`n===== round $round of $MaxRounds =====" -ForegroundColor Cyan
  $args2 = @{}; if ($Full) { $args2.Full = $true }; if ($Gui) { $args2.Gui = $true }; if ($ExtraCases) { $args2.ExtraCases = $ExtraCases }; if ($Exe) { $args2.Exe = $Exe }
  & $verify @args2
  $rep = Get-Content $latest -Raw | ConvertFrom-Json
  if ($rep.verdict -eq 'PASS') { Write-Host "`nGATE PASSED in round $round." -ForegroundColor Green; exit 0 }

  $failing = (@($rep.results | Where-Object { $_.status -eq 'FAIL' }).id + @($rep.false_done)) -join ','
  Write-Host "`nStill failing: $failing" -ForegroundColor Red
  Write-Host "Details: harness\FAILURES.md"
  if ($prev -ne $null -and $failing -eq $prev) { $stalled++ } else { $stalled = 0 }
  if ($stalled -ge 1) { Write-Host "Same failures two rounds in a row: stopping (no progress)." -ForegroundColor Yellow; exit 2 }
  $prev = $failing

  if (-not $FixCommand) { exit 1 }
  Write-Host "Running fixer: $FixCommand"
  & cmd /c $FixCommand
}
exit 1
