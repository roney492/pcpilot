# Voice

Read this before touching anything voice related.

**STATUS (2026-12-13, night): steps 2 to 5 are built. The engine (`voice.rs`), the pack download from GitHub with pinned sha256 (`voicepack.rs`, release `voice-pack-1`), the microphone (`mic.rs`, WASAPI), a Voice section in Settings (download, a Talk to PC Pilot switch, Remove voice files), a Speak button in the chat and a listening bar with live text are in the app. A spoken request always asks, even for Do it without asking. Gates G21 to G23 cover it. Not built: the hold-to-talk hotkey, the floating orb, the human test on real microphones (step 6), and nothing of this is in a release yet.**

Tags: [repo] checked in this repo; [measured] measured on the dev PC; [review] from the independent risk review, partly unchecked; [open] not tested.

## What the owner wants

A floating orb with a live transcript. Local only. Low memory. Transcription quality comes before everything else.

## Built so far

- [repo] `src/speech.rs`: `normalize_spoken` turns what a recogniser writes into what the parser expects: "ten minutes" to "10 minutes", "four thirty p m" to "4:30 pm", "forty five" to "45", "sea drive" to "c drive". "at 4M" or "at four M" (an AM that lost its A) becomes "at 4", never "in 4 minutes". Number words only change next to a time or unit word, so "open one note" stays as it is.
- [repo] `plan_with(.., from_voice)` in `actions.rs`: a voice request always asks, even for a tool set to "Do it without asking". Read-only questions answer at once.
- [repo] CLI: `--parse` and `--run` accept `--voice`; the JSON gains `heard`. Gate G17 and unit tests cover it. This is the test seam for the spoken path.
- [repo] `src/voice.rs`: loads `moonshine.dll` and the pack's own `onnxruntime.dll` by full path with `libloading` (hand-written bindings from `moonshine-c-api.h`), loads the model with the file loader for a plain ASCII folder and from memory for any other name, `Engine::stream` / `Stream::add` / `text` / `finish`, and a small WAV reader (PCM 16-bit or float, mono or stereo, any rate). Nothing is written anywhere and no options are passed. CLI: `--transcribe <wav> [--json]` prints the text; `--hear <wav>` transcribes and then runs it as a spoken request (same path as `--run --voice`: every change asks). [measured] on this PC: Windows' own voices, 4 clips, word error rate 16% through the gate, load 0.4 to 0.5 s, 0.4 s to process a 3.6 s clip, 4 partial results; a pack folder and a model folder with accents in their names both load.

## Measured on the dev PC (Moonshine 0.1.6 DLLs via the Python wheel, 32 synthetic command clips per condition)

- [measured] Tiny (34M): loads in 0.3 s, +94 MB RAM (peak 186 MB). Small (123M): loads in 0.3 s, +177 MB (peak 380 MB). Both process audio at 0.04 to 0.09 times real time, and finishing a phrase takes about 6 ms after the last audio.
- [measured] Word error rate (numbers normalised), clean / 15 dB noise / 5 dB noise: Tiny 5.5 / 8.9 / 17.1 percent; Small 4.1 / 6.2 / 6.8 percent.
- [measured] Same action as the typed sentence, through the real PC Pilot parser: Small 31/32, 27/32, 26/32; Tiny 28/32, 25/32, 22/32. Almost every miss is an app or drive name ("Kilcrom" for "kill chrome", "Close fatifi") or a lost AM.
- [measured] Keyterm biasing (60 app names) did little: a small gain for Tiny, none for Small on clean audio, and Small got worse at 5 dB (6.8 to 11.6 percent). Do not rely on it. Do not add it without a real-voice test.
- Limit: the clips are Windows' own voices (David, Zira). They are repeatable and clean, so they say nothing about real microphones, accents, rooms, Bluetooth headsets or hesitations.

## Design decisions

- [review] Model: start with **Small streaming** (robust in noise, 177 MB). Tiny is the fallback for weak PCs.
- [review] The 27 MB Windows archive from the Moonshine release is static `/MD` libraries plus `onnxruntime.dll`. PC Pilot is `/MT`, so it cannot link them. A real `moonshine.dll` (9.7 MB) exists in the PyPI wheel `moonshine_voice-0.1.6-py3-none-win_amd64.whl`, or it can be built with `MOONSHINE_BUILD_SHARED`. Plan: load the DLL at run time (`libloading`, hand-written FFI from `moonshine-c-api.h`), from an optional "voice pack" that is downloaded once and checked against a pinned SHA-256. The exe stays one file.
- [review] The pack needs the pack's own `onnxruntime.dll` (1.23.x). The dev PC has an older one in `C:\Windows\System32`. Load the pack's copy by full path first, and check the loaded path in a test.
- [review] Both DLLs need the Microsoft Visual C++ runtime, which Windows does not ship. Put the three runtime DLLs in the pack, or show a clear message.
- [review] One worker thread owns every Moonshine call; the microphone feeds it over a channel. Transcript memory is only valid until the next call.
- [review] Windows paths are narrow strings in Moonshine's loader. Use `moonshine_load_transcriber_from_memory_files` so a folder with accents or other non-ASCII letters works.
- [review] A pause makes a new "line", so join all lines and finalise on key release. Keep a short pre-roll so the first word is not clipped; a clipped "cancel" must never turn into a shutdown.
- [review] Capture with the `windows` crate (WASAPI), which is already a dependency; `cpal` is not needed. Moonshine resamples.
- [review] Privacy: the microphone is open only while listening, with a visible state. Never set `save_input_wav_path` or `log_output_text`, and set `return_audio_data` false. The transcript text is saved in chat history; say so in Settings.
- [review] Wake word means an always-open microphone and has no API in the header. Treat it as a separate project, later or never.
- [review] The orb goes in the main window first. A transparent always-on-top window is not available on the dev PC (wgpu runs on Vulkan, no alpha swap chain); a native layered window drawn by hand with per-pixel alpha works on any driver, and the floating button (`pill.rs`, see ARCHITECTURE.md) is that window. The listening orb can grow out of the button. A hidden main window does not draw, so the button must raise it directly.

## Order of work

1. Done: number tidy-up, forced confirmation, `--voice`, G17.
2. Rust spike. [measured, scratch crate outside the repo, 2026-12-13] `libloading` loads `moonshine.dll` and `onnxruntime.dll` (Small model) from a pack folder and a model folder both named with accents. The text equals the Python text; a clip gives 2 to 5 partial results, then a final one; finishing takes 0 to 4 ms; the pack's own `onnxruntime.dll` is the module in use (the PC has an old one in System32); 200 streams on one transcriber hold at about 468 MB with no growth. One cost: `moonshine_load_transcriber_from_memory_files` keeps the model buffers resident (about 215 MB more than `moonshine_load_transcriber_from_files`, which showed +177 MB in Python), so use the file loader for ordinary paths and the memory loader only for non-ASCII ones. Done in the app (`src/voice.rs`, `--transcribe`, `--hear`, gate G21). Still to do: a clean-PC run (VC++ runtime).
3. Done: voice pack download with pinned hashes. The pack is 15 files, 238 MB, published as the pre-release `voice-pack-1` (the two libraries, the four Visual C++ runtime files they need, the English Small Streaming model, and a NOTICE with the MIT licences). `download::fetch` is the one downloader (the model uses it too); a file is only put in place after its size and sha256 match, a half-finished file resumes, and `voicepack::verify` re-checks every hash once per run before the engine loads (a folder chosen by `PCPILOT_VOICE_PACK` or `PCPILOT_VOICE_MODEL` is taken as it is). Gate G22.
4. Done: `mic.rs` (WASAPI shared mode, the default recording device, Windows converts to mono 16 kHz float, a level for the meter, an access-denied message that points at the Windows privacy setting), the Settings switch (off until the pack is downloaded, then on; the microphone itself is only on while listening), Remove voice files.
5. Done: the Speak button left of Send, the listening bar (a light that follows the voice, the newest words, Stop listening and Discard, Esc discards), a pause of 1.8 s ends the speech by itself, 60 s at most, and digital silence for 3.5 s says the microphone is off or blocked. Audio is collected while the model loads, so the first words are not lost. `PCPILOT_VOICE_WAV` plays a recording instead of the microphone (the test stand-in). Gate G23.
6. Synthetic-audio gates (word error rate, audio to action, no audio written, mic idle when not listening). Then a human test: 40 spoken requests on a laptop mic, a headset and Bluetooth, quiet and noisy, by the owner and two others, weighted to cancel, am/pm and app names.
7. Hold-to-talk hotkey (`RegisterHotKey` has no key-up; poll the key state), rebindable.
8. The floating orb window.

Open risks: real-voice accuracy, Defender behaviour with an unsigned exe plus a downloaded DLL plus a microphone, CPU use next to the LLM, and the offline promise in the README, which a voice pack download changes.
