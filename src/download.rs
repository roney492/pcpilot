//! One-time model download: ranged, resumable, checked against a pinned sha256.
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

// Pinned to a commit, not `main`, so the bytes never change under the hash.
pub const URL: &str = "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/91cad51170dc346986eccefdc2dd33a9da36ead9/qwen2.5-1.5b-instruct-q4_k_m.gguf";
pub const SHA256: &str = "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e";
pub const SIZE: u64 = 1_117_320_736;

#[derive(Debug, PartialEq)]
pub enum Fail {
    LowSpace,
    Network,
    Disk,
    Mismatch,
}

impl Fail {
    pub fn message(&self) -> &'static str {
        match self {
            Fail::LowSpace => "There isn't enough free space for the model. It needs about 1.2 GB.",
            _ => "The download didn't finish. Check your internet connection and try again.",
        }
    }
}

#[cfg(target_os = "linux")]
pub fn free_space(dir: &Path) -> Option<u64> {
    crate::linux::disk_space(dir).map(|d| d.0)
}

#[cfg(windows)]
pub fn free_space(dir: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;
    let mut free = 0u64;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir.as_os_str()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// `progress(done, total, verifying)` is called about five times a second.
pub fn download(dest: &Path, mut progress: impl FnMut(u64, u64, bool)) -> Result<(), Fail> {
    let dir = dest.parent().ok_or(Fail::Disk)?;
    fs::create_dir_all(dir).map_err(|_| Fail::Disk)?;
    let part = dest.with_extension("gguf.part");
    let mut have = part.metadata().map_or(0, |m| m.len());
    if have > SIZE {
        let _ = fs::remove_file(&part);
        have = 0;
    }
    if free_space(dir).is_some_and(|f| f < SIZE - have + 100_000_000) {
        return Err(Fail::LowSpace);
    }
    if have < SIZE {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        // ponytail: no per-read timeout; a stalled link waits until the user closes the app and resumes later.
        let mut req = agent.get(URL);
        if have > 0 {
            req = req.header("Range", format!("bytes={have}-"));
        }
        let resp = req.call().map_err(|e| net(&e))?;
        let status = resp.status().as_u16();
        let mut file = match status {
            206 => OpenOptions::new().append(true).open(&part).map_err(|_| Fail::Disk)?,
            200 => {
                have = 0; // the server ignored Range: start again from zero
                File::create(&part).map_err(|_| Fail::Disk)?
            }
            _ => {
                crate::actions::log(&format!("download: unexpected HTTP status {status}"));
                return Err(Fail::Network);
            }
        };
        let mut body = resp.into_body().into_reader();
        let (mut buf, mut done, mut last) = (vec![0u8; 256 * 1024], have, Instant::now());
        loop {
            let n = body.read(&mut buf).map_err(|e| net(&e))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|_| Fail::Disk)?;
            done += n as u64;
            if last.elapsed() > Duration::from_millis(200) {
                progress(done, SIZE, false);
                last = Instant::now();
            }
        }
        file.flush().map_err(|_| Fail::Disk)?;
    }
    progress(SIZE, SIZE, true);
    let mut f = File::open(&part).map_err(|_| Fail::Disk)?;
    let (mut h, mut buf) = (Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        let n = f.read(&mut buf).map_err(|_| Fail::Disk)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    if h.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>() != SHA256 {
        drop(f);
        let _ = fs::remove_file(&part); // start from zero next time
        return Err(Fail::Mismatch);
    }
    drop(f);
    fs::rename(&part, dest).map_err(|_| Fail::Disk)
}

fn net(e: &dyn std::fmt::Display) -> Fail {
    crate::actions::log(&format!("download: {e}"));
    Fail::Network
}
