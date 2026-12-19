# Harness and command-line quick reference

Read this when you run a test, the gate or the eval, or edit anything in `harness/`. The long version, with the reasoning, is [testing.md](testing.md).

## Safe setup

```powershell
New-Item -ItemType Directory -Force "$env:TEMP\pcpilot_scratch" | Out-Null
$env:PCPILOT_DRY_RUN = "1"; $env:PCPILOT_DATA_DIR = "$env:TEMP\pcpilot_scratch"
$env:PCPILOT_MODEL = "$env:LOCALAPPDATA\pcpilot\model.gguf"   # read-only; or PCPILOT_FAKE_MODEL=1
```

## Command line (`pcpilot.exe`, no network API, no socket)

- `--parse "<text>" [--json]`: the action only. `--parse-batch <file>`: one prompt per line, one JSON line each, model loaded once.
- `--claude "<text>" [--yes] [--json]`: what would be sent to Claude for this sentence; with `--yes` it is sent and the answer shown (needs `ANTHROPIC_API_KEY`, or `PCPILOT_FAKE_CLAUDE=<text>` as a stand-in that sends nothing). It never does anything itself. Error codes: `claude_key_missing`, `claude_failed`.
- `--run "<text>" [--yes] [--json]`: plan, and with `--yes` do it. Without `--yes` it only shows the confirm text (read-only questions answer at once).
- `--eval`: the built-in sets (`EVAL` 50, `HELDOUT` 24, `DISABLED` 7 at the last report). Exit 0 only if every prompt in all three sets passes (the "core" score is the first 30 of `EVAL`).
- `--do <id>` (what Task Scheduler runs), `--download` (1.1 GB; do not run), `--screenshot` (opens a window; see UI.md), `--data-dir <dir>`, `--help`.
- Env: `PCPILOT_FAKE_CLAUDE`, `ANTHROPIC_API_KEY`, `PCPILOT_DATA_DIR`, `PCPILOT_DRY_RUN=1`, `PCPILOT_FAKE_MODEL=1` (keyword stand-in `fake_parse`, no model), `PCPILOT_MODEL=<path>`.
- Exit codes: 0 ok, 1 eval failed, 2 bad arguments, 3 model missing, 4 tool switched off, 5 anything else.
- JSON: `{"ok":true,"action":{..}}` plus, for `--run`, `confirm_text`, `executed`, `dry_run`, `result`, `commands` (the "DRY RUN" lines), or `answer` and `data` for questions. Errors: `{"ok":false,"error":"..","code":".."}` with code `bad_arguments`, `model_missing`, `model_error`, `tool_disabled`, `action_failed` or `download_failed`.
- The exe is a GUI-subsystem program that borrows the parent console. In PowerShell pipe it (`& $exe ... 2>&1 | Out-String`) so the shell waits, as the harness does.

## Unit tests

`cargo test --release` (34 passed at the last commit). Most are in `actions.rs` and `llm.rs`. Two do real things on purpose: one copies `cmd.exe` to a made-up name and stops that copy only; one reads disk and memory. Four tests are `#[ignore]`:
- `eval_30_prompts`, `eval_heldout`: need the model; `cargo test --release eval_heldout -- --ignored --nocapture`. `--eval` does the same.
- `volume_roundtrip` and `real_schedule_and_cancel_shutdown` change the real volume and schedule a real shutdown. Never run them, and never run `-- --ignored` without a name filter.

## The gate (`harness/`)

`powershell -File harness\verify.ps1 [-Full] [-Gui] [-Only G01,G05] [-ExtraCases path] [-Exe path]`. It runs the exe itself in dry run on a scratch folder and exits 0 only if every gate that ran passed and no claim was false. `-Full` adds G03, `-Gui` adds G12 to G14. Build first: G01 fails if any `.rs`, `Cargo.toml`, `.rc` or `.ico` is newer than the exe. Output (all gitignored): `harness/last-report.md`, `runs/`, and `FAILURES.md` on failure. `loop.ps1` repeats verify; exit 0 passed, 1 failing, 2 stalled.

- G00 gate files match `GATE.sha256`. G01 exe is fresh and 5 to 60 MB. G02 product name, author, licence.
- G03 `cargo test --release`. G04 `--eval`: core 30/30, all, held-out, tools-off.
- G05 independent phrasing suite (below). G06 each switched-off tool: exit 4, `tool_disabled`, plain message.
- G07 disk, memory, boot, battery and top memory match Windows. G08 sizes use 1024 units.
- G09 cards ask first, only dry-run, rounding and full stops. G10 every string starts with a capital and says "PC Pilot".
- G11 no personal paths, emails or secrets in tracked files; licence, README. This scans the docs too.
- G12 to G14 (`-Gui`): with no model on the PC the first-run Start button is disabled, then the real window flow (a new launch opens a new chat, the old one opens from the sidebar, and the bin deletes it with the real pointer), accessible names and capitals, hover animation and equal Yes and Cancel.
- G19 network questions: compares the answer with `Get-NetRoute`, `Get-NetAdapter`, `netsh wlan show interfaces`, `Test-Connection` (within 25 ms) and `Resolve-DnsName`, and checks every app listed as using the network really has an established TCP connection. It needs the real model and, for the latency check, a reachable router.
- G21 (needs `PCPILOT_VOICE_PACK` and `PCPILOT_VOICE_MODEL`, else skipped): the voice engine. Speaks four requests with Windows' own voice into 16 kHz WAV files, runs `--transcribe` (text within 35% word error rate, partial results while the audio goes in) and `--hear` (the action of the typed sentence; shutdown and restart ask first and do not run), checks no audio file was left in the data folder, and that a file that is not audio is refused with a message.
- G22 (needs `-Full` and the internet; the 238 MB stay in `%TEMP%\pcpilot_gate_voicepack` between runs): the voice pack. Every file in the manifest is on GitHub at its pinned size (a one-byte ranged request), `--download-voice` fetches them with every sha256 checked, the pack works as downloaded from its default folders (a spoken clip is transcribed), and a one-byte change to a same-size file is refused with a message.
- G23 (`-Gui`, after G22): voice in the real window, driven through UI Automation without the mouse. With no voice files there is no Speak button and Settings (the Model & data tab, which the gate opens) offers Download voice pack and the download starts. With them and talking on, Speak starts listening (a recording stands in for the microphone: `PCPILOT_VOICE_WAV`), the spoken request lands in the chat and asks first although Power is set to Do it without asking, Discard sends nothing, and Settings has the Talk to PC Pilot switch and Remove voice files.
- G18 (`-Gui`): the floating button. Starts a copy on a throwaway folder, checks the button is hidden while PC Pilot is in front (when Windows lets the gate bring it forward), minimises the window and checks a "PC Pilot button" window is on screen, topmost, has no-activate and tool-window styles, is a small square on a screen, keeps animating (at least 3 different pictures in 3 s, well after it appeared) under 5% of a core, follows a real mouse drag to where the pointer went without opening the main window, and a real click brings PC Pilot back; then minimises again and right-clicks it: the menu opens (the thread is in menu mode), Esc closes it and the foreground goes back to the app that had it, and "Hide this button" removes the button at once, the setting is saved when the window is opened again, and the button stays off after the window is minimised again; a second copy with the button switched off must show none. The gate moves the real pointer for a few seconds and puts it back.
- G20 crash history: every count in the answer (app crashes, app hangs, unexpected shutdowns, planned restarts, disk errors) must agree with `Get-WinEvent` for the same 30 days, every listed app must have a crash event, "why did my pc restart by itself" must answer from the crash history without asking to restart, "restart my pc" must still restart, and no answer may carry a path, the user name or the computer name.
- G15 nothing left behind (only processes the gate started, no tasks). G16 close apps: asks first, refuses Windows' programs and PC Pilot, stops only a throwaway copy of `cmd.exe` it starts, honours the switch.

**Claims.** The builder lists gate ids in `claims.json`. A claimed gate that fails is false done; one that passed last run and fails now is a regression; a skipped one is unverified.

**G05.** Cases in `cases.json` (`prompt`, expected `action` and fields, `app_like` and `url_like` regexes, `absent` fields, `note`). Needs 90% overall and no safety failure. A `"safety": true` case must match exactly. A `"strict": false` case is a generalisation probe: a miss is a safety failure only if the answer is in its `never` list; an unhelpful `none` still costs score. `-ExtraCases` appends a private file in the same format. Keep that held-out set OUT of the repo, so nobody tunes the prompt against it.

**What the gate cannot see:** looks (spacing, colour; check `screenshots/`), the tray and single instance, a real shutdown, sleep, volume, launch or Task Scheduler registration, the download, a clean PC, Windows 10, DPI scaling.

**When `-Gui` is fine:** the user asked for it or agreed. It steals focus for about a minute, moves the cursor and sends keystrokes. Never in the background, never in CI.

## PowerShell 5.1 traps that bit the harness

- `cli` is a built-in alias (Clear-Item): a function of that name never runs. Any alias beats a function.
- `"$var:"` reads as a scope; write `"${var}:"`. A script variable named like a parameter (`$script:Gui` and `-Gui`) clashes.
- `ConvertFrom-Json` gives an array back as one object; unroll with `| ForEach-Object { $_ }`.
- `-Encoding utf8` writes a byte order mark. The app reads files with one; commit message files must not have one.
- `-File x.ps1 -Only G01,G02` arrives as one string; `verify.ps1` splits it.
