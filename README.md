<div align="center">

<img src="assets/hero.svg" alt="PC Pilot: say it, it does it, right on your PC" width="100%">

### Tell your PC what to do, in plain words.
**A tiny AI that lives on your computer. No cloud, no account, no setup wizard.**

Ask it why your internet is slow, why an app crashed or why your PC restarted by itself, or tell it to open an app, change the volume or schedule a shutdown.

Runs on **Windows** and **Ubuntu**. On Windows you can also talk to it (an optional download). On Ubuntu, the internet questions and closing apps aren't there yet.

<p>
  <a href="https://github.com/roney492/pcpilot/releases"><img alt="latest release" src="https://img.shields.io/github/v/release/roney492/pcpilot?include_prereleases&style=for-the-badge&color=2DA8FF&labelColor=0E1729"></a>
  <a href="https://github.com/roney492/pcpilot/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/roney492/pcpilot/ci.yml?branch=main&style=for-the-badge&label=CI&labelColor=0E1729"></a>
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache%202.0-22E0D0?style=for-the-badge&labelColor=0E1729"></a>
</p>
<p>
  <img alt="Windows" src="https://img.shields.io/badge/Windows-10%20%7C%2011-2DA8FF?style=flat-square&logo=windows&logoColor=white&labelColor=0E1729">
  <img alt="Ubuntu" src="https://img.shields.io/badge/Ubuntu-22.04%2B-2DA8FF?style=flat-square&logo=ubuntu&logoColor=white&labelColor=0E1729">
  <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-FFB020?style=flat-square&logo=rust&logoColor=white&labelColor=0E1729">
  <img alt="Runs on your PC" src="https://img.shields.io/badge/AI-runs%20on%20your%20PC-34D399?style=flat-square&labelColor=0E1729">
  <img alt="No telemetry" src="https://img.shields.io/badge/telemetry-none-34D399?style=flat-square&labelColor=0E1729">
  <a href="https://github.com/roney492/pcpilot/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/roney492/pcpilot?style=flat-square&color=FFB020&labelColor=0E1729"></a>
</p>

**[Download page](https://roney492.github.io/pcpilot/)** &nbsp;·&nbsp; **[Releases](https://github.com/roney492/pcpilot/releases)** &nbsp;·&nbsp; **[See it work](#see-it-work)** &nbsp;·&nbsp; **[How it works](#how-it-works)** &nbsp;·&nbsp; **[Safety](#safe-by-design)** &nbsp;·&nbsp; **[Build it](#build-from-source)**

<img src="assets/divider.svg" alt="" width="100%">

</div>

## See it work

<div align="center">
<img src="assets/demo.svg" alt="Animated demo: type 'shut down my PC at 4am', confirm, and it is scheduled" width="100%">
</div>

<br>

<div align="center">
<img src="assets/features.svg" alt="One file. Private. Small. Safe." width="100%">
</div>

<div align="center"><img src="assets/divider.svg" alt="" width="100%"></div>

## Try saying

<div align="center">
<img src="assets/examples.svg" alt="Examples that cycle: shut down at 4am, open Spotify, set the volume, check the C drive, see what uses memory, cancel" width="100%">
</div>

| You say | PC Pilot does |
|---|---|
| `shut down my PC at 4am` | asks, then schedules a shutdown for 04:00 |
| `restart in 30 minutes` | asks, then schedules a restart |
| `put the PC to sleep` | sleeps it |
| `open Spotify` | starts an installed app |
| `close Spotify` | asks, then stops that program (unsaved work in it is lost) |
| `open youtube.com` | opens the page in your browser |
| `set volume to 40` | sets the speaker volume |
| `cancel that` | cancels the pending action |
| *Ask Claude* (optional) | off by default. Under an answer, a button lets you ask Claude (Anthropic's online AI) to explain a check in more depth, or for a second opinion when PC Pilot could not do your request. You see the exact text first (what you typed, or the numbers from a check, never files, paths or your name) and nothing is sent until you press **Send**. It needs your own Anthropic key (Settings, Model & data). If Claude suggests an action, PC Pilot checks it against its own rules and still asks you before doing anything |
| `what's the C drive usage?` | tells you how full the drive is |
| `what's using so much memory?` | lists the programs using the most memory |
| `when was this PC started?` | tells you when it last booted |
| `what's my battery level?` | reads the battery |
| `why is my PC slow?` | checks the CPU, memory, disk space and last restart, then says what is wrong in plain words: a coloured card with a bar for each, the program that is using the most, and what to try (Windows only for now) |
| `why is my internet slow?` | checks your connection and says where the slowness is: Wi-Fi signal, the router, or your provider |
| `why won't my wifi connect?` | tells you whether Wi-Fi is off, not joined, or joined without an address |
| `which apps are hogging my bandwidth?` | lists the apps with internet connections, busiest first (an estimate: Windows gives no exact per-app speed) |
| `why did Chrome crash?` | reads Windows' own crash records and says when it crashed, how often, in which file, and what that usually means |
| `why did my PC restart by itself?` | finds unexpected shutdowns and blue screens in the last 30 days, with the stop code in plain words, and whether the disk or hardware logged errors |
| `what crashed on my PC?` | lists the apps that crashed or froze recently, newest first |
| `why did Firefox crash?` on Ubuntu | reads the system journal and Ubuntu's crash reports (`/var/crash`) and says what happened and what to try |
| press **Speak** and say `restart in 30 minutes` (Windows, after you download the voice pack) | your words appear as you speak, then the usual confirm card; a spoken request always asks first |
| a Linux log pasted into the chat, or `where is the crash log on Ubuntu?` | explains a `dmesg`, `journalctl` or `/var/crash` paste (kernel panics, out-of-memory kills, crashes, disk and graphics errors), or says where to look; read on your PC, nothing is sent |

<div align="center"><img src="assets/divider.svg" alt="" width="100%"></div>

## How it works

<div align="center">
<img src="assets/how-it-works.svg" alt="You type a request, a small local model picks one action from a fixed list, you confirm, Windows does it. Cancel and nothing happens." width="100%">
</div>

The model never gets to run anything itself. Its answer is forced into a strict format that can only name one action from a short list, and your own code-side checks run before anything happens.

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="screenshots/dark_memory_980x680.png" alt="Asking what is using memory, answered with bars per program"></td>
    <td width="50%"><img src="screenshots/light_confirm_980x680.png" alt="A confirm card in the light theme"></td>
  </tr>
  <tr>
    <td align="center"><sub>Ask anything about your PC. Dark theme.</sub></td>
    <td align="center"><sub>Every action asks first. Light theme.</sub></td>
  </tr>
  <tr>
    <td><img src="screenshots/dark_empty_980x680.png" alt="The empty chat with suggestion chips"></td>
    <td><img src="screenshots/dark_firstrun_980x680.png" alt="First run: choose which tools PC Pilot may use"></td>
  </tr>
  <tr>
    <td align="center"><sub>A new chat, with ideas to try.</sub></td>
    <td align="center"><sub>First run: you choose what it may do.</sub></td>
  </tr>
</table>

<table>
  <tr>
    <td width="260"><img src="screenshots/buttons_states.png" alt="Yes and Cancel buttons: resting, hover, pressed, keyboard focus, and Cancel hover"></td>
    <td valign="middle"><b>Buttons that respond.</b><br><br>From top to bottom: resting, hover (a soft glow and a 1 px lift), pressed, keyboard focus (a 2 px ring), and Cancel on hover. Yes and Cancel are the same height with a crisp one-pixel border at every display scale.<br><br>There are two themes, <b>Night Flight</b> (dark) and <b>Daylight</b>, and PC Pilot follows your Windows setting.</td>
  </tr>
</table>

<sub>Screenshots use sample data.</sub>

## Safe by design

- **Short whitelist.** Power, open apps, close apps, open websites, volume, "do it later", and read-only system info (disk, memory, battery, start time, your internet and Wi-Fi, and the crash history from Windows' event log or Ubuntu's journal). Nothing else exists. There is no way to ask it to delete, install or send anything.
- **You choose the tools.** On first run you tick what PC Pilot may use. It remembers your choices. Change them any time in Settings.
- **Never closes Windows itself.** *Close apps* always asks first, and refuses Windows' own programs (Explorer, system services, security) and PC Pilot itself.
- **Asks first.** Every action shows a plain confirm card with the real time, for example *"Shut down this PC? Tomorrow at 04:00 · in 6 hours 20 minutes"*.
- **Always cancellable.** Shutdowns keep a countdown with Cancel, and anything scheduled shows in a Pending strip.
- **No admin rights, ever.** If Windows shows an admin prompt, or Ubuntu asks for your password, it isn't from PC Pilot.
- **Voice is optional and stays on your PC.** On Windows, **Speak** appears only after you download the voice pack and leave **Talk to PC Pilot** on. The microphone is open only while the listening bar is on screen; no audio is recorded or sent, and what you say becomes text in the chat like anything you type. A spoken request always shows the confirm card, even for a tool you set to *Do it without asking*.
- **Local.** The AI runs on your PC and what you type or say never leaves it. The internet is used once to download the model, once more if you choose voice (the speech files, about 238 MB, from this project's GitHub releases, each checked against a fixed SHA-256), and when you ask a question about your connection ("why is my internet slow?"): then PC Pilot sends a few small test pings to your router and to 1.1.1.1 and looks up one website name. Nothing else goes out, unless you switch on **Ask Claude** (below, off by default): then, and only after you press **Send** on a card that shows the exact text, that text goes to Anthropic's Claude.

## Get started

### Windows

You need Windows 11 (tested) or Windows 10 (should work, not tested yet), 64-bit, a CPU from 2013 or newer (it needs AVX2), and about 1.2 GB of free disk space for the model. While it runs it uses about 2 GB of memory, most of it the AI model.

1. Download `pcpilot.exe` from the [Releases](https://github.com/roney492/pcpilot/releases) page.
2. Double-click it. On first run, tick the things you want it to do.
3. Click **Download model** (once, ~1 GB), then say what you want.
4. Optional, to talk instead of type: open **Settings**, then **Model & data**, and click **Download voice pack** under Voice (once, about 238 MB). A **Speak** button then appears next to Send. Press it and talk; a pause ends what you said, **Discard** or Esc throws it away. English only.

### Ubuntu

You need Ubuntu 22.04 or later, 64-bit, a CPU with AVX2, and the same disk space and memory as above.

1. Download the `.deb` from the [Releases](https://github.com/roney492/pcpilot/releases) page.
2. Install it: `sudo apt install ./pcpilot-<version>-linux-amd64.deb`
3. Open **PC Pilot** from the app grid, then download the model as on Windows.

Not on Ubuntu yet: closing apps, the internet and Wi-Fi questions, the floating button and voice. Scheduled items run while you are signed in. On Wayland, PC Pilot runs through XWayland. The tray icon needs the AppIndicator extension, which Ubuntu has switched on by default.

The release files are also on [GitHub Packages](https://github.com/roney492/pcpilot/pkgs/container/pcpilot): `oras pull ghcr.io/roney492/pcpilot:latest`.

### Both

To have PC Pilot start when you sign in, turn on **Start PC Pilot when I sign in** in Settings. It starts hidden in the tray.

PC Pilot lives in the system tray too. Closing its window hides it there, and clicking the tray icon brings it back. On Windows 11 new tray icons start under the **^** arrow; drag the PC Pilot icon out to keep it visible. To exit completely, right-click the icon and choose **Quit PC Pilot**. Starting PC Pilot again while it is running just brings the open window forward.

On Windows, a small **floating button** (the PC Pilot mark on a round, softly glowing disc with a light that keeps circling it) sits over your other windows whenever PC Pilot itself is not in front (it steps aside in full-screen videos and games), much like the Copilot button in Office. Click it to open PC Pilot, drag it where you like (it stays where you leave it), or right-click it for a small menu (**Open PC Pilot**, **Hide this button**, **Quit PC Pilot**). Turn it off with the **Floating button** switch in Settings, the tray menu or that menu. It never takes the keyboard focus from the app you are typing in.

Every launch starts a **new chat**; earlier chats stay in the sidebar, and the bin that appears on a row deletes one. Answers are written out as they arrive, and soft light drifts slowly behind the chat and the sidebar. All of the motion pauses when the window is not in front, and stops completely if you turn off animations in Windows (Settings, Accessibility, Visual effects).

> Windows may show a "Windows protected your PC" notice the first time you run it. Choose **More info**, then **Run anyway**. Each release lists the file's SHA-256 so you can check it.

## Build from source

You need [Rust](https://rustup.rs), the Visual Studio C++ Build Tools, plus LLVM and CMake (llama.cpp is compiled into the exe):

```powershell
winget install LLVM.LLVM Kitware.CMake
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
cargo build --release          # -> target\release\pcpilot.exe
```

The first build compiles llama.cpp and takes a few minutes and several GB of disk. If you change the `[env]` block in `.cargo/config.toml`, run `cargo clean -p llama-cpp-sys-2 --release` so llama.cpp is rebuilt.

On Ubuntu:

```bash
sudo apt install libgtk-3-dev libxkbcommon-dev libclang-dev cmake
cargo build --release          # -> target/release/pcpilot
cargo install cargo-deb && cargo deb     # -> target/debian/*.deb
```

## Try it from the command line

Dry-run mode prints what PC Pilot *would* do and never touches your PC. Add `--json` for machine-readable output.

```powershell
$env:PCPILOT_DRY_RUN = 1
.\target\release\pcpilot.exe --run "shut down my pc at 4am" --yes
.\target\release\pcpilot.exe --run "what's the C drive usage?" --json
.\target\release\pcpilot.exe --parse "open spotify"      # just show the chosen action
.\target\release\pcpilot.exe --eval                      # score the model on a built-in prompt set
cargo test --release                                     # unit tests
```

`PCPILOT_DATA_DIR` points the app at a scratch folder instead of `%LOCALAPPDATA%\pcpilot`. Run `pcpilot.exe --help` for the rest. The full build plan is in [PLAN.md](PLAN.md).

## Built with a verification gate

"Done" is not something the build agent gets to say. [`harness/verify.ps1`](harness) re-runs every check from scratch against the built exe and decides:

- **Goals as gates:** the exe is fresh, the model's own evals and an independent phrasing suite pass (with safety prompts at 100%), answers match Windows' own numbers, tools switched off are refused, strings are capitalised and say "PC Pilot", the repo has no personal data.
- **A real-window check:** with `-Gui` it drives the actual app through Windows UI Automation: first run, ask, confirm, Yes, Cancel, restart with history kept, and button hover animation.
- **Claims are re-checked:** `harness/claims.json` lists what the builder says is finished. Anything claimed but failing is reported as **false done**, and anything that passed before and fails now as a **regression**.
- **The gate can't be edited by the builder:** its files are sealed with hashes, and `harness/loop.ps1` keeps looping fix, verify, fix until everything passes or progress stalls.

```powershell
powershell -File harness\verify.ps1 -Full -Gui
```

Every push and pull request is also built and tested by [GitHub Actions](.github/workflows/ci.yml), and Dependabot keeps the Rust crates and the workflows up to date.

## Status

Early preview, built and tested on Windows 11. Ubuntu support is new.

Known limits: one request does one thing ("open Spotify and then shut down" is not understood), the 1.5B model sometimes picks the wrong action or none on unusual wording (for example "turn off the countdown" is not understood as cancel; the **Cancel** button on the pending strip always works), it understands English only, and a confirm card always shows what it understood so you can say no. If you switch a tool off in Settings, PC Pilot says so instead of guessing. Voice (Windows) is new in this version and English only; it was tested with recorded speech, so expect some rough edges with a real microphone. Not in this version: screen reading, GPU acceleration, recurring schedules.

<div align="center"><img src="assets/divider.svg" alt="" width="100%"></div>

## Credits

Made by **Roney Dsilva**.

Built with [egui](https://github.com/emilk/egui), [llama.cpp](https://github.com/ggml-org/llama.cpp) and the [Qwen2.5-1.5B-Instruct](https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF) model (Apache-2.0). The optional voice pack uses [Moonshine](https://github.com/moonshine-ai/moonshine) and [ONNX Runtime](https://github.com/microsoft/onnxruntime), both MIT licensed.

## License

[Apache License 2.0](LICENSE) © 2026 Roney Dsilva
