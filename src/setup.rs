//! Makes it a normal app: its own folder, the Start menu, and an entry under Installed apps.
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;

const UNINSTALL: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\lyrisle");
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("lyrisle");
/// Started by Windows: it waits on the taskbar rather than opening its window.
pub const QUIET: &str = "--quiet";

fn home() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("Programs").join("lyrisle")
}

pub fn exe() -> PathBuf {
    home().join("lyrisle.exe")
}

fn shortcut() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Microsoft\\Windows\\Start Menu\\Programs\\lyrisle.lnk")
}

fn text(key: PCWSTR, name: PCWSTR, value: &str) {
    let v = HSTRING::from(value);
    let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(v.as_ptr().cast()), (v.len() as u32 + 1) * 2) };
}

pub fn installed() -> bool {
    std::env::current_exe().is_ok_and(|e| e == exe())
}

/// Copies this exe into place and lists it with Windows. Any older version has quit by now.
pub fn install() -> Result<PathBuf> {
    let to = exe();
    std::fs::create_dir_all(home())?;
    // The old one has quit, but Windows can hold on to its file for a moment
    let from = std::env::current_exe()?;
    let mut tries = 0;
    while let Err(e) = std::fs::copy(&from, &to) {
        tries += 1;
        if tries == 30 {
            return Err(e).context("copying the app");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(to.as_os_str()))?;
        link.SetDescription(w!("Spotify lyrics over your games"))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut().as_os_str()), true)?;
    }
    let path = to.display().to_string();
    for (name, value) in [
        (w!("DisplayName"), "lyrisle".to_string()),
        (w!("DisplayVersion"), env!("CARGO_PKG_VERSION").to_string()),
        (w!("DisplayIcon"), path.clone()),
        (w!("Publisher"), "defend".to_string()),
        (w!("InstallLocation"), home().display().to_string()),
        (w!("UninstallString"), format!("\"{path}\" --uninstall")),
    ] {
        text(UNINSTALL, name, &value);
    }
    let one = 1u32;
    for name in [w!("NoModify"), w!("NoRepair")] {
        let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, UNINSTALL, name, REG_DWORD.0, Some((&one as *const u32).cast()), 4) };
    }
    // It used to point at wherever the exe was downloaded to
    if starts() {
        start_with_windows(true);
    }
    // Windows keeps old pictures of files with the same name until it's told
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(to)
}

/// Up to 2.3 it was called defend lyrics. Moves what that one kept to where this one looks, and takes
/// its exe, shortcut and entry away.
pub fn carry_over() {
    let folder = |var: &str| PathBuf::from(std::env::var_os(var).unwrap_or_default());
    let videos = crate::hindsight::pictures_folder();
    let moves = [
        (folder("APPDATA").join("defend-lyrics"), crate::cache::dir("APPDATA")),
        (folder("LOCALAPPDATA").join("defend-lyrics"), crate::cache::dir("LOCALAPPDATA")),
        (videos.with_file_name("defend lyrics"), videos),
    ];
    for (old, new) in moves {
        if old.is_dir() && !new.exists() {
            let _ = std::fs::rename(old, new);
        }
    }
    if !installed() {
        return;
    }
    let old_name = w!("defend lyrics");
    if unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, old_name, RRF_RT_REG_SZ, None, None, None) }.is_ok() {
        start_with_windows(true);
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, old_name) };
    }
    let old = home().with_file_name("defend lyrics");
    let exe = old.join("defend-lyrics.exe");
    if exe.is_file() {
        // It may have quit only just now, and a running exe can be moved but not deleted
        let gone = std::env::temp_dir().join(format!("lyrisle-removed-{}.exe", std::process::id()));
        if std::fs::remove_file(&exe).is_err() {
            let _ = std::fs::rename(&exe, gone);
        }
    }
    let _ = std::fs::remove_dir(old);
    let _ = std::fs::remove_file(shortcut().with_file_name("defend lyrics.lnk"));
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\defend-lyrics")) };
}

/// Takes all of that away again, with the settings and saved lyrics. Clips' lyrics in Videos stay.
pub fn uninstall() {
    start_with_windows(false);
    let _ = std::fs::remove_file(shortcut());
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL) };
    for var in ["APPDATA", "LOCALAPPDATA"] {
        let _ = std::fs::remove_dir_all(crate::cache::dir(var));
    }
    // A running exe can't be deleted but can be moved, and Windows clears the temporary folder
    let gone = std::env::temp_dir().join(format!("lyrisle-removed-{}.exe", std::process::id()));
    if installed() && std::fs::rename(exe(), gone).is_ok() {
        let _ = std::fs::remove_dir(home());
    }
}

pub fn starts() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None).is_ok() }
}

pub fn start_with_windows(on: bool) {
    if on {
        let exe: &Path = &exe();
        text(RUN, NAME, &format!("\"{}\" {QUIET}", exe.display()));
    } else {
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
    }
}
