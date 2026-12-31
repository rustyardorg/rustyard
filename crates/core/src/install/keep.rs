use super::place::copy_recursive;
use crate::receipts::Receipt;
use crate::{Error, Result, io_at};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const INSTALLED_LIST: &str = ".rustyard-files";

fn walk(dir: &Path, below: &Path, visit: &mut dyn FnMut(&Path, bool) -> Result<bool>) -> Result<()> {
    let here = dir.join(below);
    for e in fs::read_dir(&here).map_err(io_at("read", &here))? {
        let e = e.map_err(io_at("read", &here))?;
        let path = below.join(e.file_name());
        let is_dir = e.file_type().map_err(io_at("read", &e.path()))?.is_dir();
        if visit(&path, is_dir)? && is_dir {
            walk(dir, &path, visit)?;
        }
    }
    Ok(())
}

pub(super) fn list_installed(content: &Path) -> Result<()> {
    let mut list = String::new();
    walk(content, Path::new(""), &mut |path, _| {
        list.push_str(&path.to_string_lossy());
        list.push('\n');
        Ok(true)
    })?;
    let file = content.join(INSTALLED_LIST);
    fs::write(&file, list).map_err(io_at("write", &file))
}

pub(super) fn keep_added_files(old: &Receipt, app_dir: &Path, content: &Path, main: &Path) -> Result<()> {
    if !app_dir.is_dir() {
        return Ok(());
    }
    let old_main = old.launch.as_deref().and_then(|l| l.strip_prefix(app_dir).ok());
    let mut installed: BTreeSet<String> = fs::read_to_string(app_dir.join(INSTALLED_LIST))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    installed.insert(INSTALLED_LIST.to_owned());
    installed.extend(old_main.map(|m| m.to_string_lossy().into_owned()));

    let old_home = old_main.and_then(Path::parent);
    let new_home = main.parent().unwrap_or(Path::new(""));
    let new_place = |path: &Path| -> PathBuf {
        let beside_program = old_home.and_then(|home| path.strip_prefix(home).ok());
        content.join(beside_program.map_or(path.to_owned(), |rest| new_home.join(rest)))
    };

    walk(app_dir, Path::new(""), &mut |path, is_dir| {
        let to = new_place(path);
        let taken = fs::symlink_metadata(&to).ok();
        if is_dir {
            let blocked = taken.is_some_and(|m| !m.is_dir());
            if !blocked && !installed.contains(path.to_string_lossy().as_ref()) {
                fs::create_dir_all(&to).map_err(io_at("create", &to))?;
            }
            return Ok(!blocked);
        }
        if taken.is_none() && !installed.contains(path.to_string_lossy().as_ref()) {
            link_or_copy(&app_dir.join(path), &to)?;
        }
        Ok(false)
    })
}

fn link_or_copy(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(io_at("create", parent))?;
    }
    let is_link = fs::symlink_metadata(from).is_ok_and(|m| m.is_symlink());
    if !is_link && fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    copy_recursive(from, to).map_err(|e| Error::new(format!("cannot keep {}: {e}", from.display())))
}
