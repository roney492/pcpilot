# Architecture

Read this when you change how a request becomes an action, add or change an action, or touch prefs, state, scheduling or the tray.

## Modules (`src/`)

- `main.rs`: the command line (`run_cli`, also the test surface), the eframe `App` (screens FirstRun, Chat, Settings), thread plumbing, screenshot scenes.
- `llm.rs`: one worker thread owns llama.cpp. Holds the prompt (`SYSTEM`, `SHOTS`), `Engine`, `guard()`, `fake_parse`, and the eval sets `EVAL`, `HELDOUT`, `DISABLED`.
- `when.rs`: reads a time that is written in the request, and notices one that 24 hours cannot reach. Used by `guard()`.
- `actions.rs`: the `Action` whitelist, `Prefs`, `build_grammar`, `plan()`, `execute()` (the only code that changes the PC), scheduling, pending items, `State`, close-app and system-info code, most unit tests.
- `text.rs`: shapes every user-visible string (capitals, Windows time format, durations, sizes with 1 GB = 1024^3).
- `ui.rs`: palettes, fonts, icons, brand mark, custom widgets, the tool rows (see UI.md). `tray.rs`: tray icon, single instance. `pill.rs`: the floating button. `netdiag.rs`: the network questions. `crashes.rs`: the crash history. `report.rs`: the coloured card for troubleshooting answers. `claude.rs`: the optional Ask Claude call. `voice.rs`: speech to text from an optional voice pack (see VOICE.md; `--transcribe`, `--hear`). `download.rs`: the one model download (see BUILD.md).

## Windows and Linux

Shared code holds the logic; each system call has a `#[cfg(windows)]` and a `#[cfg(target_os = "linux")]` version side by side. `linux.rs` and `tray_linux.rs` hold the larger Linux parts. `netdiag.rs`, `crashes.rs`, `pill.rs` and `voice.rs` are Windows only; `linuxlog.rs` is the Linux crash history and works everywhere (see below). The prompt, grammar and model are the same: `not_here()` in `actions.rs` says what Linux cannot do yet, and `plan` and `execute` both check it. See [LINUX.md](LINUX.md).

## From text to action

1. Text arrives from the GUI input box or from `--run` / `--parse`.
1b. `text::fix_typos` first mends a garbled command word in the first four words ("Retsrat my pc" is "Restart my pc"): same letters in another order, or one letter off a word of six or more letters; real words near a command word (`restore`, `sleepy`, `cancer`) are listed and left alone. The model and `guard` both see the mended text; the chat still shows what was typed.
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

## Voice (`voice.rs`, `mic.rs`, `voicepack.rs`)

- Optional: nothing here runs unless the user downloaded the voice pack (Settings, Voice) and left Talk to PC Pilot on. The libraries are loaded at run time from the pack folder, never linked.
- **Listening** (`voice::Listener`): the Speak button starts one worker thread that owns the recogniser; a second thread (`mic::capture`) reads the microphone and sends 20 ms chunks over a channel, so what is said while the model loads (about half a second) is not lost. The worker sends `Say::Partial` (the words so far), then `Say::Done` or `Say::Failed` to the window, which polls it each frame (`poll_voice`). Dropping the `Listener` discards the speech.
- **A spoken request** goes through `speech::normalize_spoken`, then `submit` with `voice_next`, then `plan_with(.., from_voice = true)`: it always asks, even when the tool is set to Do it without asking (G23 sets exactly that).
- **Privacy:** the microphone is open only while the listening bar is on screen; no audio and no options reach the library (no wav saving, no log of text); the transcript is the chat message, saved with the chat like typed text.
- **The pack** (`voicepack::ITEMS`): manifest compiled into the exe (name, size, sha256), fetched from the GitHub release `voice-pack-1`. Changing the pack means a new release tag, a new manifest and a new exe.

## Floating button (`pill.rs`)

- **A plain Windows layered window on its own thread, not an egui window.** `pill::open` starts the thread once; it registers a window class, creates the window hidden (`WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`, `WS_POPUP`), runs a message loop and a `SetTimer` tick. Every frame it draws the whole button by hand into a 32-bit DIB with an alpha channel (`render`: shadow, accent glow, disc, two comets, click ripple, the mark sampled from `res/icon-128.png`) and puts it on screen with `UpdateLayeredWindow` (`ULW_ALPHA`). That is what makes it a true circle with a soft edge on every graphics driver. Two things that did not work and are not coming back: a transparent egui viewport (`with_transparent`) draws a black square here because wgpu on Vulkan on this PC has no alpha-composited surface, and an opaque egui window with rounded corners shows as a square card.
- **Why not egui at all:** egui only honours `ViewportCommand::StartDrag` for a window that has the keyboard focus, and this window must never take it (the drag silently did nothing); and eframe creates a requested window only on the next pass of any window, which a minimised or tray-hidden main window does not give for a second or more.
- **When it is on screen** is decided by the same thread every 200 ms from plain Windows state (`wanted`: the main window is not visible, is minimised or is not the foreground window, and the user is not in a full-screen app, via `SHQueryUserNotificationState`); it shows with `SW_SHOWNOACTIVATE` and the entrance animation replays each time. `main.rs` `pill_update` only keeps `Shared` (theme, busy flag, motion off, start position) current and calls `pill::open` while `prefs.button` is on; `close_pill` clears `open` and saves the position (`prefs.button_pos`, in points of the main window as before).
- **Mouse:** the window procedure only records what happened (thread-locals `HELD`, `MOVED`, `GRAB`, `CLICKED`); a press captures the mouse, a move of more than five pixels is a drag and `SetWindowPos` follows the cursor (window position at press plus how far the cursor has travelled, in screen pixels), a release without a drag is a click and calls `tray::raise(true)`. `WM_NCHITTEST` returns `HTTRANSPARENT` outside the disc so the glow lets clicks through; hover is the cursor distance from the centre, polled on the tick (no mouse-leave tracking). Never hold a borrow across a Win32 call in the window procedure: `SetWindowPos` and `ReleaseCapture` send messages back into it.
- **Right-click menu:** `WM_RBUTTONUP` runs `menu()`: a native `TrackPopupMenu` with Open PC Pilot, Hide this button and Quit PC Pilot, the tray menu's requests. Quit is `tray::quit()` (raises the window so it draws, then asks). Hide closes the button's own thread at once (static `HIDE`) and the app switches the setting off and saves it at its next frame (`pill::take_hide`, first thing in `pill_update`), because a minimised window draws no frames and would never see a request sent through the tray's channel. A menu only closes on an outside click if its window is in front, so the button calls `SetForegroundWindow` for the time the menu is open and gives the foreground back to the app that had it unless the choice was Open or Quit. The animation pauses while the menu is open (the menu loop owns the thread).
- **DPI:** the size is `SIZE` points times the window's DPI each frame (`GetDpiForWindow`), so dragging it to another monitor re-renders at that scale.
- **No accessibility tree** (it is not an egui window). The tray menu ("Open PC Pilot") is the accessible way back.
- **Cost:** the animation never stops while the button is on screen (33 ms frames, 16 ms while hovered, pressed or busy; a hidden window is not drawn at all). The clock only counts the time between frames, so a pause does not make it jump. Windows animations off means one still frame, redrawn every 120 ms.
- Test it with a throwaway data folder: minimise the test window and look for a window titled "PC Pilot button". The real mouse works (G18 drags and clicks it); put a bright window under it to see the corners are transparent.

## Troubleshooting cards (`report.rs`)

- **Why:** a wall of text is hard to scan, and "why is my PC slow" has several possible causes. The questions that measure things (`slow`, `network`, `app_crashes`, `system_crashes`) answer with a card in the chat: a pill that says how it reads (All good, Worth a look, Needs attention), then one row per measured fact (status dot, value and bar in the status colour, a plain-words note), then "What to try". `ui::report_card` draws it; the top-memory bars (`Row`) still follow it for `slow`.
- **Built from the data, not the PC:** `report::build(what, &data)` turns the JSON a check already produced into a `Report`. It is pure, so the unit tests feed it fixture JSON. `execute` puts it on `Outcome.report`, the window stores it on `Msg.report` (`#[serde(default)]`, so old `state.json` files load).
- **Colour is never the only signal:** the pill and every row say the level in words (`Level::word`, `word_for_row`; screen readers read them). The status colours are `Pal::ok`, `warn`, `danger`; the contrast test checks all three as text on a card.
- **The headline:** `Report.headline` is the plain-words verdict shown as the message text, so the numbers are not said twice. `slow` and `network` set it (the network JSON carries `headline`); the crash answers leave it `None` and keep their text, because the dates and causes in it are the answer. `--run` and `--json` still print the whole text (`report::plain`).
- **`what = slow`** (Windows only; `not_here` says so on Linux): CPU busy over about 0.7 s and each program's share (`busy_by_program`, the PC Pilot process itself left out), memory used and the biggest user, free space on the C: drive, and days since the last restart (with a note when Fast Startup makes Shut down not count). The same 0.7 s look also reads each program's bytes read and written, which is what Process Explorer's I/O columns count (files, but also pipes and network, so a program is only named as the culprit when the drive itself is busy). `deep.rs` adds what Autoruns shows and a few Process Explorer readings, all read only: how busy the system drive is (`disk_busy`, the PDH counter `PhysicalDisk(*)\% Idle Time` of the disk that holds `%SystemDrive%`), what starts with Windows (`startup_items`: the Run key of the user, of all users and the 32-bit one, the two Startup folders, entries switched off in `StartupApproved` left out, the publisher from each program's version information, PC Pilot's own entry left out; scheduled tasks, services and drivers are not read yet), the power plan (the fixed command `powercfg /getactivescheme`) and how much of its top speed the CPU may use (`CallNtPowerInformation`). Thresholds are in `report::slow`: CPU 60 and 85 percent, memory 75 and 90, drive busy 70 and 90 percent, disk under 15 and 7 percent free (or under 10 and 3 GB), startup programs not from Microsoft 10 and 20, CPU held under 90 percent of its top speed (under 60 is Bad) or the Power saver plan, restart 7 and 21 days. Known background work (`report::background_work`: Defender, Windows Update, Windows Search, OneDrive and a few more) is called routine and the tip says to let it finish, never to close it. The wording guard `is_slow_pc_text` / `settle_slow` in `llm.rs` decides what counts as a slow-PC question: slow, sluggish or laggy, about the machine, not the internet, not a freeze, not an order.
- **To add a card:** give the check JSON the numbers, add a `Report` builder arm in `report::build` with its test, and nothing in the window changes.

## Ask Claude (`claude.rs`)

- **What:** an optional online second opinion, off by default (see SAFETY.md for the rules, which are the point). Two kinds: **Explain** (a button under a troubleshooting card: Claude explains the measured numbers in at most 120 plain words) and **Advise** (a button under a plain refusal: Claude explains why not, or proposes ONE whitelisted action).
- **Flow in the window:** an answer with a `Report`, or a refusal (`Action::Nothing`, except the too-far and no-level messages), gets `Msg.ask = Some(Offer)` when `prefs.claude` is on and a key exists (`claude_ready`). `Offer.stage` runs Offered (a button) to Preview (the exact text, Send, Cancel) to Sending; `Act::ClaudeOffer/ClaudeSend/ClaudeCancel` move it, and `Ev::Claude` brings the answer back (the offer is not saved with the chat). Words become a "Claude says: ..." message. A proposed action becomes `llm::guard(&question, action)` then `on_action_with(.., voice = true, offer = false)`: the normal card, which always asks, and no second offer.
- **Key:** `claude::key()` reads `ANTHROPIC_API_KEY`, else `claude.key` in the data folder (Settings writes and removes it). Reset PC Pilot and Clear history leave it alone; Remove key deletes it.
- **Command line:** `pcpilot --claude "<text>" [--yes] [--json]` runs the local pipeline; a refusal becomes an Advise request, a slow, network or crash question becomes an Explain request (the check itself runs, read only); anything PC Pilot understood itself is not sent. Without `--yes` it only prints what would be sent. It never does anything: a proposal is printed with its confirm text, and doing it takes a normal `--run`. `PCPILOT_FAKE_CLAUDE=<text>` answers instead of the API (tests, harness).
- **Request shape** (`claude::request_body`, unit-tested): `claude-opus-5-5`, `max_tokens` 6000 (thinking counts toward it), `output_config.effort` low, `fallbacks: "default"` with the `server-side-fallback-2026-07-01` beta header, one user message, no `temperature`, `top_p`, `top_k`, `thinking` or prefill (this model rejects them). Why `ureq` and not the official `anthropic` crate: that crate is async and brings tokio, hyper and about 38 more crates, and this project has no async runtime and no second HTTP client (tech-stack.md).
- **Not here yet:** streaming (the answer appears whole), follow-up questions, and sending anything automatically. Add them only with the owner's decision, since each changes what leaves the PC.

## Crash history (`crashes.rs`)

- `system_info` with `what` = `app_crashes` ("why did Chrome crash", "what crashed", "Word is not responding"; optional `app`) or `system_crashes` ("why did my PC restart by itself", "when did it last blue screen"). Read only, no administrator rights: it reads the Application and System event logs through `EvtQuery` and `EvtRender` (wevtapi), the same records the Reliability Monitor is built from, for the last 30 days, at most 400 events per query, with an XPath filter on provider and event id so the log service does the searching.
- Apps: Application Error (1000: app, version, faulting module, exception code) and Application Hang (1002), grouped by program, newest first. The exception code and the module become words (`exception_words`, `is_graphics_driver`), and the advice follows the cause (graphics driver, missing DLL, out of memory, else reinstall).
- The PC: Kernel-Power 41 and EventLog 6008 (unexpected shutdown), paired with WER-SystemErrorReporting 1001 or the `BugcheckCode` of the 41 for the blue screen stop code (`bugcheck_words`: name and plain meaning), `SleepInProgress` and `LongPowerButtonPressDetected` from the 41, User32 1074 for the last planned restart (who asked and why), and counts of disk (7, 11, 51), NTFS 55 and WHEA errors as a hint. The 41 is written when the PC starts again, so its time is when it came back.
- Only names, codes and times come out: no file paths, user names or computer name (G20 checks the answer for them). The model never reads the log; it only picks the kind and the program name, and `settle_crash_kind` in `llm.rs` decides app against PC by wording (a question about the past is never a restart order, and a program name must be in the user's own words).
- To test: `--run "what crashed on my pc" --json` with `PCPILOT_FAKE_MODEL=1`; G20 compares every count with `Get-WinEvent`.

## Linux crash history and pasted logs (`linuxlog.rs`)

- **One set of plain rules, three doors.** The rules read text and say what it means: `APP_RULES` (one program or service: out-of-memory kill, segmentation fault or trap, a failed or crashed systemd service, a core dump or an apport report) and `PC_RULES` (the machine: kernel panic, machine check, heat, disk errors, kernel Oops, graphics driver reset, hung task or soft lockup, full disk, unclean shutdown, Xorg crash, a failed dpkg). Each rule needs strings that are only in a log (`out of memory:`, `segfault at `), so a sentence that merely mentions a word is not read as one. Every rule gives a plain-words cause first and the fix after, and only names, codes and numbers (never a path, user name or host name; G-style check in the unit tests).
- **`report(pc, app)` (Linux only)** answers `system_info` `app_crashes` / `system_crashes` on Ubuntu: `journalctl -k` and `journalctl -p warning` for the last 30 days, `journalctl -b -1 -n 40` (how the boot before ended: the normal shutdown messages, or the log just stops), and the first 20 KB of the ten newest `/var/crash/*.crash` files. Read only, no sudo (an Ubuntu account is in the `adm` group). With an app name only the journal lines and reports that mention it are read. `report_from` takes the text and does the thinking, so the unit tests run it on Windows too; only the three small readers are `cfg(target_os = "linux")`.
- **`answer(text)`** runs before the model, in the chat (`submit`) and in `--run`: a Linux log pasted into the chat (dmesg, journalctl, syslog, a `/var/crash` file) or a question that names Linux and a crash or log ("where is the crash log on ubuntu"). Anything else returns `None` and goes on to the model as before. The chat box is single-line, so a paste loses its line breaks; no rule relies on them, and the unit tests run every sample both ways. A long paste is shown shortened in the bubble (`shorten`) and the log is not kept.
- Why not the model: a 1.5B model with a 3072-token prompt cannot read a log, and the prompt and grammar must not change (the eval). The model only picks the question; for a pasted log it is never asked.
- To test: `cargo test --release linuxlog` (everywhere); on Ubuntu `--run "what crashed" --json` and the checklist in LINUX.md.

## How to add a new action (derived from close_app)

`actions.rs`
1. `Action` variant (snake_case tag; add `#[serde(flatten)] when: When` if it can be timed) and `Action::when()`.
2. A `Tools` field with `#[serde(default = "fn")]` so old prefs load, plus `Prefs::default()`, `tool()` and `why_off()` ("... is turned off in Settings.").
3. A grammar rule `G_...` (tight character set, length cap) and its `add(...)` in `build_grammar`.
4. `short()`, `describe()` (card title and detail) and `none_message()`.
5. `plan()`: validate and resolve, never trust model text, decide `ask`. Then `run_now()` behind `dry_run()` with a "DRY RUN: ..." log.

`llm.rs`
6. A line in `SYSTEM` and several `SHOTS`, including synonyms ("kill chrome").
7. `Action::when_mut` if it can be timed, an arm in `anchored`, and `guard` if new wording rules are needed; they may only move toward the safer reading.
8. A `fake_parse` branch, so tests work without a model.
9. `EVAL` (append after the first 30: the core score is `take(30)`), `HELDOUT` (phrasings not in `SHOTS`), `DISABLED`, and the `prefs_without` arm.

`ui.rs`: a `ROWS` entry, a `pref_mut` arm, an icon (and its name in `icon_name` if icon-only), and any special case like the missing "without asking" menu for close_app.

Tests, then docs
10. Unit tests: JSON round trip, old prefs load, disabled tool refused (the case array in `disabled_tool_is_explained_and_refused` has a typed length), card wording and capitals, prompt coverage, refusals.
11. `harness/cases.json` phrasings and safety cases, and a gate for any real effect, using a throwaway target as G16 does. Add the tool key to `WritePrefs` in `verify.ps1`. These files are sealed: the owner decides.
12. README table and safety text, `harness/GOALS.md`, then `verify.ps1 -Seal` with the reason in the commit.
