//! Files in the folders of this computer: what [`crate::cache`] keeps

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// What is in a file. Those read lately are kept longer.
pub fn read(file: &Path) -> Option<Vec<u8>> {
    let bytes = fs::read(file).ok()?;
    if let Ok(file) = fs::File::options().append(true).open(file) {
        let _ = file.set_modified(SystemTime::now());
    }
    Some(bytes)
}

/// Whole or not at all
pub fn write(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);

    let folder = file.parent().ok_or(ErrorKind::InvalidInput)?;
    let mut make = fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(folder)?;
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let part = folder.join(format!("{}-{number}.part", std::process::id()));
    let written = fs::File::create(&part)
        .and_then(|mut part| part.write_all(bytes))
        .and_then(|()| fs::rename(&part, file));
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

/// Erases what was kept in a folder
pub fn erase(folder: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The files kept in a folder, with their dates and sizes
fn files(folder: &Path, found: &mut Vec<(SystemTime, u64, PathBuf)>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        match entry.metadata() {
            Ok(about) if about.is_dir() => files(&entry.path(), found),
            Ok(about) if about.is_file() => {
                let at = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                found.push((at, about.len(), entry.path()));
            }
            _ => {}
        }
    }
}

/// The bytes kept in a folder
pub fn size(folder: &Path) -> u64 {
    let mut found = Vec::new();
    files(folder, &mut found);
    found.iter().map(|(_, size, _)| size).sum()
}

/// Erases the oldest of what is kept in a folder, until it has this many bytes at most
pub fn trim(folder: &Path, most: u64) {
    let mut found = Vec::new();
    files(folder, &mut found);
    found.sort();
    let mut size: u64 = found.iter().map(|(_, size, _)| size).sum();
    for (_, bytes, file) in found {
        if size <= most {
            return;
        }
        if fs::remove_file(file).is_ok() {
            size -= bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_oldest_files_go_first() {
        let folder = tempfile::tempdir().unwrap();
        for (name, age) in [("a/old", 30), ("a/b/new", 10), ("older", 60)] {
            let file = folder.path().join(name);
            write(&file, &[0; 100]).unwrap();
            let at = SystemTime::now() - Duration::from_secs(age);
            let file = fs::File::options().append(true).open(file).unwrap();
            file.set_modified(at).unwrap();
        }
        assert_eq!(size(folder.path()), 300);
        trim(folder.path(), 250);
        assert!(!folder.path().join("older").exists());
        trim(folder.path(), 100);
        assert!(folder.path().join("a/b/new").exists());
        assert_eq!(size(folder.path()), 100);
        erase(folder.path()).unwrap();
        assert!(erase(folder.path()).is_ok() && size(folder.path()) == 0);
    }
}
