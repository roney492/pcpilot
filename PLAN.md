# pcpilot v1 plan

A copilot for Windows that works locally. One .exe, no wizard. Opens to previous conversations. Offers a model download if none is on disk. The user types "shut down at 4am" or "open Spotify"; a small local LLM turns it into a whitelisted JSON action; the app runs it (after a confirm card by default). Local only, no telemetry.

Decided (do not re-litigate): Rust + egui/eframe; llama.cpp embedded via `llama-cpp-2` (no Ollama); GBNF grammar forces valid action JSON; one small Q4 GGUF downloaded once from Hugging Face; CPU-first; JSON files for persistence; Windows first; no vision/screen reading in v1.

Project folder: `%USERPROFILE%\Documents\pcpilot` (separate from every other repo).

## Safety rules for whoever builds this
- Develop with `PCPILOT_DRY_RUN=1`: `execute()` prints the command instead of running it. Never run a real shutdown, restart or sleep on the dev machine. The only allowed exception is checking schedule+cancel with `shutdown /s /t 3600` immediately followed by `shutdown /a` in the same command.
- Never pass model text through `cmd /c`. Always `Command::new(exe).args(..)`.
- No admin rights, no UAC, ever.

## Milestones (build in this order; each has a "done when")

| # | Build | Done when |
|---|---|---|
| M0 | Toolchain spike: install LLVM + cmake, `cargo init`, add eframe + llama-cpp-2 | `cargo build --release` links llama.cpp into an empty egui window |
| M1 | UI shell with a fake model: history list, chat view, text box, confirm card, `state.json`; fake parser = keyword match | Typing "shut down at 4am" shows the card, Yes prints the dry-run command, conversation survives relaunch |
| M2 | **First-run screen, `prefs.json`, Settings, Reset** | Deleting `prefs.json` shows first-run; after choosing, relaunch goes straight to history; a hand-corrupted file shows first-run without crashing; `execute()` refuses a disabled tool |
| M3 | Model download: button, progress bar, resume, sha256 | Kill mid-download, relaunch resumes, sha256 matches, chat screen appears |
| M4 | Real inference on a worker thread, grammar **built from enabled tools only** | 30-prompt eval (`cargo test -- --ignored`) gets >=90% exact action match; spinner keeps animating; with "open apps" off, "open Spotify" can only produce `none` |
| M5 | Real actions, scheduling, Pending strip with Cancel | Each action runs once for real (except power, see safety rules); scheduled shutdown appears in Pending and Cancel aborts it; turning a tool off cancels its pending items |
| M6 | Ship: release profile, static CRT, no console window | The exe alone runs end to end on a clean Windows machine (no VC++ redist, no Rust) |

M0 first: the build toolchain is the biggest unknown.

## File layout (4 source files)
```
pcpilot/
  Cargo.toml
  .cargo/config.toml     # crt-static for the msvc target
  src/main.rs            # eframe app: history, chat, confirm card, pending strip, first-run + Settings UI, state.json load/save
  src/llm.rs             # worker thread owning backend+model; prompt; generate -> Action
  src/actions.rs         # Action enum, Prefs, allows(), build_grammar() (rule fragments as consts), resolve_when(), describe(), execute(), cancel(), unit tests
  src/download.rs        # ranged download to .part, sha256, rename
```
- Data: `%LOCALAPPDATA%\pcpilot\{model.gguf, state.json, prefs.json}`. Write temp file then rename.
- Threads: one std thread for the LLM, one for the download; talk to the UI over `mpsc` + `ctx.request_repaint()`. No tokio.

## Crates
- `eframe` (default features), `llama-cpp-2` 0.1.161 with `default-features = false, features = ["common"]` (avoids openmp runtime DLL), `ureq` (blocking HTTP, streaming body, Range), `sha2`, `serde`, `serde_json`, `dirs`, `chrono` (local "next 04:00"), `windows` (Core Audio `IAudioEndpointVolume`, `SetSuspendState`).
- Skipped: tokio, reqwest, anyhow, hf-hub, tray and single-instance crates.

Verified: llama-cpp-2 0.1.161 released 2026-11-03, maintained. Default model `Qwen/Qwen2.5-1.5B-Instruct-GGUF`, file `qwen2.5-1.5b-instruct-q4_k_m.gguf`, 1,117,320,736 bytes, Apache-2.0, sha256 `6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e`. The 3B is under the `qwen-research` licence: do not default to it.

Toolchain on this machine: cmake is not on PATH but ships with VS Build Tools at `C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe` (add to PATH, or `winget install Kitware.CMake`). libclang not found: `winget install LLVM.LLVM`, set `LIBCLANG_PATH=C:\Program Files\LLVM\bin`.

Not verified (settle in M0/M4): an actual MSVC build of llama-cpp-2; whether libclang is truly required; whether cmake honours crt-static; whether host CPU flags (GGML_NATIVE) get baked in; the exact `LlamaSampler::grammar(...)` signature in 0.1.16x; whether ureq keeps `Range` across Hugging Face's CDN redirect; pin an HF commit hash instead of `main`.

## Action schema and grammar
Flat JSON, `action` first. Each request is stateless (history is display-only, not fed to the model).
```json
{"action":"shutdown","at":"04:00"}
{"action":"restart","in_minutes":30}
{"action":"sleep"}
{"action":"launch_app","app":"spotify"}
{"action":"open_url","url":"https://youtube.com"}
{"action":"set_volume","level":40}
{"action":"cancel"}
{"action":"none","say":"I can't do that yet."}
```
Hand-written GBNF, one alternative per action so a field only appears with its own action:
```
root     ::= shutdown | restart | sleep | launch | url | volume | cancel | none
shutdown ::= "{\"action\":\"shutdown\"" when "}"
when     ::= ("," "\"at\":\"" hh ":" mm "\"" | "," "\"in_minutes\":" int)?
hh ::= [01][0-9] | "2"[0-3]     mm ::= [0-5][0-9]
level ::= "100" | [1-9]?[0-9]   url ::= "\"https://" [a-zA-Z0-9./?=&_%-]+ "\""
```
- Prompt: hardcoded ChatML, short system prompt, ~8 few-shot examples (filtered to enabled tools), `Now: Sun 21:40`.
- Times: the model only emits `HH:MM` or minutes; `resolve_when()` in Rust picks the next occurrence in local time (needs a unit test). Sampling: temperature 0, max 96 tokens.

## First-run screen (M2)
One screen, no wizard. Five rows, each a checkbox + plain-language line + dropdown ("Ask every time" / "Do it without asking"). Defaults: all on, all "Ask every time".

| Tool | Line shown |
|---|---|
| Power | Turn off, restart or sleep this PC. Unsaved work may be lost. |
| Open apps | Start apps already installed. It cannot install anything. |
| Open websites | Open a web address in your browser. |
| Volume | Change the speaker volume. |
| Do things later | Do any of the above at a time you pick, within 24 hours. The PC must be on. |

- Bottom: "Download model" button + progress bar if no model on disk (download runs while the user ticks boxes), and a Start button.
- "Do things later" is a toggle only; a scheduled action uses the confirm mode of the tool it schedules.
- "Without asking" keeps guard rails: shutdown/restart keep a 30-second countdown with Cancel; an app name that is not an exact match falls back to a card.
- Text on screen: "pcpilot never asks for administrator rights. If Windows shows an admin prompt, it is not from pcpilot." and "Internet is used once, to download the model."

## prefs.json
`%LOCALAPPDATA%\pcpilot\prefs.json`:
```json
{"schema":1,"first_run_done":true,"model_path":null,
 "tools":{"power":{"enabled":true,"confirm":"ask"},
          "launch_app":{"enabled":true,"confirm":"allow"},
          "open_url":{"enabled":true,"confirm":"ask"},
          "volume":{"enabled":true,"confirm":"ask"},
          "schedule":{"enabled":false}}}
```
- Missing, unparseable or unknown `schema`: fall back to `Prefs::default()` (`first_run_done: false`) -> first-run screen. Rename a bad file to `prefs.json.bad`. Never crash. No migration code.
- `model_path: null` = default location. Always check the file exists on disk; otherwise show Download.
- Later runs: `first_run_done` true -> straight to history, nothing asked.

## Enforcement
1. `build_grammar(&prefs) -> String` joins root alternatives for enabled tools only; `cancel` and `none` always included; `when` empty if scheduling is off. Rebuilt per request so Settings changes apply immediately.
2. `execute(action, &prefs)` starts with `if !prefs.allows(&action) { return Err(Disabled) }`.
3. Scheduled path: `pcpilot.exe --do <action>` loads prefs and runs the same check, so a tool disabled later neutralises tasks already scheduled.
One unit test: a disabled tool's name is absent from the grammar AND `execute()` refuses it.

## Settings and Reset
- Settings calls the same `tools_ui(ui, &mut prefs)` as first-run and saves on change.
- Turning a tool off cancels its pending items.
- "Reset pcpilot" (with confirm): cancel everything pending, delete `prefs.json`, return to first-run. "Clear history" is a separate button. Neither deletes the model file.

## Safety and Windows details
- Whitelist: serde deserialises into `enum Action`; `execute(Action)` is the only code that spawns anything.
- Confirm card text comes from `describe(&action)` using resolved values, never model prose: "Shut down Mon 14 Dec at 04:00 (in 6h 20m)? [Yes] [Cancel]". No default focus on Yes; Enter does not confirm.
- Immediate shutdown/restart still runs as `shutdown /s /t 30` with a countdown banner and Cancel.
- Scheduling shutdown/restart: `shutdown /s|/r /t <secs>`; only one pending, a new one aborts and replaces (card says "Replaces shutdown at 04:00").
- Scheduling the rest: `schtasks /create /sc once /st HH:MM /tn pcpilot_<id> /tr "<exe> --do <action>"`, next 24 hours only (never pass `/sd`), no `/ru`, no `/rl highest`.
- Cancel: Pending strip lists `{id, action, fire_at, kind}` from `state.json`; Cancel runs `shutdown /a` or `schtasks /delete /tn pcpilot_<id> /f`; prune stale entries at launch. The spoken "cancel" action does the same.
- Launch apps: model gives a name, never a path. At startup cache `powershell Get-StartApps` (name + AppID), fuzzy-match, show the real matched name on the card, launch `explorer.exe shell:AppsFolder\<AppID>`. No match = "couldn't find X", nothing runs.
- URLs: https only by grammar, re-checked in Rust; card shows the host.
- Sleep: call `SetSuspendState` directly (the rundll32 trick hibernates when hibernation is on).
- `#![windows_subsystem = "windows"]` and `CREATE_NO_WINDOW` on every child process.
- Test in M5: schtasks tasks default to "AC power only"; timers do not fire while asleep (card says "PC must be on"); schtasks on a standard non-admin account; group policy can block shutdown/task creation -> show the Windows error text plainly, never retry elevated.

## Top risks
1. Build toolchain (no libclang, cmake off PATH): M0 spike first.
2. "One exe" broken by runtime DLLs or CPU flags: no openmp, crt-static, `is_x86_feature_detected!("avx2")` check at startup with a "this PC is too old" message, clean-machine test in M6.
3. 1.1 GB download interruption/corruption: `.part`, Range resume, pinned sha256, restart from zero on mismatch, check free disk first.
4. Small-model misparse of times/intent: grammar limits damage to "wrong valid action"; card shows absolute resolved time; 30-prompt eval gates M4; no dates/timezones in v1.
5. UI freeze on low-end CPUs: worker thread owns the model, threads = half of `available_parallelism`, `n_ctx` 2048, short stateless prompt.
Also: an unsigned exe triggers SmartScreen; code signing is out of v1. Exe size probably 15-30 MB (guess); `strip = true`, `lto = "thin"`.

## Not in v1
Voice, screen reading/vision; GPU/Vulkan, Linux; multi-turn or multi-step commands; recurring schedules or anything beyond 24 hours; file operations or arbitrary shell commands; tray icon, global hotkey, autostart; model picker, auto-update; installer, code signing; per-app/per-site allowlists, prefs migration, multiple profiles.
