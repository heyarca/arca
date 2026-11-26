use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Writes `bytes` durably: temp file in the target directory, fsync, rename
/// over the target, then fsync the directory. A crash leaves either the old
/// or the new file, never a partial one.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let directory = directory.unwrap_or_else(|| Path::new("."));
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "State path needs a file name")
    })?;
    let mut temp_name: PathBuf = name.into();
    temp_name.as_mut_os_string().push(".tmp");
    let temp = directory.join(&temp_name);
    {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&temp, path)?;
    if let Ok(handle) = std::fs::File::open(directory) {
        let _ = handle.sync_all();
    }
    Ok(())
}
