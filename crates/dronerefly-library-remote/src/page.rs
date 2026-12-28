//! Files in the memory of a page, gone with it: what [`crate::cache`] keeps on the web, where nothing
//! of the flights is left behind

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Result;
use std::path::{Path, PathBuf};

use crate::cache::MAX_KEPT;

#[derive(Default)]
struct Files {
    /// With when each was used last
    all: BTreeMap<PathBuf, (u64, Vec<u8>)>,
    used: u64,
}

thread_local! {
    static FILES: RefCell<Files> = RefCell::default();
}

/// What is in a file. Those read lately are kept longer.
pub fn read(file: &Path) -> Option<Vec<u8>> {
    FILES.with_borrow_mut(|files| {
        files.used += 1;
        let (used, bytes) = files.all.get_mut(file)?;
        *used = files.used;
        Some(bytes.clone())
    })
}

/// One that would take all the room isn't kept
pub fn write(file: &Path, bytes: &[u8]) -> Result<()> {
    if bytes.len() as u64 > MAX_KEPT / 2 {
        return Ok(());
    }
    trim(Path::new(""), MAX_KEPT - bytes.len() as u64);
    FILES.with_borrow_mut(|files| {
        files.used += 1;
        let kept = (files.used, bytes.to_vec());
        files.all.insert(file.to_owned(), kept);
    });
    Ok(())
}

/// Erases what was kept in a folder
pub fn erase(folder: &Path) -> Result<()> {
    FILES.with_borrow_mut(|files| files.all.retain(|file, _| !file.starts_with(folder)));
    Ok(())
}

/// The bytes kept in a folder
pub fn size(folder: &Path) -> u64 {
    FILES.with_borrow(|files| {
        let there = files
            .all
            .iter()
            .filter(|(file, _)| file.starts_with(folder));
        there.map(|(_, (_, bytes))| bytes.len() as u64).sum()
    })
}

/// Erases the oldest of what is kept in a folder, until it has this many bytes at most
pub fn trim(folder: &Path, most: u64) {
    let mut size = size(folder);
    FILES.with_borrow_mut(|files| {
        while size > most {
            let there = files
                .all
                .iter()
                .filter(|(file, _)| file.starts_with(folder));
            let oldest = there.min_by_key(|(_, (used, _))| *used);
            let Some(oldest) = oldest.map(|(file, _)| file.clone()) else {
                return;
            };
            if let Some((_, bytes)) = files.all.remove(&oldest) {
                size -= bytes.len() as u64;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_go_first() {
        let file = |name: &str| Path::new("servers").join(name);
        for name in ["one/a", "one/b", "two/c"] {
            write(&file(name), &[0; 100]).unwrap();
        }
        assert_eq!((size(&file("one")), size(Path::new(""))), (200, 300));
        // Used again
        assert!(read(&file("one/a")).is_some());
        trim(Path::new("servers"), 250);
        assert!(read(&file("one/b")).is_none() && read(&file("one/a")).is_some());
        erase(&file("one")).unwrap();
        assert_eq!(size(Path::new("servers")), 100);
        // Too large to be worth it
        write(&file("two/d"), &vec![0; MAX_KEPT as usize / 2 + 1]).unwrap();
        assert!(read(&file("two/d")).is_none() && read(&file("two/c")).is_some());
    }
}
