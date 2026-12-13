# Architecture

Read this when you change how a request becomes an action, add or change an action, or touch prefs, state, scheduling or the tray.

## Modules (`src/`)

- `main.rs`: the command line (`run_cli`, also the test surface), the eframe `App` (screens FirstRun, Chat, Settings), thread plumbing, screenshot scenes.
- `llm.rs`: one worker thread owns llama.cpp. Holds the prompt (`SYSTEM`, `SHOTS`), `Engine`, `guard()`, `fake_parse`, and the eval sets `EVAL`, `HELDOUT`, `DISABLED`.
- `actions.rs`: the `Action` whitelist, `Prefs`, `build_grammar`, `plan()`, `execute()` (the only code that changes the PC), scheduling, pending items, `State`, close-app and system-info code, most unit tests.
- `text.rs`: shapes every user-visible string (capitals, Windows time format, durations, sizes with 1 GB = 1024^3).
- `ui.rs`: palettes, fonts, icons, brand mark, custom widgets, the tool rows (see UI.md). `tray.rs`: tray icon, single instance. `pill.rs`: the floating button. `netdiag.rs`: the network questions. `download.rs`: the one model download (see BUILD.md).

## From text to action

1. Text arrives from the GUI input box or from `--run` / `--parse`.
2. `Engine::complete_in` builds a ChatML prompt: `SYSTEM` plus the fixed few-shot `SHOTS`, then the request. The prompt and the grammar never change with Settings: the grammar is `build_grammar(&Prefs::default())`, every tool. That keeps the llama.cpp prefix cache valid and lets the model recognise a tool that is switched off. Greedy sampling, 96 tokens at most, context 3072, threads = half the cores.
3. The reply must parse as an `Action` (serde, tag `action`). Anything else is "Sorry, I didn't understand that."
4. `guard(text, action)` applies the word-based fixes in SAFETY.md. A `none` reply's `say` goes through `sanitize_say`.
5. `plan(action, prefs, state, now)` returns a `Plan`: `Reply` (text only), `Disabled` (tool off), `Cancel`, or `Card { job, title, detail, ask }`. It resolves the time (`resolve_when`: next HH:MM, or minutes rounded to the minute, at most 24 h), finds the real app (`find_app` over `Get-StartApps`, or `find_running` for close_app) and writes the card text from resolved values.
6. `ask` is true when the tool's confirm is "ask", the app name was not an exact match, or the action is close_app. Read-only `system_info` set to "allow" shows no card.
7. On Yes (or at once when `ask` is false) a thread calls `execute(job, prefs)`. It re-checks `why_off`, then: shutdown or restart runs `shutdown /s|/r /t N` (30 s when no time was given); an action with a time becomes a Task Scheduler task; the rest go through `run_now`.

## Prefs and state

Folder: `%LOCALAPPDATA%\pcpilot`, or `PCPILOT_DATA_DIR` / `--data-dir`. Files are written to a `.tmp` and renamed. A byte order mark is tolerated. A missing, corrupt or unknown-schema file gives the defaults, and a bad file is renamed to `*.bad`.

- `prefs.json`: `schema` (must be 1), `first_run_done`, `model_path`, `theme` (`system`|`dark`|`light`), and `tools.{power, launch_app, close_app, open_url, volume, schedule, system_info}`, each `{enabled, confirm: "ask"|"allow"}`. `system_info` defaults to allow, the rest to ask. `schedule.confirm` is stored but unused. Fields added later need `#[serde(default = ...)]` so old files load.
- `state.json`: `convs` (messages, cards with a `CardState`), `pending` (`id`, `job`, `kind` Shutdown|Task, `fire_at`), `next_id`. On load, unanswered cards become Cancelled and expired pending items are dropped.
- Also here: `model.gguf`, `model.gguf.part`, `pcpilot.log`, and a temporary `task_<id>.xml` while a task is registered.
- Model file: `PCPILOT_MODEL`, else `prefs.model_path`, else `model.gguf` in the folder.

## Scheduling

- Shutdown and restart use `shutdown /t <seconds>` directly (1 s to 24 h). Only one can be pending: a new one runs `shutdown /a` first, and the old item is dropped and its card marked undone.
- Everything else with a time registers task `pcpilot_<id>` from XML (`schedule_task`): one time trigger, a 10-minute end boundary, runs when available, deleted after, the user's own account, no elevation. The task runs `pcpilot.exe --do <id>` (plus `--data-dir` when a test folder is set).
- `do_pending` deletes the task, removes the item from `state.json`, re-checks prefs, then `run_now`. So a tool switched off later makes the task do nothing, and a close_app task finds the program again at run time.
- Cancel (spoken or the pending strip) calls `shutdown /a` or `schtasks /delete`. A spoken cancel cancels every pending item.

## Tray and single instance (`tray.rs`)

- The X hides the window and keeps PC Pilot running. Left click or "Open PC Pilot" shows it; "Quit PC Pilot" exits. No tray icon in screenshot scenes.
- One copy per data folder: a named mutex `Local\PCPilot-<hash of the folder>`. A second launch raises the first window (found by its exact title "PC Pilot") and exits.
- Hide and show use Win32 `ShowWindow` (see UI.md).
- **Never ask this app's own windows for their titles from inside a frame** (`GetWindowTextW` on our own HWND calls back into our own window procedure and the app hangs at start). The main window's handle comes from eframe (`frame.window_handle()`, stored with `tray::set_main`); other copies are found by title, skipping our own process; the button window is found with `FindWindowW`, which sends no messages.

## Network questions (`netdiag.rs`)

- `system_info` with `what` = `network` ("why is my internet slow", "why will Wi-Fi not connect", "is the internet down") or `top_network` ("which apps are using my bandwidth"). Read-only like the other system questions, so they follow the System info switch and need no confirmation. The grammar, the prompt examples, the guards in `llm.rs` and the eval sets know them.
- `diagnose`: adapters from `GetAdaptersAddresses` (the primary one is up, has a gateway, and is real hardware before virtual or VPN), Wi-Fi from the WLAN API (radio on or off, state, SSID, signal, rate, saved and nearby networks), six echo packets to the gateway and to 1.1.1.1 (then 8.8.8.8) with the middle time reported (a warm-up packet is sent first and not counted: the first packet after a quiet moment wakes the Wi-Fi radio and can take half a second), one name lookup, and adapter throughput over about a second (`GetIfEntry2`). The checks run on threads, so a dead connection costs a few seconds. The verdict is one of `no_adapter wifi_off wifi_connecting wifi_disconnected no_address no_router no_internet no_dns no_ping unstable weak_wifi slow_local slow_internet busy ok`, in plain words first and the facts after.
- `top_apps`: Windows gives a program that is not elevated no per-app network speed (measured here: a 6 MB/s download shows 0 in the per-process IO Read counter), so this lists programs with established internet connections (`GetExtendedTcpTable`, IPv4 and IPv6, private and loopback addresses left out), ranked by file read and write rate from the performance counters (a download being saved or a file being uploaded runs at about the transfer speed), then by connection count. The answer says it is an estimate. Do not present these numbers as bandwidth.
- Never call `GetWindowTextW` on this app's own windows from here or from any frame (see the tray notes above).

## Floating button (`pill.rs`)

- A second egui window (`show_viewport_deferred`, its own repaint cycle) of 56 points, borderless, always on top, no taskbar entry, created inactive and **hidden**. `main.rs` `pill_update` keeps the window in step with the settings (it exists while `prefs.button` is on; stop calling `pill::show` and egui closes it). **When it is on screen is decided by `pill::watch`**, a thread that every 200 ms reads plain Windows state (is the main window visible, not minimised and the foreground window; is the user in a full-screen app, via `SHQueryUserNotificationState`) and posts `ShowWindowAsync` show or hide. Why not decide in `ui()`: eframe creates a requested window at the start of the next pass of any window, and a minimised or tray-hidden main window gets no passes for a second or more, so the button appeared only after the main window came back. `Shared` carries the theme, a busy flag and the window position between the windows; `start` is fixed at creation, because a different position in a later call makes egui move the window back.
- It is opaque, not transparent: this PC runs wgpu on Vulkan, which has no alpha-composited swap chain. Windows rounds the corners and draws the shadow (`DWMWA_WINDOW_CORNER_PREFERENCE`, `DwmExtendFrameIntoClientArea`); `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` keep it from taking focus or showing in Alt+Tab (`style_window`, applied after the window exists). Windows 10 gets square corners.
- Click calls `tray::raise(true)` on the same thread; `SetForegroundWindow` can be refused for a synthetic click, a real click is allowed. Dragging uses `ViewportCommand::StartDrag`. The position is saved to `prefs.button_pos` when the button closes.
- No accessibility tree: egui only exposes the main window to screen readers. The tray menu ("Open PC Pilot") is the accessible way back.
- Idle cost: it animates when it appears (8 s), on hover, on click and while PC Pilot is working, then stands still and stops repainting; its animation clock only runs while it is active, so nothing jumps. A resting button measured 0.3 to 0.6% of one core, the same as with it off (G18 limits it to 3%). `main.rs` asks it to repaint when the busy flag or theme changes. Windows animations off means it never animates.
- Test it with a throwaway data folder: minimise the test window and look for a window titled "PC Pilot button". Synthetic mouse messages do not work (winit gets a "mouse left" from Windows because the real cursor is elsewhere); rest the real cursor over the button, then post the click.
## How to add a new action (derived from close_app)

`actions.rs`
1. `Action` variant (snake_case tag; add `#[serde(flatten)] when: When` if it can be timed) and `Action::when()`.
2. A `Tools` field with `#[serde(default = "fn")]` so old prefs load, plus `Prefs::default()`, `tool()` and `why_off()` ("... is turned off in Settings.").
3. A grammar rule `G_...` (tight character set, length cap) and its `add(...)` in `build_grammar`.
4. `short()`, `describe()` (card title and detail) and `none_message()`.
5. `plan()`: validate and resolve, never trust model text, decide `ask`. Then `run_now()` behind `dry_run()` with a "DRY RUN: ..." log.

`llm.rs`
6. A line in `SYSTEM` and several `SHOTS`, including synonyms ("kill chrome").
7. `without_invented_time`, and `guard` if new wording rules are needed; they may only move toward the safer reading.
8. A `fake_parse` branch, so tests work without a model.
9. `EVAL` (append after the first 30: the core score is `take(30)`), `HELDOUT` (phrasings not in `SHOTS`), `DISABLED`, and the `prefs_without` arm.

`ui.rs`: a `ROWS` entry, a `pref_mut` arm, an icon (and its name in `icon_name` if icon-only), and any special case like the missing "without asking" menu for close_app.

Tests, then docs
10. Unit tests: JSON round trip, old prefs load, disabled tool refused (the case array in `disabled_tool_is_explained_and_refused` has a typed length), card wording and capitals, prompt coverage, refusals.
11. `harness/cases.json` phrasings and safety cases, and a gate for any real effect, using a throwaway target as G16 does. Add the tool key to `WritePrefs` in `verify.ps1`. These files are sealed: the owner decides.
12. README table and safety text, `harness/GOALS.md`, then `verify.ps1 -Seal` with the reason in the commit.
