# Tech stack

## TL;DR

- Rust (edition 2024) with **egui/eframe 0.38.0** for the window and **llama.cpp**, built from source into the exe through **llama-cpp-2 0.1.161**.
- The model is **Qwen2.5-1.5B-Instruct, Q4_K_M GGUF** (1,117,320,736 bytes), downloaded once from a pinned Hugging Face commit and checked against a SHA-256.
- Build needs the Visual Studio C++ Build Tools, **LLVM** (libclang) and **CMake**. The C runtime is linked statically and OpenMP is off, so there is no runtime DLL to ship.
- Windows only, 64-bit, CPU with **AVX2**, no GPU use. The README quotes about 2 GB of memory in use and about 1.2 GB of free disk for the model.
- Licence: Apache-2.0. Next: [Crates](#crates), [Build toolchain](#build-toolchain), [The model](#the-model), [Platform limits](#platform-limits), [Licences](#licences). Back to the [docs index](README.md).

## Overview

| Layer | Choice | Why, as far as the repo records it |
|---|---|---|
| Language | Rust, edition 2024 (Rust 1.85 or newer) | One native exe with no runtime to install |
| UI | egui through eframe | Drawn in code (`src/ui.rs`, `src/main.rs`), so there is no web view or UI runtime to ship |
| Inference | llama.cpp, compiled in via `llama-cpp-2` | An embedded engine rather than a separate server such as Ollama keeps it to one exe. [PLAN.md](../PLAN.md) lists "no Ollama" as a decision |
| Model | Qwen2.5-1.5B-Instruct, 4-bit | Small enough for a CPU, Apache-2.0. Details in [The model](#the-model) |
| Output control | GBNF grammar | A small model only has to choose among valid actions. See [system-design.md](system-design.md#the-action-whitelist-and-the-grammar) |
| Concurrency | `std::thread` and `std::sync::mpsc` | No async runtime. `tokio` and `reqwest` are not dependencies |
| HTTP | `ureq`, blocking | Used for the model and voice downloads (Range header for resume) and the optional Ask Claude call (`claude.rs`, one POST). The official `anthropic` crate was not used: it needs tokio and about 38 more crates |
| Windows APIs | the `windows` crate, plus `shutdown`, `schtasks` and `explorer.exe` | No admin rights needed |
| Persistence | JSON files with `serde_json` | No database. See [Persistence](system-design.md#persistence) |

**Build in one line:** install Rust, the VS C++ Build Tools, LLVM and CMake, set `LIBCLANG_PATH`, then run `cargo build --release`. The first build compiles llama.cpp and takes a few minutes and several GB of disk (from the README).

**Limits in one line:** Windows 10 or 11, x64 with AVX2, CPU only, one request does one thing, and timers reach at most 24 hours ahead.

The sections below are reference material.

---

## Crates

Versions are the requirements in `Cargo.toml`. `Cargo.lock` is committed and CI builds with `--locked`.

| Crate | Version | Used for |
|---|---|---|
| `eframe` | 0.38.0 | Window, event loop and egui renderer. Default features, which include the `wgpu` renderer (wgpu 30.0.2 in `Cargo.lock`) and `accesskit`, the accessibility layer that the GUI gates in the harness read through Windows UI Automation |
| `llama-cpp-2` | 0.1.161, `default-features = false`, `features = ["common"]` | Rust bindings to llama.cpp. Its `-sys` crate compiles llama.cpp with CMake and generates bindings with bindgen, which is why libclang is needed |
| `serde`, `serde_json` | 1.0.230, 1.0.157 | `Action`, `Prefs` and `State` on disk, the model's JSON, and the CLI's `--json` output |
| `jiff` | 1.1.1, `serde` | Local time, resolving "4am" to the next 04:00, and the times saved in `state.json` (the same ISO text chrono wrote). Replaced `chrono`, which RUSTSEC-2026-0543 lists as unmaintained |
| `dirs` | 7.0.0 | The local app-data folder for the data directory |
| `sha2` | 0.11.3 | SHA-256 of the downloaded model |
| `ureq` | 3.6.0 | Blocking HTTP for the model download. Default features: rustls and gzip |
| `tray-icon` | 0.28.0 | The tray icon and its menu |
| `image` | 0.25.10, `png` only | Decoding the window and tray icons (embedded with `include_bytes!`) and writing screenshots |
| `windows` | 0.101.0 | Win32 bindings, see below |
| `embed-resource` | 3 (build dependency) | Compiles `res/pcpilot.rc` into the exe |

Not in `Cargo.toml`: any async runtime, any error-handling crate, any HTTP client besides `ureq`, any logging crate (there is a small `log()` function in `actions.rs`). `Cargo.lock` also contains a second, older `windows` version that other crates pull in.

### The `windows` crate features

| Feature | Used for |
|---|---|
| `Win32_Media_Audio`, `Win32_Media_Audio_Endpoints`, `Win32_System_Com`, `Win32_System_Com_StructuredStorage`, `Win32_System_Variant` | Master volume through `IAudioEndpointVolume`. The last two are type dependencies of the COM audio calls |
| `Win32_System_Power` | `SetSuspendState` for sleep, `GetSystemPowerStatus` for battery |
| `Win32_System_Diagnostics_ToolHelp`, `Win32_System_ProcessStatus`, `Win32_System_Threading` | Listing processes, `TerminateProcess` for Close apps, per-process memory in the fallback, and `CreateMutexW` for single instance |
| `Win32_System_Performance` | The performance counter that lists memory per program |
| `Win32_System_SystemInformation` | Total and used memory, time since start |
| `Win32_System_Registry` | The Windows light or dark setting, and the Fast Startup flag |
| `Win32_Storage_FileSystem` | Disk size and free space, and attaching to a console for the CLI |
| `Win32_System_Console` | Attaching to the parent's console so `--run` can print |
| `Win32_Graphics_Dwm` | Title bar colour and dark mode (colours need Windows 11) |
| `Win32_Globalization` | The clock in your regional format |
| `Win32_UI_WindowsAndMessaging` | Finding, hiding and showing the window for the tray |
| `Win32_Foundation`, `Win32_Security` | Handles, window handles, and the security-attributes argument of `CreateMutexW` |

## Build toolchain

| Need | Why |
|---|---|
| Rust (rustup) | Edition 2024 needs Rust 1.85 or newer. `Cargo.toml` sets no `rust-version`, and CI uses the stable toolchain |
| Visual Studio C++ Build Tools | The MSVC compiler and linker, for Rust and for llama.cpp |
| LLVM (`LLVM.LLVM` in winget) | libclang, for bindgen. Set `LIBCLANG_PATH`, for example to the LLVM `bin` folder |
| CMake (`Kitware.CMake` in winget) | Builds llama.cpp |

```powershell
winget install LLVM.LLVM Kitware.CMake
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
cargo build --release          # target\release\pcpilot.exe
```

### `.cargo/config.toml`

- `[target.x86_64-pc-windows-msvc] rustflags = ["-C", "target-feature=+crt-static"]` links the C runtime into the exe, so no Visual C++ redistributable is needed.
- The `[env]` block makes llama.cpp's CMake build match. The comment in the file says its build script only follows `crt-static` through these, and that without `/MT` the link fails with unresolved `__imp_*` symbols:
  - `LLAMA_STATIC_CRT = "1"`, `CMAKE_MSVC_RUNTIME_LIBRARY = "MultiThreaded"`, `CMAKE_POLICY_DEFAULT_CMP0091 = "NEW"`.
  - `GGML_AVX`, `GGML_AVX2`, `GGML_FMA`, `GGML_F16C` and `GGML_BMI2` are all `ON`: the CPU backend is built at an AVX2 baseline, which is a Haswell-class CPU from 2013.
- After changing the `[env]` block, run `cargo clean -p llama-cpp-sys-2 --release` so llama.cpp is rebuilt (from the README).

### No runtime DLLs

`llama-cpp-2` is added with `default-features = false`, which drops its `openmp` feature. The comment in `Cargo.toml` gives the reason: no OpenMP runtime DLL to ship. With the static CRT, the exe is meant to run on a PC with nothing extra installed. The project has not been tried on a clean PC yet (README, Status).

### Release profile and build script

- `[profile.release]` sets `strip = true` and `lto = "thin"`.
- `main.rs` starts with `windows_subsystem = "windows"` (except in tests), so the exe has no console. `attach_console()` borrows the parent's console when a command line flag such as `--run` is used, so output still reaches PowerShell.
- `build.rs` calls `embed_resource::compile("res/pcpilot.rc", ...)`. The script embeds `res/icon.ico` and a version resource (product name, company, file version). The version numbers in `pcpilot.rc` are written by hand. At the time of writing they match `Cargo.toml` (0.1.1).
- `res/make_icon.py` draws the icon files (`icon.ico`, `icon-128.png` for the window, `icon-32.png` for the tray) with Pillow. Its header says the same shapes are drawn by `ui::mark`, so the two should be kept in step. Python is not needed to build.
- Fonts are not bundled. `ui::install_fonts` reads Segoe UI from the Windows fonts folder at startup and falls back to egui's built-in font if it is missing.

### CI

`ci.yml` builds with `cargo build --release --locked` on `windows-latest`, and installs LLVM with Chocolatey when `libclang.dll` is missing. See [testing.md](testing.md#ci-and-dependabot).

## The model

| | |
|---|---|
| Model | Qwen2.5-1.5B-Instruct, GGUF, quantised Q4_K_M |
| File | `qwen2.5-1.5b-instruct-q4_k_m.gguf`, saved as `model.gguf` in the data folder |
| Size | 1,117,320,736 bytes (`download::SIZE`) |
| SHA-256 | `6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e` |
| Source | The Hugging Face `Qwen/Qwen2.5-1.5B-Instruct-GGUF` repository, pinned to a commit hash in the URL, not to `main` |
| Licence | Apache-2.0 (README and PLAN.md) |

**Why this model.** The reasons recorded in [PLAN.md](../PLAN.md) are: one small 4-bit file that runs on a CPU, an Apache-2.0 licence, and a bigger sibling (3B) that is under a research licence and so is not used as the default. The design does not depend on the model being clever. The grammar limits it to valid actions, the guard fixes known mistakes, and the confirm card shows what it understood. The worst case is a wrong but valid action that you decline.

**How it is run** (`src/llm.rs`):
- The prompt is the ChatML format written by hand in `build_prompt`: a short system message, the example pairs, then your request. It does not include earlier chat messages, so every request is independent.
- The context is 3072 tokens. Threads are half the logical CPUs, at least one. Sampling is greedy (temperature 0) under the grammar, up to 96 new tokens.
- No GPU feature is enabled on the `llama-cpp-2` dependency, so inference runs on the CPU.
- The fixed start of the prompt (system message and examples) is evaluated once at startup and reused, so each request only decodes what comes after it.

**How it is fetched** (`src/download.rs`): a free-space check (the missing bytes plus 100 MB), a ranged request to resume from `model.gguf.part`, a restart from zero if the server ignores the range, then a SHA-256 over the whole file. A mismatch deletes the partial file. Only a verified file is renamed to `model.gguf`.

**To change the model** you would edit `URL`, `SHA256` and `SIZE` in `download.rs`, change `build_prompt` if the chat template differs, and re-run the evals in [testing.md](testing.md#the-model-eval). The example list and the eval sets were tuned against this model.

## Platform limits

| Limit | Detail |
|---|---|
| Windows only | The code uses `std::os::windows`, the `windows` crate and Windows commands. CI runs on `windows-latest` only. Windows 11 is tested. Windows 10 should work and is untested (README) |
| 64-bit x86 with AVX2 | Checked at startup with `is_x86_feature_detected!("avx2")`. Without it the app says the PC is too old. Only AVX2 is checked at runtime, although FMA, F16C and BMI2 are also enabled in the build |
| CPU only | No GPU path. "GPU acceleration" is listed as not in this version (README) |
| Memory | The README quotes about 2 GB in use while it runs, most of it the model. The weights are the 1.1 GB file and the context is 3072 tokens |
| Disk | About 1.2 GB free for the model (the user-facing message). The first source build needs several GB for llama.cpp |
| Network | One download of about 1 GB. Nothing else in the app's own code uses the network |
| One request, one action | "Open Spotify and then shut down" is not understood (README). Each request starts from the same fixed prompt |
| Timers | Up to 24 hours ahead, no recurring schedules, and the PC must be on |
| English | The prompt, the examples and the guard's word lists are written for English requests |
| Unsigned exe | Windows may show a SmartScreen notice (README) |
| Title bar colours | Need Windows 11. On other builds the call is best effort |

## Licences

| Part | Licence |
|---|---|
| PC Pilot | Apache-2.0 (`LICENSE`, and `license` in `Cargo.toml`) |
| llama.cpp | MIT. The licence file is in the source that `llama-cpp-sys-2` builds |
| `eframe`, `llama-cpp-2`, `llama-cpp-sys-2`, `tray-icon`, `ureq` | `MIT OR Apache-2.0`, from each crate's own `Cargo.toml` |
| Other crates | Not checked here. Run `cargo tree` or read each crate's metadata. The repo has no licence-checking tool, and `audit.yml` checks security advisories only |
| Qwen2.5-1.5B-Instruct | Apache-2.0 according to the README. The model is downloaded by the user's copy of the app and is not part of the repo or the exe |
| Segoe UI | Not shipped. It is read from the user's Windows install |
| egui's fallback fonts | Bundled by the egui crates under their own licences |
| Icon | Drawn by `res/make_icon.py`, part of this repo |
