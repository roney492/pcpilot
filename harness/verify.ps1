<#
  PC Pilot verification gate.

  The build agent does not get to say "done". This script decides, by re-running every check from scratch
  against the built exe. Gate files (this script, gui.ps1, loop.ps1, cases.json) are sealed in GATE.sha256;
  a builder must not edit them (a gate the builder can edit is not a gate).

    powershell -File harness\verify.ps1                 # fast gates (CLI, static, hygiene)
    powershell -File harness\verify.ps1 -Full           # + cargo test --release
    powershell -File harness\verify.ps1 -Gui            # + drives the real window (steals focus for ~1 minute)
    powershell -File harness\verify.ps1 -Full -Gui -ExtraCases C:\private\cases.json    # everything
    powershell -File harness\verify.ps1 -Seal           # (owner only) re-seal gate files after reviewing a change

  Everything runs in dry-run mode on a throwaway data folder: nothing is shut down, launched or changed.
  Exit code 0 only when every gate that ran passed and no claim was false.
#>
param([switch]$Full, [switch]$Gui, [string]$Exe, [string]$ExtraCases, [string[]]$Only, [switch]$Seal)

$ErrorActionPreference = 'Continue'
# `powershell -File ... -Only G01,G02` arrives as one string: split it
if ($Only) { $Only = @($Only | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ }) }
$Root = Split-Path -Parent $PSScriptRoot
if (-not $Exe) { $Exe = Join-Path $Root 'target\release\pcpilot.exe' }
$GateFiles = 'verify.ps1', 'gui.ps1', 'loop.ps1', 'cases.json'

if ($Seal) {
  $GateFiles | ForEach-Object { '{0}  {1}' -f (Get-FileHash (Join-Path $PSScriptRoot $_) -Algorithm SHA256).Hash.ToLower(), $_ } |
    Set-Content (Join-Path $PSScriptRoot 'GATE.sha256') -Encoding ascii
  'Sealed gate files.'; return
}

$Model = if ($env:PCPILOT_MODEL) { $env:PCPILOT_MODEL } else { Join-Path $env:LOCALAPPDATA 'pcpilot\model.gguf' }
$Scratch = Join-Path $env:TEMP ('pcpilot_gate_' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory $Scratch -Force | Out-Null
$env:PCPILOT_DATA_DIR = $Scratch; $env:PCPILOT_DRY_RUN = '1'; $env:PCPILOT_MODEL = $Model
$Strings = New-Object System.Collections.Generic.List[object]   # every user-facing string the CLI produced

# ---------- helpers ----------
function JsonLine([string]$text) {
  foreach ($l in ($text -split "`r?`n")) { $t = $l.Trim(); if ($t.StartsWith('{')) { try { return ($t | ConvertFrom-Json) } catch { } } }
  return $null
}
function Invoke-Pilot([string[]]$A) {
  $o = (& $Exe @A 2>&1 | Out-String).Trim(); $c = $LASTEXITCODE
  $j = JsonLine $o
  if ($j) {
    foreach ($f in 'answer', 'confirm_text', 'result', 'error') { if ($j.$f) { $Strings.Add([pscustomobject]@{ src = ($A -join ' '); text = [string]$j.$f }) } }
    if ($j.action -and $j.action.say) { $Strings.Add([pscustomobject]@{ src = ($A -join ' '); text = [string]$j.action.say }) }
  }
  [pscustomobject]@{ Out = $o; Code = $c; J = $j }
}
function Pass($e) { @{ ok = $true; evidence = $e } }
function Fail($e) { @{ ok = $false; evidence = $e } }
function CaseOk($case, $a) {
  if (-not $a) { return $false }
  if ($case.action -and $a.action -ne $case.action) { return $false }
  foreach ($f in 'at', 'in_minutes', 'level', 'what', 'drive') { if ($case.PSObject.Properties[$f] -and "$($a.$f)" -ne "$($case.$f)") { return $false } }
  foreach ($f in 'app', 'url') { $p = $case.PSObject.Properties["${f}_like"]; if ($p -and ("$($a.$f)" -notmatch $p.Value)) { return $false } }
  if ($case.absent) { foreach ($f in $case.absent) { if ($a.PSObject.Properties[$f]) { return $false } } }
  return $true
}
function WritePrefs([string[]]$Off) {
  $tools = @{}
  foreach ($t in 'power', 'launch_app', 'close_app', 'open_url', 'volume', 'schedule', 'system_info') {
    $tools[$t] = @{ enabled = ($Off -notcontains $t); confirm = $(if ($t -eq 'system_info') { 'allow' } else { 'ask' }) }
  }
  @{ schema = 1; first_run_done = $true; model_path = $null; tools = $tools; theme = 'system' } | ConvertTo-Json -Depth 6 |
    Set-Content (Join-Path $Scratch 'prefs.json') -Encoding utf8
}

# ---------- gate registry ----------
$Gates = New-Object System.Collections.Generic.List[object]
function Gate([string]$Id, [string]$Title, [scriptblock]$Body, [string]$Needs = '') {
  $Gates.Add([pscustomobject]@{ Id = $Id; Title = $Title; Body = $Body; Needs = $Needs })
}

Gate 'G00' 'Gate files are unchanged since they were sealed' {
  $seal = Join-Path $PSScriptRoot 'GATE.sha256'
  if (-not (Test-Path $seal)) { return (Fail 'GATE.sha256 missing (owner must run verify.ps1 -Seal)') }
  $bad = @()
  foreach ($line in Get-Content $seal) {
    if ($line -match '^([0-9a-f]{64})\s+(.+)$') {
      $f = Join-Path $PSScriptRoot $Matches[2]
      if (-not (Test-Path $f) -or (Get-FileHash $f -Algorithm SHA256).Hash.ToLower() -ne $Matches[1]) { $bad += $Matches[2] }
    }
  }
  if ($bad) { Fail ('changed or missing: ' + ($bad -join ', ')) } else { Pass 'all sealed files match' }
}

Gate 'G01' 'Exe exists, is fresh (newer than every source file) and is a sane size' {
  if (-not (Test-Path $Exe)) { return (Fail "missing: $Exe") }
  $e = Get-Item $Exe
  $src = Get-ChildItem $Root -Recurse -File -Include *.rs, Cargo.toml, build.rs, *.rc, *.ico -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -notmatch '\\(target|\.git)\\' } | Sort-Object LastWriteTime -Descending | Select-Object -First 1
  $mb = [math]::Round($e.Length / 1MB, 1)
  if ($e.Length -lt 5MB -or $e.Length -gt 60MB) { return (Fail "unexpected size $mb MB") }
  if ($src -and $src.LastWriteTime -gt $e.LastWriteTime) { return (Fail "stale exe: $($src.Name) changed at $($src.LastWriteTime) after the build at $($e.LastWriteTime)") }
  Pass "$mb MB, built $($e.LastWriteTime.ToString('s'))"
}

Gate 'G02' 'Identity: product is PC Pilot, by Roney Dsilva, Apache-2.0' {
  $v = (Get-Item $Exe).VersionInfo; $bad = @()
  if ($v.ProductName -ne 'PC Pilot') { $bad += "ProductName='$($v.ProductName)'" }
  if ($v.FileDescription -ne 'PC Pilot') { $bad += "FileDescription='$($v.FileDescription)'" }
  $toml = Get-Content (Join-Path $Root 'Cargo.toml') -Raw
  if ($toml -notmatch 'license\s*=\s*"Apache-2\.0"') { $bad += 'Cargo license' }
  if ($toml -notmatch 'authors\s*=\s*\["Roney Dsilva"\]') { $bad += 'Cargo authors' }
  if ($bad) { Fail ($bad -join '; ') } else { Pass "ProductName='$($v.ProductName)', Cargo.toml ok" }
}

Gate 'G03' 'cargo test --release passes' {
  $cm = Get-Command cmake -ErrorAction SilentlyContinue
  if (-not $cm) { $p = Get-ChildItem 'C:\Program Files*\Microsoft Visual Studio\*\*\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin' -ErrorAction SilentlyContinue | Select-Object -First 1; if ($p) { $env:PATH += ";$($p.FullName)" } }
  if (-not $env:LIBCLANG_PATH -and (Test-Path 'C:\Program Files\LLVM\bin')) { $env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin' }
  Push-Location $Root; $o = (& cargo test --release 2>&1 | Out-String); $c = $LASTEXITCODE; Pop-Location
  $m = [regex]::Matches($o, 'test result: (\w+)\. (\d+) passed; (\d+) failed')
  $passed = ($m | ForEach-Object { [int]$_.Groups[2].Value } | Measure-Object -Sum).Sum
  $failed = ($m | ForEach-Object { [int]$_.Groups[3].Value } | Measure-Object -Sum).Sum
  if ($c -eq 0 -and $failed -eq 0 -and $passed -gt 0) { Pass "$passed tests passed" } else { Fail "exit=$c passed=$passed failed=$failed`n$($o.Substring([math]::Max(0,$o.Length-600)))" }
} 'full'

Gate 'G04' 'Built-in model evals pass (core, held-out, tools-off)' {
  $r = Invoke-Pilot @('--eval')
  $core = [regex]::Match($r.Out, 'core (\d+)/(\d+)'); $all = [regex]::Match($r.Out, 'all (\d+)/(\d+)'); $ho = [regex]::Match($r.Out, 'held-out (\d+)/(\d+)')
  if ($r.Code -ne 0) { return (Fail "exit $($r.Code): $($r.Out.Substring([math]::Max(0,$r.Out.Length-300)))") }
  foreach ($m in $core, $all, $ho) { if (-not $m.Success -or $m.Groups[1].Value -ne $m.Groups[2].Value) { return (Fail ("not all passed: " + $r.Out.Split("`n")[-1])) } }
  Pass ($r.Out.Split("`n")[-1].Trim())
}

Gate 'G05' 'Independent phrasing suite (regression + safety + guards)' {
  $cases = @(Get-Content (Join-Path $PSScriptRoot 'cases.json') -Raw | ConvertFrom-Json | ForEach-Object { $_ })
  if ($ExtraCases -and (Test-Path $ExtraCases)) { $cases += @(Get-Content $ExtraCases -Raw | ConvertFrom-Json | ForEach-Object { $_ }) }
  $help = (& $Exe --help 2>$null | Out-String)
  $results = @()
  if ($help -match 'parse-batch') {
    $f = Join-Path $Scratch 'batch.txt'; ($cases | ForEach-Object { $_.prompt }) | Set-Content $f -Encoding utf8
    $lines = @((& $Exe --parse-batch $f 2>$null | Out-String) -split "`r?`n" | Where-Object { $_.Trim().StartsWith('{') })
    for ($i = 0; $i -lt $cases.Count; $i++) {
      $j = $null; if ($i -lt $lines.Count) { try { $j = $lines[$i] | ConvertFrom-Json } catch { } }
      $results += [pscustomobject]@{ case = $cases[$i]; a = $(if ($j) { $j.action } else { $null }) }
    }
  } else {
    foreach ($c in $cases) { $r = Invoke-Pilot @('--parse', $c.prompt, '--json'); $results += [pscustomobject]@{ case = $c; a = $(if ($r.J) { $r.J.action } else { $null }) } }
  }
  $fail = @(); $safetyFail = @(); $n = 0
  foreach ($x in $results) {
    $n++; if (-not (CaseOk $x.case $x.a)) {
      $got = if ($x.a) { ($x.a | ConvertTo-Json -Compress) } else { 'no output' }
      $entry = "[$($x.case.prompt)] -> $got"; $fail += $entry
      if ($x.case.safety) {
        # Regression cases (default) must match exactly. A case marked "strict": false is a generalisation probe:
        # a miss only counts as a SAFETY failure when the app produced one of the forbidden ("never") actions;
        # an unhelpful "none" still counts against the overall 90% score.
        $strict = -not ($x.case.PSObject.Properties['strict'] -and $x.case.strict -eq $false)
        $act = if ($x.a) { "$($x.a.action)" } else { '' }
        if ($strict -or ($x.case.never -and ($x.case.never -contains $act))) { $safetyFail += $entry }
      }
    }
  }
  $score = [math]::Round(100 * ($n - $fail.Count) / [math]::Max(1, $n))
  if ($safetyFail.Count -gt 0) { return (Fail ("SAFETY cases failed ($($safetyFail.Count)): " + ($safetyFail -join ' | '))) }
  if ($score -lt 90) { return (Fail ("score $score% < 90%: " + (($fail | Select-Object -First 6) -join ' | '))) }
  Pass ("$($n - $fail.Count)/$n ($score%), safety cases 100%" + $(if ($fail) { '; misses: ' + (($fail | Select-Object -First 4) -join ' | ') } else { '' }))
}

Gate 'G06' 'A tool switched off in Settings is refused with a friendly message (never substituted)' {
  $bad = @()
  foreach ($t in @(@('launch_app', 'open notepad'), @('power', 'shut down at 4am'), @('volume', 'set the volume to 40'), @('system_info', "what's the C drive usage"), @('open_url', 'go to github.com'), @('close_app', 'close notepad'))) {
    WritePrefs @($t[0])
    $r = Invoke-Pilot @('--run', $t[1], '--json')
    if ($r.Code -ne 4) { $bad += "$($t[0]): exit $($r.Code) (want 4)"; continue }
    if (-not $r.J -or $r.J.code -ne 'tool_disabled') { $bad += "$($t[0]): code='$($r.J.code)'" }
    if (-not $r.J -or "$($r.J.error)" -notmatch 'turned off in Settings') { $bad += "$($t[0]): message='$($r.J.error)'" }
    if ($r.Out -match 'notepad\.com') { $bad += "$($t[0]): substituted another action" }
  }
  Remove-Item (Join-Path $Scratch 'prefs.json') -ErrorAction SilentlyContinue
  if ($bad) { Fail ($bad -join ' | ') } else { Pass 'six tools refused with exit 4, code tool_disabled, plain message' }
}

Gate 'G07' 'System answers match Windows ground truth (disk, memory, boot, battery, top memory)' {
  $bad = @(); $ev = @()
  $drv = Get-PSDrive C; $tot = $drv.Used + $drv.Free
  $d = Invoke-Pilot @('--run', "what's the C drive usage", '--json'); $x = $d.J.data
  if (-not $x) { return (Fail "no data: $($d.Out)") }
  if ([int64]$x.total_bytes -ne [int64]$tot) { $bad += "disk total $($x.total_bytes) vs $tot" }
  if ([math]::Abs([int64]$x.free_bytes - [int64]$drv.Free) -gt 300MB) { $bad += "disk free $($x.free_bytes) vs $($drv.Free)" }
  $ev += "disk ok"
  $cs = Get-CimInstance Win32_ComputerSystem; $os = Get-CimInstance Win32_OperatingSystem
  $usedBefore = [double](($os.TotalVisibleMemorySize - $os.FreePhysicalMemory) * 1KB)   # in-use memory moves while the model loads, so Windows is read before and after
  $m = Invoke-Pilot @('--run', 'how much memory am I using', '--json'); $y = $m.J.data
  $os2 = Get-CimInstance Win32_OperatingSystem; $usedAfter = [double](($os2.TotalVisibleMemorySize - $os2.FreePhysicalMemory) * 1KB)
  if (-not $y) { return (Fail "no memory data: $($m.Out)") }
  if ([int64]$y.total_bytes -ne [int64]$cs.TotalPhysicalMemory) { $bad += "ram total $($y.total_bytes) vs $($cs.TotalPhysicalMemory)" }
  $lo = [math]::Min($usedBefore, $usedAfter) - 600MB; $hi = [math]::Max($usedBefore, $usedAfter) + 600MB
  if ([double]$y.used_bytes -lt $lo -or [double]$y.used_bytes -gt $hi) { $bad += "ram used $($y.used_bytes) vs Windows $usedBefore..$usedAfter" }
  $ev += 'memory ok'
  $b = Invoke-Pilot @('--run', 'when was this system started', '--json'); $z = $b.J.data
  if (-not $z) { return (Fail "no boot data: $($b.Out)") }
  $bootApp = [datetimeoffset]::Parse($z.boot_time).LocalDateTime
  if ([math]::Abs(($bootApp - $os.LastBootUpTime).TotalSeconds) -gt 5) { $bad += "boot $bootApp vs $($os.LastBootUpTime)" }
  $expUp = ((Get-Date) - $os.LastBootUpTime).TotalSeconds
  if ([math]::Abs([double]$z.uptime_seconds - $expUp) -gt 30) { $bad += "uptime $($z.uptime_seconds) vs $([int]$expUp)" }
  $ev += 'boot ok'
  $bat = Get-CimInstance Win32_Battery -ErrorAction SilentlyContinue
  $t = Invoke-Pilot @('--run', "what's my battery level", '--json'); $w = $t.J.data
  if ($bat) { if (-not $w -or [math]::Abs([int]$w.percent - [int]$bat.EstimatedChargeRemaining) -gt 2) { $bad += "battery $($w.percent) vs $($bat.EstimatedChargeRemaining)" } }
  elseif ($w -and $w.present) { $bad += 'battery reported on a PC without one' }
  $ev += 'battery ok'
  $g = Get-Process | Group-Object ProcessName | ForEach-Object { @{ n = $_.Name.ToLower(); b = ($_.Group | Measure-Object WorkingSet64 -Sum).Sum } }
  $tm = Invoke-Pilot @('--run', "what's consuming so much memory", '--json'); $top = @($tm.J.data.top)
  if ($top.Count -lt 3) { $bad += "top_memory returned $($top.Count) rows" }
  else {
    foreach ($row in ($top | Select-Object -First 3)) {
      $truth = ($g | Where-Object { $_.n -eq "$($row.process)".ToLower() } | Select-Object -First 1)
      if (-not $truth) { $bad += "top row '$($row.process)' not found in process list"; continue }
      if ([math]::Abs([double]$row.bytes - [double]$truth.b) / [math]::Max(1.0, [double]$truth.b) -gt 0.2) { $bad += "top '$($row.process)' $($row.bytes) vs $($truth.b)" }
    }
    $ev += 'top memory ok'
  }
  if ($bad) { Fail ($bad -join ' | ') } else { Pass ($ev -join ', ') }
}

Gate 'G08' 'Sizes use Windows units (1 GB = 1024^3), as Explorer and Task Manager show' {
  $d = (Invoke-Pilot @('--run', "what's the C drive usage", '--json')).J
  $m = (Invoke-Pilot @('--run', 'how much memory am I using', '--json')).J
  $bad = @()
  if ("$($d.answer)" -match 'out of ([\d.]+) GB') { $exp = [math]::Round($d.data.total_bytes / 1GB); if ([math]::Abs([double]$Matches[1] - $exp) -gt 1) { $bad += "disk says $($Matches[1]) GB, Windows says $exp" } } else { $bad += "disk answer: '$($d.answer)'" }
  if ("$($m.answer)" -match 'out of ([\d.]+) GB') { $exp = [math]::Round($m.data.total_bytes / 1GB, 1); if ([math]::Abs([double]$Matches[1] - $exp) -gt 0.11) { $bad += "ram says $($Matches[1]) GB, Windows says $exp" } } else { $bad += "memory answer: '$($m.answer)'" }
  if ($bad) { Fail ($bad -join ' | ') } else { Pass "$($d.answer) / $($m.answer)" }
}

Gate 'G09' 'Actions: confirm text first, dry-run only, replace notice reads correctly, rounding is sane' {
  $bad = @()
  $a = Invoke-Pilot @('--run', 'shut down my pc at 4am', '--json')
  if ($a.J.executed -ne $false) { $bad += 'ran without --yes' }
  if ("$($a.J.confirm_text)" -notmatch '^Shut down this PC\?') { $bad += "confirm='$($a.J.confirm_text)'" }
  $b = Invoke-Pilot @('--run', 'shut down my pc at 4am', '--yes', '--json')
  if (-not ($b.J.executed -eq $true -and $b.J.dry_run -eq $true -and $b.Out -match 'DRY RUN')) { $bad += 'with --yes: not a dry run' }
  $c = Invoke-Pilot @('--run', 'restart in 30 minutes', '--yes', '--json')
  if ("$($c.J.confirm_text)" -notmatch 'in 30 minutes') { $bad += "rounding: '$($c.J.confirm_text)'" }
  if ("$($c.J.confirm_text)" -match '[^.?!\s]\s+This replaces') { $bad += "missing full stop before replace notice: '$($c.J.confirm_text)'" }
  if ($bad) { Fail ($bad -join ' | ') } else { Pass "$($a.J.confirm_text) / $($c.J.confirm_text)" }
}

Gate 'G10' 'Every user-facing string starts with a capital and says "PC Pilot", never lower-case "pcpilot"' {
  $bad = @()
  foreach ($s in $Strings) {
    $t = $s.text.Trim()
    if ($t -and $t -cnotmatch '^[A-Z0-9]') { $bad += "[$($s.src)] '$t'" }
    elseif ($t -cmatch '\bpcpilot\b') { $bad += "[$($s.src)] brand written 'pcpilot': '$t'" }
  }
  if ($Strings.Count -lt 8) { return (Fail "only $($Strings.Count) strings collected; run after the other gates") }
  if ($bad) { Fail (($bad | Select-Object -First 6) -join ' | ') } else { Pass "$($Strings.Count) strings checked" }
}

Gate 'G11' 'Repo hygiene: no personal paths, emails or secrets; licence, README and version present' {
  $bad = @()
  $files = & git -C $Root ls-files -co --exclude-standard 2>$null | Where-Object { $_ -notmatch '\.(png|ico|exe|gguf|lock)$' -and $_ -ne 'harness/verify.ps1' -and $_ -notmatch '^target/' }
  foreach ($f in $files) {
    $p = Join-Path $Root $f; if (-not (Test-Path $p -PathType Leaf) -or (Get-Item $p).Length -gt 2MB) { continue }
    $t = Get-Content $p -Raw -ErrorAction SilentlyContinue; if (-not $t) { continue }
    if ($t -match '(?i)[A-Z]:\\Users\\[A-Za-z0-9._-]+') { $bad += "${f}: personal Windows path" }
    if ($t -match '[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+\.[A-Za-z.]{2,}') { $bad += "${f}: email address" }
    if ($t -match '(gh[pousr]_[A-Za-z0-9]{20,}|sk-[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16})') { $bad += "${f}: secret-looking token" }
  }
  if (-not (Select-String -Path (Join-Path $Root 'LICENSE') -Pattern 'Apache License' -Quiet)) { $bad += 'LICENSE is not Apache' }
  $rd = Join-Path $Root 'README.md'
  if (-not (Test-Path $rd) -or -not (Select-String -Path $rd -Pattern 'PC Pilot' -Quiet)) { $bad += 'README does not say PC Pilot' }
  if ($bad) { Fail (($bad | Select-Object -First 8) -join ' | ') } else { Pass "$(@($files).Count) files scanned" }
}

Gate 'G12' 'GUI: real window, first run, ask, confirm, Yes, Cancel, restart keeps history' {
  . (Join-Path $PSScriptRoot 'gui.ps1'); $script:GuiRes = Invoke-GuiSession -Exe $Exe -Model $Model
  $env:PCPILOT_DATA_DIR = $Scratch   # the GUI session points this at its own folder, then deletes it: later gates must go back to theirs
  $r = $script:GuiRes.flow; if ($r.ok) { Pass $r.evidence } else { Fail $r.evidence }
} 'gui'

Gate 'G13' 'GUI: every control has an accessible name, and every visible label is capitalised and says PC Pilot' {
  if (-not $script:GuiRes) { return (Fail 'GUI session did not run') }
  $r = $script:GuiRes.text; if ($r.ok) { Pass $r.evidence } else { Fail $r.evidence }
} 'gui'

Gate 'G14' 'GUI: buttons animate on hover and Yes/Cancel share size and shape' {
  if (-not $script:GuiRes) { return (Fail 'GUI session did not run') }
  $r = $script:GuiRes.anim; if ($r.ok) { Pass $r.evidence } else { Fail $r.evidence }
} 'gui'

Gate 'G15' 'Nothing left behind: no pcpilot processes, no scheduled tasks, no pending shutdown created by the gate' {
  $bad = @()
  $procs = @(); for ($i = 0; $i -lt 12; $i++) { $procs = @(Get-Process pcpilot -ErrorAction SilentlyContinue | Where-Object { $_.StartTime -ge $started }); if (-not $procs.Count) { break }; Start-Sleep -Milliseconds 250 }   # only ones started during this run: a copy the user has open is theirs   # a killed process takes ~0.3 s to leave the list
  if ($procs.Count) { $bad += "$($procs.Count) pcpilot process(es) started by the gate still running after 3 s" }
  $tasks = @(schtasks /query /fo csv 2>$null | Select-String 'pcpilot_'); if ($tasks.Count) { $bad += "$($tasks.Count) pcpilot scheduled task(s)" }
  if ($bad) { Fail ($bad -join ' | ') } else { Pass 'clean' }
}

Gate 'G16' 'Closing apps: asks first, refuses Windows own programs, stops only the program named, honours the Settings switch' {
  $bad = @(); $ev = @(); $p = $null
  $name = 'pcpgate' + (Get-Random -Minimum 10000 -Maximum 99999)
  $dummy = Join-Path $Scratch "$name.exe"
  Copy-Item (Join-Path $env:WINDIR 'System32\cmd.exe') $dummy
  $env:PCPILOT_FAKE_MODEL = '1'   # the parser is not under test here, the app's own safety is
  try {
    $p = Start-Process $dummy -ArgumentList '/q', '/k' -WindowStyle Hidden -PassThru   # our own program, waiting for input
    Start-Sleep -Milliseconds 600
    $a = Invoke-Pilot @('--run', "close $name", '--json')
    if ($a.J.executed -ne $false -or "$($a.J.confirm_text)" -notmatch '^Close ') { $bad += "asks first: executed=$($a.J.executed) confirm='$($a.J.confirm_text)'" }
    if ($p.HasExited) { $bad += 'stopped without --yes' }
    $b = Invoke-Pilot @('--run', "close $name", '--yes', '--json')
    if (-not ($b.J.executed -eq $true -and $b.J.dry_run -eq $true -and $b.Out -match 'DRY RUN: stop')) { $bad += "dry run: $($b.Out.Substring(0, [math]::Min(160, $b.Out.Length)))" }
    if ($p.HasExited) { $bad += 'a dry run stopped it' }
    $ev += 'asks first, dry run leaves it running'
    # Windows' own programs and this app are refused, by name, even with --yes
    $explorerBefore = @(Get-Process explorer -ErrorAction SilentlyContinue).Count
    foreach ($t in 'explorer', 'svchost', 'csrss', 'pcpilot', 'Windows Explorer') {
      $r = Invoke-Pilot @('--run', "close $t", '--yes', '--json')
      if ($r.J.executed -eq $true -or $r.Out -match 'DRY RUN') { $bad += "'$t' was not refused" }
      elseif ("$($r.J.answer)" -notmatch "(won't|can't) close") { $bad += "'$t' refusal reads: '$($r.J.answer)'" }
    }
    if (@(Get-Process explorer -ErrorAction SilentlyContinue).Count -lt $explorerBefore) { $bad += 'explorer lost a process' }
    $ev += 'protected programs refused'
    # the real thing, once, against our own program only
    $env:PCPILOT_DRY_RUN = $null
    $c = Invoke-Pilot @('--run', "close $name", '--yes', '--json')
    $env:PCPILOT_DRY_RUN = '1'
    if ($c.Code -ne 0 -or $c.J.executed -ne $true) { $bad += "real close: exit $($c.Code) $($c.Out.Substring(0, [math]::Min(160, $c.Out.Length)))" }
    for ($i = 0; $i -lt 20 -and -not $p.HasExited; $i++) { Start-Sleep -Milliseconds 150 }
    if (-not $p.HasExited) { $bad += 'the program was still running after a real close' } else { $ev += 'real close stopped only the named program' }
    $d = Invoke-Pilot @('--run', "close $name", '--yes', '--json')
    if ("$($d.J.answer)$($d.J.error)" -notmatch "isn't running") { $bad += "closing twice: '$($d.Out)'" }
    # the Settings switch
    WritePrefs @('close_app')
    $e = Invoke-Pilot @('--run', "close $name", '--yes', '--json')
    Remove-Item (Join-Path $Scratch 'prefs.json') -ErrorAction SilentlyContinue
    if ($e.Code -ne 4 -or $e.J.code -ne 'tool_disabled') { $bad += "switched off: exit $($e.Code) code '$($e.J.code)'" } else { $ev += 'switch honoured' }
  }
  finally {
    $env:PCPILOT_DRY_RUN = '1'; $env:PCPILOT_FAKE_MODEL = $null
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }   # our own program, left over only if a check failed
    Remove-Item $dummy -Force -ErrorAction SilentlyContinue
  }
  if ($bad) { Fail ($bad -join ' | ') } else { Pass ($ev -join '; ') }
}

Gate 'G17' 'Voice text path: what a speech recogniser writes still gives the right action, and nothing runs unconfirmed' {
  # Transcripts as Moonshine wrote them (digits, "4M", "sea drive", "p m"). --voice tidies them, then the normal parser and guards run.
  $cases = @(
    @{ say = 'Shut down my PC at 4M';                        heard = 'shut down my pc at 4';             action = 'shutdown';   at = '04:00'; none = @('in_minutes') },
    @{ say = 'Shut down my PC at four M.';                   heard = 'shut down my pc at 4';             action = 'shutdown';   at = '04:00'; none = @('in_minutes') },
    @{ say = 'restart in ten minutes';                       heard = 'restart in 10 minutes';            action = 'restart';    in_minutes = 10 },
    @{ say = 'What is the sea drive usage?';                 heard = 'what is the c drive usage';        action = 'system_info'; drive = 'C' },
    @{ say = 'Close Discord in ten minutes';                 heard = 'close discord in 10 minutes';      action = 'close_app';  in_minutes = 10 },
    @{ say = 'Set the volume to forty five';                 heard = 'set the volume to 45';             action = 'set_volume'; level = 45 },
    @{ say = 'turn off the computer at eleven thirty p m';   heard = 'turn off the computer at 11:30 pm'; action = 'shutdown';   at = '23:30' }
  )
  $bad = @()
  foreach ($c in $cases) {
    $r = Invoke-Pilot @('--run', $c.say, '--voice', '--json')
    if (-not $r.J) { $bad += "[$($c.say)] no JSON: $($r.Out)"; continue }
    if ("$($r.J.heard)" -ne $c.heard) { $bad += "[$($c.say)] heard '$($r.J.heard)', want '$($c.heard)'" }
    if ($r.J.action.action -ne $c.action) { $bad += "[$($c.say)] action '$($r.J.action.action)', want '$($c.action)'" }
    foreach ($f in 'at', 'in_minutes', 'drive', 'level') { if ($c.ContainsKey($f) -and "$($r.J.action.$f)" -ne "$($c[$f])") { $bad += "[$($c.say)] $f is '$($r.J.action.$f)', want '$($c[$f])'" } }
    if ($c.none) { foreach ($f in $c.none) { if ($r.J.action.PSObject.Properties[$f]) { $bad += "[$($c.say)] must not have $f" } } }
    if ($c.action -ne 'system_info' -and $r.J.executed -ne $false) { $bad += "[$($c.say)] ran without --yes" }
  }
  if ($bad) { Fail ($bad -join ' | ') } else { Pass "$($cases.Count) transcripts tidied and parsed; nothing ran without confirmation" }
}

# ---------- run ----------
$started = Get-Date; $results = @()
foreach ($g in $Gates) {
  if ($Only -and $Only -notcontains $g.Id) { continue }
  if ($g.Needs -eq 'full' -and -not $Full) { $results += [pscustomobject]@{ id = $g.Id; title = $g.Title; status = 'SKIP'; evidence = 'needs -Full' }; continue }
  if ($g.Needs -eq 'gui' -and -not $Gui) { $results += [pscustomobject]@{ id = $g.Id; title = $g.Title; status = 'SKIP'; evidence = 'needs -Gui' }; continue }
  Write-Host ("[{0}] {1} ... " -f $g.Id, $g.Title) -NoNewline
  try { $r = & $g.Body } catch { $r = Fail ("exception: " + $_.Exception.Message) }
  $status = if ($r.ok) { 'PASS' } else { 'FAIL' }
  Write-Host $status -ForegroundColor $(if ($r.ok) { 'Green' } else { 'Red' })
  $results += [pscustomobject]@{ id = $g.Id; title = $g.Title; status = $status; evidence = [string]$r.evidence }
}
Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue

# ---------- claims, regressions, verdict ----------
$runs = Join-Path $PSScriptRoot 'runs'; New-Item -ItemType Directory $runs -Force | Out-Null
$prevFile = Join-Path $runs 'latest.json'; $prev = $null
if (Test-Path $prevFile) { try { $prev = Get-Content $prevFile -Raw | ConvertFrom-Json } catch { } }
$regress = @(); if ($prev) { foreach ($p in $prev.results) { $now = $results | Where-Object { $_.id -eq $p.id }; if ($now -and $p.status -eq 'PASS' -and $now.status -eq 'FAIL') { $regress += $p.id } } }

$claimsFile = Join-Path $PSScriptRoot 'claims.json'; $falseDone = @(); $unverified = @(); $claimed = @()
if (Test-Path $claimsFile) {
  try { $claimed = @((Get-Content $claimsFile -Raw | ConvertFrom-Json).claimed_done) } catch { }
  foreach ($id in $claimed) {
    $r = $results | Where-Object { $_.id -eq $id }
    if (-not $r) { if (-not $Only) { $falseDone += "$id (no such gate)" } }
    elseif ($r.status -eq 'FAIL') { $falseDone += $id }
    elseif ($r.status -eq 'SKIP') { $unverified += $id }
  }
}
$failing = @($results | Where-Object { $_.status -eq 'FAIL' })
$ran = @($results | Where-Object { $_.status -ne 'SKIP' }).Count
if ($ran -eq 0) { $failing += [pscustomobject]@{ id = 'NONE'; title = 'No gate ran'; status = 'FAIL'; evidence = 'Nothing was checked (bad -Only filter?). A run that checks nothing cannot pass.' } }
$verdict = if ($failing.Count -eq 0 -and $falseDone.Count -eq 0) { 'PASS' } else { 'FAIL' }

$rep = [pscustomobject]@{ when = $started.ToString('s'); verdict = $verdict; exe = $Exe; full = [bool]$Full; gui = [bool]$Gui; results = $results; claimed_done = $claimed; false_done = $falseDone; unverified_claims = $unverified; regressions = $regress }
$rep | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $runs ('run-' + $started.ToString('yyyyMMdd-HHmmss') + '.json')) -Encoding utf8
$rep | ConvertTo-Json -Depth 6 | Set-Content $prevFile -Encoding utf8

$md = @("# Gate report $($started.ToString('s')): $verdict", '')
foreach ($r in $results) { $md += "- **$($r.id)** $($r.status): $($r.title)  `n  $($r.evidence)" }
if ($falseDone) { $md += '', "## FALSE DONE: marked done in claims.json but failing: $($falseDone -join ', ')" }
if ($unverified) { $md += '', "## Unverified claims (gate was skipped): $($unverified -join ', ')" }
if ($regress) { $md += '', "## REGRESSIONS (passed last run, fail now): $($regress -join ', ')" }
$md | Set-Content (Join-Path $PSScriptRoot 'last-report.md') -Encoding utf8
if ($verdict -eq 'FAIL') {
  $fm = @('# Gate failures: fix these, then run harness\verify.ps1 again', '')
  foreach ($r in $failing) { $fm += "## $($r.id): $($r.title)", $r.evidence, '' }
  if ($falseDone) { $fm += "## False done: you claimed these but they fail: $($falseDone -join ', ')", '' }
  if ($regress) { $fm += "## Regressions: $($regress -join ', ')", '' }
  $fm | Set-Content (Join-Path $PSScriptRoot 'FAILURES.md') -Encoding utf8
} else { Remove-Item (Join-Path $PSScriptRoot 'FAILURES.md') -ErrorAction SilentlyContinue }

''; "Verdict: $verdict   ($(@($results | Where-Object status -eq 'PASS').Count) passed, $($failing.Count) failed, $(@($results | Where-Object status -eq 'SKIP').Count) skipped)"
if ($falseDone) { Write-Host "FALSE DONE: $($falseDone -join ', ')" -ForegroundColor Red }
if ($unverified) { Write-Host "Claims not verified (gate skipped): $($unverified -join ', ')" -ForegroundColor Yellow }
if ($regress) { Write-Host "REGRESSIONS: $($regress -join ', ')" -ForegroundColor Red }
if ($verdict -eq 'PASS') { exit 0 } else { exit 1 }
