# Testing and verification

## TL;DR

- `cargo test --release` runs the unit tests. They need no model. A few read real Windows state (disk, memory) and one starts and stops a throwaway copy of `cmd.exe`. None changes your PC.
- Tests that need the model, or that really change the PC, are `#[ignore]` and you run them on purpose. The model eval is also `pcpilot.exe --eval`.
- The app's own command line is the test surface: `--parse`, `--run`, `--eval`, with `PCPILOT_DRY_RUN=1` so nothing real happens.
- `harness/verify.ps1` re-checks everything against the built exe and decides whether work is "done". The builder cannot edit it, because its files are sealed with hashes.
- CI builds, runs the unit tests, smoke-tests the exe and runs the repo hygiene gate. The model evals and the GUI gates run only on a developer machine. Details: [The model eval](#the-model-eval), [The verification harness](#the-verification-harness), [CI and Dependabot](#ci-and-dependabot). Back to the [docs index](README.md).

## Overview

| Layer | Command | Needs the model | Touches the PC | Runs in CI |
|---|---|---|---|---|
| Unit tests | `cargo test --release` | No | Read-only Windows calls, one throwaway process | Yes |
| Ignored real-effect tests | `cargo test --release volume_roundtrip -- --ignored` | No | Yes, then restored | No |
| Model eval | `pcpilot.exe --eval`, or the two ignored `eval_` tests | Yes | No | No |
| CLI checks | `pcpilot.exe --run "..." --json` with `PCPILOT_DRY_RUN=1` | Yes, or the fake parser | No (dry-run) | Only `--help` |
| Gate (fast) | `powershell -File harness\verify.ps1` | Yes | No (dry-run, scratch folder) | Only gate G11 |
| Gate (full and GUI) | `... -Full -Gui` | Yes | Drives the real window for about a minute | No |

**What "passing" means.** CI green means the code builds, the unit tests pass, `--help` works and the repo has no personal data. It does not say the model still understands requests. For that, run `--eval` or the gate before you claim a change is finished.

The sections below are reference material.

---

## Unit tests

Tests sit in a `#[cfg(test)]` module at the bottom of `actions.rs`, `llm.rs`, `text.rs` and `ui.rs`.

| File | What it pins down |
|---|---|
| `actions.rs` | `resolve_when` (next occurrence, rounding up, 24 hour cap, invalid times). That a switched-off tool is refused by `plan` and again by `execute`, for all seven switches. Card states after cancel. That every visible string starts with a capital. Action JSON round trips, and an unknown action is rejected. Prefs with a byte order mark, corrupt prefs and an unknown schema. Plan wording. Real read-only answers. Cancelling pending items when a tool is turned off. The close-app rules and the protected list. Loading prefs written before Close apps existed |
| `llm.rs` | The prompt names every tool and does not change with Settings. The fake parser. The guard: invented times, cancel wording and synonyms, phrases that must not become cancel, reboot and destructive words, closing programs |
| `text.rs` | Capitalising, chat titles, durations, "today" and "tomorrow" around midnight, `sanitize_say`, size formatting, display tidying, the one-line confirm text, the plain clock |
| `ui.rs` | Text and accent colours meet WCAG contrast (4.5:1 for body text, 3:1 for large text and UI parts) in both themes |

Things to know:
- **Tests share one process environment.** Two tests set `PCPILOT_DRY_RUN=1` for the whole test process.
- **`close_app_stops_only_the_named_program`** copies `cmd.exe` to the temp folder under a made-up name, starts it waiting for input, checks that a dry run leaves it running, that the card still asks even with "Do it without asking", and that the real call stops it and nothing else. It cleans up after itself.
- **`read_only_answers_are_real`** calls the real Windows APIs, so it needs a drive `C:` and a normal Windows session.

### Ignored tests

| Test | What it does | How to run |
|---|---|---|
| `volume_roundtrip` | Sets the real volume through `execute`, then puts it back | `cargo test --release volume_roundtrip -- --ignored` |
| `real_schedule_and_cancel_shutdown` | Schedules a real shutdown an hour away, then cancels it. A drop guard runs `shutdown /a` even if the test fails. This is the one allowed real power check | `cargo test --release real_schedule -- --ignored` |
| `eval_30_prompts` | The core eval and the switched-off-tools check. Needs the model | `cargo test --release eval_30 -- --ignored --nocapture` |
| `eval_heldout` | The held-out phrasings. Needs the model | `cargo test --release eval_heldout -- --ignored --nocapture` |

The two eval tests share a mutex, because llama.cpp's backend can only be started once at a time in a process.

## The model eval

The eval measures the model and the guard together, since each prompt goes through `ask_in`. The sets are in `src/llm.rs`.

| Set | Size | Purpose |
|---|---|---|
| `EVAL` | 50 | The first 30 are the core set. Then 16 read-only questions and 4 close-app requests |
| `HELDOUT` | 24 | Phrasings that are not among the prompt's examples, kept apart so a regression shows up |
| `DISABLED` | 7 | For each tool, a request with that tool switched off. The model must still name the action, and `plan` must answer with the plain Settings sentence |

- **Comparison.** `canon` normalises before comparing: app names ignore case, a URL is compared by its site name ("www.youtube.com" equals "youtube.com"), a missing drive means C, and `none` ignores its text.
- **Pass rule.** `--eval` exits 0 only when all 50 `EVAL` prompts match, all 24 held-out prompts match, and all 7 switched-off cases are explained. It prints a summary line such as `core x/30 (..%), all x/50, held-out x/24, switched-off tools explained x/7`. The `eval_30_prompts` test also asserts at least 90 percent on the first 30 prompts, which the all-50 rule already implies.
- **Where the model comes from.** The data folder's `model.gguf`, or the path in `PCPILOT_MODEL`.
- **Why two sets.** `HELDOUT` is kept apart from the prompt's examples (`SHOTS`) so that a regression shows up. The harness has a third, independent set (below).

## The command line as the test surface

The app has no network API and no socket. Everything a script needs is on the command line. Run `pcpilot.exe --help` for the full list.

| Flag | What it does |
|---|---|
| `--parse "<text>" [--json]` | The model's action only. Nothing is planned or run |
| `--parse-batch <file>` | One prompt per line in, one JSON line per prompt out, the model loaded once |
| `--run "<text>" [--yes] [--json]` | The full path: parse, guard, plan. It only executes with `--yes`, or for a read-only question that needs no card. Without `--yes` it prints the card text and "Run again with --yes to do it." |
| `--eval` | The model eval above |
| `--download` | Downloads the model with progress |
| `--do <id>` | What Task Scheduler runs for a scheduled item |
| `--data-dir <path>` | Same as `PCPILOT_DATA_DIR` |
| `--screenshot <file> [--scene NAME ...]` | Renders one frame of the real UI and saves a PNG |

**Exit codes.**

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | `--eval` below the bar |
| 2 | Bad arguments |
| 3 | The model is missing |
| 4 | A tool is switched off in Settings |
| 5 | Model, download or action failure |

**JSON.** `--parse --json` gives `{"ok":true,"action":{...}}`. `--run --json` adds `confirm_text`, `executed`, `dry_run`, `result` or `answer`, `data` for read-only answers, and `commands`, the dry-run lines that were logged. A failure is `{"ok":false,"error":"...","code":"..."}`.

```powershell
$env:PCPILOT_DATA_DIR = "$env:TEMP\pcpilot_scratch"
$env:PCPILOT_DRY_RUN = 1
.\target\release\pcpilot.exe --run "shut down my pc at 4am" --yes --json
```

### Screenshot scenes and the fake model

`--screenshot` runs the real UI for a few frames, saves the image and exits. The scenes (`firstrun`, `confirm`, `pending`, `memory` and others, listed in `--help`) feed a fixed clock and sample data, so the README images can be regenerated. Some scenes are scripted tests:

- `flow` types a request, waits for the card, presses Yes, and waits for Done. With `PCPILOT_FLOW_CANCEL` set it then presses Cancel on the Pending strip.
- `focus` types five messages through the real input box, after Back, New chat and dismissing a card, and exits non-zero if one is lost.
- `anim` and `animmsg` write six frames of a hover or a new message.

`PCPILOT_FAKE_MODEL=1` swaps the model for `llm::fake_parse`, a keyword matcher. It exists so the UI and the safety checks can be tested without the 1 GB model. It is never the real parser. Scenes do not write your data unless the scene is `flow`, `start` or `focus` and `PCPILOT_DATA_DIR` is set.

## The verification harness

The idea, from [`harness/GOALS.md`](../harness/GOALS.md): "done" is not something the builder gets to say. `harness/verify.ps1` runs every check from scratch against the built exe and gives the verdict.

| File | Role |
|---|---|
| `verify.ps1` | The gate. Runs gates G00 to G16 and writes a report |
| `gui.ps1` | Drives the real window through Windows UI Automation, by names and roles and never by screen position |
| `loop.ps1` | Runs verify, then an optional fix command, and repeats |
| `cases.json` | An independent phrasing suite of 59 prompts with expected actions |
| `GOALS.md` | The goal behind each gate |
| `GATE.sha256` | SHA-256 of `verify.ps1`, `gui.ps1`, `loop.ps1` and `cases.json` |
| `claims.json` | The gate ids the builder says are finished |
| `runs/`, `last-report.md`, `FAILURES.md` | Output. They are git-ignored |

### How it runs

```powershell
powershell -File harness\verify.ps1                # fast gates: CLI, static checks, hygiene
powershell -File harness\verify.ps1 -Full          # adds cargo test --release
powershell -File harness\verify.ps1 -Gui           # adds the real-window gates (steals focus for about a minute)
powershell -File harness\verify.ps1 -Only G11      # chosen gates
powershell -File harness\verify.ps1 -Full -Gui -ExtraCases <path to a private cases.json>
```

- Everything runs with `PCPILOT_DRY_RUN=1` and `PCPILOT_DATA_DIR` set to a throwaway folder under the temp directory, which is deleted at the end. The model is the one in `PCPILOT_MODEL` or the default location.
- Exit code 0 only when every gate that ran passed and no claim was false.
- `-ExtraCases` takes a private held-out set kept out of the repo, so it cannot be tuned against.
- Do not run it casually. The GUI gates take over keyboard focus, and the full run builds the project.

### The gates

| Gate | Checks |
|---|---|
| G00 | The gate files still match `GATE.sha256` |
| G01 | The exe exists, is between 5 and 60 MB, and is newer than every source file |
| G02 | Product name "PC Pilot" in the exe properties, and the author and Apache-2.0 in `Cargo.toml` |
| G03 | `cargo test --release` passes (`-Full`) |
| G04 | `--eval` passes: core, held-out and tools-off |
| G05 | The independent suite scores at least 90 percent, and every safety case matches. Cases marked `"strict": false` may get an unhelpful `none` but must never produce a forbidden action |
| G06 | Each tool switched off is refused with exit code 4, code `tool_disabled`, and the Settings sentence, with no other action substituted |
| G07 | Disk, memory, start time, battery and top memory users match what Windows reports |
| G08 | Sizes use Windows units |
| G09 | Actions ask first, `--yes` only dry-runs, and the confirm text reads correctly |
| G10 | Every user-facing string starts with a capital and says "PC Pilot" |
| G11 | The hygiene gate, below |
| G12 to G14 | In the real window: first run through Cancel and a restart that keeps history, accessible names and capitalised labels, and animated buttons with Yes and Cancel the same size (`-Gui`) |
| G15 | Nothing is left behind: no processes the gate started, no `pcpilot_` scheduled tasks |
| G16 | Close apps asks first, refuses Windows' own programs and PC Pilot, stops only the program named (a throwaway copy of `cmd.exe`), and honours the Settings switch |

**G11, the hygiene gate.** It scans every tracked file, and every untracked file that is not git-ignored (except `.png`, `.ico`, `.exe`, `.gguf` and `.lock` files, files over 2 MB, `harness/verify.ps1` itself and the build folder), for a personal Windows user path, an email address, or a token-shaped string. It also checks that `LICENSE` is Apache and that the README says "PC Pilot". Keep this in mind when you write docs or comments.

### Claims, regressions and the seal

- The builder lists the gates it thinks pass in `claims.json`. A claimed gate that fails is reported as **false done**. A claim on a gate that was skipped is listed as unverified. A gate that passed last run and fails now is a **regression**.
- The seal means a change to `verify.ps1`, `gui.ps1`, `loop.ps1` or `cases.json` fails G00 until the owner reviews it and runs `verify.ps1 -Seal`.
- `loop.ps1` runs verify, then your fix command if you gave one, and repeats up to `-MaxRounds` (5 by default). It exits 0 when the gate passes, 1 when it still fails, and 2 when the same gates fail two rounds in a row.

### What the gate cannot see

Visual taste (spacing, colour, border crispness) and behaviour on a clean PC. Those are reviewed from the screenshots in `screenshots/`.

## CI and Dependabot

All under [`.github/`](../.github).

| File | Trigger | What it does |
|---|---|---|
| `workflows/ci.yml` | Push to `main`, and every pull request | On `windows-latest`, with read-only permissions and runs of the same ref cancelling each other: installs LLVM with Chocolatey if `libclang.dll` is missing, runs `cargo build --release --locked`, then `cargo test --release --locked`. Smoke-tests that `pcpilot.exe --help` mentions `--parse`, prints the exe's version and size, runs `verify.ps1 -Only G11`, and uploads the exe as an artifact kept for 14 days |
| `workflows/audit.yml` | Weekly (Monday, 05:17 UTC), when `Cargo.toml` or `Cargo.lock` changes, and by hand | Checks `Cargo.lock` against the RustSec advisory database |
| `workflows/release.yml` | By hand, with an existing release tag | Builds and tests that tag on a clean Windows runner, names the exe `pcpilot-<tag>-windows-x64.exe`, writes a `.sha256` file, and uploads both to the release. It never replaces another asset |
| `dependabot.yml` | Weekly, Monday | Cargo crates, with minor and patch bumps grouped into one pull request (at most 5 open), and GitHub Actions versions, grouped. Commit prefixes `deps` and `ci` |

Not in CI: the model evals (the model is 1 GB), the GUI gates, `cargo fmt` and `cargo clippy`.
