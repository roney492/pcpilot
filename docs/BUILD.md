# Build and release

Read this when you build, change `.cargo/config.toml` or `Cargo.toml`, bump a version, make a release, or touch CI.

## Prerequisites (Windows 64-bit, MSVC target)

- Rust stable, 1.89 or newer (the Linux single-instance lock uses `File::try_lock`), target `x86_64-pc-windows-msvc`.
- Visual Studio C++ Build Tools. They also hold the only cmake on the dev PC.
- LLVM, for libclang (bindgen builds the llama.cpp bindings): `winget install LLVM.LLVM Kitware.CMake`.
- Python with Pillow, only for `res/make_icon.py`.

## Commands

```powershell
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
$env:PATH += ";C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin"
cargo build --release     # target\release\pcpilot.exe, about 24 MB
cargo test --release      # reuses the release build of llama.cpp
```

cmake is not on the default PATH of a fresh shell, so set both lines in every shell (`verify.ps1` G03 does the same itself). The first build compiles llama.cpp: a few minutes, `target\` about 2 GB, several GB free on the drive while it runs. The running exe: if the user has `target\release\pcpilot.exe` open, the link step fails. Do not kill it. Rename the file (Windows allows renaming a running exe), for example `Rename-Item target\release\pcpilot.exe pcpilot.in-use.exe`. Cargo also hard-links `target\release\deps\pcpilot-<hash>.exe`; renaming that is the next step if the link still fails. I did not test this here.

## Linux (Ubuntu)

```bash
sudo apt install libgtk-3-dev libxkbcommon-dev libclang-dev cmake
cargo build --release
cargo test --release
cargo install cargo-deb && cargo deb   # target/debian/pcpilot_<version>-1_amd64.deb
```

Build releases on Ubuntu 22.04: the package then needs glibc 2.35 or newer. What differs and what to check by hand is in [LINUX.md](LINUX.md).

## `.cargo/config.toml` and `Cargo.toml`

- `crt-static` for the MSVC target, so the exe needs no VC++ redistributable. llama.cpp's cmake only follows it through `LLAMA_STATIC_CRT`, `CMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded` and `CMAKE_POLICY_DEFAULT_CMP0091=NEW`; without them the link fails with unresolved `__imp_*` symbols.
- `GGML_AVX`, `AVX2`, `FMA`, `F16C`, `BMI2` are ON: an AVX2 baseline (2013 and later). `Engine::load` and the window check AVX2 at startup and say "too old" if it is missing.
- `llama-cpp-2` uses `default-features = false`, which drops OpenMP, so there is no runtime DLL. Do not turn it back on.
- **After any change to the `[env]` block run `cargo clean -p llama-cpp-sys-2 --release`**, or llama.cpp is not rebuilt with the new flags.
- Release profile: `strip = true`, `lto = "thin"`. `build.rs` embeds `res/pcpilot.rc` (icon, version info) with `embed-resource`. The file `.cargo/config.toml` starts with a byte order mark; cargo accepts it.

## The model

`qwen2.5-1.5b-instruct-q4_k_m.gguf` (Qwen2.5-1.5B-Instruct, Apache-2.0), 1,117,320,736 bytes, SHA-256 `6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e`. `download.rs` pins the Hugging Face URL to a commit (`91cad511...`), so the bytes never change under the hash. It resumes with a `Range` request into `model.gguf.part`, needs the remaining size plus 100 MB free, and checks the hash before the rename. Changing the model means changing `URL`, `SHA256` and `SIZE`, and re-running `--eval`. The prompt is hard-coded ChatML, so a model with another template needs `build_prompt` changed. The 3B model has a research-only licence: do not default to it.

## CI (`.github/workflows/`)

- `ci.yml`: on push to main and on pull requests. windows-latest: ensure LLVM, `cargo build --release --locked`, `cargo test --release --locked`, a smoke test (`--help` must mention `--parse`), and `harness\verify.ps1 -Only G11`. The exe is kept as an artifact for 14 days. A second job on ubuntu-22.04 builds, tests, smoke-tests in dry run and keeps the `.deb`. Model evals do not run in CI.
- `audit.yml`: RustSec audit of `Cargo.lock`, weekly (Monday) and whenever a `Cargo.toml`, `Cargo.lock` or `.cargo/audit.toml` changes. `.cargo/audit.toml` lists the accepted "unmaintained" notices (the Linux-only eframe sub-dependencies), each with its reason.
- `release.yml`: manual (`workflow_dispatch`, input `tag`). It builds and tests that tag on clean runners and attaches `pcpilot-<tag>-windows-x64.exe` and `pcpilot-<tag>-linux-amd64.deb`, each with a `.sha256` file, next to the existing assets. It never replaces one. It then pushes those files to GitHub Packages as `ghcr.io/<owner>/pcpilot:<tag>` and `:latest` with `oras` (GitHub has no registry for plain `.exe` or `.deb` files). A new package starts private: the owner makes it public once, in the package's settings.
- `dependabot.yml`: weekly on Monday for cargo (minor and patch in one pull request, prefix `deps`) and for actions (prefix `ci`). CI must be green before the owner merges.

## Versions and releases

- A bump touches `Cargo.toml` `version` and `res/pcpilot.rc` (`FILEVERSION`, `PRODUCTVERSION`, `FileVersion`, `ProductVersion`), then rebuild so `Cargo.lock` is current (CI uses `--locked`). No gate checks that the two agree. A code comment says close apps arrives in 0.2.0.
- A release is the owner's call. Pattern so far (v0.1.0, v0.1.1): the locally built exe passes `verify.ps1 -Full -Gui`; a GitHub pre-release tagged `vX.Y.Z` is created with assets `pcpilot.exe` and `pcpilot.exe.sha256`; the notes list the SHA-256 and what was tested. Every release is a pre-release, so the README links to `/releases`, not `/releases/latest`. Run `release.yml` afterwards for the CI-built copy.
- Do not create tags, releases or pushes unless the user asks.

## Icons

`python res\make_icon.py res` rewrites `icon.ico`, `icon-128.png` (window) and `icon-32.png` (tray). Then rebuild: G01 treats a newer `.ico` as a stale exe. See UI.md.
