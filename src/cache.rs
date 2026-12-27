//! Small text files under %LOCALAPPDATA%\defend-lyrics\cache.
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::Duration;

pub fn dir(var: &str) -> PathBuf {
    let base = std::env::var_os(var).map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("defend-lyrics")
}

fn path(key: &str) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut h);
    dir("LOCALAPPDATA").join("cache").join(format!("{:016x}.txt", h.finish()))
}

pub fn read(key: &str, days: u64) -> Option<String> {
    let p = path(key);
    let age = p.metadata().ok()?.modified().ok()?.elapsed().unwrap_or_default();
    (age < Duration::from_secs(days * 86_400)).then(|| std::fs::read_to_string(p).ok())?
}

pub fn write(key: &str, text: &str) {
    let p = path(key);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, text);
}

pub fn remove(key: &str) {
    let _ = std::fs::remove_file(path(key));
}

pub fn clear() {
    let _ = std::fs::remove_dir_all(dir("LOCALAPPDATA").join("cache"));
}
