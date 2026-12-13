//! The microphone: the default recording device through WASAPI (shared mode), as mono 16 kHz audio in short chunks. It is open
//! only while `capture` runs, and nothing is written anywhere: the chunks go to the recogniser and are dropped.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::time::Duration;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eCapture, eConsole,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};

pub const RATE: u32 = 16_000;

/// A little audio: mono, `RATE` samples a second, -1 to 1.
pub struct Chunk {
    pub samples: Vec<f32>,
}

/// How loud a chunk is, 0 to about 1 (the root of its mean square), for the level meter.
pub fn loudness(samples: &[f32]) -> f32 {
    if samples.is_empty() { 0.0 } else { (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt() }
}

/// Reads the microphone until `stop` is set, sending chunks of about 20 ms and keeping `level` (an f32's bits) up to date.
/// Returns what went wrong in words the user can act on.
pub fn capture(tx: Sender<Chunk>, stop: Arc<AtomicBool>, level: Arc<AtomicU32>) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let r = run(&tx, &stop, &level);
        CoUninitialize();
        r
    }
}

unsafe fn run(tx: &Sender<Chunk>, stop: &AtomicBool, level: &AtomicU32) -> Result<(), String> {
    let blocked = |e: windows::core::Error| {
        if e.code().0 as u32 == 0x8007_0005 {
            "Windows is not letting PC Pilot use the microphone. Turn it on in Windows Settings, under Privacy and security, then Microphone.".to_string()
        } else {
            format!("I could not open the microphone ({e}).")
        }
    };
    let en: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(blocked)?;
    let dev = unsafe { en.GetDefaultAudioEndpoint(eCapture, eConsole) }.map_err(|_| "I could not find a microphone on this PC.".to_string())?;
    let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None) }.map_err(blocked)?;
    // ask for mono 16 kHz floats and let Windows do the converting
    let want = WAVEFORMATEX { wFormatTag: 3, nChannels: 1, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 4, nBlockAlign: 4, wBitsPerSample: 32, cbSize: 0 };
    unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 1_000_000, 0, &want, None) }.map_err(blocked)?;
    let cap: IAudioCaptureClient = unsafe { client.GetService() }.map_err(blocked)?;
    unsafe { client.Start() }.map_err(blocked)?;
    let mut result = Ok(());
    'outer: while !stop.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
        loop {
            let n = match unsafe { cap.GetNextPacketSize() } {
                Ok(n) => n,
                Err(e) => {
                    result = Err(blocked(e));
                    break 'outer;
                }
            };
            if n == 0 {
                break;
            }
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
            if let Err(e) = unsafe { cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None) } {
                result = Err(blocked(e));
                break 'outer;
            }
            let samples = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() { vec![0.0; frames as usize] } else { unsafe { std::slice::from_raw_parts(data as *const f32, frames as usize) }.to_vec() };
            let _ = unsafe { cap.ReleaseBuffer(frames) };
            level.store(loudness(&samples).to_bits(), Relaxed);
            if tx.send(Chunk { samples }).is_err() {
                break 'outer; // nobody is listening any more
            }
        }
    }
    let _ = unsafe { client.Stop() };
    level.store(0, Relaxed);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_is_zero_for_silence_and_grows_with_volume() {
        assert_eq!(loudness(&[]), 0.0);
        assert_eq!(loudness(&[0.0; 160]), 0.0);
        assert!((loudness(&[0.5, -0.5, 0.5, -0.5]) - 0.5).abs() < 1e-6);
        assert!(loudness(&[0.8; 10]) > loudness(&[0.1; 10]));
    }
}
