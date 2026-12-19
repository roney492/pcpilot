<div align="center">

<img src="assets/hero.svg" alt="PC Pilot: say it, it does it, right on your PC" width="100%">

### Tell your PC what to do, in plain words.
**A tiny AI that lives on your computer. No cloud, no account, no setup wizard.**

Ask it why your PC is slow, why your internet is slow or why an app crashed. Or tell it to open an app, change the volume or schedule a shutdown. It answers in plain words and colour, and asks before it changes anything.

Runs on **Windows** and **Ubuntu**, and works fully **offline**: [perfect for air-gapped systems](#perfect-for-air-gapped-systems).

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
  <img alt="Air-gapped ready" src="https://img.shields.io/badge/air--gapped-ready-34D399?style=flat-square&labelColor=0E1729">
  <img alt="Works offline" src="https://img.shields.io/badge/works-offline-34D399?style=flat-square&labelColor=0E1729">
  <a href="https://github.com/roney492/pcpilot/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/roney492/pcpilot?style=flat-square&color=FFB020&labelColor=0E1729"></a>
</p>

**[Download page](https://roney492.github.io/pcpilot/)** &nbsp;·&nbsp; **[Releases](https://github.com/roney492/pcpilot/releases)** &nbsp;·&nbsp; **[See it work](#see-it-work)** &nbsp;·&nbsp; **[How it works](#how-it-works)** &nbsp;·&nbsp; **[Air-gapped](#perfect-for-air-gapped-systems)** &nbsp;·&nbsp; **[Safety](#safe-by-design)** &nbsp;·&nbsp; **[Build it](#build-test-and-verify)**

<img src="assets/divider.svg" alt="" width="100%">

</div>

## See it work

<div align="center">
<img src="assets/demo.svg" alt="Animated demo: type 'shut down my PC at 4am', confirm, and it is scheduled" width="100%">
</div>

<br>

<div align="center">
<img src="assets/features.svg" alt="One file. Private and air-gapped ready. Small. Safe." width="100%">
</div>

<div align="center"><img src="assets/divider.svg" alt="" width="100%"></div>

## Why PC Pilot

| | **PC Pilot** | Cloud assistants and chatbots | Agents that run commands |
|---|---|---|---|
| Works with no internet (air-gapped) | **Yes**, once its model file is on the PC | No | Usually not |
| Your requests leave your PC | **Never by default.** An optional online helper shows you the exact text first | Always | Usually |
| Account, API key or subscription | **None** | Usually | Usually |
| Can run any command | **No.** A short fixed list of actions | Not applicable | Yes |
| Asks before it changes anything | **Always**, with the real time on the card | Not applicable | Sometimes |
| Sees your PC's real numbers | **Yes**: CPU, memory, disk, crash logs, network | No, it cannot see your PC | Only through a shell |
| Needs a GPU, a service or an installer | **No.** One 26 MB exe and a 1 GB model, on the CPU | A browser and an account | Varies |
| Open source | **Yes**, Apache 2.0 | Usually not | Varies |

<sub>The other two columns are kinds of tools, not named products, and each tool differs. The trade-off: PC Pilot's model is small (1.5B), English only, and does one thing per request. It is a PC assistant, not a chatbot.</sub>

## Perfect for air-gapped systems

PC Pilot has **no update check, no telemetry and no licence server**, and its AI runs on your CPU. After a one-time copy of its model file it needs the network for nothing.

**Set it up without internet**

1. On a connected PC, download from [Releases](https://github.com/roney492/pcpilot/releases) the Windows exe (or the Ubuntu `.deb`) and its `.sha256` file, and the model [`qwen2.5-1.5b-instruct-q4_k_m.gguf`](https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/91cad51170dc346986eccefdc2dd33a9da36ead9/qwen2.5-1.5b-instruct-q4_k_m.gguf) (1,117,320,736 bytes).
2. Check the hashes. The model's SHA-256 must be `6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e` (Windows: `certutil -hashfile <file> SHA256`, Ubuntu: `sha256sum <file>`). PC Pilot checks this itself only when it downloads the model, not when you place one, so do it here.
3. Carry the files over on removable media. Put the model, renamed to `model.gguf`, in `%LOCALAPPDATA%\pcpilot` (Ubuntu: `~/.local/share/pcpilot`), or point the `PCPILOT_MODEL` variable at it.
4. Start PC Pilot. It sees the model, skips the download, and you are ready.

**What touches the network, and only when you ask**

- **Download model** and **Download voice pack**: only if you click them. Skip both on an air-gapped PC.
- *"Why is my internet slow?"* (Windows): sends a few pings to your router and to 1.1.1.1 and looks up one name. On an isolated network it simply tells you there is no internet.
- **Ask Claude**: off by default. It needs the internet and your own key, and nothing is sent until you press **Send**.

Windows needs nothing installed: it is one exe. On Ubuntu the `.deb` needs a few standard desktop libraries; on a minimal system, install what `apt` lists from your own mirror first.

<div align="center"><img src="assets/divider.svg" alt="" width="100%"></div>

## Try saying

| You say | PC Pilot does |
|---|---|
| `shut down my PC at 4am`, `restart in 30 minutes`, `put the PC to sleep` | asks, then does it (a time within the next 24 hours) |
| `open Spotify`, `close Spotify`, `open youtube.com` | starts an installed app, stops one (asks first, never Windows' own programs), opens a page |
| `set volume to 40`, `cancel that` | sets the volume, cancels what is pending |
| `why is my PC slow?` | checks the CPU, memory, how hard the drive is working, free space, what starts with Windows, the power plan and the last restart, and shows a coloured card: a bar for each, the program behind it, and what to try first. It reads the kind of data Autoruns and Process Explorer show, and changes nothing (Windows) |
| `why is my internet slow?`, `why won't my wifi connect?` | says where the problem is: Wi-Fi signal, the router, your provider, or Wi-Fi being off (Windows) |
| `why did Chrome crash?`, `why did my PC restart by itself?` | reads the system's own crash records: when, how often, the stop code in plain words (on Ubuntu, from the journal and `/var/crash`) |
| `what's using so much memory?`, `what's the C drive usage?`, `when was this PC started?` | answers with bars and numbers |
| press **Speak** and talk (Windows, after the voice pack) | your words appear as you speak, then the usual confirm card; a spoken request always asks |

**Answers you can scan.** Troubleshooting answers come as a colour card: a verdict, then one row per measurement with a bar and a plain-words note. Colour is never the only signal: every row also says its level in words.

**Ask Claude (optional, off by default).** Under an answer, a button can ask Claude (Anthropic's online AI) to explain a check in more depth, or for a second opinion when PC Pilot could not do your request. You see the exact text first (what you typed, or the numbers from a check, never files, paths or your name), and nothing is sent until you press **Send**. It needs your own Anthropic key. If Claude suggests an action, PC Pilot checks it against its own rules and still asks you first.

## How it works

<div align="center">
<img src="assets/how-it-works.svg" alt="You type a request, a small local model picks one action from a fixed list, you confirm, Windows does it. Cancel and nothing happens." width="100%">
</div>

The model never runs anything itself. Its answer is forced into a strict format that can only name one action from a short list, and checks in code run before anything happens.

<table>
  <tr>
    <td width="50%"><img src="screenshots/dark_memory_980x680.png" alt="Asking what is using memory, answered with bars per program"></td>
    <td width="50%"><img src="screenshots/light_confirm_980x680.png" alt="A confirm card in the light theme"></td>
  </tr>
  <tr>
    <td align="center"><sub>Ask anything about your PC. Dark theme.</sub></td>
    <td align="center"><sub>Every action asks first. Light theme.</sub></td>
  </tr>
</table>

<sub>Screenshots use sample data.</sub>

## Safe by design

- **A short whitelist.** Power, open and close apps, open websites, volume, "do it later", and read-only questions about your PC. There is no way to ask it to delete, install or send anything.
- **You choose the tools.** On first run you tick what PC Pilot may use, and you can change it any time in Settings.
- **Asks first, always cancellable.** Every action shows a plain card with the real time, for example *"Shut down this PC? Tomorrow at 04:00 · in 6 hours 20 minutes"*. Shutdowns keep a countdown with Cancel, and anything scheduled shows in a Pending strip. *Close apps* refuses Windows' own programs and PC Pilot itself.
- **No admin rights, ever.** If Windows shows an admin prompt, or Ubuntu asks for your password, it isn't from PC Pilot.
- **It stays on your PC.** What you type or say is not sent anywhere. The internet is used to download the model (once), the optional voice pack (once, about 238 MB), for a network question (a few pings and one name lookup), and, only if you switch on Ask Claude and press Send, to send the text you were shown. The microphone is open only while the listening bar is on screen; nothing is recorded.

## Get started

**Windows** (11 tested, 10 should work; 64-bit, a CPU from 2013 or newer with AVX2, about 1.2 GB of disk and 2 GB of memory while running)

1. Download `pcpilot-<version>-windows-x64.exe` from [Releases](https://github.com/roney492/pcpilot/releases) and double-click it. If Windows shows "Windows protected your PC", choose **More info**, then **Run anyway**; each release lists the file's SHA-256.
2. Tick what it may do, click **Download model** (once, about 1.1 GB), then say what you want. (No internet? See [air-gapped setup](#perfect-for-air-gapped-systems).)
3. Optional: **Settings**, **Model & data**, **Download voice pack** (once, about 238 MB) adds a **Speak** button. English only.

**Ubuntu** (22.04 or later, same hardware): download the `.deb`, run `sudo apt install ./pcpilot-<version>-linux-amd64.deb`, open **PC Pilot** from the app grid, and download the model as above. Not on Ubuntu yet: closing apps, the "why is my PC slow" and internet questions, the floating button and voice. On Wayland it runs through XWayland.

PC Pilot lives in the system tray (closing the window hides it; **Quit PC Pilot** exits), can start hidden when you sign in (Settings), and on Windows adds a small floating button over other windows that steps aside in full-screen apps. Every launch starts a new chat; earlier chats stay in the sidebar. Release files are also on [GitHub Packages](https://github.com/roney492/pcpilot/pkgs/container/pcpilot).

## Build, test and verify

```powershell
winget install LLVM.LLVM Kitware.CMake
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
cargo build --release          # -> target\release\pcpilot.exe (Ubuntu: see docs/BUILD.md)
$env:PCPILOT_DRY_RUN = 1       # prints what it would do and never touches your PC
.\target\release\pcpilot.exe --run "shut down my pc at 4am" --yes
cargo test --release
```

"Done" is not something the build agent gets to say: [`harness/verify.ps1`](harness) re-runs every check against the built exe (model evals, a phrasing suite with safety prompts at 100%, answers matched to Windows' own numbers, a real-window check through UI Automation) with sealed gate files, and flags anything claimed but failing as **false done**. Every push is built and tested by [GitHub Actions](.github/workflows/ci.yml), a weekly audit checks the dependencies, and [`tools/research`](docs/RESEARCH.md) has an Opus-driven research script that hunts for sentences that break the guards. The developer docs are in [docs](docs/README.md), the build plan in [PLAN.md](PLAN.md).

## Status

Early preview, built and tested on Windows 11; Ubuntu support is newer. Known limits: one request does one thing ("open Spotify and then shut down" is not understood); the 1.5B model sometimes picks the wrong action or none on unusual wording (the **Cancel** button on the pending strip always works, and a confirm card always shows what it understood); English only; voice was tested with recorded speech, so expect rough edges with a real microphone. Not yet: screen reading, GPU acceleration, recurring schedules.

<div align="center"><img src="assets/divider.svg" alt="" width="100%"></div>

## Credits

Made by **Roney Dsilva**.

Built with [egui](https://github.com/emilk/egui), [llama.cpp](https://github.com/ggml-org/llama.cpp) and the [Qwen2.5-1.5B-Instruct](https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF) model (Apache-2.0). The optional voice pack uses [Moonshine](https://github.com/moonshine-ai/moonshine) and [ONNX Runtime](https://github.com/microsoft/onnxruntime), both MIT licensed.

## License

[Apache License 2.0](LICENSE) © 2026 Roney Dsilva
