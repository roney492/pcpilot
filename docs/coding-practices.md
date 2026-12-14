# Coding practices

## TL;DR

- **Errors are values with two audiences.** The user gets one plain sentence. The technical detail goes to `pcpilot.log` and stderr. Bad files are renamed and replaced by defaults, never fatal.
- **No shell, ever.** Programs start through `Command::new(exe).args(..)` with no console window. Model text never reaches a command line, except one checked `https://` address.
- **Develop in dry-run mode.** `PCPILOT_DRY_RUN=1` makes every effect print instead of happen. Pair it with `PCPILOT_DATA_DIR` so your own saved state is not touched.
- **No admin rights.** There is no elevation code anywhere.
- Tests sit next to the code, the model eval is `pcpilot --eval`, and a sealed harness decides "done". See [testing.md](testing.md). Details: [Error handling](#error-handling), [Starting programs](#starting-programs), [Dry-run mode](#dry-run-mode). Back to the [docs index](README.md).

## Overview

| Practice | In one line | Detail |
|---|---|---|
| Error handling | `Result` with plain-language text, `log()` for the rest, no `unwrap` on runtime paths | [Error handling](#error-handling) |
| No shell | `Command::new(exe).args(..)`, `CREATE_NO_WINDOW`, no `cmd /c` | [Starting programs](#starting-programs) |
| Dry run | One switch, checked where the effect happens | [Dry-run mode](#dry-run-mode) |
| No admin | No elevation, no manifest asking for it | [No admin rights](#no-admin-rights) |
| Files | Atomic writes, bad files renamed | [Files](#files) |
| Wording | One module shapes every visible string, and a test enforces the capitals | [User-visible text](#user-visible-text) |
| Threads | Channels, not shared locks | [Threads](#threads) |
| Tests | Unit tests inline, model evals ignored by default, harness outside the code | [testing.md](testing.md) |

Rule of thumb: if a change lets model output reach the PC without passing through the grammar, `guard`, `plan` and `execute`, it is a safety change. Read [the safety model](system-design.md#safety-model) first.

The sections below are reference material.

---

## Error handling

- **User-facing errors are built in one place.** `actions::ExecErr` has a stable `code` and a `text` for the user. `ExecErr::failed(detail)` logs the technical detail and returns a fixed friendly sentence ("Windows didn't allow that..."). `ExecErr::say(text)` is for sentences already written for the user. The codes are `tool_disabled` and `action_failed`, and the CLI turns them into exit codes 4 and 5 (`exit_for`).
- **Expected outcomes are data, not errors.** `plan()` returns a `Plan` enum. "I couldn't find an app called X", "Power actions are turned off in Settings." and "Zoom isn't running." are `Plan::Reply` or `Plan::Disabled` values, not `Err`.
- **Other layers use small types.** `llm.rs` returns `Result<_, String>` and the UI replaces any error with "Sorry, I didn't understand that." `download::Fail` is an enum (`LowSpace`, `Network`, `Disk`, `Mismatch`) with a `message()`. `run()` returns the child's output as the error string, which is then logged.
- **Technical detail goes to `actions::log`.** It writes to stderr and appends a timestamped line to `pcpilot.log` in the data folder. A panic hook in `main` logs panics there too, because the GUI exe has no console.
- **Runtime paths do not unwrap.** They fall back with `unwrap_or_default` or `unwrap_or_else`, or ignore a best-effort failure with `let _ =`. Outside tests the only `unwrap` calls are on constant dates in a screenshot scene, and one `expect` on the built-in eval fixtures.
- **Bad files never crash the app.** `Prefs::load` and `State::load` rename a file that does not parse to `.bad` and continue with defaults. `Prefs::load` does the same for a schema it does not know. A byte order mark is accepted, because Notepad and PowerShell can write one.
- **Poisoned mutexes are recovered** with `unwrap_or_else(|e| e.into_inner())`.
- **No error-handling crate.** There is no `anyhow` or `thiserror` in `Cargo.toml`.

## Starting programs

- Every external program goes through `actions::run(exe, args)`: `Command::new(exe).args(args).creation_flags(CREATE_NO_WINDOW).output()`. `exe` is a literal in the source: `shutdown`, `schtasks` or `explorer.exe`. The module comment says "a shell, a console window or model text on a command line" are all avoided.
- The one `powershell` call is `Get-StartApps`, with a fixed command text and `-NoProfile -NonInteractive`. It is read-only and no request text is in it. It is in `start_apps`.
- Stopping a program does not use `taskkill`. `close_app` calls `OpenProcess` and `TerminateProcess` on process ids that the app listed itself.
- Sleep calls `SetSuspendState`. The code comment says a `rundll32` command would hibernate when hibernation is on.
- `explorer.exe` reports exit code 1 even when it did what it was asked, so `run` ignores its exit code. A comment says so.
- Task Scheduler gets an XML file instead of command-line options. The text fields in it are XML-escaped, and the file is deleted after `schtasks /create`.
- In `src/`, `cmd.exe` appears only in a test, which copies it under a made-up name to have a harmless program to stop.

## Dry-run mode

`PCPILOT_DRY_RUN=1` (exactly `1`) is checked by `actions::dry_run()` at the point where the effect would happen, not at the caller. That way a new code path cannot forget it.

| Effect | In dry-run |
|---|---|
| `shutdown`, `schtasks`, `explorer.exe` through `run` | Logs `DRY RUN: <exe> <args>` and returns success |
| Sleep, volume change | Logs `DRY RUN: SetSuspendState(sleep)` or `DRY RUN: set volume N` |
| Close an app | Finds the program, logs `DRY RUN: stop <name> (N processes)`, stops nothing |
| Scheduling | Logs the task XML and writes no file |
| Cancel | Goes through `run`, so it only logs |
| Reads (installed apps, process list, disk, memory, battery) | Run for real. They change nothing |

- `--run "<text>" --yes --json` returns `"dry_run": true` and a `commands` array with the logged lines, so scripts can assert on them.
- The chat header shows "Dry run: nothing is really done".
- Dry-run can still save `state.json` (a scheduled item is recorded as pending) and the GUI saves `prefs.json`, so always set `PCPILOT_DATA_DIR` to a scratch folder as well. The harness does this.
- Two `#[ignore]` tests deliberately do real things, and each puts things back: `volume_roundtrip` and `real_schedule_and_cancel_shutdown` (schedule a shutdown an hour away, then abort it, with a drop guard that runs `shutdown /a` even if the test fails).

## No admin rights

- No `runas`, no `ShellExecute` verb, no elevation anywhere in `src/`. `res/pcpilot.rc` contains an icon and version info only.
- Everything works as the current user: `shutdown` for your own session, a Task Scheduler task for your own account, `TerminateProcess` on your own programs, and read-only Win32 calls. System info avoids admin by using the performance counters instead of per-process queries that need rights.
- The first-run screen says: "PC Pilot never asks for administrator rights. If Windows shows an admin prompt, it is not from PC Pilot."
- If Windows or group policy refuses, show the Windows result in a plain sentence. Do not retry with more rights.

## Files

- `actions::write_atomic` writes `<file>.tmp` and renames it. Use it for anything that must survive a crash.
- The model download uses `.part` plus a SHA-256 check, then a rename.
- JSON files use serde defaults for fields added later, so older files still load. There is no migration code.

## User-visible text

- **One module shapes strings.** `text.rs` owns sentence case, natural times ("Tomorrow at ..."), durations ("in 6 hours 20 minutes") and sizes. Sizes use 1024-based units labelled GB and MB so the numbers match Explorer and Task Manager.
- **Capitals and the name.** Every visible sentence starts with a capital, and the product is "PC Pilot", never lower-case `pcpilot`. The unit test `every_visible_string_starts_with_a_capital` and harness gates G10 and G13 enforce it.
- **Model text is treated as untrusted.** Only the `say` of a `none` action is shown, after `text::sanitize_say`. Cards are built from resolved values.
- **Display tidying is display only.** `display_user_text` fixes "pc" to "PC" in a bubble, but the stored text and the model input stay as typed.

## Threads

- The UI thread owns `Prefs` and `State`. Workers receive a clone or a message and answer through an `mpsc` channel, then call `ctx.request_repaint()`. There are no `Arc<Mutex<State>>` objects.
- Do not block the UI thread with slow work. The exception today is cancel, which waits for `shutdown /a` or `schtasks /delete`.
- No async runtime. See [Threads and messages](system-design.md#threads-and-messages).

## `unsafe` and Windows calls

- `unsafe` is used for Win32 calls and nothing else. Each block is small, inside the function that needs it, and checks the result. Examples are `volume`, `processes`, `close_app`, `counters_by_program`, the tray window search, and the title bar styling.
- Edition 2024 makes `std::env::set_var` unsafe. `main` calls it for `--data-dir` before any thread starts, with a comment saying so. Tests that set `PCPILOT_DRY_RUN` use the same unsafe call.

## Environment variables and flags

| Name | Effect |
|---|---|
| `PCPILOT_DATA_DIR`, `--data-dir <path>` | Use this folder instead of `%LOCALAPPDATA%\pcpilot`. Also keeps the tray's single-instance check separate, so tests can run beside a real copy |
| `PCPILOT_DRY_RUN=1` | Dry-run mode |
| `PCPILOT_MODEL=<path>` | Use a model kept elsewhere, for tests |
| `PCPILOT_FAKE_MODEL=1` | Use the keyword parser `llm::fake_parse` instead of the model. Only for screenshots and tests, never the real parser |
| `PCPILOT_SHOT_FRAMES`, `PCPILOT_FLOW_CANCEL` | Knobs for the scripted screenshot scenes |

## Comments and style

- Each file starts with a `//!` line saying what it owns. Doc comments say why, often naming the failure that caused a rule (for example why the task XML exists, or why the tray hides the window with `ShowWindow`). Keep that habit.
- A few deliberate shortcuts carry a `ponytail:` comment that names the limit. An example is the missing read timeout in `download.rs`.
- The repo has no rustfmt or clippy configuration, and CI runs neither. Match the surrounding code. Long lines are common.

## Checklist: adding a tool

Derived from how `close_app` is wired. Search the code for `close_app` or `CloseApp` to see each place.

1. `actions.rs`: an `Action` variant (and `Action::when` if it can be timed), a field in `Tools` with a default and a serde default for older prefs files, an arm in `Prefs::tool`, and a message in `Prefs::why_off`.
2. Grammar: a `G_*` constant and an `add(...)` line in `build_grammar`. Limit every field's characters and length.
3. `plan()`: resolve the model's text against the real PC (installed apps, running programs) and refuse what does not resolve. Add the arms in `describe`, `short` and `none_message`, and decide `ask`.
4. Execution: an arm in `run_now` (it is also what `--do` runs for scheduled actions). Honour `dry_run()`. Re-check anything dangerous here, since a scheduled run skips the planning step.
5. `llm.rs`: a sentence in `SYSTEM`, examples in `SHOTS`, an arm in `anchored` (and in `Action::when_mut` if it can be timed), and any `guard` rule that is needed. Add the keyword in `fake_parse`.
6. UI: a row in `ROWS` in `ui.rs` with an `Icon`, an arm in `pref_mut`, and the exception list in `tools_ui` if there is no confirm choice.
7. Tests: prompts in `EVAL` and `HELDOUT`, an entry in `DISABLED` and `prefs_without`, and a case in the `disabled_tool_is_explained_and_refused` test. The harness files are sealed, so ask the owner to re-seal if `harness/cases.json` should change.
8. Docs: the README's tool list and the Settings text.

## Before you open a pull request

CI runs `cargo build --release --locked`, `cargo test --release --locked`, a `--help` smoke test and the repo hygiene gate. Run the first two locally. Do not put local Windows paths, email addresses or token-like strings in any file, because the hygiene gate (G11) scans the whole repo for them. See [testing.md](testing.md#ci-and-dependabot).
