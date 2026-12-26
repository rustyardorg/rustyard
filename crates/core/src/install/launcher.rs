use crate::archive::Extracted;
use crate::manifest::Manifest;
use crate::oxidize::desktop_entry_lines;
use std::fs;
use std::io::Read;
use std::path::{Component, Path};

pub(super) fn text(manifest: &Manifest, installed: &Path, program: &Path, files: &[Extracted]) -> String {
    let shipped = shipped_entry(installed, program, files);
    let value = |key: &str| shipped.as_deref().and_then(|entry| value(entry, key));
    let categories = value("Categories")
        .filter(|c| are_categories(c))
        .unwrap_or_else(|| menu_category(manifest.category.as_deref()));
    let categories = ended(categories);
    let mut text = format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec=\"{}\"\nTerminal=false\nComment=Installed by Rustyard\nCategories={categories}\n",
        manifest.name.replace(['\n', '\r'], " "),
        installed
            .join(program)
            .to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\""),
    );
    let kept = |key: &str| value(key).filter(|v| !v.is_empty() && !v.contains(char::is_control));
    if let Some(keywords) = kept("Keywords") {
        text.push_str(&format!("Keywords={}\n", ended(keywords)));
    }
    if let Some(class) = kept("StartupWMClass") {
        text.push_str(&format!("StartupWMClass={class}\n"));
    }
    if let Some(icon) = icon(installed, files, value("Icon").map(icon_name), &manifest.id) {
        let icon = installed.join(icon);
        if let Some(path) = icon.to_str().filter(|p| !p.contains(char::is_control)) {
            text.push_str(&format!("Icon={}\n", path.replace('\\', "\\\\")));
        }
    }
    text
}

fn shipped_entry(installed: &Path, program: &Path, files: &[Extracted]) -> Option<String> {
    files
        .iter()
        .filter(|f| f.path.extension().is_some_and(|x| x == "desktop"))
        .filter_map(|f| fs::read_to_string(installed.join(&f.path)).ok())
        .find(|entry| starts(entry, program))
}

fn starts(entry: &str, program: &Path) -> bool {
    value(entry, "Exec")
        .and_then(command)
        .is_some_and(|command| Path::new(command).file_name() == program.file_name())
}

fn command(exec: &str) -> Option<&str> {
    match exec.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => exec.split_whitespace().next(),
    }
}

fn icon_name(icon: &str) -> &str {
    let name = icon.rsplit('/').next().unwrap_or(icon);
    [".png", ".svg"]
        .iter()
        .find_map(|extension| name.strip_suffix(extension))
        .unwrap_or(name)
}

fn value<'a>(entry: &'a str, key: &str) -> Option<&'a str> {
    desktop_entry_lines(entry)
        .filter_map(|line| line.split_once('='))
        .find(|(k, _)| k.trim_end() == key)
        .map(|(_, v)| v.trim_start())
}

fn are_categories(s: &str) -> bool {
    s.trim_end_matches(';')
        .split(';')
        .all(|c| !c.is_empty() && c.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

fn ended(list: &str) -> String {
    format!("{};", list.trim_end_matches(';'))
}

fn menu_category(category: Option<&str>) -> &'static str {
    match category {
        Some("development") => "Development;",
        Some("games") => "Game;",
        Some("server" | "social") => "Network;",
        Some("system") => "System;",
        _ => "Utility;",
    }
}

fn icon<'a>(installed: &Path, files: &'a [Extracted], named: Option<&str>, id: &str) -> Option<&'a Path> {
    let icons: Vec<&Path> = files.iter().map(|f| f.path.as_path()).filter(|p| is_icon(p)).collect();
    let called = |name: &str| sharpest(icons.iter().copied(), name);
    let elsewhere = |name: &str| {
        let pictures = files.iter().map(|f| f.path.as_path());
        sharpest(pictures.filter(|p| could_be_icon(&installed.join(p), p)), name)
    };
    let named = named.and_then(|name| called(name).or_else(|| elsewhere(name)));
    named.or_else(|| called(id)).or_else(|| {
        let first = icons.first()?.file_stem()?;
        icons
            .iter()
            .all(|p| p.file_stem() == Some(first))
            .then(|| called(first.to_str()?))
            .flatten()
    })
}

fn sharpest<'a>(icons: impl Iterator<Item = &'a Path>, name: &str) -> Option<&'a Path> {
    icons
        .filter(|p| p.file_stem().is_some_and(|s| s == name))
        .max_by_key(|p| sharpness(p))
}

fn is_icon(path: &Path) -> bool {
    path.extension().is_some_and(|x| x == "png" || x == "svg")
        && within(path, "hicolor")
        && within(path, "apps")
        && !within(path, "symbolic")
}

fn could_be_icon(file: &Path, path: &Path) -> bool {
    !within(path, "symbolic")
        && path
            .extension()
            .is_some_and(|x| x == "svg" || (x == "png" && is_square_png(file)))
}

fn within(path: &Path, folder: &str) -> bool {
    path.components().any(|c| c == Component::Normal(folder.as_ref()))
}

fn is_square_png(file: &Path) -> bool {
    let mut start = [0; 24];
    fs::File::open(file).and_then(|mut f| f.read_exact(&mut start)).is_ok()
        && start.starts_with(b"\x89PNG\r\n\x1a\n")
        && start[16..20] == start[20..24]
}

fn sharpness(path: &Path) -> u32 {
    if path.extension().is_some_and(|x| x == "svg") {
        return u32::MAX;
    }
    path.components()
        .filter_map(|c| c.as_os_str().to_str()?.split_once('x')?.0.parse().ok())
        .max()
        .unwrap_or(0)
}
