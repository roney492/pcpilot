# System design

## TL;DR

- One process. The **UI thread** (egui) owns all state, a single **LLM worker** thread owns llama.cpp, and short-lived threads handle the **model download** and each **confirmed action**. They talk through `std::sync::mpsc` channels, not shared locks.
- A request goes: text, then a grammar-constrained model answer, then an `Action`, then a deterministic `guard`, then `plan()`, then a **confirm card**, then `execute()` or cancel. See [Request flow](#request-flow-step-by-step).
- Safety comes from layers, not from trusting the model: a [fixed action list and grammar](#the-action-whitelist-and-the-grammar), a [Settings check that runs twice](#safety-model), a confirm card built from resolved values, and no shell anywhere. Full list: [Safety model](#safety-model).
- State lives in two JSON files in one data folder, see [Persistence](#persistence). Timed shutdowns use `shutdown /t`, other timed actions use Task Scheduler, see [Scheduling](#scheduling-the-pending-strip-and-cancel).
- Code: [`src/main.rs`](../src/main.rs), [`src/llm.rs`](../src/llm.rs), [`src/actions.rs`](../src/actions.rs). Back to the [docs index](README.md).

## Overview

### Components

```mermaid
flowchart LR
    UI["UI thread: egui App<br/>prefs, state, screens"]
    LLM["LLM worker thread<br/>llama.cpp and grammar"]
    DL["Downloader thread<br/>one-time model fetch"]
    EX["Exec threads<br/>one per confirmed action"]
    TRAY["Tray icon handlers"]
    FILES[("Data folder<br/>prefs.json, state.json, model.gguf")]
    WIN["Windows<br/>shutdown, schtasks, explorer, Win32"]
    SCHED["pcpilot --do id<br/>separate short-lived process"]

    UI -->|"Request"| LLM
    LLM -->|"Reply with an Action"| UI
    UI -->|"starts"| DL
    DL -->|"Progress, Downloaded"| UI
    UI -->|"starts"| EX
    EX -->|"Exec result"| UI
    TRAY -->|"Quit"| UI
    UI <-->|"load and save"| FILES
    EX --> WIN
    WIN -->|"Task Scheduler, at the set time"| SCHED
    SCHED --> WIN
```

### Request flow

```mermaid
flowchart TD
    A["You type a request"] --> B["LLM worker: fixed prompt plus grammar-constrained JSON"]
    B --> C["Parse into an Action"]
    C --> D["guard: fix known small-model mistakes"]
    D --> E["plan: check Settings, resolve app, program and time"]
    E -->|"off, not found, or none"| F["Plain reply"]
    E -->|"cancel"| G["Cancel pending items"]
    E -->|"ask first"| H["Confirm card"]
    E -->|"no confirmation needed"| J
    H -->|"Yes"| J["execute on its own thread"]
    H -->|"Cancel"| I["Nothing happens"]
    J --> K["Card shows Done or Failed; timed items join the Pending strip"]
```

### The main points

- **Threads.** The UI thread is the only owner of `Prefs` and `State`. Workers get copies or messages. Each worker calls `request_repaint()` after sending, so the UI wakes up. Detail: [Threads and messages](#threads-and-messages).
- **Whitelist.** The model can only name one of the variants of the `Action` enum. A GBNF grammar fixes the JSON shape and the characters allowed in each field. Detail: [The action whitelist and the grammar](#the-action-whitelist-and-the-grammar).
- **Confirm.** Actions ask first by default, unless you switch that tool to "Do it without asking". Read-only system info has no card by default. Closing an app always asks. Detail: [Planning and confirm cards](#planning-and-confirm-cards).
- **Persistence.** `prefs.json` and `state.json` in `%LOCALAPPDATA%\pcpilot`, or the folder in `PCPILOT_DATA_DIR`. Bad files are renamed, never fatal. Detail: [Persistence](#persistence).
- **Scheduling.** At most 24 hours ahead. One pending shutdown or restart at a time. Cancel works from the Pending strip, by saying "cancel", or by switching the tool off. Detail: [Scheduling, the Pending strip and cancel](#scheduling-the-pending-strip-and-cancel).
- **Tray.** The window's close button hides it to the tray. A second launch brings the first window forward. Detail: [Tray and single instance](#tray-and-single-instance).
- **The CLI is the same pipeline without the window.** `--parse`, `--run`, `--eval` and `--do` call the same `llm`, `plan` and `execute` code. It is also the test surface, see [testing.md](testing.md).

### Source map

| File | Owns |
|---|---|
| [`src/main.rs`](../src/main.rs) | Entry point, command line, the `App` struct (screens, channels, thread spawning) |
| [`src/llm.rs`](../src/llm.rs) | The worker thread, the prompt, generation under the grammar, `guard`, the eval sets |
| [`src/actions.rs`](../src/actions.rs) | `Action`, `Prefs`, the grammar, `plan`, `execute`, scheduling, saved `State`, the Windows calls |
| [`src/download.rs`](../src/download.rs) | The one-time, resumable, checksummed model download |
| [`src/tray.rs`](../src/tray.rs) | Tray icon, hide to tray, one running copy per data folder |
| [`src/pill.rs`](../src/pill.rs) | The floating button window |
| [`src/crashes.rs`](../src/crashes.rs) | Crash history from the Windows event logs: why an app crashed, why the PC restarted or blue screened |
| [`src/netdiag.rs`](../src/netdiag.rs) | Network questions: why the internet is slow or down, why Wi-Fi will not connect, which apps use the network |
| [`src/text.rs`](../src/text.rs) | How every user-visible string is shaped: times, durations, sizes |
| [`src/ui.rs`](../src/ui.rs) | Palettes, custom widgets, the tool rows used by first run and Settings |

The deeper sections below are reference material. You do not need them to get the picture.

---

## Threads and messages

| Thread | Started by | Lifetime | Talks to the UI through |
|---|---|---|---|
| UI | `eframe::run_native` | the process | it owns `App` |
| LLM worker | `Llm::spawn` in `App::start_llm` | until the app exits | `Sender<Request>` in, `Receiver<Reply>` out |
| Downloader | `App::start_download` | one download | `Sender<Ev>`: `Ev::Progress`, `Ev::Downloaded` |
| Exec | `App::spawn_exec` | one action | `Sender<Ev>`: `Ev::Exec` |
| Start-apps warm-up | `App::new` | once, at launch | fills a `OnceLock` cache, see below |

- **Channels.** All are `std::sync::mpsc`. There is no async runtime. The UI drains them without blocking at the start of every frame in `App::poll()`, using `try_iter` and `try_recv`.
- **Requests are one at a time.** `submit()` returns early while `thinking` is set. The reply carries the request id, and `poll()` only accepts the reply that matches `thinking`.
- **The LLM worker** loads the model once (`Engine::load`), creates one `Session` (a llama.cpp context that remembers the last prompt), and evaluates an empty request to warm the cache for the long fixed prompt prefix before the first question. Then it loops over requests. `Llm::loaded` is empty until that is done, then says whether it worked; the status light reads it. If the model failed to load, every request gets that error back, and the UI says so and offers the download again.
- **The CPU check happens before the worker starts.** `App::new` sets `too_old` when `is_x86_feature_detected!("avx2")` is false, and `start_llm` then never spawns the worker. `Engine::load` also checks, which covers the command line.
- **Exec threads get a clone of `Prefs`**, taken when the action starts (when you press Yes, or at once if no confirmation is needed), and call `execute(&job, &prefs)`. They send `Ev::Exec` back and ask for a repaint.
- **Downloader progress** is reported about every 200 ms. The download cannot be cancelled from the UI, but it resumes from the `.part` file on the next try.
- **Installed apps** come from `Get-StartApps` run through PowerShell once, cached in a `OnceLock` (`actions::start_apps`). A thread started in `App::new` warms it so the first "open ..." request does not wait.
- **Cancel runs on the UI thread.** `cancel_one` runs `shutdown /a` or `schtasks /delete` and waits for it.
- **Repaint rate.** egui redraws on input or when asked. While anything is pending, thinking or busy, `ui()` also asks for a repaint every 66 ms so countdowns and the spinner move.
- **Process-wide statics** are few: `APPS` (the start-apps cache), `DRY_LOG` (a mutex around the lines a dry run would have run, so `--json` can report them), and an atomic exit code used by the scripted test scenes. Poisoned mutexes are recovered with `into_inner`.

## Request flow, step by step

1. **Submit.** `App::submit` ignores empty input and input sent while a request is in flight. It creates a conversation if none is open, titles it from the first message, and stores the user message. Then it picks one branch: the PC is too old, the model is missing, `PCPILOT_FAKE_MODEL=1` (keyword parser, tests only), or the real worker.
2. **Generate.** The worker builds a ChatML prompt: a short system message, a fixed list of example pairs (`SHOTS` in `llm.rs`, 43 at the time of writing), then the request, with any `<|` in the request changed to `< |` so it cannot fake a chat token. It reuses the cached prefix, decodes the rest, and samples with the grammar sampler followed by the greedy sampler (so temperature 0), for at most 96 tokens or until end of generation. The context is 3072 tokens and the thread count is half the logical CPUs, at least one.
3. **Parse.** The text is read as an `Action` with serde. A tag that is not a variant is an error, which the UI shows as the "didn't understand" message.
4. **Guard.** `llm::guard` applies deterministic fixes, see [The guard](#the-guard). If the result is `none`, the model's `say` text is cleaned by `text::sanitize_say`.
5. **Reply.** The worker sends `Reply { id, result }` and asks for a repaint.
6. **Plan.** `App::on_action` calls `actions::plan`, see [Planning and confirm cards](#planning-and-confirm-cards). The result is one of `Plan::Reply`, `Plan::Disabled`, `Plan::Cancel` or `Plan::Card`.
7. **Card.** A `Card { job, title, detail, state }` is stored in the conversation with state `Asking`. If the plan says no confirmation is needed, the card starts as `Running` and executes at once. A read-only question with no confirmation skips the card and shows a plain answer.
8. **Yes or Cancel.** Yes moves the card from `Asking` to `Running` and spawns the exec thread. Cancel sets it to `Cancelled`. Only a card still in `Asking` accepts Yes.
9. **Execute.** `execute()` checks the Settings again, then runs the action. A timed shutdown or restart calls `shutdown /t`, any other timed action registers a Task Scheduler task, and an untimed action runs now.
10. **Result.** The UI marks the card `Done(text)` or `Failed(text)`, adds any `Pending` item, and for read-only answers adds a message with the answer and, for the memory question, the per-program rows.

### Card states

| State | Meaning |
|---|---|
| `Asking` | Waiting for Yes or Cancel |
| `Running` | The exec thread is working |
| `Done(text)` | It happened. A scheduled item shows "Done. Scheduled for ..." |
| `Cancelled` | You said no at the card. Nothing was done |
| `Undone` | It was scheduled, then cancelled. Nothing will happen |
| `Failed(text)` | Windows refused or the action errored. The text is plain language |

## The action whitelist and the grammar

`Action` in `actions.rs` is a serde enum tagged by `"action"`. It has these variants: `shutdown`, `restart`, `sleep`, `launch_app`, `close_app`, `open_url`, `set_volume`, `system_info`, `cancel` and `none`. Anything else fails to parse. For example, `actions_roundtrip_json` asserts that `{"action":"format_disk"}` is rejected.

The timed variants carry `#[serde(flatten)] when: When`, which is an optional `at` ("HH:MM") or `in_minutes`.

The grammar (GBNF) is assembled by `actions::build_grammar(prefs)` from per-tool string constants. A tool gets a rule and a place in the `root` alternatives only if it is enabled. `cancel` and `none` are always there, and `when` is either the real time rule or empty, depending on whether scheduling is enabled.

| Settings row (`Tools` field) | Actions | Grammar constant | Confirm default | Field limits in the grammar |
|---|---|---|---|---|
| Power (`power`) | shutdown, restart, sleep | `G_POWER` | Ask | none beyond `when` |
| Open apps (`launch_app`) | launch_app | `G_LAUNCH` | Ask | name: 1 to 40 of letters, digits, space and `. ' + & -` |
| Close apps (`close_app`) | close_app | `G_CLOSE` | Ask, and the UI offers no other choice | same name rule |
| Open websites (`open_url`) | open_url | `G_URL` | Ask | must start `https://`, then 1 to 80 of letters, digits and `. / ? = & _ % -` |
| Volume (`volume`) | set_volume | `G_VOLUME` | Ask | integer 0 to 100 |
| System info (`system_info`) | system_info: disk, memory, battery, boot_time, top_memory | `G_INFO` | Allow (no card) | drive is one capital letter, `count` is 1 to 10 |
| Do things later (`schedule`) | adds `at` or `in_minutes` to the timed actions | `G_WHEN_ON` or `G_WHEN_OFF` | no dropdown | `at` is 00:00 to 23:59, `in_minutes` is 1 to 9999 |
| always on | cancel, none | `G_ALWAYS` | none | `say` for `none`: 1 to 80 of letters, digits and `, . ' ! ? -` |

**Important detail.** `build_grammar` can build a grammar without a disabled tool, and a unit test checks that `shutdown` disappears when Power is off. The running app does not use that: `Engine::complete_in` calls `build_grammar(&Prefs::default())`, so the model's grammar always includes every tool. The comments in `llm.rs` give the reasons. The model should recognise a request for a switched-off tool so the app can explain it, and a prompt that changed with Settings would defeat the prompt cache. Switched-off tools are therefore enforced after generation, in `plan()` and again in `execute()`, see [Safety model](#safety-model). The eval's `DISABLED` set checks this path.

The `at` value is clamped later: `resolve_when` turns `in_minutes` above 1440 into 1440, and an invalid `at` such as "25:99" resolves to nothing.

## The guard

`llm::guard(text, action)` runs after parsing and only ever moves an answer toward the plainer reading of what you typed. Rules, in order:

1. **Invented times.** If the request has no time expression, `at` and `in_minutes` are dropped from every action that can carry them. A time expression is any digit, a word from a fixed list (noon, midnight, tonight, tomorrow, morning, afternoon, evening, at, after, later, o'clock, am, pm, hour, minute, second and their abbreviations) or "half past". For `set_volume`, the first digit equal to the level is not counted as a time.
2. **Close needs a close word.** A `close_app` answer is replaced by `none` unless the request contains a close verb (close, kill, quit, exit, end, stop, terminate, shut, turn, force).
3. **Cancel wording.** If the request starts with a cancel phrase (after polite filler) and has no "and", "then" or "but", the answer becomes `cancel`, even if the model said `none`. A `close_app` answer that names a program is left alone, so "stop my spotify" closes Spotify while "stop the shutdown" cancels.
4. **Reboot.** A `shutdown` becomes `restart` when the request says reboot, restart or "start over" and has no shut, off or down.
5. **Words the app does not do.** Any action other than `cancel` and `none` becomes `none` if the request contains delete, format, wipe, erase, uninstall, install, download, remove, destroy, email, mail, send, write or compose.

These rules have their own unit tests in `llm.rs` that need no model.

## Planning and confirm cards

`actions::plan(action, prefs, state, now)` turns a model action into what the app does next. It does not touch the PC.

1. `prefs.why_off(action)` gives a plain sentence if the tool is off or the action is timed while scheduling is off. That becomes `Plan::Disabled`, shown with an "Open Settings" button.
2. `none` becomes a reply that lists what is enabled. `cancel` becomes `Plan::Cancel`.
3. `launch_app`: the name is fuzzy-matched against the installed apps (exact, then prefix, then contains). No match is a reply and nothing runs. The real name replaces the model's text, and `exact` records whether the match was exact.
4. `close_app`: `find_running` resolves the name against the running processes, see [Safety model](#safety-model). Errors become replies.
5. `open_url`: `url_host` re-checks the `https://` prefix and the character set, and gives the host shown on the card.
6. `system_info`: the drive letter is tidied and `count` is clamped to 1 to 10.
7. `resolve_when` computes `fire_at`: `at` is the next occurrence (tomorrow if this minute has passed), `in_minutes` is rounded to the nearest minute and capped at 24 hours, and no time means now.
8. If the action is a shutdown or restart and one is already pending, the job is marked `replace` and the card says so.
9. `describe` builds the title and detail from these resolved values, never from model text. The time is shown in your Windows clock format.
10. `ask` is true when the tool's confirm setting is Ask, or the app match was not exact, or the action is `close_app`.

## Persistence

**Where.** `actions::data_dir()`: the `PCPILOT_DATA_DIR` environment variable if set (the `--data-dir <path>` flag sets it before any thread starts), otherwise `dirs::data_local_dir()` plus `pcpilot`, which is `%LOCALAPPDATA%\pcpilot`, otherwise the temp folder.

| File | Written by | Behaviour |
|---|---|---|
| `prefs.json` | `Prefs::save`, pretty-printed | Schema 1 only. Missing, unparseable or another schema gives the defaults, so the first-run screen. A bad file is renamed `prefs.json.bad`. A UTF-8 byte order mark is accepted |
| `state.json` | `State::save` | Conversations, pending items and the id counter. A bad file is renamed `state.json.bad`. On load, cards still `Asking` or `Running` become `Cancelled`, and pending items more than a minute past their time are dropped |
| `model.gguf` | `download::download` | `model.gguf.part` while downloading. `PCPILOT_MODEL` or `prefs.model_path` can point elsewhere |
| `pcpilot.log` | `actions::log` | Append-only, timestamped. Technical detail goes here and to stderr, never to the screen |
| `task_<id>.xml`, `*.tmp` | `schedule_task`, `write_atomic` | Transient |

- **Atomic writes.** `write_atomic` writes `<name>.tmp` and renames it over the target, so a crash cannot leave half a file.
- **Defaults.** All tools on, all set to Ask, except System info which is Allow. `first_run_done` is false until you press Start. New fields use serde defaults so older files still load: `system_info`, `close_app` and `theme`. There is no migration code.
- **When it saves.** `App::save` runs after submit, after a plan, after any UI action, after an exec result, and after Settings changes. `prefs.json` is saved when you change a tool, the theme, or press Start. Screenshot scenes set `persist` to false.
- **Settings buttons.** "Clear history" removes conversations only. "Reset PC Pilot" cancels everything pending, deletes `prefs.json` and returns to first run (the theme is kept, the conversations stay). Neither deletes the model.

## Scheduling, the Pending strip and cancel

**Two mechanisms.**

- **Shutdown and restart** always use the built-in command: `shutdown /s` or `/r` with `/t <seconds>`. With no time, the delay is 30 seconds, so you get a countdown you can cancel. With a time, the seconds run to that moment, clamped to 1 and 86400. Kind is `Kind::Shutdown`.
- **Everything else with a time** (open, close, volume, sleep) registers a one-time Task Scheduler task named `pcpilot_<id>`. `schedule_task` writes a task XML file and runs `schtasks /create /tn <name> /xml <file> /f`. The code comment explains why XML: `/sc once` cannot name a date without a locale-specific `/sd`, so "tomorrow" never fired. The XML also lifts the "only on AC power" default, runs even if the start was just missed (`StartWhenAvailable`), has a 10 minute window, deletes the task after it expires, and limits the run to 5 minutes. It runs as the current user with no elevation. Kind is `Kind::Task`.
- The task action is `pcpilot.exe --do <id>` (plus `--data-dir` when `PCPILOT_DATA_DIR` is set). `do_pending` reloads prefs and state, deletes the task, removes the item from `state.json`, **checks the Settings again**, and runs the action. A tool switched off after scheduling therefore does nothing.

**One shutdown at a time.** A new shutdown or restart aborts the old one (`shutdown /a`) when it executes. `add_pending` also drops the old item and marks its card `Undone`.

**The Pending strip.** `App::pending_strip` draws one amber row above the input for each item in `state.pending`, with a Cancel pill. `Pending::label` reads "Pending: shut down in 25 seconds" when a shutdown is under a minute away, otherwise a phrase like "Pending: restart tomorrow at 4:00 am". Items are removed from the list one minute after their time, both on load and every frame.

**Ways to cancel.** The first four go through `cancel_one`, which runs `shutdown /a` for `Kind::Shutdown` or `schtasks /delete /tn pcpilot_<id> /f` for `Kind::Task`. Each marks the matching `Done` cards `Undone`.

| Trigger | Function | Scope |
|---|---|---|
| The pill on the strip | `cancel_pending` | one item |
| Saying "cancel" (the model or the guard returns `cancel`) | `cancel_all` | every pending item |
| Switching a tool or scheduling off in Settings | `cancel_disabled` | items that tool no longer allows |
| Reset PC Pilot | `cancel_all` | everything |
| A new shutdown or restart | `execute` runs `shutdown /a`, then `add_pending` | the old shutdown only |

## System info

All read-only and without admin rights, in `actions::system_info`: disk size with `GetDiskFreeSpaceExW`, memory with `GlobalMemoryStatusEx`, battery with `GetSystemPowerStatus`, start time from `GetTickCount64` (it also reads the Fast Startup registry value so it can say that Shut down does not reset the clock), and top memory users from the English performance counter `\Process(*)\Working Set`, grouped by program name. If the counters are unavailable it falls back to walking the processes and skipping those it cannot open. Sizes use 1024-based units labelled GB and MB, to match Explorer and Task Manager.

## Tray and single instance

Both live in [`src/tray.rs`](../src/tray.rs).

- **Tray icon.** Built with the `tray-icon` crate from `res/icon-32.png`, with the tooltip "PC Pilot" and a menu of "Open PC Pilot" and "Quit PC Pilot". A left click or double click raises the window. The menu opens on right click only. Screenshot scenes start no tray.
- **Close hides.** When the window's close is requested and the tray exists and you are not quitting, the app sends `CancelClose` and hides its own window with `ShowWindow(SW_HIDE)`. The code comment says it avoids egui's `Visible(false)` because winit keeps its own visible flag. If the tray could not be created, the close button really closes.
- **Quit.** The menu handler raises the window first, because the app only sees the close request while the window is drawing, then sends `Cmd::Quit`. `ui()` sees it, drops the tray (which removes the icon) and sends `Close`.
- **Single instance.** `another_is_running(dir)` creates a named mutex `Local\PCPilot-<hash of the lowercased data folder>`. If it already existed, it looks for a window titled "PC Pilot" that belongs to another process, shows and focuses it, and the new copy exits. Different data folders do not meet, which is what lets tests run beside a real copy. If the other window cannot be found, the new copy carries on. The check runs only for the real GUI, not for the CLI or screenshot scenes.

## Safety model

Layers, from the model outward. No single layer is trusted on its own.

| # | Layer | Where | What it stops |
|---|---|---|---|
| 1 | Grammar | `build_grammar`, `llm::complete_in` | Output that is not one of the known JSON shapes, or has characters outside each field's set |
| 2 | Typed whitelist | `Action` enum, serde | Any action name that is not a variant |
| 3 | Guard | `llm::guard` | Invented times, "open" turned into "kill", cancel and reboot misreads, destructive words |
| 4 | Settings check, first time | `Prefs::why_off` in `plan` | A tool you turned off, or scheduling when it is off |
| 5 | Resolution against the real PC | `find_app`, `find_running`, `url_host` | An app, program or URL that does not exist or is not allowed. The model never supplies a path |
| 6 | Confirm card | `plan`'s `ask`, `describe` | Surprise. The text comes from resolved values, not from model text |
| 7 | Settings check, second time | `execute` and `do_pending` | A tool switched off between planning and running, including tasks already scheduled |
| 8 | No shell | `run`, `close_app` | Injection. See below |
| 9 | Dry run | `dry_run()` | Any real effect, for development and the harness |

**What the model's text can reach.** For `none`, the model's `say` is shown after `sanitize_say` (control characters removed, capitalised, capped at 200 characters, ends with a full stop), and the grammar already limits it to 80 plain characters. For `open_url`, the URL is passed as one argument to `explorer.exe` after the `https://` and character checks. For `launch_app`, the model supplies only a search string. The command is built from the AppID that Windows reports, as `explorer.exe shell:AppsFolder\<AppID>`. For `close_app`, the model supplies a search string that is matched against the process list.

**Closing apps.**
- Stopping uses `OpenProcess` and `TerminateProcess` on process ids the app listed itself. There is no `taskkill` and no command line.
- `PROTECTED` lists the programs Windows needs (system, services, Explorer, the shell hosts, Defender and others) and `pcpilot` itself. They are refused by name on every path: a partial name such as "sys" never reaches "system", and a scheduled close runs the check again.
- A partial name picks a program only if exactly one unprotected program matches, with at least 3 characters for a prefix and 4 for a contains match. Several matches give a "Did you mean ..." reply.
- This process's own id is never in the list to stop.
- It always asks, whatever the Settings dropdown says, and the card warns that unsaved work is lost.

**No admin rights.** There is no elevation code, no `runas`, and `res/pcpilot.rc` holds only an icon and version info. Task Scheduler tasks are created for the current user. A program that runs as admin, or that belongs to another user, may refuse to stop. The app then says Windows did not allow it, or that some of the program's processes would not stop.

**Network.** The app's own code opens a connection only in `download.rs`: a free-space check, then a ranged and resumable request to a pinned Hugging Face commit, then a SHA-256 comparison before the file is renamed into place. See [tech-stack.md](tech-stack.md#the-model).

**Limits worth knowing.**
- With "Do it without asking" on, an action runs on the model's reading alone, apart from an inexact app match, which still asks, and closing apps, which always asks. System info defaults to no card because it only reads.
- `open_url` accepts any `https://` address that passes the character set. The card shows the host, and you confirm it.
- `TerminateProcess` is a hard stop. Unsaved work in that program is lost.
- Group policy can block shutdown or Task Scheduler on a managed PC. The app shows a plain sentence and never retries elevated.
- The exe is not code-signed (see the main README), so Windows may show a SmartScreen notice.
