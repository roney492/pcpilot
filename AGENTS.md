# AGENTS.md: PC Pilot

PC Pilot is a one-exe Windows assistant (Rust, eframe/egui, llama.cpp with a 1.5B Qwen2.5 GGUF model). The user types a sentence; a grammar-constrained model turns it into ONE whitelisted JSON action; the app shows a confirm card and only then acts.
Write "PC Pilot" in anything the user reads. The exe, repo and data folder are lower-case `pcpilot`. Author Roney Dsilva, Apache-2.0.

Code is in `src/`: `main.rs` (command line and window), `llm.rs` (prompt, model, guards), `actions.rs` (whitelist, prefs, planning, the only code that acts), `text.rs`, `ui.rs`, `tray.rs`, `pill.rs` (the floating button), `netdiag.rs` (network questions), `crashes.rs` (crash history from the event logs), `download.rs`.

## Hard rules

- Never run a real shutdown, restart or sleep. Tests use `PCPILOT_DRY_RUN=1` and a throwaway `PCPILOT_DATA_DIR`. Never run `cargo test -- --ignored` as a whole.
- Only stop processes you started yourself. Never kill or touch a `pcpilot.exe` the user may have running; a running exe blocks `cargo build`, so rename it instead (docs/BUILD.md).
- Do not drive the user's mouse or keyboard or open windows on their desktop unless they asked. The `-Gui` gate and `--screenshot` do this (about a minute).
- Model text never reaches a shell. Only whitelisted actions exist; adding one is a deliberate change (docs/ARCHITECTURE.md). One narrow case is documented in docs/SAFETY.md.
- The gate decides "done", not the builder. `harness/verify.ps1`, `gui.ps1`, `loop.ps1` and `cases.json` are sealed by `GATE.sha256`. Changing them is the owner's call, needs `-Seal` afterwards, and the commit says why.
- Commit as Roney Dsilva with the identity already in this repo's git config. No Co-Authored-By trailer. Write the message to a file and use `git commit -F` (no BOM; PowerShell 5.1 quoting mangles `-m`).
- Never put personal paths or email addresses in files; use `%USERPROFILE%`. Gate G11 scans for them.
- Never read or write the user's data in `%LOCALAPPDATA%\pcpilot` (prefs, history, log); use a scratch data dir. The model file there may only be loaded, read-only, through `PCPILOT_MODEL`.

## Commands (PowerShell 5.1, repo root)

Set once per shell. cmake and libclang paths are in docs/BUILD.md.

```powershell
$env:PCPILOT_DRY_RUN = "1"; $env:PCPILOT_DATA_DIR = "$env:TEMP\pcpilot_scratch"
$env:PCPILOT_MODEL = "$env:LOCALAPPDATA\pcpilot\model.gguf"   # read-only; or PCPILOT_FAKE_MODEL=1 for no model
```

1. Build: `cargo build --release` (needs cmake on PATH and `LIBCLANG_PATH`; see docs/BUILD.md)
2. Unit tests: `cargo test --release`
3. Dry run: `.\target\release\pcpilot.exe --run "shut down at 4am" --json` (add `--yes` to "do" it; still a dry run)
4. Gate: `powershell -File harness\verify.ps1 -Full` (no `-Gui` unless the user agrees)
5. Model eval: `.\target\release\pcpilot.exe --eval` (exit 0 only if every set passes)

## If you are about to ... read ...

| If you are about to | Read |
|---|---|
| Change how a sentence becomes an action, or add or change an action | docs/ARCHITECTURE.md |
| Touch a guard, a confirm card, close apps, scheduling, the network | docs/SAFETY.md |
| Run a test, the gate or the eval, or edit anything in `harness/` | docs/HARNESS.md |
| Build, change `.cargo/config.toml`, bump a version, release, or touch CI | docs/BUILD.md |
| Change the look, an icon, a string on screen, the window or take screenshots | docs/UI.md |
| Touch anything about voice or the microphone (text side built, microphone not yet) | docs/VOICE.md |

Deeper background (whole system, tech choices, coding practices, long testing guide) is indexed in docs/README.md. Also: `README.md` is the public face; `PLAN.md` is the original v1 plan (parts are out of date, for example the grammar is no longer built from enabled tools); `harness/GOALS.md` lists the gates.
