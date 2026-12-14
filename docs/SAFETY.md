# Safety

Read this when you touch a guard, a confirm card, close apps, scheduling, the network, or anything that starts a process.

The model is a 1.5B network that sometimes picks the wrong action. The design assumes that. Damage is limited to "a wrong but valid action, shown on a card the user can refuse". Each invariant below says why it exists. Do not weaken one without the owner's say.

## Invariants

- **Whitelist and grammar.** The `Action` enum is the whole vocabulary. The GBNF grammar forces one JSON object of a known shape, with short character sets and length caps, and serde rejects anything else (a test feeds it `format_disk`). Why: so no text the model writes can name an unknown capability.
- **One door.** `execute()` is the only code that changes the PC (read-only lookups, such as the installed-apps list, run outside it). It refuses anything switched off, even if the planner did not. Why: defence in depth. `--do` (scheduled tasks) re-checks prefs too, so a tool turned off later neutralises tasks already scheduled.
- **A switched-off tool is explained, never replaced.** `plan` returns `Disabled` with a plain message ("Opening apps is turned off in Settings."); the CLI exits 4 with code `tool_disabled`. With scheduling off only the timed form is refused. Why: before 0.1.1, "open notepad" with Open apps off offered notepad.com. Turning a tool off also cancels its pending items.
- **Confirm cards.** Every action asks first unless the user chose "Do it without asking" for that tool. The text comes from resolved values (`describe`), never model prose; a `none` reply's `say` is cleaned by `sanitize_say`. Without asking, shutdown and restart still start with a 30 s countdown, and an app name that is not an exact match still gets a card.
- **close_app always asks**, whatever the setting, and its Settings row has no "without asking" choice. Why: it ends a program and loses unsaved work.
- **close_app targets.** A name must match one running program: exactly (aliases such as "google chrome" are mapped), or by a partial name that matches exactly one unprotected program (3+ characters at the start, 4+ anywhere). Several matches give a question, not a guess. The `PROTECTED` list (Windows' own processes, security services, `pcpilot`) is refused by name when planning and again when executing, so a schedule cannot bypass it. This process is never in the id list. Stopping is `TerminateProcess` on ids we listed ourselves.
- **No admin rights.** No elevation, no UAC, no `/rl highest`, no `sudo` or `pkexec`; tasks run as the user. On Linux, logind lets the signed-in user power off without a password, and PC Pilot never passes the flag that would let it prompt for one. Why: if the system asks for an admin password, it must not be from PC Pilot.
- **Local.** Three network uses, all owner-approved (the third, the voice pack, is under Voice below): the model download (Hugging Face, pinned to a commit, with a pinned size and SHA-256; a mismatch deletes the partial file), and the network questions in `netdiag.rs`, which only run when the user asks one: a few ICMP echo packets to the default gateway and to 1.1.1.1 (8.8.8.8 if that gets no answer), and one name lookup of www.microsoft.com through the system resolver. No payload leaves the PC, nothing the user typed is sent, no telemetry. The crash questions in `crashes.rs` use no network at all: they read the Windows Application and System event logs (read only, no administrator rights) and the answer carries only app names, codes and times, never a path, a user name or the computer name. Any other network call is the owner's decision, and the README must change with it.
- **Dry run.** `PCPILOT_DRY_RUN=1` (exactly "1") turns `run()`, sleep, volume and close into "DRY RUN: ..." log lines. The JSON reports `dry_run` and `commands`.
- **No shell.** Programs start with `Command::new(exe).args(..)`. Shutdown and schtasks get numbers and our own file path. Apps launch by the AppID from `Get-StartApps`, not by model text. The one model-derived argument is the https URL passed to `explorer.exe`: the grammar limits it to `https://` plus a short character set (80 characters at most), and `url_host` checks it again.
- **The same on Linux** (`linux.rs`). `busctl` (logind) and `systemctl` get fixed words and numbers; `pactl` gets a number; `gsettings` gets a fixed key; apps launch by the path of an installed `.desktop` file with `gio launch`, never by model text. The https URL goes to `gio open`, not `xdg-open`, which is a shell script. Timed jobs are systemd user units in `~/.config/systemd/user`: the only model-influenced text in them is the `Description`, which is stripped of control characters so it cannot add a line, and `ExecStart` is our own path, quoted.
- **Voice** (`voice.rs`, `mic.rs`, `voicepack.rs`, Windows only). Off until the user clicks Download voice pack in Settings and leaves Talk to PC Pilot on. The pack comes from this project's GitHub release `voice-pack-1`: every file is pinned by size and SHA-256 in the exe, and a mismatch deletes it. The microphone is opened only while the listening bar is on screen. No audio is saved or sent, and the speech engine is given no option that saves audio or text. What was said is only text after that: it goes through the same parser, guards and whitelist as typed text, so voice adds no action, and a spoken request always shows the confirm card, even for a tool set to Do it without asking. Why: a recogniser mishears (a clipped first word can turn "cancel" into something else), and the card is the person's chance to say no.
- **Crash history on Linux** (`linuxlog.rs`) starts `journalctl` with fixed words and numbers only (`-k`, `-p warning`, `--since "30 days ago"`, `-b -1`, `-n <number>`), never text from the model or the user, and reads `/var/crash/*.crash` (the first 20 KB of ten files). Read only, no `sudo`, no network. Only names, codes and numbers come out of what it reads: no path, user name or host name. A Linux log pasted into the chat is read by the same rules and is never sent to the model, run or kept.
- **Start at sign-in** is only ever switched by the user in Settings, never by the model: a `Run` value on Windows, a file in `~/.config/autostart` on Linux. A dry run writes neither.

## Guards in `llm.rs::guard` (all English word lists)

- **Invented times.** `at` or `in_minutes` is dropped unless the request has a time word (a digit, am/pm, noon, tonight, "at", "later", "in an hour" ...). Why: "open the browser to bbc.com" came back with `at 00:00`.
- **Written times.** A clock or delay spelled out in the request ("at 17:45", "in half an hour") replaces the model's reading of it (`when.rs`). A bare "at 9" keeps the model's am or pm. Two times, or wording it does not know, leave the model's answer. Why: "shut down at 17:45" came back as 19:45.
- **Out of reach.** More than 24 hours ahead, a day that is not the one the time falls on, or a repeat ("every day") becomes `none` with a hint. Why: "restart in 48 hours" was cut to tomorrow, and "shut down on friday" lost its day.
- **Anchored.** The request must hold a word for the action (`anchored`): a power word, the site's name, a volume word and the level, the topic of a system question. Otherwise `none`. Topic words allow one wrong letter. App names are left to `find_app`. Why: with no good answer the model picks the nearest tool: "brightness to 50" set the volume, "log off" asked to shut down, "what time is it" read out the crash history.
- **Cancel wording.** If the request starts with a cancel phrase (after filler like "please") and has no "and", "then" or "but", the answer becomes `cancel`, even if the model said `none`. Why: the model answered "abort the shutdown" with a shutdown. "Don't forget to restart at 9" stays a restart.
- **Reboot wording.** "reboot", "restart" or "start over" without shut, off or down turns a `shutdown` into `restart`.
- **Destructive words.** delete, format, wipe, erase, uninstall, install, download, remove, destroy, email, mail, send, write and compose turn any other action into `none`.
- **Close verbs.** A `close_app` answer needs a close word in the request (close, kill, quit, exit, end, stop, terminate, shut, turn, force), so "open chrome" can never become a kill.
- **"Stop my spotify" exemption.** `stop` + `my/the/that` normally means cancel. If the model named a program (not a pending noun like shutdown, timer or countdown), it stays a close.

## Changing a guard or an invariant

- A guard may only move an answer toward the safer, plainer reading of the user's own words. Never toward a bigger action.
- Every new guard or word needs a unit test in `llm.rs` and, if it is about safety, a `"safety": true` case in `harness/cases.json` (the owner seals that file).
- Do not widen the grammar, add a way to run model text, add network use or ask for admin rights without the owner's say. Update this file and the README in the same change.

## Known gaps (do not hide them)

- "turn off the countdown" is not read as cancel (the one miss in G05). The Cancel button on the pending strip always works.
- "stop the music" becomes `cancel` and cancels every pending item, scheduled tasks included.
- "restart steam" can restart the PC. The card says "Restart this PC?", so the user can refuse. `cases.json` has a probe, "restart chrome".
- One request does one thing. "Open Spotify and then shut down" is not two actions.
- close_app is a hard stop. The card says unsaved work is lost. The protected list is a short deny list by name, not an allow list.
- Times are within 24 hours, and the PC must be on.
- English only. The word lists are English, so a power or volume request in another language is refused. Before, "reinicia en diez minutos" (restart in ten minutes) lost its delay and offered a shutdown in 30 seconds.
- Not tested: a clean PC, Windows 10, non-English requests. The exe is unsigned.
