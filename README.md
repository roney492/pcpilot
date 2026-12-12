<div align="center">

<img src="assets/hero.svg" alt="pcpilot: say it, it does it, right on your PC" width="100%">

### Tell your PC what to do, in plain words.
**A tiny AI that lives on your computer. No cloud, no account, no setup wizard.**

<p>
  <a href="https://github.com/roney492/pcpilot/releases"><img alt="release" src="https://img.shields.io/github/v/release/roney492/pcpilot?include_prereleases&style=flat-square&color=7c5cff"></a>
  <img alt="platform" src="https://img.shields.io/badge/platform-Windows-0078D4?style=flat-square&logo=windows&logoColor=white">
  <img alt="built with Rust" src="https://img.shields.io/badge/built%20with-Rust-dea584?style=flat-square&logo=rust&logoColor=white">
  <img alt="offline" src="https://img.shields.io/badge/runs-100%25%20offline-34d399?style=flat-square">
  <img alt="telemetry none" src="https://img.shields.io/badge/telemetry-none-34d399?style=flat-square">
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache%202.0-22d3ee?style=flat-square"></a>
  <a href="https://github.com/roney492/pcpilot/stargazers"><img alt="stars" src="https://img.shields.io/github/stars/roney492/pcpilot?style=flat-square&color=fbbf24"></a>
</p>

**[Download](https://github.com/roney492/pcpilot/releases)** &nbsp;·&nbsp; **[How it works](#how-it-works)** &nbsp;·&nbsp; **[Safety](#safe-by-design)** &nbsp;·&nbsp; **[Build it](#build-from-source)**

</div>

---

## See it work

<div align="center">
<img src="assets/demo.svg" alt="Animated demo: type 'shut down my PC at 4am', confirm, and it is scheduled" width="100%">
</div>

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
    <td><img src="screenshots/dark_firstrun_980x680.png" alt="First run: choose which tools pcpilot may use"></td>
  </tr>
  <tr>
    <td align="center"><sub>A new chat, with ideas to try.</sub></td>
    <td align="center"><sub>First run: you choose what it may do.</sub></td>
  </tr>
</table>

<sub>Screenshots use sample data.</sub>

## Why

You shouldn't need a cloud assistant, a subscription or a scripting course to say *"turn this PC off at 4am"*.

| | |
|---|---|
| **One file** | Download `pcpilot.exe`, double-click, done. No installer wizard. |
| **Private** | The model runs on your PC. Nothing you type leaves it. No telemetry. |
| **Small** | The app is one ~23 MB file. The AI model (~1 GB) downloads once, on a button click, and runs on your CPU, so no special graphics card is needed. |
| **Safe** | It can only do a short list of things, and it asks before it does them. |

## Try saying

| You say | pcpilot does |
|---|---|
| `shut down my PC at 4am` | schedules a shutdown for 04:00 |
| `restart in 30 minutes` | schedules a restart |
| `put the PC to sleep` | sleeps it |
| `open Spotify` | starts an installed app |
| `open youtube.com` | opens the page in your browser |
| `set volume to 40` | sets the speaker volume |
| `cancel that` | cancels the pending action |
| `what's the C drive usage?` | tells you how full the drive is |
| `what's using so much memory?` | lists the programs using the most memory |
| `when was this PC started?` | tells you when it last booted |
| `what's my battery level?` | reads the battery |

## How it works

```mermaid
flowchart LR
  A["You type<br/>'shut down at 4am'"] --> B["Small local model<br/>(llama.cpp)"]
  B -->|"only a fixed list of actions"| C{"Confirm card"}
  C -->|Yes| D["Windows does it"]
  C -->|Cancel| E["Nothing happens"]
```

The model never gets to run anything itself. Its answer is forced into a strict format that can only name one action from a short list, and your own code-side checks run before anything happens.

## Safe by design

- **Short whitelist.** Power, open apps, open websites, volume, "do it later", and read-only system info. Nothing else exists. There is no way to ask it to delete, install or send anything.
- **You choose the tools.** On first run you tick what pcpilot may use. It remembers your choices. Change them any time in Settings.
- **Asks first.** Every action shows a plain confirm card with the real time, for example *"Shut down Mon 14 Dec at 04:00 (in 6h 20m)?"*.
- **Always cancellable.** Shutdowns keep a countdown with Cancel, and anything scheduled shows in a Pending strip.
- **No admin rights, ever.** If Windows shows an admin prompt, it isn't from pcpilot.
- **Offline.** The internet is used once, to download the model.

## Get started

You need Windows 10 or 11 (64-bit), a CPU from 2013 or newer (it needs AVX2), and about 1.2 GB of free disk space for the model. While it runs it uses about 2 GB of memory, most of it the AI model.

1. Download `pcpilot.exe` from the [Releases](https://github.com/roney492/pcpilot/releases) page.
2. Double-click it. On first run, tick the things you want it to do.
3. Click **Download model** (once, ~1 GB), then say what you want.

> Windows may show a "Windows protected your PC" notice because the exe isn't code-signed yet. Choose **More info**, then **Run anyway**.

## Build from source

You need [Rust](https://rustup.rs), the Visual Studio C++ Build Tools, plus LLVM and CMake (llama.cpp is compiled into the exe):

```powershell
winget install LLVM.LLVM Kitware.CMake
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
cargo build --release          # -> target\release\pcpilot.exe
```

The first build compiles llama.cpp and takes a few minutes and several GB of disk. If you change the `[env]` block in `.cargo/config.toml`, run `cargo clean -p llama-cpp-sys-2 --release` so llama.cpp is rebuilt.

## Try it from the command line

Dry-run mode prints what pcpilot *would* do and never touches your PC. Add `--json` for machine-readable output.

```powershell
$env:PCPILOT_DRY_RUN = 1
.\target\release\pcpilot.exe --run "shut down my pc at 4am" --yes
.\target\release\pcpilot.exe --run "what's the C drive usage?" --json
.\target\release\pcpilot.exe --parse "open spotify"      # just show the chosen action
.\target\release\pcpilot.exe --eval                      # score the model on a built-in prompt set
cargo test --release                                     # unit tests
```

`PCPILOT_DATA_DIR` points the app at a scratch folder instead of `%LOCALAPPDATA%\pcpilot`. Run `pcpilot.exe --help` for the rest. The full build plan is in [PLAN.md](PLAN.md).

## Status

Early preview, tested on Windows 11 only. The exe is not code-signed yet, and it has not been tried on a clean PC.

Known limits: one request does one thing ("open Spotify and then shut down" is not understood), the 1.5B model sometimes picks the wrong action on unusual wording, and a confirm card always shows what it understood so you can say no. If you switch a tool off in Settings, a request for it can come back as the nearest allowed action (with Open apps off, "open notepad" offers to open notepad.com instead), and nothing runs without your Yes. Not in this version: voice, screen reading, Linux, GPU acceleration, recurring schedules.

## Credits

Made by **Roney Dsilva**.

Built with [egui](https://github.com/emilk/egui), [llama.cpp](https://github.com/ggml-org/llama.cpp) and the [Qwen2.5-1.5B-Instruct](https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF) model (Apache-2.0).

## License

[Apache License 2.0](LICENSE) © 2026 Roney Dsilva
