use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use dronerefly_flight_log::sha256;
use dronerefly_library::LibraryError;
use rusqlite::{Connection, ErrorCode, OpenFlags};

use crate::backups::copy_synced;
use crate::disk::io;
use crate::{
    beside, disk, exists, remove_database, remove_file, rename, DiskFolder, Folder, Progress,
    Result, StoredFile, StoredLibrary, BESIDE, DATABASE, PARTIAL,
};

/// What [`back_up`] did
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BackedUp {
    /// How many logs the library has
    pub files: usize,
    /// Those that weren't there yet
    pub copied: usize,
    /// Bytes of those
    pub bytes: u64,
    /// The paths of those that couldn't be copied, and why
    pub left: Vec<(String, LibraryError)>,
}

/// Brings the backup of a library up to date while it is open, in a folder of its own: it can be
/// opened as any other library. The logs already there aren't copied again, and those of the flights
/// erased for good since the last time go.
///
/// Flights are added and erased meanwhile, but for a moment at the end. Stopped or failed, the
/// database of the time before is still there, and the next time goes on from the logs copied.
pub async fn back_up(from: &StoredLibrary, to: &Path, progress: Progress<'_>) -> Result<BackedUp> {
    fs::create_dir_all(to).map_err(|error| io(error, to))?;
    let folder = disk(to);
    folder.remove_partial()?;
    let mut copy = Copy {
        from,
        to,
        before: files_of(&to.join(DATABASE))?,
        folder,
        there: HashSet::new(),
        copied: 0,
        bytes: 0,
    };
    // Nearly all of them, however long it takes
    copy.bring(progress).await?;
    // Then those that came since, with none added nor erased
    let held = from.hold_files().await;
    let (files, left) = copy.bring(progress).await?;
    drop(held);

    // What another program left beside the old database would damage the new one
    let database = to.join(DATABASE);
    for end in BESIDE {
        remove_file(&beside(&database, end))?;
    }
    rename(&to.join(PARTIAL), &database)?;
    let kept: HashSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
    for path in copy.before.keys() {
        if !kept.contains(path.as_str()) {
            copy.folder.remove(path).await?;
        }
    }
    copy.folder.remove_partial()?;
    Ok(BackedUp {
        files: files.len(),
        copied: copy.copied,
        bytes: copy.bytes,
        left,
    })
}

struct Copy<'a> {
    from: &'a StoredLibrary,
    to: &'a Path,
    folder: DiskFolder,
    /// The hash of each file, by its path, as the last backup had them
    before: HashMap<String, String>,
    /// The path and the hash of those known to be there
    there: HashSet<(String, String)>,
    copied: usize,
    bytes: u64,
}

impl Copy<'_> {
    /// Copies the database under its partial name, then the files it has that aren't there. Gives
    /// all of them, and those that couldn't be copied.
    async fn bring(
        &mut self,
        progress: Progress<'_>,
    ) -> Result<(Vec<StoredFile>, Vec<(String, LibraryError)>)> {
        let partial = self.to.join(PARTIAL);
        remove_database(&partial)?;
        self.from.with_database(|db| copy_synced(db, &partial))?;
        let files: Vec<_> = self
            .from
            .files()?
            .into_iter()
            .map(|(_, file)| file)
            .collect();
        let mut left = Vec::new();
        for (done, file) in files.iter().enumerate() {
            if !progress(done, files.len()) {
                return Err(LibraryError::Stopped);
            }
            if self.has(file)? {
                continue;
            }
            let bytes = match self.from.folder().read(&file.path).await {
                Ok(bytes) if sha256(&bytes) == file.sha256 => bytes,
                Ok(_) => {
                    let why = "it isn't as it was added";
                    left.push((file.path.clone(), LibraryError::Damaged(why.into())));
                    continue;
                }
                Err(error) => {
                    left.push((file.path.clone(), error));
                    continue;
                }
            };
            self.folder.write(&file.path, &bytes).await?;
            self.copied += 1;
            self.bytes += bytes.len() as u64;
            self.there.insert((file.path.clone(), file.sha256.clone()));
        }
        progress(files.len(), files.len());
        Ok((files, left))
    }

    /// Whether a file is there. A path may be that of another log since the last time: what the
    /// last backup doesn't tell is read.
    fn has(&mut self, file: &StoredFile) -> Result<bool> {
        let known = (file.path.clone(), file.sha256.clone());
        if self.there.contains(&known) {
            return Ok(true);
        }
        let at = self.folder.path(&file.path)?;
        let size = match fs::metadata(&at) {
            Ok(there) => there.len(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(io(error, &at)),
        };
        let has = size == file.size
            && (self.before.get(&file.path) == Some(&file.sha256)
                || sha256(&fs::read(&at).map_err(|error| io(error, &at))?) == file.sha256);
        if has {
            self.there.insert(known);
        }
        Ok(has)
    }
}

/// The hash of each file of a backup, by its path. None when it isn't there, or doesn't open: it is
/// made again then.
fn files_of(database: &Path) -> Result<HashMap<String, String>> {
    if !exists(database)? {
        return Ok(HashMap::new());
    }
    let read = || -> rusqlite::Result<HashMap<String, String>> {
        let db = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut files = db.prepare("SELECT path, sha256 FROM files")?;
        let files = files.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        files.collect()
    };
    match read() {
        Ok(files) => Ok(files),
        // It would go on writing in the old one
        Err(error)
            if matches!(
                error.sqlite_error_code(),
                Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
            ) =>
        {
            let database = database.display();
            let error = format!("{database} is open in another program. Close that program first");
            Err(LibraryError::Other(error))
        }
        Err(_) => Ok(HashMap::new()),
    }
}
