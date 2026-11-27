use cap_fs_ext::{
    DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt, OpenOptionsMaybeDirExt,
};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, DirBuilder, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use cap_std::fs::{DirBuilderExt, OpenOptionsExt};

/// A session directory held open after verification. Capture and recovery
/// write through its descriptors, never by re-walking an ambient path, so a
/// parent renamed or substituted after validation cannot redirect them.
pub struct SessionDir {
    pub(crate) path: PathBuf,
    pub(crate) parent: Dir,
    pub(crate) root: Dir,
}

impl SessionDir {
    /// The session directory's full path, for reporting artifacts.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            path: self.path.clone(),
            parent: self.parent.try_clone()?,
            root: self.root.try_clone()?,
        })
    }

    /// Exclusively creates the session child of `path`. Parent and child must
    /// be owned by the current user and the child never follows a symlink; an
    /// existing directory is refused. Prepared sessions are opened through
    /// `OwnerSessions::open_prepared` instead.
    pub(crate) fn open(path: &Path, create: bool) -> io::Result<Self> {
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::other("Recording needs a session directory"))?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let parent = open_trusted(parent)?;
        if create {
            create_dir(&parent, Path::new(name))?;
        }
        let root = open_dir(&parent, Path::new(name))?;
        Ok(Self {
            path: path.into(),
            parent,
            root,
        })
    }

    pub(crate) fn from_parts(path: PathBuf, parent: Dir, root: Dir) -> Self {
        Self { path, parent, root }
    }
}

/// Opens a trusted anchor directory by path, requiring its ownership. Only
/// the storage root is opened this way; everything below it goes through
/// descriptor-relative opens that never follow symlinks.
pub(crate) fn open_trusted(path: &Path) -> io::Result<Dir> {
    let dir = Dir::open_ambient_dir(path, ambient_authority())?;
    require_owner(&dir.dir_metadata()?)?;
    Ok(dir)
}

/// Creates `name` under `parent` with mode 0700, or accepts the existing
/// directory. Either way it is opened without following symlinks and must be
/// owned by the current user with no group or other permission bits.
pub(crate) fn ensure_private_dir(parent: &Dir, name: &str) -> io::Result<Dir> {
    match create_dir(parent, Path::new(name)) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    open_private_dir(parent, name)
}

/// Opens `name` under `parent` without following symlinks and requires its
/// ownership and privacy.
pub(crate) fn open_private_dir(parent: &Dir, name: &str) -> io::Result<Dir> {
    let dir = open_dir(parent, Path::new(name))?;
    require_private(&dir.dir_metadata()?)?;
    Ok(dir)
}

fn require_private(metadata: &cap_std::fs::Metadata) -> io::Result<()> {
    require_owner(metadata)?;
    #[cfg(unix)]
    {
        use cap_std::fs::MetadataExt as _;
        if metadata.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Recording directory must be private to the current user",
            ));
        }
    }
    Ok(())
}

pub(crate) fn create_dir(parent: &Dir, name: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    #[cfg(not(unix))]
    builder.recursive(false);
    parent.create_dir_with(name, &builder)
}

pub(crate) fn open_dir(parent: &Dir, name: &Path) -> io::Result<Dir> {
    let dir = parent.open_dir_nofollow(name)?;
    require_owner(&dir.dir_metadata()?)?;
    Ok(dir)
}

pub(crate) fn create_file(dir: &Dir, name: &str) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .follow(FollowSymlinks::No);
    #[cfg(unix)]
    options.mode(0o600);
    dir.open_with(name, &options)
}

pub(crate) fn open_file(dir: &Dir, name: &str, write: bool) -> io::Result<Option<File>> {
    let metadata = match dir.symlink_metadata(name) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    if !metadata.is_file() {
        return Err(unexpected_file());
    }
    let mut options = OpenOptions::new();
    options.read(true).write(write).follow(FollowSymlinks::No);
    // A FIFO substituted between lstat and open must not block before fstat.
    #[cfg(unix)]
    options.custom_flags(libc::O_NONBLOCK);
    let file = dir.open_with(name, &options)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(unexpected_file());
    }
    require_owner(&metadata)?;
    Ok(Some(file))
}

pub(crate) fn sync_dir(dir: &Dir) -> io::Result<()> {
    // Open a readable directory descriptor, not a potentially O_PATH clone.
    let mut options = OpenOptions::new();
    options.read(true).maybe_dir(true);
    dir.open_with(".", &options)?.sync_all()
}

fn unexpected_file() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Recording entries must be regular unlinked files",
    )
}

fn require_owner(metadata: &cap_std::fs::Metadata) -> io::Result<()> {
    #[cfg(unix)]
    {
        use cap_std::fs::MetadataExt as _;
        // geteuid has no arguments and no memory or device side effects.
        if metadata.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Recording entry is not owned by the current user",
            ));
        }
    }
    #[cfg(not(unix))]
    let _ = metadata;
    Ok(())
}
