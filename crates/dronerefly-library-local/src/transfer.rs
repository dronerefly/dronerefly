use std::fs::{self, File};
use std::path::{Path, PathBuf};

use dronerefly_library::LibraryError;

use crate::backups::copy_synced;
use crate::disk::{io, sync, sync_folder};
use crate::{
    disk, exists, make_empty, remove_database, remove_file, rename, LocalLibrary, Opening,
    Progress, Result, DATABASE, PARTIAL,
};

/// What [`save_copy`] copied
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copied {
    /// How many files, the database left out
    pub files: usize,
    /// Those the library should have and hasn't: they are missing from the copy too
    pub missing: Vec<String>,
}

/// Copies a library whole, while it is open, into a folder that isn't there or is empty. It can
/// then be opened as any other. Flights can be edited meanwhile; adding one waits.
///
/// Stopped or failed, it leaves a folder that has no database, and so is no library.
pub async fn save_copy(from: &LocalLibrary, to: &Path, progress: Progress<'_>) -> Result<Copied> {
    let outside = |path: &Path| fs::canonicalize(path).map_err(|error| io(error, path));
    make_empty(to)?;
    if outside(to)?.starts_with(outside(from.root())?) {
        let error = "a library can't be copied inside itself";
        return Err(LibraryError::Other(error.into()));
    }
    // No log is erased meanwhile, nor added after the database
    let _files = from.library().hold_files().await;
    let partial = to.join(PARTIAL);
    from.library()
        .with_database(|db| copy_synced(db, &partial))?;

    let files = files(from.root())?;
    for (done, file) in files.iter().enumerate() {
        if !progress(done, files.len()) {
            return Err(LibraryError::Stopped);
        }
        copy_file(&from.root().join(file), &to.join(file))?;
    }
    progress(files.len(), files.len());
    let mut missing = Vec::new();
    for (_, file) in from.library().files()? {
        if !exists(&disk(to).path(&file.path)?)? {
            missing.push(file.path);
        }
    }
    rename(&partial, &to.join(DATABASE))?;
    Ok(Copied {
        files: files.len(),
        missing,
    })
}

/// All the files of a library but its database, from its folder: the logs, those of no flight too,
/// the backups, and whatever was put there
fn files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        let at = root.join(&folder);
        let fail = |error| io(error, &at);
        for entry in fs::read_dir(&at).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let name = entry.file_name();
            let kind = entry.file_type().map_err(fail)?;
            let database = name.to_string_lossy().starts_with(DATABASE);
            // Hidden: of the system, or ours and not whole
            if name.to_string_lossy().starts_with('.') || folder.as_os_str().is_empty() && database
            {
                continue;
            }
            if kind.is_dir() {
                folders.push(folder.join(name));
            } else if kind.is_file() {
                files.push(folder.join(name));
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Copies a file, whole and on the disk at the end. On a disk that can, it takes no more room.
fn copy_file(from: &Path, to: &Path) -> Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder).map_err(|error| io(error, folder))?;
    }
    fs::copy(from, to).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => io(error, from),
        _ => io(error, to),
    })?;
    // For reading: the copy of a file that can't be written can't be either
    let file = File::open(to).and_then(|file| if cfg!(unix) { sync(&file) } else { Ok(()) });
    file.map_err(|error| io(error, to))?;
    sync_folder(to);
    Ok(())
}

/// Moves a library that isn't open to a folder that isn't there, or is empty. To another disk, it is
/// copied, the copy checked, and only then is the first one erased: stopped, the library is whole in
/// `from` or in `to`.
pub async fn move_library(
    from: &Path,
    to: &Path,
    opening: &Opening,
    progress: Progress<'_>,
) -> Result<LocalLibrary> {
    // Nobody else has it, and it is whole
    drop(LocalLibrary::open(from, opening)?);
    make_empty(to)?;
    let _ = fs::remove_file(to.join(".DS_Store"));
    fs::remove_dir(to).map_err(|error| io(error, to))?;
    match fs::rename(from, to) {
        Ok(()) => {
            sync_folder(from);
            sync_folder(to);
            LocalLibrary::open(to, opening)
        }
        Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
            move_to_other_disk(from, to, opening, progress).await
        }
        Err(error) => Err(io(error, from)),
    }
}

pub(crate) async fn move_to_other_disk(
    from: &Path,
    to: &Path,
    opening: &Opening,
    progress: Progress<'_>,
) -> Result<LocalLibrary> {
    let old = LocalLibrary::open(from, opening)?;
    save_copy(&old, to, progress).await?;
    let new = LocalLibrary::open(to, opening)?;
    let files = files(from)?;
    for file in &files {
        let read = |root: &Path| {
            let path = root.join(file);
            fs::read(&path).map_err(|error| io(error, &path))
        };
        if read(from)? != read(to)? {
            let error = format!("the copy of {} doesn't match the original", file.display());
            return Err(LibraryError::Other(error));
        }
    }
    drop(old);

    // The database first: what is left after a stop is no longer taken for the library. Then what
    // was copied, and nothing else
    remove_file(&from.join(DATABASE))?;
    for file in &files {
        remove_file(&from.join(file))?;
    }
    remove_empty_folders(from);
    Ok(new)
}

/// Erases a library that isn't open, for good: its database, its logs and its backups. What else was
/// put in its folder stays, and the folder with it.
pub fn delete_library(root: &Path, opening: &Opening) -> Result<()> {
    // Nobody else has it
    drop(LocalLibrary::open(root, opening)?);
    // The database first: stopped, what is left can be repaired, or deleted by hand
    remove_database(&root.join(DATABASE))?;
    for folder in ["logs", "backups", "flights"] {
        let folder = root.join(folder);
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(io(error, &folder));
            }
            _ => {}
        }
    }
    let _ = fs::remove_file(root.join(".DS_Store"));
    let _ = fs::remove_dir(root);
    Ok(())
}

/// Erases a folder and those in it, where there is nothing else
fn remove_empty_folders(folder: &Path) {
    let _ = fs::remove_file(folder.join(".DS_Store"));
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove_empty_folders(&entry.path());
        }
    }
    let _ = fs::remove_dir(folder);
}
