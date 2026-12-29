use crate::paths::Paths;
use crate::pkgmgr::Manager;
use crate::{Result, bail, registry};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Locale {
    #[default]
    En,
    ZhCn,
    Ja,
    Ru,
    Tr,
    Uk,
    Vi,
}

impl Locale {
    pub const ALL: [Locale; 7] = [
        Locale::En,
        Locale::ZhCn,
        Locale::Ja,
        Locale::Ru,
        Locale::Tr,
        Locale::Uk,
        Locale::Vi,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::ZhCn => "zh-CN",
            Locale::Ja => "ja",
            Locale::Ru => "ru",
            Locale::Tr => "tr",
            Locale::Uk => "uk",
            Locale::Vi => "vi",
        }
    }

    pub fn native_name(self) -> &'static str {
        match self {
            Locale::En => "English",
            Locale::ZhCn => "简体中文",
            Locale::Ja => "日本語",
            Locale::Ru => "Русский",
            Locale::Tr => "Türkçe",
            Locale::Uk => "Українська",
            Locale::Vi => "Tiếng Việt",
        }
    }

    /// Maps a POSIX or BCP 47 language tag (such as `zh_CN.UTF-8` or `ja-JP`)
    /// to a supported locale. Traditional Chinese tags return `None` until a
    /// Traditional Chinese catalog exists.
    pub fn from_tag(tag: &str) -> Option<Locale> {
        let stripped = tag.trim().split(['.', '@']).next().unwrap_or("");
        if stripped.is_empty() {
            return None;
        }
        let normalized = stripped.replace('_', "-").to_ascii_lowercase();
        if matches!(normalized.as_str(), "c" | "posix") {
            return None;
        }
        let mut parts = normalized.split('-');
        match parts.next()? {
            "en" => Some(Locale::En),
            "ja" => Some(Locale::Ja),
            "ru" => Some(Locale::Ru),
            "tr" => Some(Locale::Tr),
            "uk" => Some(Locale::Uk),
            "vi" => Some(Locale::Vi),
            "zh" => {
                let traditional = parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo"));
                if traditional { None } else { Some(Locale::ZhCn) }
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguageChoice {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "ja")]
    Ja,
    #[serde(rename = "ru")]
    Ru,
    #[serde(rename = "tr")]
    Tr,
    #[serde(rename = "uk")]
    Uk,
    #[serde(rename = "vi")]
    Vi,
}

impl LanguageChoice {
    pub const ALL: [LanguageChoice; 8] = [
        LanguageChoice::System,
        LanguageChoice::En,
        LanguageChoice::ZhCn,
        LanguageChoice::Ja,
        LanguageChoice::Ru,
        LanguageChoice::Tr,
        LanguageChoice::Uk,
        LanguageChoice::Vi,
    ];

    pub fn resolve(self, system: Locale) -> Locale {
        match self {
            LanguageChoice::System => system,
            LanguageChoice::En => Locale::En,
            LanguageChoice::ZhCn => Locale::ZhCn,
            LanguageChoice::Ja => Locale::Ja,
            LanguageChoice::Ru => Locale::Ru,
            LanguageChoice::Tr => Locale::Tr,
            LanguageChoice::Uk => Locale::Uk,
            LanguageChoice::Vi => Locale::Vi,
        }
    }

    pub fn from_key(key: &str) -> Option<LanguageChoice> {
        if key.trim().eq_ignore_ascii_case("system") {
            return Some(LanguageChoice::System);
        }
        Locale::from_tag(key).map(|locale| match locale {
            Locale::En => LanguageChoice::En,
            Locale::ZhCn => LanguageChoice::ZhCn,
            Locale::Ja => LanguageChoice::Ja,
            Locale::Ru => LanguageChoice::Ru,
            Locale::Tr => LanguageChoice::Tr,
            Locale::Uk => LanguageChoice::Uk,
            Locale::Vi => LanguageChoice::Vi,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: ThemeChoice,
    #[serde(
        default,
        skip_serializing_if = "is_system_language",
        deserialize_with = "known_language"
    )]
    pub language: LanguageChoice,
    #[serde(deserialize_with = "current_registry_url")]
    pub registry_url: String,
    /// Allow installing through package managers already on this machine
    /// (Homebrew, WinGet, Scoop, Flatpak, Cargo, ...) when no direct
    /// download fits. Rustyard never installs a package manager itself.
    pub use_package_managers: bool,
    /// Install through this package manager when it has the application.
    /// `None`: direct downloads first. Applications that are already
    /// installed stay with whatever installed them.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "known_manager")]
    pub install_with: Option<Manager>,
    /// Applications (by id) updated without asking, when the update is a
    /// verified portable download that needs no administrator rights.
    /// Off for every application unless the user turns it on.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub auto_update: BTreeSet<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub start_menu_answered: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub star_asked: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub oxidize_seen: bool,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden_programs: BTreeSet<String>,
    /// Set when config.toml holds settings that were neither loaded nor kept.
    /// Only `load_noting` can set it; visible so `..Config::default()` works.
    #[doc(hidden)]
    #[serde(skip)]
    pub unsaved: Unsaved,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unsaved(Option<Why>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    NotOpened,
    NotKept,
}

fn is_system_language(choice: &LanguageChoice) -> bool {
    *choice == LanguageChoice::System
}

// EXTERNAL: a config saved by a newer Rustyard may name a language this version does not know.
fn known_language<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<LanguageChoice, D::Error> {
    Ok(LanguageChoice::from_key(&String::deserialize(d)?).unwrap_or(LanguageChoice::System))
}

// EXTERNAL: a config saved by a newer Rustyard may name a manager this version does not know.
fn known_manager<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<Manager>, D::Error> {
    Ok(Manager::from_key(&String::deserialize(d)?))
}

// EXTERNAL: shipped Rustyard versions wrote the default URL whenever any setting was saved, so a saved old
// default is not a choice the user made.
fn current_registry_url<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<String, D::Error> {
    let url = String::deserialize(d)?;
    Ok(if url == registry::LEGACY_URL {
        registry::DEFAULT_URL.to_string()
    } else {
        url
    })
}

pub(crate) fn keep(file: &Path, bytes: &[u8]) -> std::result::Result<PathBuf, (PathBuf, std::io::Error)> {
    use std::io::Write;
    let mut n = 1;
    loop {
        let bad = file.with_extension(if n == 1 {
            "toml.bad".to_string()
        } else {
            format!("toml.bad{n}")
        });
        match std::fs::File::create_new(&bad) {
            Ok(mut f) => {
                let written = f.write_all(bytes).and_then(|()| f.sync_all());
                drop(f);
                if let Err(e) = written {
                    let _ = std::fs::remove_file(&bad);
                    return Err((bad, e));
                }
                return Ok(bad);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => match std::fs::read(&bad) {
                Ok(kept) if kept == bytes => return Ok(bad),
                Ok(_) => n += 1,
                Err(e) => return Err((bad, e)),
            },
            Err(e) => return Err((bad, e)),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            theme: ThemeChoice::System,
            language: LanguageChoice::System,
            registry_url: registry::DEFAULT_URL.to_string(),
            use_package_managers: true,
            install_with: None,
            auto_update: BTreeSet::new(),
            start_menu_answered: false,
            star_asked: false,
            oxidize_seen: false,
            hidden_programs: BTreeSet::new(),
            unsaved: Unsaved(None),
        }
    }
}

impl Config {
    pub fn load(paths: &Paths) -> Config {
        Config::load_noting(paths).0
    }

    /// Like `load`, plus what to tell the user when config.toml did not read.
    pub fn load_noting(paths: &Paths) -> (Config, Option<String>) {
        let bytes = match std::fs::read(&paths.config_file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Config::default(), None),
            Err(e) => {
                let note = format!(
                    "Your settings in {} could not be opened ({e}), so Rustyard is using default settings. \
                     Changes to settings will not be saved. Restart Rustyard once the file can be opened.",
                    paths.config_file.display()
                );
                return (Config::unsaved(Why::NotOpened), Some(note));
            }
        };
        let parsed = std::str::from_utf8(&bytes).ok().and_then(|t| toml::from_str(t).ok());
        if let Some(config) = parsed {
            return (config, None);
        }
        match keep(&paths.config_file, &bytes) {
            Ok(bad) => {
                let note = format!(
                    "Your settings in {} could not be read, so Rustyard started with default settings. \
                     Your file was kept as {}.",
                    paths.config_file.display(),
                    bad.display()
                );
                (Config::default(), Some(note))
            }
            Err((bad, e)) => {
                let note = format!(
                    "Your settings in {} could not be read, so Rustyard is using default settings. \
                     Changes to settings will not be saved, because your file could not be copied to {} ({e}). \
                     Correct or delete the file, then restart Rustyard.",
                    paths.config_file.display(),
                    bad.display()
                );
                (Config::unsaved(Why::NotKept), Some(note))
            }
        }
    }

    fn unsaved(why: Why) -> Config {
        Config {
            unsaved: Unsaved(Some(why)),
            ..Config::default()
        }
    }

    /// Refused when the user's own settings never loaded: saving would
    /// replace them with defaults.
    pub fn save(&self, paths: &Paths) -> Result<()> {
        let file = paths.config_file.display();
        match self.unsaved.0 {
            Some(Why::NotOpened) => bail!(
                "nothing was saved, because {file} could not be opened when Rustyard started and saving would \
                 replace your settings in it. Restart Rustyard once the file can be opened."
            ),
            Some(Why::NotKept) => bail!(
                "nothing was saved, because {file} could not be read or copied when Rustyard started and saving \
                 would replace what you wrote in it. Correct or delete the file, then restart Rustyard."
            ),
            None => {}
        }
        crate::receipts::write_atomic(&paths.config_file, toml::to_string_pretty(self)?.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_other_versions_are_read() {
        // EXTERNAL: Rustyard 0.3.4 and older wrote no `install_with`.
        let old = "theme = \"dark\"\nuse_package_managers = false\n";
        let c: Config = toml::from_str(old).unwrap();
        assert_eq!((c.install_with, c.use_package_managers), (None, false));
        assert!(!toml::to_string(&c).unwrap().contains("install_with"));

        let chosen = Config {
            install_with: Some(Manager::Winget),
            ..c
        };
        let text = toml::to_string(&chosen).unwrap();
        assert!(text.contains("install_with = \"winget\""));
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), chosen);

        let c: Config = toml::from_str("theme = \"dark\"\ninstall_with = \"someday\"\n").unwrap();
        assert_eq!((c.install_with, c.theme), (None, ThemeChoice::Dark));
    }

    #[test]
    fn a_saved_old_default_registry_url_follows_the_default() {
        let read = |url: &str| toml::from_str::<Config>(&format!("registry_url = \"{url}\"\n")).unwrap();
        assert_eq!(read(registry::LEGACY_URL).registry_url, registry::DEFAULT_URL);
        assert_eq!(read(registry::DEFAULT_URL).registry_url, registry::DEFAULT_URL);
        let own = "https://example.com/mirror/index.json";
        assert_eq!(read(own).registry_url, own);
        assert_eq!(Config::default().registry_url, registry::DEFAULT_URL);
    }

    #[test]
    fn locale_tags_parse_supported_languages_and_skip_traditional_chinese() {
        for (tag, expected) in [
            ("en", Some(Locale::En)),
            ("en-US", Some(Locale::En)),
            ("en_GB.UTF-8", Some(Locale::En)),
            ("zh", Some(Locale::ZhCn)),
            ("zh-CN", Some(Locale::ZhCn)),
            ("zh_CN.UTF-8", Some(Locale::ZhCn)),
            ("zh-Hans-CN", Some(Locale::ZhCn)),
            ("zh-SG", Some(Locale::ZhCn)),
            ("zh-TW", None),
            ("zh-Hant-HK", None),
            ("zh_MO.UTF-8", None),
            ("ja", Some(Locale::Ja)),
            ("ja-JP", Some(Locale::Ja)),
            ("ru", Some(Locale::Ru)),
            ("RU", Some(Locale::Ru)),
            ("ru-RU", Some(Locale::Ru)),
            ("ru_RU.UTF-8", Some(Locale::Ru)),
            ("ru-KZ", Some(Locale::Ru)),
            ("tr", Some(Locale::Tr)),
            ("TR", Some(Locale::Tr)),
            ("tr-TR", Some(Locale::Tr)),
            ("tr_TR.UTF-8", Some(Locale::Tr)),
            ("uk", Some(Locale::Uk)),
            ("uk-UA", Some(Locale::Uk)),
            ("uk_UA.UTF-8", Some(Locale::Uk)),
            ("vi", Some(Locale::Vi)),
            ("vi-VN", Some(Locale::Vi)),
            ("vi_VN.UTF-8", Some(Locale::Vi)),
            ("ruby", None),
            ("ja_JP.UTF-8@variant", Some(Locale::Ja)),
            ("fr-FR", None),
            ("C", None),
            ("POSIX", None),
            ("", None),
        ] {
            assert_eq!(Locale::from_tag(tag), expected, "{tag}");
        }
    }

    #[test]
    fn language_choice_round_trips_and_tolerates_unknown_values() {
        let default = Config::default();
        assert_eq!(default.language, LanguageChoice::System);
        assert!(!toml::to_string(&default).unwrap().contains("language"));

        for (choice, expected_key) in [
            (LanguageChoice::En, "en"),
            (LanguageChoice::ZhCn, "zh-CN"),
            (LanguageChoice::Ja, "ja"),
            (LanguageChoice::Ru, "ru"),
            (LanguageChoice::Tr, "tr"),
            (LanguageChoice::Uk, "uk"),
            (LanguageChoice::Vi, "vi"),
        ] {
            let cfg = Config {
                language: choice,
                ..default.clone()
            };
            let text = toml::to_string(&cfg).unwrap();
            assert!(text.contains(&format!("language = \"{expected_key}\"")), "{text}");
            assert_eq!(toml::from_str::<Config>(&text).unwrap().language, choice);
        }

        let old: Config = toml::from_str("theme = \"dark\"\n").unwrap();
        assert_eq!(old.language, LanguageChoice::System);

        let future: Config = toml::from_str("language = \"fr\"\n").unwrap();
        assert_eq!(future.language, LanguageChoice::System);

        assert!(toml::from_str::<Config>("language = 123\n").is_err());
        assert_eq!(LanguageChoice::System.resolve(Locale::Ja), Locale::Ja);
        assert_eq!(LanguageChoice::ZhCn.resolve(Locale::Ja), Locale::ZhCn);
    }
}

#[cfg(test)]
mod bad_file_tests;
