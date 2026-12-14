<#
  Drives the REAL PC Pilot window through Windows UI Automation (names and roles, never screen coordinates),
  so it keeps working when the theme or layout changes. Dot-sourced by verify.ps1 -Gui.
  Runs in dry-run mode on a throwaway data folder. It steals keyboard focus for about a minute.
#>
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
if (-not ('GN' -as [type])) {
  Add-Type @'
using System; using System.Runtime.InteropServices;
public static class GN {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
  [StructLayout(LayoutKind.Sequential)] public struct PT { public int X, Y; }
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(PT p);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  /// The process that owns the window under a screen point: a click is only sent when that is the app under test.
  public static uint OwnerAt(int x, int y) { uint pid; GetWindowThreadProcessId(WindowFromPoint(new PT { X = x, Y = y }), out pid); return pid; }
  public static void Click() { mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(90); mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); }
}
'@
}
$script:AE = [System.Windows.Automation.AutomationElement]

function Gui-Window([int]$ProcId, [int]$TimeoutSec = 40) {
  $end = (Get-Date).AddSeconds($TimeoutSec)
  while ((Get-Date) -lt $end) {
    $kids = $script:AE::RootElement.FindAll('Children', (New-Object System.Windows.Automation.PropertyCondition($script:AE::ProcessIdProperty, $ProcId)))
    foreach ($k in $kids) { if ($k.Current.Name -and $k.Current.BoundingRectangle.Width -gt 200) { return $k } }
    Start-Sleep -Milliseconds 400
  }
  return $null
}
function Gui-All($win) { $win.FindAll('Descendants', [System.Windows.Automation.Condition]::TrueCondition) }
function Gui-Type($el) { $el.Current.ControlType.ProgrammaticName.Replace('ControlType.', '') }
function Gui-Texts($win) { @(Gui-All $win | Where-Object { (Gui-Type $_) -eq 'Text' } | ForEach-Object { $_.Current.Name } | Where-Object { $_ }) }
function Gui-Find($win, [string]$Name) {
  $c = New-Object System.Windows.Automation.PropertyCondition($script:AE::NameProperty, $Name)
  $win.FindAll('Descendants', $c) | Where-Object { (Gui-Type $_) -in 'Button', 'Custom', 'CheckBox', 'MenuItem', 'ListItem', 'Hyperlink' } | Select-Object -First 1
}
function Gui-Invoke($el) { ($el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)).Invoke() }
function Gui-WaitText($win, [string]$Re, [int]$Sec = 20) {
  $end = (Get-Date).AddSeconds($Sec)
  while ((Get-Date) -lt $end) { if (@(Gui-Texts $win) -match $Re) { return $true }; Start-Sleep -Milliseconds 400 }
  return $false
}
function Gui-Say($win, [string]$Text) {
  $h = [IntPtr]$win.Current.NativeWindowHandle; [GN]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 400
  $edit = Gui-All $win | Where-Object { (Gui-Type $_) -eq 'Edit' } | Select-Object -First 1
  if ($edit) { try { $edit.SetFocus() } catch { } }
  Start-Sleep -Milliseconds 300
  [System.Windows.Forms.SendKeys]::SendWait($Text); Start-Sleep -Milliseconds 300; [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
}
function Gui-Grab($r) {
  $bmp = New-Object System.Drawing.Bitmap ([int]$r.Width), ([int]$r.Height)
  $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen([int]$r.Left, [int]$r.Top, 0, 0, $bmp.Size); $g.Dispose(); $bmp
}
function Gui-Diff($a, $b) {
  $sum = 0; $n = 0
  for ($y = 0; $y -lt $a.Height; $y += 2) { for ($x = 0; $x -lt $a.Width; $x += 2) {
      $p = $a.GetPixel($x, $y); $q = $b.GetPixel($x, $y)
      $sum += [math]::Abs($p.R - $q.R) + [math]::Abs($p.G - $q.G) + [math]::Abs($p.B - $q.B); $n += 3 } }
  [math]::Round($sum / [math]::Max(1, $n), 2)
}
function Gui-Pending([string]$Data) {
  $f = Join-Path $Data 'state.json'; if (-not (Test-Path $f)) { return 0 }
  try { @((Get-Content $f -Raw | ConvertFrom-Json).pending).Count } catch { -1 }
}
function Gui-Convs([string]$Data) {
  $f = Join-Path $Data 'state.json'; if (-not (Test-Path $f)) { return -1 }
  try { $j = Get-Content $f -Raw | ConvertFrom-Json; if ($null -eq $j.convs) { 0 } else { @($j.convs).Count } } catch { -1 }
}
function Gui-WaitUntil([scriptblock]$Cond, [int]$Sec = 10) {
  $end = (Get-Date).AddSeconds($Sec); while ((Get-Date) -lt $end) { if (& $Cond) { return $true }; Start-Sleep -Milliseconds 300 }; return $false
}
# unnamed interactive controls and badly written labels on the current screen
function Gui-Audit($win, [System.Collections.Generic.List[string]]$Unnamed, [System.Collections.Generic.List[string]]$BadText, [string]$Screen) {
  foreach ($e in (Gui-All $win)) {
    $t = Gui-Type $e; $n = $e.Current.Name
    if ($t -in 'Button', 'CheckBox', 'ComboBox', 'Edit', 'Hyperlink' -or ($t -eq 'Custom' -and $e.GetSupportedPatterns().Count -gt 0 -and $t -ne 'Pane')) {
      if (-not $n -and $t -ne 'Edit') { $Unnamed.Add("$Screen/$t") }
    }
    if ($t -eq 'Text' -and $n) {
      if ($n -cnotmatch '^[A-Z0-9✓•"(]') { $BadText.Add("${Screen}: '$n'") }
      elseif ($n -cmatch '\bpcpilot\b') { $BadText.Add("${Screen}: brand written lower-case: '$n'") }
    }
  }
}

function Invoke-GuiSession([string]$Exe, [string]$Model) {
  [GN]::SetProcessDPIAware() | Out-Null
  $res = @{ flow = @{ ok = $false; evidence = 'not run' }; text = @{ ok = $false; evidence = 'not run' }; anim = @{ ok = $false; evidence = 'not run' } }
  $data = Join-Path $env:TEMP ('pcpilot_gui_' + [guid]::NewGuid().ToString('N').Substring(0, 8)); New-Item -ItemType Directory $data | Out-Null
  $env:PCPILOT_DATA_DIR = $data; $env:PCPILOT_DRY_RUN = '1'; $env:PCPILOT_MODEL = $Model
  $steps = New-Object System.Collections.Generic.List[string]; $problems = New-Object System.Collections.Generic.List[string]
  $unnamed = New-Object 'System.Collections.Generic.List[string]'; $badText = New-Object 'System.Collections.Generic.List[string]'
  $proc = $null
  try {
    # no model on this PC: the first-run screen must not let Start be pressed
    $env:PCPILOT_MODEL = Join-Path $data 'no_model_here.gguf'
    $p0 = Start-Process $Exe -PassThru; $w0 = Gui-Window $p0.Id 40
    if (-not $w0) { $problems.Add('no window for the model-missing check') }
    else {
      Start-Sleep -Seconds 2; $s0 = Gui-Find $w0 'Start'
      if (-not $s0) { $problems.Add("no 'Start' control on the first-run screen when the model is missing") }
      elseif ($s0.Current.IsEnabled) { $problems.Add('Start can be pressed while the model is missing') }
      else { $steps.Add('Start waits for the model') }
    }
    Get-Process -Id $p0.Id -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep -Seconds 2
    $env:PCPILOT_MODEL = $Model
    $proc = Start-Process $Exe -PassThru
    $win = Gui-Window $proc.Id 40
    if (-not $win) { $problems.Add('no window appeared in 40 s'); throw 'nowin' }
    Start-Sleep -Seconds 2
    if ($win.Current.Name -ne 'PC Pilot') { $problems.Add("window title is '$($win.Current.Name)', want 'PC Pilot'") }
    $steps.Add("window '$($win.Current.Name)'")

    # first run
    Gui-Audit $win $unnamed $badText 'first-run'
    $start = Gui-Find $win 'Start'
    if (-not $start) { $problems.Add("no control named 'Start' on the first-run screen"); throw 'nostart' }
    Gui-Invoke $start
    if (Gui-WaitUntil { (Test-Path (Join-Path $data 'prefs.json')) -and ((Get-Content (Join-Path $data 'prefs.json') -Raw) -match '"first_run_done":\s*true') } 10) { $steps.Add('Start saved prefs') } else { $problems.Add('Start did not save prefs.json') }
    Start-Sleep -Seconds 1; Gui-Audit $win $unnamed $badText 'new-chat'

    # a read-only question
    Gui-Say $win "what's the C drive usage"
    if (Gui-WaitText $win 'drive is' 40) { $steps.Add('disk answer shown') } else { $problems.Add('no disk answer within 40 s') }

    # an action: confirm card, hover, Yes, pending, Cancel
    Gui-Say $win 'shut down my pc at 4am'
    if (Gui-WaitText $win '^Shut down this PC\?' 40) {
      $steps.Add('confirm card shown'); Gui-Audit $win $unnamed $badText 'chat'
      $yes = Gui-Find $win 'Yes'; $no = Gui-Find $win 'Cancel'
      if ($yes -and $no) {
        $ry = $yes.Current.BoundingRectangle; $rn = $no.Current.BoundingRectangle; $ev = @()
        if ([math]::Abs($ry.Height - $rn.Height) -gt 1) { $res.anim.bad = "Yes is $($ry.Height) px tall, Cancel $($rn.Height)" }
        elseif ($ry.Height -lt 28) { $res.anim.bad = "buttons only $($ry.Height) px tall" }
        else { $ev += "Yes/Cancel both $([int]$ry.Height) px tall" }
        [GN]::SetForegroundWindow([IntPtr]$win.Current.NativeWindowHandle) | Out-Null
        [GN]::SetCursorPos([int]($ry.Left - 40), [int]($ry.Top + $ry.Height / 2)) | Out-Null; Start-Sleep -Milliseconds 600
        $a = Gui-Grab $ry
        [GN]::SetCursorPos([int]($ry.Left + $ry.Width / 2), [int]($ry.Top + $ry.Height / 2)) | Out-Null; Start-Sleep -Milliseconds 500
        $b = Gui-Grab $ry; $d = Gui-Diff $a $b; $a.Dispose(); $b.Dispose()
        [GN]::SetCursorPos([int]($ry.Left - 40), [int]($ry.Top + $ry.Height / 2)) | Out-Null
        if ($d -lt 2.0) { $res.anim.bad = "no visible hover change on Yes (mean pixel change $d, need >= 2)" } else { $ev += "hover changes Yes by $d" }
        if (-not $res.anim.bad) { $res.anim = @{ ok = $true; evidence = ($ev -join '; ') } } else { $res.anim = @{ ok = $false; evidence = $res.anim.bad } }
      } else { $res.anim = @{ ok = $false; evidence = "buttons named 'Yes' and 'Cancel' not found" } }
      $yes = Gui-Find $win 'Yes'
      if ($yes) {
        Gui-Invoke $yes
        if (Gui-WaitText $win '^Done\.' 15) { $steps.Add("Yes -> 'Done.'") } else { $problems.Add("no 'Done.' after Yes") }
        if (Gui-WaitUntil { (Gui-Pending $data) -eq 1 } 8) { $steps.Add('pending item saved') } else { $problems.Add('pending item not saved after Yes') }
        $c = Gui-Find $win 'Cancel'
        if ($c) {
          Gui-Invoke $c
          if (Gui-WaitUntil { (Gui-Pending $data) -eq 0 } 8) { $steps.Add('Cancel removed the pending item') } else { $problems.Add('Cancel did not remove the pending item') }
          if (Gui-WaitText $win 'Cancelled' 6) { $steps.Add("card updated to 'Cancelled'") } else { $problems.Add("card still says Scheduled after cancel (no 'Cancelled' text)") }
        } else { $problems.Add("no 'Cancel' control for the pending strip") }
      } else { $problems.Add("no 'Yes' control") }
    } else { $problems.Add('no confirm card for "shut down my pc at 4am" within 40 s'); $res.anim = @{ ok = $false; evidence = 'no confirm card appeared' } }

    # settings screen
    $set = Gui-Find $win 'Settings'
    if ($set) { Gui-Invoke $set; Start-Sleep -Seconds 1; Gui-Audit $win $unnamed $badText 'settings'; $back = Gui-Find $win 'Back'; if ($back) { Gui-Invoke $back; Start-Sleep -Milliseconds 600 } else { $problems.Add("no 'Back' control in Settings") } }
    else { $problems.Add("no control named 'Settings'") }

    # a new launch keeps the history in the sidebar, skips first run, and opens a NEW chat (not the last one)
    Stop-Process -Id $proc.Id -Force; Start-Sleep -Seconds 2
    $proc = Start-Process $Exe -PassThru; $win = Gui-Window $proc.Id 40
    if ($win) {
      Start-Sleep -Seconds 3
      if (@(Gui-Texts $win) -match 'drive is') { $problems.Add('a new launch showed the last conversation instead of a new chat') } else { $steps.Add('a new launch opens a new chat') }
      if (Gui-Find $win 'Start') { $problems.Add('first-run screen shown again after restart') }
      $row = Gui-All $win | Where-Object { (Gui-Type $_) -in 'Button', 'Custom' -and $_.Current.Name -match 'drive' } | Select-Object -First 1
      if ($row) {
        Gui-Invoke $row
        if (Gui-WaitText $win 'drive is' 20) { $steps.Add('history survived a restart (opened from the sidebar)') } else { $problems.Add('the old chat did not open from the sidebar') }
        # delete with the real pointer: onto the row, then onto the bin (the bin used to vanish just as the pointer reached it)
        $rr = $row.Current.BoundingRectangle; $k = $rr.Width / 223.0
        $bx = [int]($rr.Right - 20 * $k); $by = [int]($rr.Top + $rr.Height / 2)
        [GN]::SetForegroundWindow([IntPtr]$win.Current.NativeWindowHandle) | Out-Null
        [GN]::SetCursorPos([int]($rr.Left + $rr.Width / 3), $by) | Out-Null; Start-Sleep -Milliseconds 500
        [GN]::SetCursorPos($bx, $by) | Out-Null; Start-Sleep -Milliseconds 500
        if ([GN]::OwnerAt($bx, $by) -eq $proc.Id) {
          [GN]::Click()
          if (Gui-WaitUntil { (Gui-Convs $data) -eq 0 } 8) { $steps.Add('the bin deleted the conversation') } else { $problems.Add('clicking the bin did not delete the conversation') }
        } else { $problems.Add('the pointer was not over PC Pilot, so the bin could not be tried') }
        [GN]::SetCursorPos([int]($rr.Left - 60), $by) | Out-Null
      } else { $problems.Add('the conversation is missing from the sidebar after a restart') }
    } else { $problems.Add('no window after restart') }
  } catch { if ($_.Exception.Message -notin 'nowin', 'nostart') { $problems.Add("exception: $($_.Exception.Message)") } }
  finally {
    if ($proc) { Get-Process -Id $proc.Id -ErrorAction SilentlyContinue | Stop-Process -Force }
    Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
  }
  $res.flow = if ($problems.Count) { @{ ok = $false; evidence = ($problems -join ' | ') + ' (did: ' + ($steps -join ', ') + ')' } } else { @{ ok = $true; evidence = ($steps -join ', ') } }
  $tp = @()
  if ($unnamed.Count) { $tp += "$($unnamed.Count) interactive control(s) without an accessible name, e.g. $((($unnamed | Group-Object | Select-Object -First 4 | ForEach-Object { $_.Name + ' x' + $_.Count }) -join ', '))" }
  if ($badText.Count) { $tp += "labels: $((($badText | Select-Object -Unique | Select-Object -First 5) -join ' | '))" }
  $res.text = if ($tp.Count) { @{ ok = $false; evidence = ($tp -join ' ; ') } } else { @{ ok = $true; evidence = 'all controls named; all visible labels start with a capital' } }
  return $res
}

# Voice in the real window: the Voice card in Settings, the microphone button, a recording standing in for the microphone,
# and a spoken request that still asks first. $Cache is a data folder that already holds the voice pack.
function Invoke-VoiceGui([string]$Exe, [string]$Model, [string]$Cache, [string]$Wav) {
  [GN]::SetProcessDPIAware() | Out-Null
  $steps = New-Object System.Collections.Generic.List[string]; $problems = New-Object System.Collections.Generic.List[string]
  $tools = @{}; foreach ($t in 'power', 'launch_app', 'close_app', 'open_url', 'volume', 'schedule', 'system_info') { $tools[$t] = @{ enabled = $true; confirm = 'ask' } }
  $tools['power'].confirm = 'allow'   # a typed power request would not ask here; a spoken one still must
  $prefs = { param($dir, $voice) [IO.File]::WriteAllText((Join-Path $dir 'prefs.json'), (@{ schema = 1; first_run_done = $true; model_path = $null; tools = $tools; theme = 'dark'; voice = $voice; button = $false } | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding $false)) }
  $env:PCPILOT_DRY_RUN = '1'; $env:PCPILOT_MODEL = $Model; $env:PCPILOT_VOICE_PACK = $null; $env:PCPILOT_VOICE_MODEL = $null
  $proc = $null
  try {
    # A: no voice files yet: no microphone button, a Download voice pack button in Settings that starts the download
    $none = Join-Path $env:TEMP ('pcpilot_gate_novoice_' + [guid]::NewGuid().ToString('N').Substring(0, 6)); New-Item -ItemType Directory $none | Out-Null
    & $prefs $none $false; $env:PCPILOT_DATA_DIR = $none; $env:PCPILOT_VOICE_WAV = $null
    $proc = Start-Process $Exe -PassThru; $win = Gui-Window $proc.Id 40
    if (-not $win) { $problems.Add('no window (no voice files)') }
    else {
      Start-Sleep -Seconds 3
      if (Gui-Find $win 'Speak') { $problems.Add('a Speak button is shown without the voice files') }
      $set = Gui-Find $win 'Settings'; if ($set) { Gui-Invoke $set; Start-Sleep -Seconds 1 } $mt = Gui-Find $win 'Model & data'; if ($mt) { Gui-Invoke $mt; Start-Sleep -Milliseconds 600 } # the Voice section is on this tab
      $dl = Gui-Find $win 'Download voice pack'
      if (-not $dl) { $problems.Add("no 'Download voice pack' button in Settings") }
      else {
        Gui-Invoke $dl
        if (Gui-WaitText $win '\d+ of \d+ MB' 25) { $steps.Add('Settings offers the voice pack and the download starts') } else { $problems.Add('the voice pack download did not start') }
      }
    }
    Get-Process -Id $proc.Id -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep -Seconds 2; Remove-Item $none -Recurse -Force -ErrorAction SilentlyContinue

    # B: the pack is there and talking is on: speak a request
    & $prefs $Cache $true; Remove-Item (Join-Path $Cache 'state.json') -Force -ErrorAction SilentlyContinue
    $env:PCPILOT_DATA_DIR = $Cache; $env:PCPILOT_VOICE_WAV = $Wav
    $proc = Start-Process $Exe -PassThru; $win = Gui-Window $proc.Id 40
    if (-not $win) { $problems.Add('no window (with voice files)') }
    else {
      Start-Sleep -Seconds 4
      $mic = Gui-Find $win 'Speak'
      if (-not $mic) { $problems.Add('no Speak button although the voice files are there and talking is on') }
      else {
        Gui-Invoke $mic
        if (Gui-WaitUntil { [bool](Gui-Find $win 'Stop listening') } 6) { $steps.Add('Speak starts listening') } else { $problems.Add('Speak did not start listening') }
        $ask = Gui-WaitText $win '^Restart this PC\?' 40
        if ($ask) {
          $steps.Add('the spoken request asks first, although Power is set to Do it without asking')
          if (@(Gui-Texts $win) -match '^Restart in 30 minutes$') { $steps.Add("the chat shows what was heard ('Restart in 30 minutes')") } else { $problems.Add("the heard words are not in the chat: $((Gui-Texts $win) -join ' | ')") }
        } else { $problems.Add("a spoken 'restart in thirty minutes' gave no confirm card: $((Gui-Texts $win | Select-Object -Last 6) -join ' | ')") }
        if (Gui-Find $win 'Stop listening') { $problems.Add('still listening after the request was sent') }
        # Discard throws the speech away
        $before = @(@(Gui-Texts $win) -match '^Restart in 30 minutes$').Count
        $mic = Gui-Find $win 'Speak'; if ($mic) { Gui-Invoke $mic; $d = $null; for ($i = 0; $i -lt 20 -and -not $d; $i++) { Start-Sleep -Milliseconds 300; $d = Gui-Find $win 'Discard' } }
        if ($d) { Gui-Invoke $d; Start-Sleep -Seconds 5; $after = @(@(Gui-Texts $win) -match '^Restart in 30 minutes$').Count; if ($after -eq $before -and -not (Gui-Find $win 'Stop listening')) { $steps.Add('Discard sends nothing') } else { $problems.Add('Discard still sent what was said') } } else { $problems.Add('no Discard button while listening') }
        # Settings: the switch and the way to remove the files
        $set = Gui-Find $win 'Settings'; if ($set) { Gui-Invoke $set; Start-Sleep -Seconds 1 } $mt = Gui-Find $win 'Model & data'; if ($mt) { Gui-Invoke $mt; Start-Sleep -Milliseconds 600 } # the Voice section is on this tab
        if ((Gui-All $win | Where-Object { $_.Current.Name -eq 'Talk to PC Pilot' }) -and (Gui-Find $win 'Remove voice files')) { $steps.Add('Settings has the Talk to PC Pilot switch and Remove voice files') } else { $problems.Add('Settings lacks the Talk to PC Pilot switch or Remove voice files') }
      }
    }
  } catch { $problems.Add("exception: $($_.Exception.Message)") }
  finally { if ($proc) { Get-Process -Id $proc.Id -ErrorAction SilentlyContinue | Stop-Process -Force }; $env:PCPILOT_VOICE_WAV = $null }
  if ($problems.Count) { return @{ ok = $false; evidence = ($problems -join ' | ') + ' (did: ' + ($steps -join ', ') + ')' } }
  return @{ ok = $true; evidence = ($steps -join '; ') }
}
