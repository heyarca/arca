use rustix::{
    fd::OwnedFd,
    fs::{self, AtFlags, Dir, FileType, Mode, OFlags},
    io::{Errno, Result},
};
use serde::Serialize;
use std::{
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
};

const SOURCE: &str = ".agents/skills";
const TARGET: &str = ".claude/skills";
const OPEN_DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Status {
    Ready,
    Linked,
    Conflict,
}

#[derive(Debug, Serialize)]
struct Skill {
    name: String,
    source: String,
    target: String,
    status: Status,
}

#[derive(Debug, Serialize)]
pub(super) struct Catalog {
    skills: Vec<Skill>,
}

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty() && !matches!(name, "." | "..") && !name.contains(['/', '\\', '\0'])
}

enum Directory {
    Open(OwnedFd),
    Missing,
    Blocked,
}

/// Open one component without following a symlink, including one swapped in after mkdir.
fn directory(parent: &OwnedFd, name: &str, create: bool) -> Result<Directory> {
    let open = || fs::openat(parent, name, OPEN_DIR, Mode::empty());
    let opened = match open() {
        Err(Errno::NOENT) if create => {
            match fs::mkdirat(parent, name, Mode::from_raw_mode(0o777)) {
                Ok(()) | Err(Errno::EXIST) => (),
                Err(e) => return Err(e),
            }
            open()
        }
        opened => opened,
    };
    match opened {
        Ok(fd) => Ok(Directory::Open(fd)),
        Err(Errno::NOENT) => Ok(Directory::Missing),
        Err(Errno::LOOP | Errno::NOTDIR) => Ok(Directory::Blocked),
        Err(e) => Err(e),
    }
}

/// Recognize direct relative and absolute links to the verified source without resolving
/// any other link, including one that would leave the workspace and lead back to it.
fn matches_link(parent: &OwnedFd, name: &str, relative: &Path, absolute: &Path) -> Result<bool> {
    match fs::readlinkat(parent, name, Vec::new()) {
        Ok(link) => {
            let destination = Path::new(OsStr::from_bytes(link.to_bytes()));
            Ok(destination == relative || destination == absolute)
        }
        Err(Errno::NOENT | Errno::INVAL) => Ok(false),
        Err(e) => Err(e),
    }
}

enum Targets {
    Directory(OwnedFd),
    Missing,
    Shared,
    Conflict,
}

pub(super) struct Workspace {
    root: OwnedFd,
    path: PathBuf,
}

impl Workspace {
    pub(super) fn open(path: PathBuf) -> Result<Self> {
        // Only the T3 record may name a symlinked workspace. Once resolved, pin its
        // physical directory and never follow symlinks when opening catalog directories.
        if !path.is_absolute() {
            return Err(Errno::INVAL);
        }
        let path = path
            .canonicalize()
            .map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::IO))?;
        let mut root = fs::open("/", OPEN_DIR, Mode::empty())?;
        for component in path.components().skip(1) {
            let Component::Normal(name) = component else {
                return Err(Errno::INVAL);
            };
            root = fs::openat(&root, name, OPEN_DIR, Mode::empty())?;
        }
        Ok(Self { root, path })
    }

    fn source_names(&self) -> Result<Vec<String>> {
        let mut names = Vec::new();
        let Directory::Open(agents) = directory(&self.root, ".agents", false)? else {
            return Ok(names);
        };
        let Directory::Open(skills) = directory(&agents, "skills", false)? else {
            return Ok(names);
        };
        for entry in Dir::read_from(&skills)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            if !valid_name(name) {
                continue;
            }
            let Directory::Open(skill) = directory(&skills, name, false)? else {
                continue;
            };
            match fs::statat(&skill, "SKILL.md", AtFlags::SYMLINK_NOFOLLOW) {
                Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile => {
                    names.push(name.to_owned());
                }
                Ok(_) | Err(Errno::NOENT) => (),
                Err(e) => return Err(e),
            }
        }
        names.sort_unstable();
        Ok(names)
    }

    fn targets(&self, create: bool) -> Result<Targets> {
        let claude = match directory(&self.root, ".claude", create)? {
            Directory::Open(fd) => fd,
            Directory::Missing => return Ok(Targets::Missing),
            Directory::Blocked => return Ok(Targets::Conflict),
        };
        Ok(match directory(&claude, "skills", create)? {
            Directory::Open(fd) => Targets::Directory(fd),
            Directory::Missing => Targets::Missing,
            Directory::Blocked => {
                let relative = Path::new("..").join(SOURCE);
                if matches_link(&claude, "skills", &relative, &self.path.join(SOURCE))? {
                    Targets::Shared
                } else {
                    Targets::Conflict
                }
            }
        })
    }

    pub(super) fn list(&self) -> Result<Catalog> {
        let names = self.source_names()?;
        let mut skills = Vec::with_capacity(names.len());
        if names.is_empty() {
            return Ok(Catalog { skills });
        }
        let targets = self.targets(false)?;
        for name in names {
            let source = format!("{SOURCE}/{name}");
            let target = format!("{TARGET}/{name}");
            let status = match &targets {
                Targets::Missing => Status::Ready,
                Targets::Shared => Status::Linked,
                Targets::Conflict => Status::Conflict,
                Targets::Directory(dir) => {
                    match fs::statat(dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
                        Err(Errno::NOENT) => Status::Ready,
                        Ok(stat) => {
                            let relative = Path::new("../..").join(&source);
                            if FileType::from_raw_mode(stat.st_mode) == FileType::Symlink
                                && matches_link(dir, &name, &relative, &self.path.join(&source))?
                            {
                                Status::Linked
                            } else {
                                Status::Conflict
                            }
                        }
                        Err(e) => return Err(e),
                    }
                }
            };
            skills.push(Skill {
                name,
                source,
                target,
                status,
            });
        }
        Ok(Catalog { skills })
    }

    pub(super) fn link(&self, name: &str) -> Result<Option<Catalog>> {
        if !valid_name(name) || !self.source_names()?.iter().any(|source| source == name) {
            return Ok(None);
        }
        if let Targets::Directory(dir) = self.targets(true)? {
            let relative = Path::new("../..").join(SOURCE).join(name);
            // symlinkat will not replace any kind of existing directory entry.
            match fs::symlinkat(&relative, &dir, name) {
                Ok(()) | Err(Errno::EXIST) => (),
                Err(e) => return Err(e),
            }
        }
        self.list().map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, os::unix::fs::symlink};

    fn project() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("project");
        fs::create_dir(&root).unwrap();
        (temp, root)
    }

    fn add_skill(root: &Path, name: &str) -> PathBuf {
        let skill = root.join(SOURCE).join(name);
        fs::create_dir_all(&skill).unwrap();
        // The link feature does not read the file or require valid front matter.
        fs::write(skill.join("SKILL.md"), [0xff]).unwrap();
        skill
    }

    fn statuses(catalog: &Catalog) -> Vec<(&str, &Status)> {
        catalog
            .skills
            .iter()
            .map(|skill| (skill.name.as_str(), &skill.status))
            .collect()
    }

    #[test]
    fn preview_is_read_only_and_linking_one_skill_creates_a_relative_link() {
        let (_temp, root) = project();
        let review = add_skill(&root, "review");
        add_skill(&root, "build");
        fs::create_dir(root.join(SOURCE).join("empty")).unwrap();
        let workspace = Workspace::open(root.clone()).unwrap();
        let preview = workspace.list().unwrap();
        assert_eq!(
            statuses(&preview),
            [("build", &Status::Ready), ("review", &Status::Ready)]
        );
        assert_eq!(
            serde_json::to_value(&preview.skills[1]).unwrap(),
            json!({"name":"review","source":".agents/skills/review","target":".claude/skills/review","status":"ready"}),
        );
        assert!(!root.join(".claude").exists());
        let target = root.join(TARGET).join("review");
        let relative = Path::new("../../.agents/skills/review");
        for _ in 0..2 {
            let result = workspace.link("review").unwrap().unwrap();
            assert_eq!(
                statuses(&result),
                [("build", &Status::Ready), ("review", &Status::Linked)]
            );
            assert_eq!(fs::read_link(&target).unwrap(), relative);
            assert_eq!(target.canonicalize().unwrap(), review);
        }
        assert!(!root.join(TARGET).join("build").exists());
    }

    #[test]
    fn refuses_unknown_or_non_catalog_names_before_creating_directories() {
        let (_temp, root) = project();
        let workspace = Workspace::open(root.clone()).unwrap();
        assert!(workspace.list().unwrap().skills.is_empty());
        add_skill(&root, "review");
        for name in [
            "",
            ".",
            "..",
            "../review",
            "a/review",
            "a\\review",
            "review/",
            "Review",
            "missing",
        ] {
            assert!(workspace.link(name).unwrap().is_none(), "{name}");
        }
        assert!(!root.join(".claude").exists());
    }

    #[test]
    fn a_target_that_appears_after_preview_is_never_replaced() {
        let (temp, root) = project();
        let source = add_skill(&root, "review");
        let workspace = Workspace::open(root.clone()).unwrap();
        assert_eq!(
            statuses(&workspace.list().unwrap()),
            [("review", &Status::Ready)]
        );
        let target = root.join(TARGET).join("review");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, "user skill").unwrap();
        assert_eq!(
            statuses(&workspace.link("review").unwrap().unwrap()),
            [("review", &Status::Conflict)]
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "user skill");
        fs::remove_file(&target).unwrap();

        let outside = temp.path().join("missing");
        symlink(&outside, &target).unwrap();
        assert_eq!(
            statuses(&workspace.link("review").unwrap().unwrap()),
            [("review", &Status::Conflict)]
        );
        assert_eq!(fs::read_link(&target).unwrap(), outside);
        fs::remove_file(&target).unwrap();

        fs::create_dir(&target).unwrap();
        assert_eq!(
            statuses(&workspace.link("review").unwrap().unwrap()),
            [("review", &Status::Conflict)]
        );
        assert!(fs::symlink_metadata(&target).unwrap().is_dir());
        fs::remove_dir(&target).unwrap();

        symlink(&source, &target).unwrap();
        assert_eq!(
            statuses(&workspace.link("review").unwrap().unwrap()),
            [("review", &Status::Linked)]
        );
        assert_eq!(fs::read_link(&target).unwrap(), source);
    }

    #[test]
    fn recognizes_a_whole_catalog_link_without_writing_through_it() {
        let (_temp, root) = project();
        let source = add_skill(&root, "review");
        let workspace = Workspace::open(root.clone()).unwrap();
        fs::create_dir(root.join(".claude")).unwrap();
        let target = root.join(TARGET);
        for destination in [PathBuf::from("../.agents/skills"), root.join(SOURCE)] {
            symlink(&destination, &target).unwrap();
            assert_eq!(
                statuses(&workspace.list().unwrap()),
                [("review", &Status::Linked)]
            );
            assert_eq!(
                statuses(&workspace.link("review").unwrap().unwrap()),
                [("review", &Status::Linked)]
            );
            assert_eq!(fs::read_link(&target).unwrap(), destination);
            assert!(fs::symlink_metadata(&source).unwrap().is_dir());
            fs::remove_file(&target).unwrap();
        }
    }

    #[test]
    fn never_writes_through_an_unsafe_target_parent() {
        let (temp, root) = project();
        add_skill(&root, "review");
        let workspace = Workspace::open(root.clone()).unwrap();
        let outside = temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let claude = root.join(".claude");
        symlink(&outside, &claude).unwrap();
        assert_eq!(
            statuses(&workspace.link("review").unwrap().unwrap()),
            [("review", &Status::Conflict)]
        );
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        fs::remove_file(&claude).unwrap();
        fs::create_dir(&claude).unwrap();

        symlink(&outside, root.join(TARGET)).unwrap();
        assert_eq!(
            statuses(&workspace.link("review").unwrap().unwrap()),
            [("review", &Status::Conflict)]
        );
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        fs::remove_file(root.join(TARGET)).unwrap();

        fs::write(root.join(TARGET), "not a directory").unwrap();
        assert_eq!(
            statuses(&workspace.link("review").unwrap().unwrap()),
            [("review", &Status::Conflict)]
        );
        assert_eq!(
            fs::read_to_string(root.join(TARGET)).unwrap(),
            "not a directory"
        );
    }

    #[test]
    fn a_symlinked_workspace_path_resolves_to_the_real_project() {
        let (temp, root) = project();
        let source = add_skill(&root, "review");
        let parent_alias = temp.path().join("parent-alias");
        symlink(root.parent().unwrap(), &parent_alias).unwrap();
        let workspace = Workspace::open(parent_alias.join("project")).unwrap();
        assert_eq!(
            statuses(&workspace.list().unwrap()),
            [("review", &Status::Ready)]
        );
        assert_eq!(
            statuses(&workspace.link("review").unwrap().unwrap()),
            [("review", &Status::Linked)]
        );
        let target = root.join(TARGET).join("review");
        assert_eq!(
            fs::read_link(&target).unwrap(),
            Path::new("../../.agents/skills/review")
        );
        assert_eq!(target.canonicalize().unwrap(), source);
    }

    #[test]
    fn ignores_source_symlinks() {
        let (temp, root) = project();
        let workspace = Workspace::open(root.clone()).unwrap();
        let outside = temp.path().join("outside");
        let outside_skill = add_skill(&outside, "external");
        let agents = root.join(".agents");
        symlink(outside.join(".agents"), &agents).unwrap();
        assert!(workspace.list().unwrap().skills.is_empty());
        fs::remove_file(&agents).unwrap();
        fs::create_dir(&agents).unwrap();
        let catalog = root.join(SOURCE);
        symlink(outside.join(SOURCE), &catalog).unwrap();
        assert!(workspace.list().unwrap().skills.is_empty());
        fs::remove_file(&catalog).unwrap();
        fs::create_dir(&catalog).unwrap();
        symlink(&outside_skill, catalog.join("linked-folder")).unwrap();
        let skill = catalog.join("linked-file");
        fs::create_dir(&skill).unwrap();
        symlink(outside_skill.join("SKILL.md"), skill.join("SKILL.md")).unwrap();
        fs::create_dir_all(catalog.join("directory-file").join("SKILL.md")).unwrap();
        assert!(workspace.list().unwrap().skills.is_empty());
        assert!(workspace.link("linked-folder").unwrap().is_none());
        assert!(!root.join(".claude").exists());
    }
}
