//! Speech to text with Moonshine, loaded at run time. The library is not linked into the exe: it lives in an optional "voice pack"
//! folder (`moonshine.dll` and its own `onnxruntime.dll`) beside a folder with the model files, so the exe stays one file and PC Pilot
//! works the same without any of it. Every call into the library must come from one thread: whoever owns the `Engine` is that thread.
//!
//! Privacy: nothing here writes audio or text anywhere (no `save_input_wav_path`, no `log_output_text`, no options at all), and the
//! transcript memory is copied out at once because the library reuses it on the next call.
use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library};
use std::ffi::{CStr, CString, c_char};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The header version the bindings below were written against (`MOONSHINE_HEADER_VERSION`).
const HEADER_VERSION: i32 = 30000;
/// Model architecture numbers: Tiny streaming and Small streaming.
const ARCH_TINY: u32 = 2;
const ARCH_SMALL: u32 = 4;

/// Where the voice pack (the two DLLs) is: `PCPILOT_VOICE_PACK`, else `voice\pack` in the data folder.
pub fn pack_dir() -> PathBuf {
    std::env::var_os("PCPILOT_VOICE_PACK").map(PathBuf::from).unwrap_or_else(|| crate::actions::data_dir().join("voice").join("pack"))
}

/// Where the model files are: `PCPILOT_VOICE_MODEL`, else `voice\small-streaming-en` in the data folder.
pub fn model_dir() -> PathBuf {
    std::env::var_os("PCPILOT_VOICE_MODEL").map(PathBuf::from).unwrap_or_else(|| crate::actions::data_dir().join("voice").join("small-streaming-en"))
}

// ---- the library's own types (moonshine-c-api.h), only the parts read here ----

#[repr(C)]
struct Line {
    text: *const c_char,
    audio_data: *const f32,
    audio_data_count: usize,
    start_time: f32,
    duration: f32,
    id: u64,
    is_complete: i8,
    is_updated: i8,
    is_new: i8,
    has_text_changed: i8,
    have_speakers_changed: i8,
    speaker_spans: *const u8,
    speaker_span_count: u64,
    last_transcription_latency_ms: u32,
    words: *const u8,
    word_count: u64,
}

#[repr(C)]
struct Transcript {
    lines: *mut Line,
    line_count: u64,
}

type LoadFiles = unsafe extern "C" fn(*const c_char, u32, *const u8, u64, i32) -> i32;
type LoadMemory = unsafe extern "C" fn(*const *const c_char, *const *const u8, *const u64, u64, u32, *const u8, u64, i32) -> i32;
type CreateStream = unsafe extern "C" fn(i32, u32) -> i32;
type StreamOp = unsafe extern "C" fn(i32, i32) -> i32;
type AddAudio = unsafe extern "C" fn(i32, i32, *const f32, u64, i32, u32) -> i32;
type Transcribe = unsafe extern "C" fn(i32, i32, u32, *mut *mut Transcript) -> i32;
type FreeTranscriber = unsafe extern "C" fn(i32);
type ErrorText = unsafe extern "C" fn(i32) -> *const c_char;

/// A loaded recogniser. Dropping it frees the model.
pub struct Engine {
    _ort: Library,
    _lib: Library,
    h: i32,
    create: CreateStream,
    start: StreamOp,
    stop: StreamOp,
    free_stream: StreamOp,
    add: AddAudio,
    transcribe: Transcribe,
    free: FreeTranscriber,
    err: ErrorText,
    /// Model files handed over from memory (only for a folder name that is not plain ASCII); they stay until the model is freed.
    _kept: Vec<Vec<u8>>,
}

impl Engine {
    /// Loads the library from `pack` and the model from `model`.
    pub fn open(pack: &Path, model: &Path) -> Result<Engine, String> {
        for f in ["moonshine.dll", "onnxruntime.dll"] {
            if !pack.join(f).is_file() {
                return Err(format!("the voice pack is missing {f}"));
            }
        }
        if !model.join("streaming_config.json").is_file() {
            return Err("the voice model is missing".into());
        }
        crate::voicepack::verify()?; // a file that is not the one that was published is refused
        // the pack's own onnxruntime first, by full path: Windows would otherwise find an older one in System32
        let ort = unsafe { Library::load_with_flags(pack.join("onnxruntime.dll"), LOAD_WITH_ALTERED_SEARCH_PATH) }.map_err(|e| format!("onnxruntime.dll: {e}"))?;
        let lib = unsafe { Library::load_with_flags(pack.join("moonshine.dll"), LOAD_WITH_ALTERED_SEARCH_PATH) }.map_err(|e| format!("moonshine.dll: {e}"))?;
        macro_rules! sym {
            ($t:ty, $n:literal) => {
                *unsafe { lib.get::<$t>($n) }.map_err(|e| format!("moonshine.dll is not the library PC Pilot expects ({e})"))?
            };
        }
        let err: ErrorText = sym!(ErrorText, b"moonshine_error_to_string\0");
        let load_files: LoadFiles = sym!(LoadFiles, b"moonshine_load_transcriber_from_files\0");
        let load_memory: LoadMemory = sym!(LoadMemory, b"moonshine_load_transcriber_from_memory_files\0");
        let arch = if model.to_string_lossy().to_lowercase().contains("tiny") { ARCH_TINY } else { ARCH_SMALL };
        let mut kept = Vec::new();
        let h = match model.to_str().filter(|s| s.is_ascii()) {
            // the library takes narrow paths: a plain one goes straight in (this keeps memory lowest) ...
            Some(plain) => {
                let c = CString::new(plain).map_err(|_| "bad model path".to_string())?;
                unsafe { load_files(c.as_ptr(), arch, std::ptr::null(), 0, HEADER_VERSION) }
            }
            // ... a folder with accents or other letters is read here and handed over as memory
            None => {
                let names = ["adapter.ort", "cross_kv.ort", "decoder_kv.ort", "decoder_kv_with_attention.ort", "encoder.ort", "frontend.model.ort", "frontend.weights.ort", "streaming_config.json", "tokenizer.bin"];
                for n in names {
                    kept.push(std::fs::read(model.join(n)).map_err(|e| format!("{n}: {e}"))?);
                }
                let cnames: Vec<CString> = names.iter().map(|n| CString::new(*n).unwrap()).collect();
                let (pn, pm): (Vec<*const c_char>, Vec<*const u8>) = (cnames.iter().map(|c| c.as_ptr()).collect(), kept.iter().map(|b| b.as_ptr()).collect());
                let sz: Vec<u64> = kept.iter().map(|b| b.len() as u64).collect();
                unsafe { load_memory(pn.as_ptr(), pm.as_ptr(), sz.as_ptr(), names.len() as u64, arch, std::ptr::null(), 0, HEADER_VERSION) }
            }
        };
        let e = Engine {
            create: sym!(CreateStream, b"moonshine_create_stream\0"),
            start: sym!(StreamOp, b"moonshine_start_stream\0"),
            stop: sym!(StreamOp, b"moonshine_stop_stream\0"),
            free_stream: sym!(StreamOp, b"moonshine_free_stream\0"),
            add: sym!(AddAudio, b"moonshine_transcribe_add_audio_to_stream\0"),
            transcribe: sym!(Transcribe, b"moonshine_transcribe_stream\0"),
            free: sym!(FreeTranscriber, b"moonshine_free_transcriber\0"),
            err,
            h,
            _ort: ort,
            _lib: lib,
            _kept: kept,
        };
        if h < 0 {
            return Err(format!("the voice model would not load: {}", e.message(h)));
        }
        Ok(e)
    }

    fn message(&self, code: i32) -> String {
        let p = unsafe { (self.err)(code) };
        if p.is_null() { format!("error {code}") } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    }

    /// Starts listening. Audio goes in with `Stream::add`; one stream at a time is all PC Pilot needs.
    pub fn stream(&self) -> Result<Stream<'_>, String> {
        let id = unsafe { (self.create)(self.h, 0) };
        if id < 0 {
            return Err(self.message(id));
        }
        let s = Stream { e: self, id, last: String::new(), changes: 0 };
        let r = unsafe { (self.start)(self.h, id) };
        if r != 0 { Err(self.message(r)) } else { Ok(s) }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if self.h >= 0 {
            unsafe { (self.free)(self.h) };
        }
    }
}

/// One stretch of speech. Dropping it frees it.
pub struct Stream<'a> {
    e: &'a Engine,
    id: i32,
    last: String,
    /// How many times the text so far changed (the partial results a live display would have shown).
    pub changes: usize,
}

impl Stream<'_> {
    /// Feeds mono audio at any sample rate (the library resamples).
    pub fn add(&mut self, samples: &[f32], rate: u32) -> Result<(), String> {
        let r = unsafe { (self.e.add)(self.e.h, self.id, samples.as_ptr(), samples.len() as u64, rate as i32, 0) };
        if r != 0 { Err(self.e.message(r)) } else { Ok(()) }
    }

    /// Everything heard so far, as one line of text.
    pub fn text(&mut self) -> Result<String, String> {
        let mut out: *mut Transcript = std::ptr::null_mut();
        let r = unsafe { (self.e.transcribe)(self.e.h, self.id, 0, &mut out) };
        if r != 0 {
            return Err(self.e.message(r));
        }
        let t = join_lines(out);
        if t != self.last && !t.is_empty() {
            self.changes += 1;
            self.last = t.clone();
        }
        Ok(t)
    }

    /// Ends the speech and returns the final text. A pause inside it made several lines in the library; they are joined.
    pub fn finish(mut self) -> Result<String, String> {
        let r = unsafe { (self.e.stop)(self.e.h, self.id) };
        if r != 0 {
            return Err(self.e.message(r));
        }
        self.text()
    }
}

impl Drop for Stream<'_> {
    fn drop(&mut self) {
        unsafe { (self.e.free_stream)(self.e.h, self.id) };
    }
}

/// The transcript's lines as one string. The memory belongs to the library and is only good until its next call, so it is copied here.
fn join_lines(t: *mut Transcript) -> String {
    if t.is_null() {
        return String::new();
    }
    let t = unsafe { &*t };
    (0..t.line_count as usize)
        .filter_map(|k| {
            let l = unsafe { &*t.lines.add(k) };
            (!l.text.is_null()).then(|| unsafe { CStr::from_ptr(l.text) }.to_string_lossy().trim().to_string()).filter(|s| !s.is_empty())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---- a WAV file in, for the command line and the tests ----

/// Mono samples and the sample rate of a PCM 16-bit or 32-bit float WAV (stereo is averaged to mono).
pub fn read_wav(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let b = std::fs::read(path).map_err(|e| format!("could not read the audio file: {e}"))?;
    parse_wav(&b)
}

fn parse_wav(b: &[u8]) -> Result<(Vec<f32>, u32), String> {
    let bad = || "that is not a WAV file PC Pilot can read (use PCM 16-bit or float, mono or stereo)".to_string();
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(bad());
    }
    let (mut i, mut fmt) = (12usize, None);
    while i + 8 <= b.len() {
        let n = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = b.get(i + 8..(i + 8 + n).min(b.len())).ok_or_else(bad)?;
        match &b[i..i + 4] {
            b"fmt " if body.len() >= 16 => {
                fmt = Some((u16::from_le_bytes([body[0], body[1]]), u16::from_le_bytes([body[2], body[3]]) as usize, u32::from_le_bytes(body[4..8].try_into().unwrap()), u16::from_le_bytes([body[14], body[15]])));
            }
            b"data" => {
                let (tag, ch, rate, bits) = fmt.ok_or_else(bad)?;
                let ch = ch.clamp(1, 2);
                let all: Vec<f32> = match (tag, bits) {
                    (1, 16) => body.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(),
                    (3, 32) => body.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
                    _ => return Err(bad()),
                };
                let mono = if ch == 1 { all } else { all.chunks_exact(2).map(|p| (p[0] + p[1]) / 2.0).collect() };
                return if mono.is_empty() || rate == 0 { Err(bad()) } else { Ok((mono, rate)) };
            }
            _ => {}
        }
        i += 8 + n + (n & 1);
    }
    Err(bad())
}

/// What a recording said, and what it cost.
pub struct Heard {
    pub text: String,
    /// Times the text changed while the audio went in (the partial results).
    pub partials: usize,
    pub audio_s: f32,
    pub load_ms: u128,
    pub process_s: f32,
}

/// Transcribes a recording the way the microphone will feed it: a little silence in front (so a first word is not clipped),
/// tenth-of-a-second pieces, the text read every few pieces, then the speech ended.
pub fn transcribe_file(wav: &str) -> Result<Heard, String> {
    let (mut audio, rate) = read_wav(Path::new(wav))?;
    let t0 = Instant::now();
    let e = Engine::open(&pack_dir(), &model_dir())?;
    let load_ms = t0.elapsed().as_millis();
    let (lead, tail) = ((rate as f32 * 0.2) as usize, (rate as f32 * 0.6) as usize);
    audio.splice(0..0, std::iter::repeat_n(0.0, lead));
    audio.extend(std::iter::repeat_n(0.0, tail));
    let audio_s = audio.len() as f32 / rate as f32;
    let mut s = e.stream()?;
    let t1 = Instant::now();
    for (k, chunk) in audio.chunks((rate / 10).max(1) as usize).enumerate() {
        s.add(chunk, rate)?;
        if (k + 1) % 3 == 0 {
            s.text()?;
        }
    }
    let process_s = t1.elapsed().as_secs_f32();
    let partials = s.changes;
    let text = s.finish()?;
    Ok(Heard { text, partials, audio_s, load_ms, process_s })
}

// ---- listening: the microphone (or a recording standing in for it) to text, on one worker thread ----

/// What the listener tells the window.
pub enum Say {
    /// What has been heard so far, changing as more is said.
    Partial(String),
    /// The speech ended: everything that was said (empty when nothing was heard or it was discarded).
    Done(String),
    /// It could not listen, in words for the user.
    Failed(String),
}

/// Where the audio comes from. `File` plays a recording at normal speed, as a test stand-in for the microphone.
pub enum Source {
    Mic,
    File(PathBuf),
}

/// One stretch of listening. Dropping it (or `cancel`) ends it.
pub struct Listener {
    pub rx: std::sync::mpsc::Receiver<Say>,
    /// How loud it is now (an f32's bits), for the level meter.
    pub level: std::sync::Arc<std::sync::atomic::AtomicU32>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// Quiet this long after the last new word ends the speech by itself.
const PAUSE_ENDS: std::time::Duration = std::time::Duration::from_millis(1800);
/// Nothing but digital silence this long means the microphone is off or blocked.
const DEAD_AIR: std::time::Duration = std::time::Duration::from_millis(3500);
const LONGEST: std::time::Duration = std::time::Duration::from_secs(60);

impl Listener {
    /// Starts at once: audio is collected while the model loads, so the first words are not lost.
    pub fn start(src: Source, notify: impl Fn() + Send + 'static) -> Listener {
        use std::sync::atomic::AtomicBool;
        use std::sync::{Arc, mpsc::channel};
        let (tx, rx) = channel();
        let (stop, cancel, level) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), Arc::new(std::sync::atomic::AtomicU32::new(0)));
        let l = Listener { rx, level: level.clone(), stop: stop.clone(), cancel: cancel.clone() };
        std::thread::spawn(move || listen(src, tx, stop, cancel, level, notify));
        l
    }

    /// The user is done talking: the text so far is finished and sent as `Say::Done`.
    pub fn finish(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Throw it away: `Say::Done` arrives with no text.
    pub fn cancel(&self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        self.finish();
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn listen(src: Source, tx: std::sync::mpsc::Sender<Say>, stop: std::sync::Arc<std::sync::atomic::AtomicBool>, cancel: std::sync::Arc<std::sync::atomic::AtomicBool>, level: std::sync::Arc<std::sync::atomic::AtomicU32>, notify: impl Fn()) {
    use std::sync::atomic::Ordering::Relaxed;
    use std::sync::mpsc::{RecvTimeoutError, channel};
    let say = |s: Say| {
        let _ = tx.send(s);
        notify();
    };
    let (ctx, crx) = channel::<crate::mic::Chunk>();
    match src {
        Source::Mic => {
            let (tx2, stop2, level2) = (tx.clone(), stop.clone(), level.clone());
            std::thread::spawn(move || {
                if let Err(e) = crate::mic::capture(ctx, stop2.clone(), level2) {
                    let _ = tx2.send(Say::Failed(e));
                    stop2.store(true, Relaxed);
                }
            });
        }
        Source::File(path) => {
            let (stop2, level2) = (stop.clone(), level.clone());
            std::thread::spawn(move || {
                let Ok((audio, rate)) = read_wav(&path) else { return };
                let step = (rate / 10).max(1) as usize;
                let tail = vec![0.0f32; rate as usize * 3 / 2];
                for piece in audio.chunks(step).chain(tail.chunks(step)) {
                    if stop2.load(Relaxed) {
                        break;
                    }
                    level2.store(crate::mic::loudness(piece).to_bits(), Relaxed);
                    // the recogniser takes any rate, but the microphone path is 16 kHz: hand over the recording as it is
                    if rate != crate::mic::RATE {
                        // resample by picking samples: good enough for a test recording
                        let k = rate as f32 / crate::mic::RATE as f32;
                        let n = (piece.len() as f32 / k) as usize;
                        let r: Vec<f32> = (0..n).map(|i| piece[((i as f32 * k) as usize).min(piece.len() - 1)]).collect();
                        if ctx.send(crate::mic::Chunk { samples: r }).is_err() {
                            break;
                        }
                    } else if ctx.send(crate::mic::Chunk { samples: piece.to_vec() }).is_err() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            });
        }
    }
    let engine = match Engine::open(&pack_dir(), &model_dir()) {
        Ok(e) => e,
        Err(e) => {
            crate::actions::log(&format!("voice: {e}"));
            stop.store(true, Relaxed);
            say(Say::Failed("I could not start listening. Try removing and downloading the voice files again in Settings.".into()));
            return;
        }
    };
    let mut s = match engine.stream() {
        Ok(s) => s,
        Err(e) => {
            crate::actions::log(&format!("voice: {e}"));
            stop.store(true, Relaxed);
            say(Say::Failed("I could not start listening.".into()));
            return;
        }
    };
    let (begun, mut changed, mut pieces, mut peak, mut last) = (Instant::now(), Instant::now(), 0u32, 0.0f32, String::new());
    loop {
        if stop.load(Relaxed) {
            break;
        }
        match crx.recv_timeout(std::time::Duration::from_millis(30)) {
            Ok(c) => {
                peak = peak.max(crate::mic::loudness(&c.samples));
                if s.add(&c.samples, crate::mic::RATE).is_err() {
                    break;
                }
                pieces += 1;
                if pieces % 3 == 0 {
                    if let Ok(t) = s.text() {
                        if t != last {
                            last = t.clone();
                            changed = Instant::now();
                            say(Say::Partial(t));
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break, // the audio ended
        }
        if !last.is_empty() && changed.elapsed() > PAUSE_ENDS {
            break;
        }
        if peak == 0.0 && begun.elapsed() > DEAD_AIR {
            stop.store(true, Relaxed);
            say(Say::Failed("I can't hear anything. Check that your microphone is on, and that Windows allows PC Pilot to use it (Settings, Privacy and security, Microphone).".into()));
            return;
        }
        if begun.elapsed() > LONGEST {
            break;
        }
    }
    stop.store(true, Relaxed); // the microphone closes now
    let text = if cancel.load(Relaxed) { Ok(String::new()) } else { s.finish() };
    match text {
        Ok(t) => say(Say::Done(t)),
        Err(e) => {
            crate::actions::log(&format!("voice: {e}"));
            say(Say::Failed("I could not understand that recording.".into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(tag: u16, ch: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut v = b"RIFF".to_vec();
        v.extend((36 + data.len() as u32).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        v.extend(tag.to_le_bytes());
        v.extend(ch.to_le_bytes());
        v.extend(rate.to_le_bytes());
        v.extend((rate * ch as u32 * bits as u32 / 8).to_le_bytes());
        v.extend((ch * bits / 8).to_le_bytes());
        v.extend(bits.to_le_bytes());
        v.extend(b"data");
        v.extend((data.len() as u32).to_le_bytes());
        v.extend(data);
        v
    }

    #[test]
    fn reads_the_wav_files_a_recorder_makes() {
        let pcm: Vec<u8> = [0i16, 16384, -16384, 32767].iter().flat_map(|s| s.to_le_bytes()).collect();
        let (mono, rate) = parse_wav(&wav(1, 1, 16000, 16, &pcm)).unwrap();
        assert_eq!((mono.len(), rate), (4, 16000));
        assert!((mono[1] - 0.5).abs() < 1e-4 && (mono[2] + 0.5).abs() < 1e-4);
        // stereo is averaged to one channel
        let (m, r) = parse_wav(&wav(1, 2, 44100, 16, &pcm)).unwrap();
        assert_eq!((m.len(), r), (2, 44100));
        assert!((m[0] - 0.25).abs() < 1e-4);
        // 32-bit float
        let fl: Vec<u8> = [0.25f32, -0.5].iter().flat_map(|s| s.to_le_bytes()).collect();
        assert_eq!(parse_wav(&wav(3, 1, 48000, 32, &fl)).unwrap().0, vec![0.25, -0.5]);
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        assert!(parse_wav(b"not a wav at all").is_err());
        assert!(parse_wav(&wav(1, 1, 16000, 8, &[1, 2, 3])).is_err()); // 8-bit
        assert!(parse_wav(&wav(1, 1, 16000, 16, &[])).is_err()); // no audio
        assert!(parse_wav(&wav(1, 1, 16000, 16, &[1, 2, 3, 4])[..30]).is_err()); // cut off
    }

    #[test]
    fn a_missing_pack_says_so_and_loads_nothing() {
        let nowhere = std::env::temp_dir().join("pcpilot_no_such_voice_pack");
        let e = Engine::open(&nowhere, &nowhere).err().expect("must fail");
        assert!(e.contains("voice pack"), "{e}");
    }
}
