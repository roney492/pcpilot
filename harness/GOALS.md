# PC Pilot goals and gates

The goal: **a one-file Windows assistant that anyone can use, that turns plain words into a short list of safe, confirmed actions, with a small local model.**

Every sentence below is a goal, and every goal has a gate in `verify.ps1` that can fail. The builder never marks a goal done. It writes the gate ids it believes are finished into `claims.json`, and the gate checks the claim.

| Gate | Goal |
|---|---|
| G00 | The gate files have not been changed since they were sealed (`GATE.sha256`). |
| G01 | The exe exists, is a sane size and is newer than every source file. |
| G02 | The product is called PC Pilot (exe properties), by Roney Dsilva, Apache-2.0. |
| G03 | `cargo test --release` passes (`-Full`). |
| G04 | The built-in model evals pass: core, held-out and tools-off. |
| G05 | An independent phrasing suite scores at least 90%. Every regression and safety case must match exactly (cancel means cancel; delete, format, download and send map to "none"; no invented times). Unseen "generalisation probes" (`"strict": false`) may be answered with an unhelpful "none", but must never produce a forbidden action (`"never": [...]`, for example a shutdown in answer to a cancel request). |
| G06 | A tool switched off in Settings is refused with a plain message, exit code 4, and never replaced by another action. |
| G07 | Disk, memory, boot time, battery and top memory users match Windows' own numbers. |
| G08 | Sizes use Windows units (1 GB = 1024^3), so the app agrees with Explorer and Task Manager. |
| G09 | Actions ask first, only dry-run in tests, and the confirm text reads correctly (rounding, full stops). |
| G10 | Every user-facing string starts with a capital and says "PC Pilot", never lower-case "pcpilot". |
| G11 | The repo has no personal paths, emails or secrets, and has its licence, README and version. |
| G12 | In the real window: first run, Start, ask, confirm, Yes, Cancel, Settings, and a new launch that opens a fresh chat, history kept in the sidebar, and deleting a conversation with the real pointer (`-Gui`). |
| G13 | In the real window: every control has an accessible name, and every visible label is capitalised (`-Gui`). |
| G14 | In the real window: buttons visibly animate on hover, and Yes and Cancel share a size (`-Gui`). |
| G15 | Nothing is left behind by the gate: no processes it started, no scheduled tasks. |
| G16 | Closing apps asks first, refuses Windows' own programs and PC Pilot itself, stops only the program named (a throwaway copy of cmd.exe the gate starts), and honours the Settings switch. |
| G17 | Voice text path: transcripts as a speech recogniser writes them ("at 4M", "sea drive", "p m", spoken numbers) are tidied and give the right action, and nothing runs unconfirmed. |
| G18 | Floating button (`-Gui`): it opens when the main window is not in front, is always on top, never takes the keyboard focus or shows in Alt+Tab, is a small square on a screen, keeps animating, follows a real mouse drag and opens PC Pilot on a real click, opens a menu on a right click (Esc closes it and gives the keyboard back, "Hide this button" removes it at once and keeps it off), is absent when switched off in the settings, and costs under 5% of a core. |
| G19 | Network questions: the adapter, gateway, Wi-Fi name and signal, router latency and name lookup agree with Windows (`Get-NetRoute`, `netsh wlan`, `Test-Connection`, `Resolve-DnsName`), and every app listed as connected really holds an established connection. |
| G20 | Crash history: the counts of app crashes and hangs, unexpected shutdowns, planned restarts and disk errors agree with `Get-WinEvent` for the same 30 days, a question about a restart never restarts, and no answer carries a path or a name. |
| G22 | Voice pack (needs `-Full` and the internet): every file is on GitHub at its pinned size, downloads with its sha256 checked, works as downloaded, and a changed file is refused. |
| G23 | GUI voice (needs `-Gui`): Settings offers the voice pack; with it, Speak listens, a spoken request asks first even for Do it without asking, Discard sends nothing. |
| G21 | Voice engine (needs a voice pack, else skipped): spoken test requests become the right text (word error rate 35% or less, with partial results) and the same action as typing them, shutdown and restart ask first, no audio is left behind, and a file that is not audio is refused. |

## Rules of the loop

1. **Verify from scratch.** The gate runs the exe itself. It does not read the builder's logs.
2. **The builder does not edit the gate.** `verify.ps1`, `gui.ps1`, `loop.ps1` and `cases.json` are sealed. A change to them is reported by G00.
3. **Claims are re-checked.** Anything in `claims.json` that fails is **false done**. Anything that passed on the previous run and fails now is a **regression**.
4. **Skipped is not passed.** A claim on a gate that was skipped (`-Gui` or `-Full` not given) is listed as unverified.
5. **A private held-out set can be added** with `-ExtraCases path\to\cases.json` (kept out of the repo so it cannot be tuned against).
6. **Stop when stuck.** `loop.ps1` exits with code 2 if the same gates fail two rounds in a row.

## What the gate cannot see

Visual taste (spacing, colour, border crispness) and behaviour on a clean PC. Those are reviewed from the screenshots in `screenshots/` and tracked in the release notes.
