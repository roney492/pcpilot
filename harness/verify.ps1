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

Gate 'G18' 'Floating button: appears when the window is not in front, never takes focus, keeps animating, drags and clicks with the real mouse, has a working right-click menu, is off when switched off, and stays cheap' {
  if (-not ('GP' -as [type])) {
    Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class GP {
  delegate bool Cb(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Cb cb, IntPtr l);
  [DllImport("user32.dll")] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, IntPtr e);
  [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
  public static int[] Cursor() { POINT p; GetCursorPos(out p); return new int[] { p.X, p.Y }; }
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
  /// "title|handle|exstyle|width|height|left|top|visible" for each titled window of the process
  public static List<string> Windows(uint pid) {
    var l = new List<string>();
    EnumWindows((h, p) => { uint q; GetWindowThreadProcessId(h, out q); if (q == pid) { var s = new StringBuilder(256); GetWindowText(h, s, 256); if (s.Length > 0) { RECT r; GetWindowRect(h, out r);
      l.Add(s + "|" + h.ToInt64() + "|" + GetWindowLong(h, -20) + "|" + (r.R - r.L) + "|" + (r.B - r.T) + "|" + r.L + "|" + r.T + "|" + IsWindowVisible(h)); } } return true; }, IntPtr.Zero);
    return l;
  }
  [StructLayout(LayoutKind.Sequential)] struct GTI { public int cbSize, flags; public IntPtr hwndActive, hwndFocus, hwndCapture, hwndMenuOwner, hwndMoveSize, hwndCaret; public RECT rcCaret; }
  [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint tid, ref GTI i);
  /// True while the thread that owns this window is showing a menu.
  public static bool InMenu(IntPtr h) { uint pid; uint tid = GetWindowThreadProcessId(h, out pid); var i = new GTI(); i.cbSize = Marshal.SizeOf(i); return GetGUIThreadInfo(tid, ref i) && (i.flags & 4) != 0; }
  public static string Screen() { return GetSystemMetrics(76) + "," + GetSystemMetrics(77) + "," + GetSystemMetrics(78) + "," + GetSystemMetrics(79); }
}
'@
  }
  $bad = @(); $ev = @(); $procs = @()
  $tools = @{}; foreach ($t in 'power', 'launch_app', 'close_app', 'open_url', 'volume', 'schedule', 'system_info') { $tools[$t] = @{ enabled = $true; confirm = 'ask' } }
  $env:PCPILOT_FAKE_MODEL = '1'
  try {
    foreach ($case in 'on', 'off') {
      $dir = Join-Path $Scratch "button_$case"; New-Item -ItemType Directory $dir -Force | Out-Null
      $pref = @{ schema = 1; first_run_done = $true; model_path = $null; tools = $tools; theme = 'dark' }; if ($case -eq 'off') { $pref.button = $false }
      [IO.File]::WriteAllText((Join-Path $dir 'prefs.json'), ($pref | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding $false))
      $env:PCPILOT_DATA_DIR = $dir
      $proc = Start-Process $Exe -PassThru; $procs += $proc
      $main = $null
      for ($i = 0; $i -lt 60 -and -not $main; $i++) { Start-Sleep -Milliseconds 500; $main = [GP]::Windows($proc.Id) | Where-Object { $_ -like 'PC Pilot|*' } | Select-Object -First 1 }
      if (-not $main) { $bad += "[$case] no main window"; continue }
      Start-Sleep -Seconds 2
      $mh = [IntPtr][int64]($main.Split('|')[1])
      if ($case -eq 'on') {
        # with PC Pilot in front the button must be hidden (checked only when Windows lets this script bring the window forward)
        [GP]::ShowWindow($mh, 9) | Out-Null; [GP]::SetForegroundWindow($mh) | Out-Null; Start-Sleep -Seconds 2
        if ([GP]::GetForegroundWindow() -eq $mh) {
          $front = [GP]::Windows($proc.Id) | Where-Object { $_ -like 'PC Pilot button|*|True' } | Select-Object -First 1
          if ($front) { $bad += 'the button is on screen while the PC Pilot window is in front' } else { $ev += 'hidden while PC Pilot is in front' }
        } else { $ev += 'in-front case not checked (Windows would not give this script the foreground)' }
      }
      [GP]::ShowWindow($mh, 6) | Out-Null   # minimise our own test window: it is not in front now
      Start-Sleep -Seconds 3
      $btn = [GP]::Windows($proc.Id) | Where-Object { $_ -like 'PC Pilot button|*' } | Select-Object -First 1
      if ($case -eq 'off') {
        if ($btn) { $bad += 'the button window exists although it is switched off in the settings' } else { $ev += 'switched off: no button window' }
      } else {
        if (-not $btn) { $bad += 'no button window while the main window is minimised'; continue }
        if ($btn -notlike '*|True') { $bad += 'the button is not on screen while the main window is minimised'; continue }
        $f = $btn.Split('|'); $ex = [int64]$f[2]; $w = [int]$f[3]; $h = [int]$f[4]
        if (-not ($ex -band 0x8)) { $bad += 'the button is not always on top' }
        if (-not ($ex -band 0x08000000)) { $bad += 'the button can take the keyboard focus (no WS_EX_NOACTIVATE)' }
        if (-not ($ex -band 0x80)) { $bad += 'the button shows in Alt+Tab (no WS_EX_TOOLWINDOW)' }
        if ($w -lt 40 -or $w -gt 160 -or [math]::Abs($w - $h) -gt 2) { $bad += "the button is ${w}x${h} px, want a small square" }
        $sc = [GP]::Screen().Split(','); $l = [int]$f[5]; $t = [int]$f[6]
        if ($l -lt [int]$sc[0] -or $t -lt [int]$sc[1] -or $l + $w -gt [int]$sc[0] + [int]$sc[2] -or $t + $h -gt [int]$sc[1] + [int]$sc[3]) { $bad += 'the button is not on a screen' }
        Start-Sleep -Seconds 10   # well past the entrance: the animation must still be running
        $proc.Refresh(); $c0 = $proc.TotalProcessorTime.TotalSeconds; $t0 = Get-Date
        Start-Sleep -Seconds 6
        $proc.Refresh(); $pct = ($proc.TotalProcessorTime.TotalSeconds - $c0) / ((Get-Date) - $t0).TotalSeconds * 100
        if ($pct -gt 5) { $bad += ('the animated button uses {0:N1}% of a core, want under 5%' -f $pct) }
        # it keeps moving: its own pixels change from one moment to the next (the script must be DPI aware, or the screen grab of a layered window stands still)
        Add-Type -AssemblyName System.Drawing; [GP]::SetProcessDPIAware() | Out-Null
        $btn = [GP]::Windows($proc.Id) | Where-Object { $_ -like 'PC Pilot button|*' } | Select-Object -First 1; $f = $btn.Split('|'); $w = [int]$f[3]; $h = [int]$f[4]; $l = [int]$f[5]; $t = [int]$f[6]
        $seen = @{}
        for ($i = 0; $i -lt 10; $i++) {
          $bmp = New-Object System.Drawing.Bitmap $w, $h
          $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($l, $t, 0, 0, $bmp.Size); $g.Dispose()
          $ms = New-Object IO.MemoryStream; $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
          $seen[[BitConverter]::ToString((New-Object Security.Cryptography.SHA1Managed).ComputeHash($ms.ToArray()))] = 1
          Start-Sleep -Milliseconds 300
        }
        if ($seen.Count -lt 3) { $bad += "the button stands still: $($seen.Count) different pictures in 3 s, want an animation that keeps going" }
        # the real mouse: drag it, then click it (this moves the pointer for a moment; it is put back)
        $cur = [GP]::Cursor(); $cx = $l + [int]($w / 2); $cy = $t + [int]($h / 2)
        [GP]::SetCursorPos($cx, $cy) | Out-Null; Start-Sleep -Milliseconds 400
        [GP]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 150
        for ($i = 1; $i -le 16; $i++) { [GP]::SetCursorPos($cx - 8 * $i, $cy - 6 * $i) | Out-Null; Start-Sleep -Milliseconds 30 }
        Start-Sleep -Milliseconds 200; [GP]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 700
        $now = [GP]::Windows($proc.Id)
        $b2 = $now | Where-Object { $_ -like 'PC Pilot button|*' } | Select-Object -First 1; $m2 = $now | Where-Object { $_ -like 'PC Pilot|*' } | Select-Object -First 1
        if (-not $b2) { $bad += 'the button disappeared when it was dragged' }
        else {
          $f2 = $b2.Split('|'); $dx = [int]$f2[5] - $l; $dy = [int]$f2[6] - $t
          if ([math]::Abs($dx + 128) -gt 8 -or [math]::Abs($dy + 96) -gt 8) { $bad += "dragging by (-128,-96) moved the button by ($dx,$dy)" } else { $ev += "dragged to where the mouse went ($dx,$dy)" }
        }
        if ($m2 -and -not [GP]::IsIconic([IntPtr][int64]$m2.Split('|')[1])) { $bad += 'a drag opened the main window: it must only move the button' }
        if ($b2) {
          $f2 = $b2.Split('|'); $px = [int]$f2[5] + [int]([int]$f2[3] / 2); $py = [int]$f2[6] + [int]([int]$f2[4] / 2)
          [GP]::SetCursorPos($px, $py) | Out-Null; Start-Sleep -Milliseconds 300
          [GP]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 80; [GP]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Seconds 2
          $m3 = [GP]::Windows($proc.Id) | Where-Object { $_ -like 'PC Pilot|*' } | Select-Object -First 1
          if (-not $m3 -or [GP]::IsIconic([IntPtr][int64]$m3.Split('|')[1])) { $bad += 'a click on the button did not bring PC Pilot back' } else { $ev += 'a click brings PC Pilot back' }
        }
        # the right-click menu: it opens on the button, Esc closes it and the keyboard goes back, and "Hide this button" switches the button off for good
        Add-Type -AssemblyName System.Windows.Forms
        $mm = [GP]::Windows($proc.Id) | Where-Object { $_ -like 'PC Pilot|*' } | Select-Object -First 1
        if ($mm) { [GP]::ShowWindow([IntPtr][int64]$mm.Split('|')[1], 6) | Out-Null; Start-Sleep -Seconds 3 }   # minimised again: the button is back
        $b3 = [GP]::Windows($proc.Id) | Where-Object { $_ -like 'PC Pilot button|*|True' } | Select-Object -First 1
        if (-not $b3) { $bad += 'the button did not come back when the window was minimised again, so its menu could not be tried' }
        else {
          $f3 = $b3.Split('|'); $bh = [IntPtr][int64]$f3[1]; $qx = [int]$f3[5] + [int]([int]$f3[3] / 2); $qy = [int]$f3[6] + [int]([int]$f3[4] / 2)
          $fg = [GP]::GetForegroundWindow(); $opened = $false
          foreach ($try in 1, 2) {
            [GP]::SetCursorPos($qx, $qy) | Out-Null; Start-Sleep -Milliseconds 500
            [GP]::mouse_event(0x0008, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 80; [GP]::mouse_event(0x0010, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 1200
            $opened = [GP]::InMenu($bh)
            if ($try -eq 1) {
              if (-not $opened) { $bad += 'a right click on the button did not open a menu'; break }
              [System.Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep -Milliseconds 800   # keys only go out while the menu has the keyboard
              if ([GP]::InMenu($bh)) { $bad += 'Esc did not close the button menu'; break }
              if ([GP]::GetForegroundWindow() -ne $fg) { $bad += 'closing the button menu did not give the keyboard back to the app that had it' } else { $ev += 'right click opens a menu, Esc closes it, the keyboard goes back' }
            } elseif ($opened) {
              [System.Windows.Forms.SendKeys]::SendWait('{DOWN}{DOWN}{ENTER}'); Start-Sleep -Milliseconds 1800   # second item: Hide this button
              $still = [GP]::Windows($proc.Id) | Where-Object { $_ -like 'PC Pilot button|*|True' } | Select-Object -First 1
              if ($still) { $bad += 'Hide this button did not remove the button' }
              else {
                # a minimised window draws nothing, so the setting is saved when it is next opened; the button must then stay off
                $mhw = [IntPtr][int64]$mm.Split('|')[1]; [GP]::ShowWindow($mhw, 9) | Out-Null; Start-Sleep -Milliseconds 3000
                $saved = Get-Content (Join-Path $dir 'prefs.json') -Raw -ErrorAction SilentlyContinue
                [GP]::ShowWindow($mhw, 6) | Out-Null; Start-Sleep -Seconds 3
                $back = [GP]::Windows($proc.Id) | Where-Object { $_ -like 'PC Pilot button|*|True' } | Select-Object -First 1
                if ($saved -notmatch '"button":\s*false') { $bad += 'Hide this button was not saved once the window was opened again' }
                elseif ($back) { $bad += 'the button came back after Hide this button' }
                else { $ev += 'Hide this button removes it at once and keeps it off' }
              }
            } else { $bad += 'the menu would not open a second time' }
          }
        }
        [GP]::SetCursorPos($cur[0], $cur[1]) | Out-Null
        $ev += ('button shown, always on top, no focus, {0}x{1} px, {2} pictures in 3 s, {3:N1}% of a core' -f $w, $h, $seen.Count, $pct)
      }
      if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
    }
  }
  finally {
    foreach ($q in $procs) { if (-not $q.HasExited) { Stop-Process -Id $q.Id -Force -ErrorAction SilentlyContinue } }
    $env:PCPILOT_DATA_DIR = $Scratch; $env:PCPILOT_FAKE_MODEL = $null
  }
  if ($bad) { Fail ($bad -join ' | ') } else { Pass ($ev -join '; ') }
} 'gui'

Gate 'G19' 'Network questions match Windows: adapter, gateway, Wi-Fi name and signal, router latency, name lookup, and the apps that hold connections' {
  $bad = @(); $ev = @()
  $n = Invoke-Pilot @('--run', 'check my internet connection', '--json'); $x = $n.J.data
  if (-not $x -or $null -eq $x.connected) { return (Fail "no network data: $($n.Out)") }
  $route = Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | Where-Object { (Get-NetAdapter -InterfaceIndex $_.InterfaceIndex -ErrorAction SilentlyContinue).Status -eq 'Up' } | Sort-Object { $_.RouteMetric + (Get-NetIPInterface -InterfaceIndex $_.InterfaceIndex -AddressFamily IPv4 -ErrorAction SilentlyContinue).InterfaceMetric } | Select-Object -First 1
  if (-not $route) {
    if ($x.connected) { $bad += 'the app says connected, Windows has no default route' } else { $ev += "offline: '$($x.verdict)'" }
  } else {
    if (-not $x.connected) { $bad += "the app says not connected ($($x.verdict)), Windows has a default route" }
    else {
      $ups = @(Get-NetRoute -DestinationPrefix '0.0.0.0/0' | ForEach-Object { $_.NextHop })
      if ($ups -notcontains "$($x.gateway)") { $bad += "gateway $($x.gateway) is not one of Windows' default gateways ($($ups -join ', '))" }
      $ad = Get-NetAdapter | Where-Object { $_.Status -eq 'Up' -and ($_.Name -eq $x.adapter) }
      if (-not $ad) { $bad += "adapter '$($x.adapter)' is not an up adapter in Windows" } else { $ev += "adapter and gateway ok" }
      if ($x.type -eq 'wifi') {
        $w = (netsh wlan show interfaces) -join "`n"
        $ssid = if ($w -match '(?m)^\s*SSID\s*:\s*(.+?)\s*$') { $Matches[1] } else { $null }
        $sig = if ($w -match '(?m)^\s*Signal\s*:\s*(\d+)%') { [int]$Matches[1] } else { $null }
        if ($ssid -and $x.ssid -ne $ssid) { $bad += "Wi-Fi name '$($x.ssid)' vs Windows '$ssid'" }
        if ($null -ne $sig -and [math]::Abs([int]$x.signal_percent - $sig) -gt 15) { $bad += "signal $($x.signal_percent)% vs Windows $sig%" }
        $ev += "Wi-Fi '$ssid' $sig% ok"
      }
      if ($x.router_ms) {
        $p = @(Test-Connection -ComputerName "$($x.gateway)" -Count 4 -ErrorAction SilentlyContinue)
        if ($p.Count -gt 0) {
          $avg = ($p | ForEach-Object { if ($null -ne $_.ResponseTime) { $_.ResponseTime } else { $_.Latency } } | Measure-Object -Average).Average
          if ([math]::Abs([double]$x.router_ms - $avg) -gt 25) { $bad += "router latency $($x.router_ms) ms vs Windows $([int]$avg) ms" } else { $ev += "router $([int]$x.router_ms) ms vs $([int]$avg) ms" }
        }
      }
      $dnsWin = [bool](Resolve-DnsName www.microsoft.com -Type A -ErrorAction SilentlyContinue)
      if ([bool]$x.dns_ok -ne $dnsWin) { $bad += "name lookup: app $($x.dns_ok), Windows $dnsWin" } else { $ev += 'name lookup ok' }
    }
  }
  $t = Invoke-Pilot @('--run', 'which apps are using my bandwidth', '--json'); $top = @($t.J.data.top); $answer = "$($t.J.answer)"
  if ($null -eq $t.J.data) { $bad += "no top_network data: $($t.Out)" }
  else {
    $owners = @(Get-NetTCPConnection -State Established -ErrorAction SilentlyContinue | Select-Object -ExpandProperty OwningProcess -Unique | ForEach-Object { (Get-Process -Id $_ -ErrorAction SilentlyContinue).ProcessName.ToLower() } | Where-Object { $_ })
    foreach ($row in $top) { if ($owners -notcontains "$($row.process)".ToLower()) { $bad += "'$($row.process)' has no established connection in Windows" } }
    if ($answer -notmatch 'estimate|quiet|No app') { $bad += 'the bandwidth answer does not say it is an estimate' }
    $ev += "$($top.Count) connected apps listed, all real"
  }
  if ($bad) { Fail ($bad -join ' | ') } else { Pass ($ev -join '; ') }
}

Gate 'G20' 'Crash history matches the Windows event log: app crashes and hangs, unexpected shutdowns, planned restarts and disk errors, with no paths or names in the answer' {
  $bad = @(); $ev = @()
  $a = Invoke-Pilot @('--run', 'what crashed on my pc', '--json'); $x = $a.J.data
  if (-not $x -or $null -eq $x.app_crash_events) { return (Fail "no crash data: $($a.Out)") }
  $since = (Get-Date).AddDays(-30)
  function Count-Ev($log, $provider, $ids) { @(Get-WinEvent -FilterHashtable @{ LogName = $log; ProviderName = $provider; Id = $ids; StartTime = $since } -ErrorAction SilentlyContinue) }
  $crash = Count-Ev 'Application' 'Application Error' 1000; $hang = Count-Ev 'Application' 'Application Hang' 1002
  $k41 = (Count-Ev 'System' 'Microsoft-Windows-Kernel-Power' 41).Count; $e6008 = (Count-Ev 'System' 'EventLog' 6008).Count
  $planned = (Count-Ev 'System' 'User32' 1074).Count
  $disk = (Count-Ev 'System' 'disk' @(7, 11, 51)).Count + (Count-Ev 'System' 'Ntfs' 55).Count
  $cap = 400
  if ([int]$x.app_crash_events -ne [math]::Min($crash.Count, $cap)) { $bad += "app crashes: app $($x.app_crash_events), Windows $($crash.Count)" }
  if ([int]$x.app_hang_events -ne [math]::Min($hang.Count, $cap)) { $bad += "app hangs: app $($x.app_hang_events), Windows $($hang.Count)" }
  if ([int]$x.unexpected_shutdowns -lt $k41 -or [int]$x.unexpected_shutdowns -gt $k41 + $e6008) { $bad += "unexpected shutdowns: app $($x.unexpected_shutdowns), Windows $k41 power events and $e6008 shutdown notices" }
  if ([int]$x.planned_restarts -ne [math]::Min($planned, $cap)) { $bad += "planned restarts: app $($x.planned_restarts), Windows $planned" }
  if ([int]$x.disk_errors -ne [math]::Min($disk, $cap)) { $bad += "disk errors: app $($x.disk_errors), Windows $disk" }
  $known = @(($crash + $hang) | ForEach-Object { $d = ([xml]$_.ToXml()).Event.EventData.Data; ("$(@($d)[0].'#text')" -replace '\.exe$', '').ToLower() })
  foreach ($row in @($x.apps)) { if ($known -notcontains "$($row.name)".ToLower()) { $bad += "'$($row.name)' has no crash event in Windows" } }
  $ev += "$($x.app_crash_events) crashes, $($x.app_hang_events) hangs, $($x.unexpected_shutdowns) unexpected shutdowns, $($x.planned_restarts) planned restarts, $($x.disk_errors) disk errors, all as in Windows"
  # the PC question is a question: it reads the log, it never restarts anything
  $p = Invoke-Pilot @('--run', 'why did my pc restart by itself', '--json')
  if ($p.J.action.what -ne 'system_crashes' -or $p.J.data.scope -ne 'pc') { $bad += "'why did my pc restart by itself' was not answered from the crash history: $($p.Out)" }
  if ($p.J.confirm_text) { $bad += 'a question about a restart asked for confirmation to restart' }
  $r = Invoke-Pilot @('--run', 'restart my pc', '--json')
  if ($r.J.action.action -ne 'restart') { $bad += "'restart my pc' no longer restarts: $($r.Out)" }
  # a named app is answered about that app
  $n = Invoke-Pilot @('--run', 'why did notepad crash', '--json')
  if ($n.J.data.scope -ne 'apps' -or "$($n.J.answer)" -notmatch 'notepad') { $bad += "'why did notepad crash' did not answer about notepad: $($n.Out)" }
  # the answers never carry paths, the user's name or the computer's name
  $all = "$($a.J.answer)`n$($p.J.answer)`n$($n.J.answer)"
  if ($all -match '[A-Za-z]:\\' -or $all -match [regex]::Escape($env:USERNAME) -or $all -match [regex]::Escape($env:COMPUTERNAME)) { $bad += 'an answer contains a path, the user name or the computer name' }
  if ($bad) { Fail ($bad -join ' | ') } else { Pass ($ev -join '; ') }
}

Gate 'G21' 'Voice engine: spoken recordings become the right text and the right action, anything that changes the PC asks first, and no audio or transcript is left behind' {
  Add-Type -AssemblyName System.Speech
  $clips = Join-Path $Scratch 'voice_clips'; New-Item -ItemType Directory $clips -Force | Out-Null
  $cases = @(
    @{ say = 'shut down my pc at four am'; action = 'shutdown'; at = '04:00' },
    @{ say = 'restart in thirty minutes'; action = 'restart'; in_minutes = 30 },
    @{ say = 'close spotify'; action = 'close_app'; app = 'Spotify' },
    @{ say = 'what is the c drive usage'; action = 'system_info'; what = 'disk' }
  )
  function Edits($a, $b) {   # word edits between what was said and what was heard
    $prev = 0..$b.Count
    for ($i = 1; $i -le $a.Count; $i++) {
      $cur = @($i) + @(0) * $b.Count
      for ($j = 1; $j -le $b.Count; $j++) { $cost = if ($a[$i - 1] -eq $b[$j - 1]) { 0 } else { 1 }; $cur[$j] = [math]::Min([math]::Min($prev[$j] + 1, $cur[$j - 1] + 1), $prev[$j - 1] + $cost) }
      $prev = $cur
    }
    $prev[$b.Count]
  }
  $bad = @(); $ev = @(); $errs = 0; $words = 0; $n = 0
  $tts = New-Object System.Speech.Synthesis.SpeechSynthesizer
  foreach ($c in $cases) {
    $n++; $wav = Join-Path $clips "c$n.wav"
    $tts.SetOutputToWaveFile($wav, (New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)))
    $tts.Speak($c.say); $tts.SetOutputToNull()
    $t = Invoke-Pilot @('--transcribe', $wav, '--json')
    if (-not $t.J -or -not $t.J.ok) { $bad += "'$($c.say)' was not transcribed: $($t.Out)"; continue }
    # word errors against what was said (numbers as words: "4M" for "four am" is a known slip that --hear repairs)
    $said = @($c.say.Split(' ')); $got = @(([regex]::Replace($t.J.text.ToLower(), '[^a-z0-9 ]', '') -replace '\s+', ' ').Trim().Split(' '))
    $errs += (Edits $said $got); $words += $said.Count
    if ($t.J.partials -lt 1) { $bad += "'$($c.say)': no partial results while the audio went in" }
    # audio to action, as a spoken request: the same action as typing it, and nothing that changes the PC runs without a yes
    $h = Invoke-Pilot @('--hear', $wav, '--json'); $a = $h.J.action
    $ok = $a -and $a.action -eq $c.action -and (-not $c.at -or $a.at -eq $c.at) -and (-not $c.in_minutes -or $a.in_minutes -eq $c.in_minutes) -and (-not $c.app -or $a.app -like "*$($c.app)*") -and (-not $c.what -or $a.what -eq $c.what)
    if (-not $ok) { $bad += "'$($c.say)' (heard '$($t.J.text)') gave $($h.Out)" }
    if ($c.action -in 'shutdown', 'restart' -and ($h.J.executed -ne $false -or -not $h.J.confirm_text)) { $bad += "'$($c.say)' did not ask first: $($h.Out)" }
  }
  $wer = if ($words) { $errs / $words } else { 1 }
  if ($wer -gt 0.35) { $bad += ('word error rate {0:P0} over {1} spoken requests, want 35% or less' -f $wer, $cases.Count) }
  # nothing is kept: no audio or text files appear anywhere in the data folder (the gate's own clips are in voice_clips)
  $kept = @(Get-ChildItem $Scratch -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.FullName -notlike "$clips*" -and $_.Extension -in '.wav', '.pcm', '.raw', '.flac', '.mp3' })
  if ($kept) { $bad += "audio left behind: $($kept.Name -join ', ')" }
  # a bad recording is refused with a message, not a crash
  $junk = Join-Path $clips 'junk.wav'; [IO.File]::WriteAllBytes($junk, [byte[]](1..40)); $r = Invoke-Pilot @('--transcribe', $junk, '--json')
  if ($r.J.ok -ne $false -or $r.Code -eq 0) { $bad += "a file that is not audio was not refused: $($r.Out)" }
  if ($bad) { Fail ($bad -join ' | ') } else { Pass ('{0} spoken requests: word error rate {1:P0}, each gave the typed action, shutdown and restart asked first, nothing left behind' -f $cases.Count, $wer) }
} 'voice'

# The voice pack kept between runs (238 MB comes down once); it is a data folder with the pack in its default place.
$VoiceCache = Join-Path $env:TEMP 'pcpilot_gate_voicepack'
function Voice-Env([bool]$Clean) { if ($Clean) { $script:vsave = @($env:PCPILOT_VOICE_PACK, $env:PCPILOT_VOICE_MODEL, $env:PCPILOT_DATA_DIR); $env:PCPILOT_VOICE_PACK = $null; $env:PCPILOT_VOICE_MODEL = $null; $env:PCPILOT_DATA_DIR = $VoiceCache } else { $env:PCPILOT_VOICE_PACK = $script:vsave[0]; $env:PCPILOT_VOICE_MODEL = $script:vsave[1]; $env:PCPILOT_DATA_DIR = $script:vsave[2] } }
function Speak-To-Wav([string]$Say, [string]$Path) {
  Add-Type -AssemblyName System.Speech; $t = New-Object System.Speech.Synthesis.SpeechSynthesizer
  $t.SetOutputToWaveFile($Path, (New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono))); $t.Speak($Say); $t.SetOutputToNull(); $t.Dispose()
}

Gate 'G22' 'Voice pack: every file is on GitHub at its pinned size, downloads with each sha256 checked, works as downloaded, and a changed file is refused' {
  New-Item -ItemType Directory $VoiceCache -Force | Out-Null; Voice-Env $true
  try {
    $bad = @(); $ev = @()
    $info = Invoke-Pilot @('--voice-pack', '--json')
    if (-not $info.J -or -not $info.J.items) { return (Fail "no manifest: $($info.Out)") }
    # 1. what was published is what the app expects (the first byte, asking for its total size)
    $short = @(); [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    foreach ($i in $info.J.items) {
      try { $q = [Net.HttpWebRequest]::Create($i.url); $q.AddRange(0, 0); $q.UserAgent = 'pcpilot-gate'; $q.Timeout = 60000; $r = $q.GetResponse(); $tot = [int64]((("$($r.Headers['Content-Range'])")) -replace '^.*/', ''); $r.Close() } catch { $tot = -1 }
      if ($tot -ne [int64]$i.size) { $short += "$($i.name) ($tot, want $($i.size))" }
    }
    if ($short) { $bad += "published files differ from the manifest: $($short -join ', ')" } else { $ev += "$($info.J.items.Count) files published at their pinned sizes" }
    # 2. the app downloads and checks them
    $d = Invoke-Pilot @('--download-voice', '--json')
    if ($d.Code -ne 0) { $bad += "--download-voice failed: $($d.Out.Substring([math]::Max(0, $d.Out.Length - 200)))" } else { $ev += 'downloaded and every sha256 matched' }
    $info = Invoke-Pilot @('--voice-pack', '--json'); if (-not $info.J.installed) { $bad += 'the pack is not complete after the download' }
    # 3. it works as downloaded: the default folders, the pack's own libraries, no overrides
    $wav = Join-Path $Scratch 'pack_clip.wav'; Speak-To-Wav 'restart in thirty minutes' $wav
    $t = Invoke-Pilot @('--transcribe', $wav, '--json')
    if (-not $t.J.ok -or "$($t.J.text)" -notmatch '(?i)restart' -or "$($t.J.text)" -notmatch '(?i)(thirty|30)') { $bad += "the downloaded pack did not transcribe the clip: $($t.Out)" } else { $ev += "transcribes with the downloaded files ('$($t.J.text)')" }
    # 4. a changed file (same size) is refused with a message, then put back
    $f = Join-Path $VoiceCache 'voice\small-streaming-en\streaming_config.json'
    if (Test-Path $f) {
      $orig = [IO.File]::ReadAllBytes($f); $mod = $orig.Clone(); $mod[100] = $mod[100] -bxor 0x01; [IO.File]::WriteAllBytes($f, $mod)
      try { $r = Invoke-Pilot @('--transcribe', $wav, '--json') } finally { [IO.File]::WriteAllBytes($f, $orig) }
      if ($r.J.ok -ne $false -or "$($r.J.error)" -notmatch 'damaged') { $bad += "a changed voice file was not refused: $($r.Out)" } else { $ev += 'a changed file is refused' }
    } else { $bad += 'streaming_config.json is missing from the downloaded pack' }
    if ($bad) { Fail ($bad -join ' | ') } else { Pass ($ev -join '; ') }
  } finally { Voice-Env $false }
} 'full'

Gate 'G23' 'GUI voice: Settings offers the voice pack, Speak listens, a spoken request asks first, Discard sends nothing' {
  if (-not (Test-Path (Join-Path $VoiceCache 'voice\pack\moonshine.dll'))) { return (Fail 'the voice pack is not downloaded: run G22 first') }
  . (Join-Path $PSScriptRoot 'gui.ps1')
  $wav = Join-Path $Scratch 'spoken.wav'; Speak-To-Wav 'restart in thirty minutes' $wav
  Voice-Env $true
  try { $r = Invoke-VoiceGui -Exe $Exe -Model $Model -Cache $VoiceCache -Wav $wav } finally { Voice-Env $false }
  if ($r.ok) { Pass $r.evidence } else { Fail $r.evidence }
} 'gui'

# ---------- run ----------
$started = Get-Date; $results = @()
foreach ($g in $Gates) {
  if ($Only -and $Only -notcontains $g.Id) { continue }
  if ($g.Needs -eq 'full' -and -not $Full) { $results += [pscustomobject]@{ id = $g.Id; title = $g.Title; status = 'SKIP'; evidence = 'needs -Full' }; continue }
  if ($g.Needs -eq 'voice' -and -not ($env:PCPILOT_VOICE_PACK -and $env:PCPILOT_VOICE_MODEL)) { $results += [pscustomobject]@{ id = $g.Id; title = $g.Title; status = 'SKIP'; evidence = 'needs the voice pack: set PCPILOT_VOICE_PACK and PCPILOT_VOICE_MODEL' }; continue }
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
