//! One-time downloads (the model, the voice pack): ranged, resumable, each file checked against a pinned size and sha256.
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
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

impl Fail {
    /// The same, for the voice pack.
    pub fn voice_message(&self) -> &'static str {
        match self {
            Fail::LowSpace => "There isn't enough free space for the voice files. They need about 300 MB.",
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

/// The model. `progress(done, total, verifying)` is called about five times a second.
pub fn download(dest: &Path, progress: impl FnMut(u64, u64, bool)) -> Result<(), Fail> {
    fetch(URL, dest, SIZE, SHA256, progress)
}

/// One file: ranged, resumable (the unfinished part is `<name>.part`), and only put in place when its size and sha256 are right.
pub fn fetch(url: &str, dest: &Path, size: u64, sha256: &str, mut progress: impl FnMut(u64, u64, bool)) -> Result<(), Fail> {
    let dir = dest.parent().ok_or(Fail::Disk)?;
    fs::create_dir_all(dir).map_err(|_| Fail::Disk)?;
    let part = PathBuf::from({
        let mut p = dest.as_os_str().to_owned();
        p.push(".part");
        p
    });
    let mut have = part.metadata().map_or(0, |m| m.len());
    if have > size {
        let _ = fs::remove_file(&part);
        have = 0;
    }
    if free_space(dir).is_some_and(|f| f < size - have + 100_000_000) {
        return Err(Fail::LowSpace);
    }
    if have < size {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        // ponytail: no per-read timeout; a stalled link waits until the user closes the app and resumes later.
        let mut req = agent.get(url);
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
                progress(done, size, false);
                last = Instant::now();
            }
        }
        file.flush().map_err(|_| Fail::Disk)?;
    }
    progress(size, size, true);
    if sha256_of(&part).ok_or(Fail::Disk)? != sha256 {
        let _ = fs::remove_file(&part); // start from zero next time
        return Err(Fail::Mismatch);
    }
    fs::rename(&part, dest).map_err(|_| Fail::Disk)
}

/// The sha256 of a file, as lower-case hex.
pub fn sha256_of(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let (mut h, mut buf) = (Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn net(e: &dyn std::fmt::Display) -> Fail {
    crate::actions::log(&format!("download: {e}"));
    Fail::Network
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A one-file web server on this PC: every request gets `body`.
    fn serve(body: &'static [u8]) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let _ = s.read(&mut [0u8; 2048]);
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(body);
            }
        });
        format!("http://127.0.0.1:{port}/file")
    }

    #[test]
    fn a_file_is_kept_only_when_its_hash_matches() {
        let body: &'static [u8] = b"hello voice pack";
        let url = serve(body);
        let dir = std::env::temp_dir().join(format!("pcpilot_fetch_test_{}", std::process::id()));
        let want: String = Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        // a tampered or wrong file is refused and nothing is left behind
        let bad = dir.join("bad.bin");
        assert_eq!(fetch(&url, &bad, body.len() as u64, &"0".repeat(64), |_, _, _| {}), Err(Fail::Mismatch));
        assert!(!bad.exists() && !dir.join("bad.bin.part").exists());
        // the right one is put in place
        let good = dir.join("good.bin");
        assert_eq!(fetch(&url, &good, body.len() as u64, &want, |_, _, _| {}), Ok(()));
        assert_eq!(fs::read(&good).unwrap(), body);
        assert!(!dir.join("good.bin.part").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
