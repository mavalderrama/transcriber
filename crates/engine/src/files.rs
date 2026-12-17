//! What the app keeps on disk: under `~/Library/Application Support/Transcriber` on macOS, `%APPDATA%\Transcriber` on
//! Windows.
use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

pub fn folder() -> PathBuf {
    if let Some(dir) = std::env::var_os("TRANSCRIBER_HOME") {
        return dir.into();
    }
    let home = std::env::home_dir().unwrap_or_default();
    if cfg!(windows) {
        let roaming = std::env::var_os("APPDATA").map_or_else(|| home.join("AppData").join("Roaming"), Into::into);
        return roaming.join("Transcriber");
    }
    home.join("Library/Application Support/Transcriber")
}

/// Takes a folder for this app alone, until what it gives is dropped or the app ends, however it does. `None` if another
/// has it: two of them would write over each other's library.
pub fn claim(folder: &Path) -> Result<Option<std::fs::File>> {
    std::fs::create_dir_all(folder)?;
    let file = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(folder.join("in-use"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

/// Reads a JSON file; the default if it isn't there. One that can't be read is put aside, not overwritten.
pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    read(&folder().join(name))
}

fn read<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(bytes) = std::fs::read(path) else { return T::default() };
    serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        eprintln!("{}: {e}", path.display());
        let _ = std::fs::rename(path, path.with_extension("unreadable"));
        T::default()
    })
}

pub fn save<T: Serialize>(name: &str, value: &T) -> Result<()> {
    write(&folder().join(name), &serde_json::to_vec(value)?)
}

/// Replaces a file in one step, so that a crash can't leave half of it.
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let folder = path.parent().context("no folder")?;
    std::fs::create_dir_all(folder)?;
    let partial = path.with_extension("tmp");
    std::fs::write(&partial, bytes)?;
    std::fs::rename(&partial, path)?;
    Ok(())
}

/// The size of a folder, with all it contains.
pub fn size_of(folder: &Path) -> u64 {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    files
        .map(|f| match f.metadata() {
            Ok(m) if m.is_dir() => size_of(&f.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_replaced_whole_and_its_folder_made() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("a/b/settings.json");
        write(&path, b"first, and longer").unwrap();
        write(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        let left: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().map(|f| f.unwrap().file_name()).collect();
        assert_eq!(left, ["settings.json"]);
    }

    #[test]
    fn a_folder_is_one_apps_at_a_time() {
        let home = tempfile::tempdir().unwrap();
        let mine = home.path().join("not made yet");
        let first = claim(&mine).unwrap();
        assert!(first.is_some());
        assert!(claim(&mine).unwrap().is_none());
        assert!(claim(&home.path().join("another")).unwrap().is_some());
        drop(first);
        assert!(claim(&mine).unwrap().is_some());
        // what can't be told isn't taken for another app
        std::fs::write(home.path().join("file"), "").unwrap();
        assert!(claim(&home.path().join("file")).is_err());
    }

    #[test]
    fn what_cant_be_written_leaves_the_old_one() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("settings.json");
        write(&path, b"good").unwrap();
        std::fs::create_dir(home.path().join("settings.tmp")).unwrap(); // in the way
        assert!(write(&path, b"new").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"good");
    }

    #[test]
    fn one_that_cant_be_read_is_put_aside() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("voices.json");
        assert_eq!(read::<Vec<u8>>(&path), [0u8; 0]);
        write(&path, b"[1, 2]").unwrap();
        assert_eq!(read::<Vec<u8>>(&path), [1, 2]);
        write(&path, b"[1, ").unwrap();
        assert_eq!(read::<Vec<u8>>(&path), [0u8; 0]);
        assert!(!path.exists());
        assert_eq!(std::fs::read(home.path().join("voices.unreadable")).unwrap(), b"[1, ");
    }

    #[test]
    fn a_folder_counts_what_is_inside_its_folders() {
        let home = tempfile::tempdir().unwrap();
        write(&home.path().join("a.bin"), &[0; 10]).unwrap();
        write(&home.path().join("b/c/d.bin"), &[0; 32]).unwrap();
        assert_eq!(size_of(home.path()), 42);
        assert_eq!(size_of(&home.path().join("gone")), 0);
    }
}
