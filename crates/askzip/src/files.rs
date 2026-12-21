//! Reading a folder and writing one back.

use crate::archive::{Entry, File};
use anyhow::{bail, ensure, Context, Result};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Reads a file or every file below a folder, in a stable order.
/// Also returns what was left out: symbolic links and special files.
pub fn read(root: &Path) -> Result<(Vec<File>, Vec<PathBuf>)> {
    let (mut out, mut left) = (Vec::new(), Vec::new());
    for e in walkdir::WalkDir::new(root)
        .follow_root_links(true)
        .sort_by_file_name()
    {
        let e = e?;
        if e.file_type().is_dir() {
            continue;
        }
        let path = e.path();
        if !fs::symlink_metadata(path)?.is_file() && e.depth() > 0 {
            left.push(path.to_path_buf());
            continue;
        }
        let inside = path.strip_prefix(root)?;
        let inside = if inside.as_os_str().is_empty() {
            Path::new(root.file_name().context("no file name")?)
        } else {
            inside
        };
        let name = inside
            .iter()
            .map(|c| c.to_str())
            .collect::<Option<Vec<_>>>()
            .with_context(|| format!("{}: the name is not UTF-8", path.display()))?;
        let meta = fs::metadata(path)?;
        let data = fs::read(path).with_context(|| path.display().to_string())?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        // Such a name could not be written back safely everywhere, so it is refused now, not at unpack.
        ensure!(
            !name.iter().any(|c| c.contains('\\')),
            "{}: names with a backslash cannot be stored",
            path.display()
        );
        out.push(File {
            path: name.join("/"),
            data,
            executable: executable(&meta),
            modified,
        });
    }
    Ok((out, left))
}

/// Writes files below a new folder. Refuses names that would land anywhere else.
pub fn write(root: &Path, entries: &[Entry], data: &[Vec<u8>]) -> Result<()> {
    for e in entries {
        let p = Path::new(&e.path);
        let plain = p.components().all(|c| matches!(c, Component::Normal(_)))
            && !e.path.contains('\\')
            && !e.path.is_empty();
        ensure!(plain, "the archive holds an unsafe path: {:?}", e.path);
    }
    if fs::symlink_metadata(root).is_ok() {
        bail!(
            "{} already exists; choose another folder with -o",
            root.display()
        );
    }
    fs::create_dir_all(root)?;
    for (e, d) in entries.iter().zip(data) {
        let to = root.join(&e.path);
        fs::create_dir_all(to.parent().unwrap())?;
        let mut f = fs::File::create_new(&to).with_context(|| to.display().to_string())?;
        f.write_all(d)?;
        if e.executable {
            make_executable(&f)?;
        }
        if let Some(t) = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(e.modified)) {
            let _ = f.set_modified(t);
        }
    }
    Ok(())
}

#[cfg(unix)]
fn executable(m: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    m.permissions().mode() & 0o100 != 0
}

#[cfg(unix)]
fn make_executable(f: &fs::File) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut p = f.metadata()?.permissions();
    p.set_mode(p.mode() | (p.mode() & 0o444) >> 2);
    Ok(f.set_permissions(p)?)
}

#[cfg(not(unix))]
fn executable(_: &fs::Metadata) -> bool {
    false
}

#[cfg(not(unix))]
fn make_executable(_: &fs::File) -> Result<()> {
    Ok(())
}
