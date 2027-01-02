use crate::assets::Format;
use crate::install::{Action, Plan};
use crate::manifest::{is_valid_binary, is_valid_id};
use crate::paths::Paths;
use crate::receipts::{self, Method, Receipt};
use crate::registry::{App, Index};
use crate::replace::{self, Mode};
use crate::{Error, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    version: u8,
    apps: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    replace: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retire: Vec<String>,
}

fn portable(r: &Receipt) -> bool {
    !matches!(r.method, Method::Assisted { .. }) && r.may_be_the_users().is_none()
}

fn related(index: &Index, app: &App, name: &str) -> bool {
    index
        .incumbents
        .iter()
        .any(|i| i.commands.iter().any(|c| c == name) && app.alternative_to(i).is_some())
}

pub fn export(index: &Index, installed: &[Receipt]) -> Result<(String, usize, usize)> {
    let mut apps = Vec::new();
    let mut stale = 0;
    for r in installed.iter().filter(|r| portable(r)) {
        let Some(app) = index.app(&r.id) else { continue };
        if index.block(app.id(), None, None).is_some() {
            continue;
        }
        let mut entry = Entry {
            id: r.id.clone(),
            replace: Vec::new(),
            retire: Vec::new(),
        };
        for t in &r.replaces {
            if !related(index, app, &t.command) {
                stale += 1;
                continue;
            }
            match t.mode {
                Mode::Redirect => entry.replace.push(t.command.clone()),
                Mode::Retire => entry.retire.push(t.command.clone()),
            }
        }
        entry.replace.sort();
        entry.retire.sort();
        apps.push(entry);
    }
    apps.sort_by(|a, b| a.id.cmp(&b.id));
    let skipped = installed.len() - apps.len();
    let profile = Profile { version: 1, apps };
    profile.check()?;
    Ok((toml::to_string_pretty(&profile)?, skipped, stale))
}

// EXTERNAL: `>` in Windows PowerShell 5.1 writes UTF-16 with a byte order mark.
fn decode(bytes: &[u8]) -> Option<String> {
    let unit: fn([u8; 2]) -> u16 = match bytes {
        [0xFF, 0xFE, ..] => u16::from_le_bytes,
        [0xFE, 0xFF, ..] => u16::from_be_bytes,
        _ => {
            let text = std::str::from_utf8(bytes).ok()?;
            return Some(text.strip_prefix('\u{FEFF}').unwrap_or(text).to_owned());
        }
    };
    let (units, []) = bytes[2..].as_chunks::<2>() else {
        return None;
    };
    String::from_utf16(&units.iter().copied().map(unit).collect::<Vec<_>>()).ok()
}

impl Profile {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let text = decode(bytes).ok_or_else(|| Error::new("expected a UTF-8 or UTF-16 profile"))?;
        Self::parse(&text)
    }

    fn parse(text: &str) -> Result<Self> {
        let profile: Self = toml::from_str(text)
            .map_err(|_| Error::new("invalid Rustyard profile. Check the TOML fields and types"))?;
        profile.check()?;
        Ok(profile)
    }

    fn check(&self) -> Result<()> {
        if self.version != 1 {
            bail!("unsupported Rustyard profile version {}", self.version);
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for entry in &self.apps {
            if !is_valid_id(&entry.id) || !ids.insert(&entry.id) {
                bail!("invalid or repeated app id in the profile");
            }
            for name in entry.replace.iter().chain(&entry.retire) {
                if !is_valid_binary(name) || !names.insert(name.to_ascii_lowercase()) {
                    bail!("invalid or repeated command in the profile for {}", entry.id);
                }
            }
        }
        Ok(())
    }
}

pub struct Changes {
    pub install: Vec<String>,
    pub replacements: Vec<(String, Mode, Vec<String>)>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.install.is_empty() && self.replacements.is_empty()
    }

    pub fn for_each_install(
        &mut self,
        mut prepare: impl FnMut(&str) -> Result<Plan>,
        mut apply: impl FnMut(&Plan) -> Result<bool>,
    ) -> Result<()> {
        let mut plans = Vec::new();
        for id in &self.install {
            let plan = prepare(id)?;
            let commands = self.replacements.iter().any(|(owner, ..)| owner == id);
            check_plan(&plan, commands)?;
            plans.push(plan);
        }
        for plan in plans {
            if !apply(&plan)? {
                self.replacements.retain(|(owner, ..)| *owner != plan.id);
            }
        }
        Ok(())
    }
}

pub fn changes(index: &Index, installed: &[Receipt], profile: Profile) -> Result<Changes> {
    let found = if profile
        .apps
        .iter()
        .any(|e| !e.replace.is_empty() || !e.retire.is_empty())
    {
        crate::oxidize::scan(index)
    } else {
        Vec::new()
    };
    let mut changes = Changes {
        install: Vec::new(),
        replacements: Vec::new(),
    };
    for entry in profile.apps {
        let Some(app) = index.app(&entry.id) else {
            bail!(
                "unknown app in the profile: {}. Remove it from the profile, or refresh the registry with rustyard sync",
                entry.id
            );
        };
        if entry
            .replace
            .iter()
            .chain(&entry.retire)
            .any(|name| !related(index, app, name))
        {
            bail!("the profile requests an unrelated command for {}", entry.id);
        }
        let here = installed.iter().find(|r| r.id == entry.id);
        check_block(index, app, here)?;
        let commands = !entry.replace.is_empty() || !entry.retire.is_empty();
        if commands && app.manifest.gui && app.manifest.binaries.is_empty() {
            bail!("{} has no declared terminal command for this profile", entry.id);
        }
        if here.is_none() {
            changes.install.push(entry.id.clone());
        }
        for (mode, mut names) in [(Mode::Redirect, entry.replace), (Mode::Retire, entry.retire)] {
            if let Some(r) = here {
                names.retain(|name| !r.replaces.iter().any(|t| t.command == *name && t.mode == mode));
            }
            if names.is_empty() {
                continue;
            }
            check_names(installed, app, &names, here)?;
            for name in &names {
                if !found
                    .iter()
                    .any(|f| f.commands.contains(name) && f.alternatives.iter().any(|(a, ..)| a.id() == entry.id))
                {
                    bail!(
                        "{} cannot replace {name} on this computer. Check your profile",
                        entry.id
                    );
                }
            }
            changes.replacements.push((entry.id.clone(), mode, names));
        }
    }
    Ok(changes)
}

fn check_plan(plan: &Plan, commands: bool) -> Result<()> {
    if !plan.is_automatic() || plan.adopts() {
        bail!("a profile cannot adopt an existing package or run a system installer");
    }
    if matches!(plan.action, Action::Build(_)) {
        bail!(
            "{} has to be built from source here, so install it by itself",
            plan.name
        );
    }
    if commands
        && matches!(
            plan.action,
            Action::Download {
                format: Format::Dmg,
                ..
            }
        )
    {
        bail!("this download cannot take over a command from the profile");
    }
    Ok(())
}

fn check_block(index: &Index, app: &App, here: Option<&Receipt>) -> Result<()> {
    let version = here.map(|r| r.version.as_str());
    if index
        .block(app.id(), version, here.and_then(|r| r.sha256.as_deref()))
        .is_some()
    {
        bail!("the registry blocks {} in this profile", app.id());
    }
    Ok(())
}

fn check_names(installed: &[Receipt], app: &App, names: &[String], here: Option<&Receipt>) -> Result<()> {
    if here.is_some_and(|r| !portable(r) || !crate::replace::can_take_over(r, app)) {
        bail!("{} cannot take over a command from this profile", app.id());
    }
    for name in names {
        if let Some(owner) = installed.iter().find(|r| {
            r.replaces
                .iter()
                .any(|t| t.command.eq_ignore_ascii_case(name) && (r.id != app.id() || t.command != *name))
        }) {
            bail!("the profile would take {name} away from {}", owner.id);
        }
    }
    Ok(())
}

pub fn installed(paths: &Paths) -> Result<Vec<Receipt>> {
    let (installed, bad) = receipts::scan(paths);
    if let Some(file) = bad.first() {
        bail!("cannot use a profile while {} is unreadable", file.display());
    }
    Ok(installed)
}

pub fn apply(index: &Index, paths: &Paths, app: &App, names: &[String], mode: Mode) -> Result<replace::Applied> {
    let current = installed(paths)?;
    let Some(r) = current.iter().find(|r| r.id == app.id()) else {
        bail!("{} is no longer installed", app.id());
    };
    check_block(index, app, Some(r))?;
    check_names(&current, app, names, Some(r))?;
    replace::apply_to(paths, app, names, mode, std::slice::from_ref(r))
}

#[cfg(test)]
fn download(id: &str, format: Format) -> Plan {
    Plan {
        id: id.into(),
        name: "Tool".into(),
        version: "1".into(),
        action: Action::Download {
            url: String::new(),
            file_name: String::new(),
            size: 1,
            format,
            check: crate::install::Check::default(),
        },
        verification: crate::receipts::Verification::GithubDigest,
        notes: Vec::new(),
        elevated: false,
    }
}

#[test]
fn a_profile_is_read_in_every_encoding_a_shell_writes() {
    let text = "version = 1\r\n[[apps]]\r\nid = 'eza'\r\n";
    let marked = || std::iter::once(0xFEFF).chain(text.encode_utf16());
    let little: Vec<u8> = marked().flat_map(u16::to_le_bytes).collect();
    let big: Vec<u8> = marked().flat_map(u16::to_be_bytes).collect();
    for bytes in [text.into(), format!("\u{FEFF}{text}").into_bytes(), little.clone(), big] {
        assert_eq!(Profile::read(&bytes).unwrap().apps[0].id, "eza", "{bytes:?}");
    }
    for bytes in [&little[..little.len() - 1], b"\xFF\xFE\x00\xD8", b"\xC3"] {
        let err = Profile::read(bytes).err().unwrap();
        assert!(err.to_string().contains("UTF-16"), "{err}");
    }
}

#[test]
fn profile_commands_require_a_managed_terminal_target() {
    let plan = |format| download("tool", format);
    assert!(check_plan(&plan(Format::Installer), false).is_err());
    assert!(check_plan(&plan(Format::Dmg), true).is_err());
    assert!(check_plan(&plan(Format::Dmg), false).is_ok());
    assert!(check_plan(&plan(Format::Zip), true).is_ok());
}

#[test]
fn declining_an_install_skips_only_that_apps_commands() {
    let mut plan = Changes {
        install: vec!["bat".into(), "eza".into(), "fd".into()],
        replacements: vec![
            ("bat".into(), Mode::Redirect, vec!["cat".into()]),
            ("eza".into(), Mode::Retire, vec!["ls".into()]),
        ],
    };
    let mut asked = Vec::new();
    plan.for_each_install(
        |id| Ok(download(id, Format::Zip)),
        |plan| {
            asked.push(plan.id.clone());
            Ok(plan.id != "eza")
        },
    )
    .unwrap();
    assert_eq!(asked, ["bat", "eza", "fd"]);
    assert_eq!(plan.replacements.len(), 1);
    assert_eq!(plan.replacements[0].0, "bat");
}
