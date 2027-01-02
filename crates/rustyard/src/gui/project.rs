use super::*;
use serde::Deserialize;
use std::io::ErrorKind;
use std::path::Path;
#[cfg(windows)]
use std::path::{Component, Prefix};
use std::sync::LazyLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    app: String,
    files: Vec<String>,
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/project-tools.json")).expect("valid project tools")
});

pub(super) fn dropped(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<Message> {
    let iced::Event::Window(iced::window::Event::FileDropped(path)) = event else {
        return None;
    };
    path.into_os_string().into_string().ok().map(Message::ProjectPath)
}

#[derive(Clone, Debug)]
pub(super) struct Match {
    pub id: &'static str,
    pub file: &'static str,
}

fn find_tools(mut is_file: impl FnMut(&str) -> Option<bool>) -> Option<Vec<Match>> {
    let mut found = Vec::new();
    for rule in RULES.iter() {
        for file in &rule.files {
            if is_file(file)? {
                found.push(Match { id: &rule.app, file });
                break;
            }
        }
    }
    Some(found)
}

pub(super) fn check(input: &str) -> Option<Vec<Match>> {
    let path = input.trim();
    let path = path.strip_prefix('"').and_then(|p| p.strip_suffix('"')).unwrap_or(path);
    let folder = Path::new(path).components().as_path();
    #[cfg(windows)]
    if !matches!(folder.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    {
        return None;
    }
    if !folder.is_absolute() || !folder.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    find_tools(|file| match folder.join(file).symlink_metadata() {
        Ok(metadata) => Some(metadata.is_file()),
        Err(e) if e.kind() == ErrorKind::NotFound => Some(false),
        Err(_) => None,
    })
}

#[cfg(test)]
pub(super) fn fixture() -> Vec<Match> {
    find_tools(|file| Some(matches!(file, "uv.lock" | "ruff.toml" | "justfile"))).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_check_stops_after_the_first_match_for_each_tool() {
        let mut probes = Vec::new();
        let results = find_tools(|file| {
            probes.push(file.to_owned());
            Some(true)
        })
        .unwrap();
        assert_eq!(results.len(), RULES.len());
        assert_eq!(probes.len(), RULES.len());
        assert!(find_tools(|_| None).is_none());
    }

    #[test]
    fn project_rules_use_distinct_basenames_and_bundled_tools() {
        let index = Index::parse(registry::bundled().as_bytes()).unwrap();
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        assert!(!RULES.is_empty());
        for rule in RULES.iter() {
            assert!(ids.insert(&rule.app));
            let app = index.app(&rule.app).unwrap();
            assert_eq!(app.manifest.kind, Kind::Application);
            assert!(!app.partial_rust());
            assert!(!rule.files.is_empty());
            for name in &rule.files {
                assert!(names.insert(name));
                assert_eq!(
                    Path::new(name).file_name().and_then(|n| n.to_str()),
                    Some(name.as_str())
                );
                assert!(!name.contains(['/', '\\', ':']));
            }
        }
    }
}
