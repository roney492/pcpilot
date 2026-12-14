//! "Start PC Pilot when I sign in": one entry for this user that runs this exe with `--autostart`. On Windows that is
//! a value under the Run key, on Linux a file in ~/.config/autostart. No administrator rights either way.
use crate::actions::{dry_run, log};

/// What the sign-in entry passes: start hidden in the tray.
pub const FLAG: &str = "--autostart";

/// Writes or removes the entry. A dry run only says what it would do.
pub fn set(on: bool) -> Result<(), String> {
    if dry_run() {
        log(&format!("DRY RUN: start at sign-in {}", if on { "on" } else { "off" }));
        return Ok(());
    }
    write(on)
}

// ---------- Windows ----------

#[cfg(windows)]
mod win {
    use windows::core::{PCWSTR, w};
    pub const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    /// Where Task Manager's "Startup apps" page records that the user switched an entry off.
    pub const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
    pub const NAME: PCWSTR = w!("PC Pilot");

    pub fn command() -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(format!("\"{}\" {}", exe.display(), super::FLAG))
    }
}

/// True when Windows will start this very exe at sign-in.
#[cfg(windows)]
pub fn is_on() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegGetValueW};
    let mut text = [0u16; 1024];
    let mut size = std::mem::size_of_val(&text) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, win::RUN, win::NAME, RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) };
    let value = String::from_utf16_lossy(&text[..(size as usize / 2).min(text.len())]);
    if r.is_err() || !win::command().is_ok_and(|c| value.trim_end_matches('\0').eq_ignore_ascii_case(&c)) {
        return false;
    }
    // an odd first byte means switched off in Task Manager
    let mut state = [0u8; 16];
    let mut size = state.len() as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, win::APPROVED, win::NAME, RRF_RT_REG_BINARY, None, Some(state.as_mut_ptr().cast()), Some(&mut size)) };
    r.is_err() || state[0] & 1 == 0
}

#[cfg(windows)]
fn write(on: bool) -> Result<(), String> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
    let r = if on {
        let data: Vec<u16> = win::command()?.encode_utf16().chain([0]).collect();
        let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, win::RUN, win::NAME, REG_SZ.0, Some(data.as_ptr().cast()), (data.len() * 2) as u32) };
        // the user has just asked for it here, so an earlier "off" from Task Manager no longer stands
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, win::APPROVED, win::NAME) };
        r
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, win::RUN, win::NAME) }
    };
    if r == ERROR_SUCCESS || (!on && r == ERROR_FILE_NOT_FOUND) { Ok(()) } else { Err(format!("registry error {}", r.0)) }
}

// ---------- Linux ----------

#[cfg(target_os = "linux")]
fn file() -> Option<std::path::PathBuf> {
    Some(dirs::config_dir()?.join("autostart").join("pcpilot.desktop"))
}

/// An `Exec` argument as the desktop entry rules want it: quoted, escaped twice over, and `%` doubled.
#[cfg(target_os = "linux")]
fn exec_word(s: &str) -> String {
    let mut q = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '`' | '$' => q.extend(['\\', '\\', c]),
            '\\' => q.push_str("\\\\\\\\"),
            '%' => q.push_str("%%"),
            c => q.push(c),
        }
    }
    q.push('"');
    q
}

#[cfg(target_os = "linux")]
fn exec_line(exe: &str) -> String {
    format!("Exec={} {FLAG}", exec_word(exe))
}

#[cfg(target_os = "linux")]
fn entry(exe: &str) -> String {
    let plain = exe.replace('\\', "\\\\");
    format!(
        "[Desktop Entry]\nType=Application\nName=PC Pilot\nComment=Starts PC Pilot in the tray\n{}\nTryExec={plain}\nIcon=pcpilot\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exec_line(exe)
    )
}

/// True when the entry's text still starts `exe`: a moved exe, or an entry switched off elsewhere, is off.
#[cfg(target_os = "linux")]
fn starts(entry: &str, exe: &str) -> bool {
    let has = |line: &str| entry.lines().any(|l| l.trim() == line);
    has(&exec_line(exe)) && !has("Hidden=true") && !has("X-GNOME-Autostart-enabled=false")
}

#[cfg(target_os = "linux")]
fn exe() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    exe.to_str().filter(|e| !e.contains(['\n', '\r'])).map(String::from).ok_or_else(|| "the program's path cannot be written to a desktop entry".into())
}

#[cfg(target_os = "linux")]
pub fn is_on() -> bool {
    let (Some(f), Ok(exe)) = (file(), exe()) else { return false };
    std::fs::read_to_string(f).is_ok_and(|t| starts(&t, &exe))
}

#[cfg(target_os = "linux")]
fn write(on: bool) -> Result<(), String> {
    let f = file().ok_or("no configuration folder")?;
    if on {
        crate::actions::write_atomic(&f, entry(&exe()?).as_bytes()).map_err(|e| e.to_string())
    } else {
        match std::fs::remove_file(f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn the_sign_in_entry_names_this_exe_until_it_is_switched_off() {
        let e = entry("/opt/my apps/pcpilot");
        assert!(e.contains("\nExec=\"/opt/my apps/pcpilot\" --autostart\n"), "{e}");
        assert!(starts(&e, "/opt/my apps/pcpilot"));
        assert!(!starts(&e, "/usr/bin/pcpilot"), "a moved exe shows as off");
        assert!(!starts(&e.replace("enabled=true", "enabled=false"), "/opt/my apps/pcpilot"));
        assert!(!starts(&format!("{e}Hidden=true\n"), "/opt/my apps/pcpilot"));
        assert_eq!(exec_word(r#"/a b/$x`"\%"#), r#""/a b/\\$x\\`\\"\\\\%%""#);
    }

    #[test]
    fn the_entry_is_written_and_removed() {
        let dir = std::env::temp_dir().join(format!("pcpilot_auto_{}", std::process::id()));
        // only this test reads or sets it
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &dir) };
        assert!(!is_on());
        write(true).unwrap();
        assert!(is_on());
        if let Ok(out) = std::process::Command::new("desktop-file-validate").arg(file().unwrap()).output() {
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        }
        write(false).unwrap();
        write(false).unwrap(); // already gone
        assert!(!is_on());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
