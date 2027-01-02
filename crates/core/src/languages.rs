use crate::manifest::Manifest;
use crate::registry::{App, Section};
use crate::{Error, Result, bail};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "languages.toml";
pub const RUST: &str = "Rust";
pub const MIN_PERCENT: u8 = 30;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Languages {
    #[serde(default, rename = "language")]
    others: Vec<Language>,
    #[serde(skip)]
    rust: Language,
}

/// A language, and how to measure how much of a repository is written in it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Language {
    pub name: String,
    pub about: String,
    /// What to know before installing its apps. Set, the section is marked
    /// as experimental.
    #[serde(default)]
    pub warning: Option<String>,
    #[serde(default)]
    github: Vec<String>,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    confirmed: Option<Vec<String>>,
}

impl Default for Language {
    fn default() -> Self {
        Language {
            name: RUST.into(),
            about: String::new(),
            warning: None,
            github: Vec::new(),
            extensions: Vec::new(),
            confirmed: None,
        }
    }
}

/// How much of a repository is in the app's language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Share {
    /// It is the largest language.
    Main,
    /// Another language is larger.
    Partial,
}

#[derive(Debug)]
pub struct ShareFailure {
    pub message: String,
    pub percent: u8,
    pub minimum: Option<u8>,
    pub larger_languages: usize,
}

impl Languages {
    pub fn read(registry: &Path) -> Result<Languages> {
        match std::fs::read_to_string(registry.join(FILE)) {
            Ok(text) => Languages::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Languages::default()),
            Err(e) => bail!("{FILE}: {e}"),
        }
    }

    pub fn parse(text: &str) -> Result<Languages> {
        let languages: Languages = toml::from_str(text).map_err(|e| Error::new(format!("{FILE}: {e}")))?;
        let mut seen = vec![section_id(RUST)];
        for language in &languages.others {
            let id = section_id(&language.name);
            if !id.starts_with(|c: char| c.is_ascii_lowercase()) || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
                bail!("{FILE}: `{}` must be one word of letters and digits", language.name);
            }
            if seen.contains(&id) {
                bail!("{FILE}: `{}` is listed twice", language.name);
            }
            if language.about.trim().is_empty() {
                bail!("{FILE}: `about` is empty for {}", language.name);
            }
            seen.push(id);
        }
        Ok(languages)
    }

    pub fn of(&self, manifest: &Manifest) -> std::result::Result<&Language, String> {
        let Some(name) = manifest.language.as_deref() else {
            return Ok(&self.rust);
        };
        let language = self
            .others
            .iter()
            .find(|l| l.name == name)
            .ok_or_else(|| format!("`{name}` is not in {FILE}. Leave `language` out for an app written in Rust"))?;
        if language.unconfirmed(&manifest.id) {
            return Err(language.confirmation_needed());
        }
        Ok(language)
    }

    /// Every app of another language than Rust in the section of its language,
    /// in the order of the file. Rust apps are left in `apps`.
    pub fn sections(&self, apps: &mut Vec<App>) -> Vec<Section> {
        let mut sections = Vec::new();
        for language in &self.others {
            let (own, rest) = std::mem::take(apps)
                .into_iter()
                .partition(|a| a.language() == language.name);
            *apps = rest;
            let section = Section {
                language: language.name.clone(),
                about: language.about.clone(),
                warning: language.warning.clone(),
                apps: own,
            };
            if !section.apps.is_empty() {
                sections.push(section);
            }
        }
        sections
    }
}

pub fn section_id(language: &str) -> String {
    language.to_lowercase()
}

impl Language {
    fn unconfirmed(&self, app: &str) -> bool {
        self.confirmed.as_ref().is_some_and(|c| !c.iter().any(|id| id == app))
    }

    fn confirmation_needed(&self) -> String {
        format!(
            "not confirmed as written in {0}: a maintainer adds it to `confirmed` in {FILE}",
            self.name
        )
    }

    pub fn needs_files(&self) -> bool {
        !self.extensions.is_empty()
    }

    /// GitHub's bytes per language with everything that counts as this one
    /// under its name. `files` are the repository's paths and sizes, used
    /// only when [`Language::needs_files`].
    pub fn tally(&self, languages: BTreeMap<String, u64>, files: &[(String, u64)]) -> BTreeMap<String, u64> {
        let known_to_github = languages.contains_key(&self.name);
        let mut tally = BTreeMap::new();
        for (name, bytes) in languages {
            let name = if self.github.contains(&name) {
                self.name.clone()
            } else {
                name
            };
            *tally.entry(name).or_default() += bytes;
        }
        let uncounted: u64 = files
            .iter()
            .filter(|(path, _)| !known_to_github && self.has_extension(path))
            .map(|(_, size)| size)
            .sum();
        if uncounted > 0 {
            *tally.entry(self.name.clone()).or_default() += uncounted;
        }
        tally
    }

    fn has_extension(&self, path: &str) -> bool {
        Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| self.extensions.iter().any(|known| known == e))
    }

    /// This language's share of the code in percent and whether it
    /// qualifies: it must be at least [`MIN_PERCENT`] and the largest or
    /// second largest language, unless a maintainer confirms its apps.
    /// Otherwise the reason it does not.
    pub fn share(&self, tally: &BTreeMap<String, u64>) -> std::result::Result<(u8, Share), String> {
        self.measure_share(tally).map_err(|why| why.message)
    }

    pub fn measure_share(&self, tally: &BTreeMap<String, u64>) -> std::result::Result<(u8, Share), ShareFailure> {
        let name = &self.name;
        let total: u64 = tally.values().sum();
        let own = tally.get(name).copied().unwrap_or(0);
        let percent = (own * 100).checked_div(total).unwrap_or(0) as u8;
        let mut larger: Vec<(&str, u64)> = tally
            .iter()
            .filter(|(_, b)| **b > own)
            .map(|(l, b)| (l.as_str(), *b))
            .collect();
        larger.sort_by_key(|a| std::cmp::Reverse(a.1));
        let confirmed = self.confirmed.is_some();
        let share = match larger.len() {
            _ if own == 0 => None,
            0 => Some(Share::Main),
            1 => Some(Share::Partial),
            _ => confirmed.then_some(Share::Partial),
        };
        match share {
            Some(s) if confirmed || percent >= MIN_PERCENT => Ok((percent, s)),
            _ => Err(ShareFailure {
                percent,
                minimum: (!confirmed).then_some(MIN_PERCENT),
                larger_languages: larger.len(),
                message: format!(
                    "not mainly {name} ({name} is {percent}% of the code; it must be at least {MIN_PERCENT}% and the largest or second largest language{})",
                    match larger.as_slice() {
                        [] => String::new(),
                        l => format!(
                            "; larger: {}",
                            l.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ")
                        ),
                    }
                ),
            }),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const LANGUAGES: &str = r#"
[[language]]
name = "Zig"
about = "A systems language."

[[language]]
name = "Rattle"
about = "A research language."
warning = "It changes often."
github = ["Rust"]
extensions = ["rt"]
confirmed = ["bob", "rattlesql"]
"#;

    fn langs(l: &[(&str, u64)]) -> BTreeMap<String, u64> {
        l.iter().map(|(n, b)| (n.to_string(), *b)).collect()
    }

    fn manifest(id: &str, language: Option<&str>) -> Manifest {
        let language = language.map(|l| format!("language = \"{l}\"\n")).unwrap_or_default();
        Manifest::parse(
            &format!("name = \"{id}\"\nrepository = \"https://github.com/a/{id}\"\n{language}"),
            id,
        )
        .unwrap()
    }

    #[test]
    fn rust_must_be_largest_or_second_largest() {
        let rust = Language::default();
        let share = |l: &[(&str, u64)]| rust.share(&rust.tally(langs(l), &[]));
        assert_eq!(share(&[("Rust", 90), ("C", 10)]), Ok((90, Share::Main)));
        // EXTERNAL: GitHub's bytes per language for OpenIDEA on 17 December 2026.
        let openidea = [("TypeScript", 45_686_542), ("Rust", 35_759_825), ("CSS", 1_294_385)];
        assert_eq!(share(&openidea), Ok((43, Share::Partial)));
        let third = share(&[("Go", 40), ("TypeScript", 31), ("Rust", 30)]).unwrap_err();
        assert!(third.starts_with("not mainly Rust (Rust is 29% of the code"), "{third}");
        assert!(third.contains("larger: Go, TypeScript"), "{third}");
        assert!(share(&[("TypeScript", 75), ("Rust", 25)]).is_err());
        let scattered = [
            ("Rust", 20),
            ("C", 10),
            ("Go", 10),
            ("Zig", 10),
            ("Lua", 10),
            ("Nix", 10),
        ];
        assert!(share(&scattered).is_err());
        assert!(share(&[("C", 10)]).is_err());
        assert!(share(&[]).is_err());
    }

    #[test]
    fn an_app_is_rust_unless_its_manifest_names_a_listed_language() {
        let languages = Languages::parse(LANGUAGES).unwrap();
        let name = |m: &Manifest| languages.of(m).map(|l| l.name.clone());
        assert_eq!(name(&manifest("ripgrep", None)).unwrap(), "Rust");
        assert_eq!(name(&manifest("zls", Some("Zig"))).unwrap(), "Zig");
        assert!(
            name(&manifest("hugo", Some("Go")))
                .unwrap_err()
                .contains("not in languages.toml")
        );
        assert!(name(&manifest("zls", Some("zig"))).is_err());
    }

    #[test]
    fn a_language_statistics_cannot_tell_apart_needs_a_maintainer() {
        let languages = Languages::parse(LANGUAGES).unwrap();
        assert_eq!(
            languages.of(&manifest("ripgrep", Some("Rattle"))).unwrap_err(),
            "not confirmed as written in Rattle: a maintainer adds it to `confirmed` in languages.toml"
        );
        let rattle = languages.of(&manifest("bob", Some("Rattle"))).unwrap();
        let mostly_tests = langs(&[("Python", 60), ("C", 25), ("Rattle", 15)]);
        assert_eq!(rattle.share(&mostly_tests), Ok((15, Share::Partial)));
        assert!(rattle.share(&langs(&[("Python", 60)])).is_err());
    }

    #[test]
    fn files_github_does_not_count_are_added_to_the_language() {
        let languages = Languages::parse(LANGUAGES).unwrap();
        let rattle = languages.of(&manifest("bob", Some("Rattle"))).unwrap();
        let files = [("src/main.rt".into(), 60), ("a.rtf".into(), 500), ("rt".into(), 500)];
        let tally = rattle.tally(langs(&[("Rust", 20), ("Python", 20)]), &files);
        assert_eq!(tally, langs(&[("Rattle", 80), ("Python", 20)]));
        let counted_by_github = rattle.tally(langs(&[("Rattle", 60), ("Rust", 20)]), &files);
        assert_eq!(counted_by_github, langs(&[("Rattle", 80)]));
    }

    #[derive(Deserialize)]
    struct SharedCase {
        why: String,
        language: Language,
        sizes: BTreeMap<String, u64>,
        files: Vec<(String, u64)>,
        percent: Option<u8>,
        listed: bool,
    }

    #[test]
    fn the_app_suggestions_check_and_the_registry_agree_on_a_share() {
        let cases: Vec<SharedCase> = serde_json::from_str(include_str!("../tests/language-shares.json")).unwrap();
        for case in cases {
            let share = case.language.share(&case.language.tally(case.sizes, &case.files));
            assert_eq!(share.is_ok(), case.listed, "{}", case.why);
            assert_eq!(share.ok().map(|(percent, _)| percent), case.percent, "{}", case.why);
        }
    }

    #[test]
    fn a_languages_file_with_a_mistake_is_refused() {
        for (from, to, why) in [
            ("\"Zig\"", "\"Rust\"", "listed twice"),
            ("\"Zig\"", "\"Rattle\"", "listed twice"),
            ("\"Zig\"", "\"C++\"", "one word"),
            ("A systems language.", " ", "`about` is empty"),
            ("extensions", "extension", "unknown field"),
        ] {
            let error = Languages::parse(&LANGUAGES.replacen(from, to, 1))
                .unwrap_err()
                .to_string();
            assert!(error.contains(why), "{error}");
        }
    }

    pub(crate) fn with_zig_app() -> crate::registry::Index {
        let bundled = crate::registry::bundled();
        let mut index = crate::registry::Index::parse(bundled.as_bytes()).unwrap();
        let mut app = index.app("just").unwrap().clone();
        app.manifest.id = "zig-app".into();
        app.manifest.name = "Zigzagger".into();
        app.manifest.alternatives_to.clear();
        app.meta.language = Some("Zig".into());
        index.sections = vec![Section {
            language: "Zig".into(),
            about: "Fast, light apps.".into(),
            warning: None,
            apps: vec![app],
        }];
        index
    }
}
