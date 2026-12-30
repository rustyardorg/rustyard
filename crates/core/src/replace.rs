use crate::config::Config;
use crate::manifest::Relation;
use crate::paths::Paths;
use crate::pkgmgr::which;
use crate::receipts::{self, Method, Receipt};
use crate::registry::{self, App};
use crate::{Error, Result, bail, io_at};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    Redirect,
    /// The old name stops working and points to the new one.
    Retire,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Takeover {
    pub command: String,
    pub mode: Mode,
    /// What the new app is started with: a path, or a name on PATH.
    pub program: String,
}

impl Takeover {
    fn new_name(&self) -> String {
        Path::new(&self.program)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.program.clone())
    }
}

const MARKER: &str = "# Rustyard: replaced program names";
const CREATED: &str = "# Created by Rustyard, which deletes this file again when you undo every replace.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Sh,
    Fish,
    PowerShell,
}

struct Profile {
    family: Family,
    file: PathBuf,
}

fn generated(paths: &Paths, family: Family) -> PathBuf {
    paths.data.join(match family {
        Family::Sh => "replace.sh",
        Family::Fish => "replace.fish",
        Family::PowerShell => "replace.ps1",
    })
}

fn launch_command(r: &Receipt, app: &App) -> Result<String> {
    let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().into_owned());
    let main = r.launch.as_deref().and_then(stem);
    if let Some(p) = r.executables.iter().find(|p| stem(p) == main).or(r.executables.first()) {
        return Ok(p.to_string_lossy().into_owned());
    }
    if let Method::Package { .. } = r.method {
        return Ok(package_command(r, Some(app)));
    }
    bail!(
        "{} does not install a terminal command, so an old name cannot open it",
        r.name
    )
}

fn package_command(r: &Receipt, app: Option<&App>) -> String {
    app.and_then(|a| a.manifest.binaries.first()).unwrap_or(&r.id).clone()
}

/// How the app relates to the programs whose names [`names`] takes over;
/// `None` when there are no names to take over.
pub fn relation<'a>(found: impl Iterator<Item = (Relation, &'a [String])> + Clone) -> Option<Relation> {
    [Relation::Direct, Relation::Partial].into_iter().find(|wanted| {
        found
            .clone()
            .any(|(rel, commands)| rel == *wanted && !commands.is_empty())
    })
}

/// The old names to take over, given how the app relates to each program
/// found here and the names that program has. Partial alternatives only
/// count when no direct one has a name.
pub fn names<'a>(found: impl Iterator<Item = (Relation, &'a [String])> + Clone) -> Vec<String> {
    let wanted = relation(found.clone());
    found
        .filter(|(rel, _)| Some(*rel) == wanted)
        .flat_map(|(_, commands)| commands.iter().cloned())
        .collect()
}

pub fn can_take_over(r: &Receipt, app: &App) -> bool {
    launch_command(r, app).is_ok()
}

pub(crate) fn refresh(r: &mut Receipt, app: &App) -> bool {
    if r.replaces.is_empty() {
        return false;
    }
    let Ok(program) = launch_command(r, app) else {
        return false;
    };
    let moved = r.replaces.iter().any(|t| t.program != program);
    for t in &mut r.replaces {
        t.program.clone_from(&program);
    }
    moved
}

/// What [`apply`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// In words, for the user.
    pub said: String,
    /// A shell here does not run the script with the new names; `said` tells why.
    pub blocked: bool,
}

/// Let the installed `app` take over `commands`. A name belongs to one app at a time; the latest choice wins.
pub fn apply(paths: &Paths, app: &App, commands: &[String], mode: Mode) -> Result<Applied> {
    refuse_while_unreadable(paths)?;
    apply_to(paths, app, commands, mode, &receipts::load_all(paths))
}

pub(crate) fn apply_to(
    paths: &Paths,
    app: &App,
    commands: &[String],
    mode: Mode,
    before_all: &[Receipt],
) -> Result<Applied> {
    let Some(mut r) = before_all.iter().find(|r| r.id == app.id()).cloned() else {
        bail!("{} is not installed", app.manifest.name);
    };
    let program = launch_command(&r, app)?;
    let commands: Vec<&String> = commands
        .iter()
        .filter(|c| crate::manifest::is_valid_binary(c))
        .collect();
    if commands.is_empty() {
        bail!("{} has nothing to replace on this computer", app.manifest.name);
    }
    for mut other in before_all.iter().cloned() {
        let before = other.replaces.len();
        other.replaces.retain(|t| !commands.contains(&&t.command));
        if other.id != r.id && other.replaces.len() != before {
            receipts::save(paths, &other)?;
        }
    }
    r.replaces.retain(|t| !commands.contains(&&t.command));
    r.replaces.extend(commands.iter().map(|c| Takeover {
        command: c.to_string(),
        mode,
        program: program.clone(),
    }));
    receipts::save(paths, &r)?;
    let names = quoted(commands.iter().map(|c| c.as_str()));
    let new = r.replaces[r.replaces.len() - 1].new_name();
    let blocked = match sync(paths) {
        Ok(b) => b,
        Err(e) => {
            for r in before_all {
                receipts::save(paths, r)?;
            }
            let _ = sync(paths);
            return Err(e);
        }
    };
    let effect = match mode {
        Mode::Redirect => format!("In new terminals, {names} now opens {}.", r.name),
        Mode::Retire => format!("In new terminals, {names} is retired; use `{new}` instead."),
    };
    Ok(Applied {
        blocked: blocked.is_some(),
        said: blocked.unwrap_or(effect),
    })
}

pub fn restore(paths: &Paths, id: &str) -> Result<String> {
    refuse_while_unreadable(paths)?;
    let Some(mut r) = receipts::load(paths, id) else {
        bail!("`{id}` is not installed");
    };
    if r.replaces.is_empty() {
        bail!("{} has not replaced anything", r.name);
    }
    let names = quoted(r.replaces.iter().map(|t| t.command.as_str()));
    let before = std::mem::take(&mut r.replaces);
    receipts::save(paths, &r)?;
    if let Err(e) = sync(paths) {
        return Err(recover_restore(paths, r, before, e));
    }
    Ok(format!(
        "In new terminals, {names} opens the original again. {} is still installed.",
        r.name
    ))
}

fn recover_restore(paths: &Paths, mut r: Receipt, mut before: Vec<Takeover>, error: Error) -> Error {
    let (all, bad) = receipts::scan(paths);
    if let Some(file) = bad.first() {
        return Error::new(format!(
            "{error}. Could not put the old names back because {} could not be read",
            file.display()
        ));
    }
    if !all.contains(&r) {
        return error;
    }
    before.retain(|old| !all.iter().flat_map(|r| &r.replaces).any(|t| t.command == old.command));
    if before.is_empty() {
        return error;
    }
    r.replaces = before;
    if let Err(e) = receipts::save(paths, &r) {
        return Error::new(format!("{error}. Could not put the old names back: {e}"));
    }
    let _ = sync(paths);
    error
}

fn quoted<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
}

pub fn refuse_while_unreadable(paths: &Paths) -> Result<()> {
    match unreadable_note(paths) {
        Some(note) => bail!(
            "{note} To change them, first move what could not be read somewhere else. \
             Rustyard then no longer knows that app or its old names."
        ),
        None => Ok(()),
    }
}

pub fn unreadable_note(paths: &Paths) -> Option<String> {
    unreadable_names(paths).map(|what| format!("{what}, so no old name was added or removed."))
}

pub fn uninstall_note(paths: &Paths, app_name: &str) -> Option<String> {
    unreadable_names(paths).map(|what| format!("{what}, so only the old names of {app_name} were given back."))
}

/// Whether a script has an old name that goes with the uninstalled `r`.
pub fn has_names(paths: &Paths, r: &Receipt) -> bool {
    let (gone, others) = (gone(paths, r), takeovers(paths));
    [Family::Sh, Family::Fish, Family::PowerShell]
        .into_iter()
        .any(|f| fs::read_to_string(generated(paths, f)).is_ok_and(|s| without(f, &s, &gone, &others) != s))
}

fn without(family: Family, script: &str, gone: &[Takeover], others: &[Takeover]) -> String {
    edited(family, script, |name, text| {
        (!goes(gone, others, family, name, text)).then(|| text.to_string())
    })
}

pub(crate) fn left_note(paths: &Paths, r: &Receipt, why: &Error, stays: bool) -> (bool, String) {
    let profiles = (!paths.isolated).then(|| profiles_to_check(dirs::document_dir()));
    left_note_in(paths, r, why, stays, profiles.as_deref())
}

fn profiles_to_check(docs: Option<PathBuf>) -> Vec<Profile> {
    let mut all: Vec<Profile> = profiles_here().into_iter().map(|(p, _)| p).collect();
    if let (true, Some(docs)) = (cfg!(windows), docs) {
        all.extend(powershells(&docs).map(|(_, file)| Profile {
            family: Family::PowerShell,
            file,
        }));
    }
    all
}

fn powershells(docs: &Path) -> [(&'static str, PathBuf); 2] {
    [("powershell", "WindowsPowerShell"), ("pwsh", "PowerShell")]
        .map(|(exe, dir)| (exe, docs.join(dir).join("profile.ps1")))
}

fn left_note_in(paths: &Paths, r: &Receipt, why: &Error, stays: bool, profiles: Option<&[Profile]>) -> (bool, String) {
    let unreadable = unreadable_names(paths);
    let (gone, others) = (gone(paths, r), takeovers(paths));
    let (mut with_names, mut unknown) = (Vec::new(), Vec::new());
    let (mut scripts, mut outdated, mut locked) = (0, false, false);
    for family in [Family::Sh, Family::Fish, Family::PowerShell] {
        let file = generated(paths, family);
        let loaded = || profiles.is_none_or(|all| all.iter().any(|p| p.family == family && loads(p)));
        match fs::read_to_string(&file) {
            Ok(s) => {
                let named = without(family, &s, &gone, &others) != s;
                let differs = unreadable.is_none() && (others.is_empty() || s != script(family, &others));
                if (differs || named) && loaded() {
                    outdated |= differs;
                    if named {
                        with_names.push(file);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                locked |= file.is_file();
                if loaded() {
                    unknown.push(file);
                }
            }
        }
        scripts += 1;
    }
    let behind = behind(paths);
    let differs = behind || (unreadable.is_none() && locked);
    let left = outdated || !with_names.is_empty() || !unknown.is_empty();
    let mut note = if left {
        format!("An old name may be left in new terminals: {why}.")
    } else {
        format!(
            "No old name of {} is left in new terminals, but a file could not be changed: {why}.",
            r.name
        )
    };
    let own = !r.replaces.is_empty() || !with_names.is_empty();
    if own || unreadable.is_some() {
        with_names.append(&mut unknown);
    }
    let again = (stays && differs).then(|| "open Rustyard again".to_string());
    let by_hand = if !with_names.is_empty() {
        let files: Vec<String> = with_names.iter().map(|f| f.display().to_string()).collect();
        let files = files.join(" and ");
        Some(if own {
            format!("remove Rustyard's lines for {} from {files} yourself", r.name)
        } else {
            format!("remove any line that opens {} from {files} yourself", r.name)
        })
    } else {
        (scripts == 0 && !behind).then(|| "remove Rustyard's line from it yourself".to_string())
    };
    if let Some(todo) = [again, by_hand]
        .into_iter()
        .flatten()
        .reduce(|a, b| format!("{a}, or {b}"))
    {
        note += &format!(" When nothing blocks that file, {todo}.");
    }
    if let Some(what) = unreadable {
        note += &format!(" {what}.");
    }
    (left, note)
}

fn loads(p: &Profile) -> bool {
    has_line(p).unwrap_or(true)
}

fn has_line(p: &Profile) -> std::io::Result<bool> {
    match fs::read(&p.file) {
        // EXTERNAL: a PowerShell profile may be UTF-16, which puts a NUL beside each ASCII character.
        Ok(mut text) => {
            text.retain(|b| *b != 0);
            Ok(String::from_utf8_lossy(&text).contains(MARKER))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn unreadable_names(paths: &Paths) -> Option<String> {
    let files = receipts::unreadable(paths);
    if files.contains(&paths.receipts) {
        return Some(format!(
            "The receipts folder {} could not be read",
            paths.receipts.display()
        ));
    }
    let n = files.len();
    let s = if n == 1 { "" } else { "s" };
    let names: Vec<String> = files
        .iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy();
            Some(match receipts::misfiled_hint(p) {
                Some(hint) => format!("{name} ({hint})"),
                None => name.into_owned(),
            })
        })
        .collect();
    (n > 0).then(|| {
        format!(
            "{n} receipt{s} in {} could not be read ({})",
            paths.receipts.display(),
            names.join(", ")
        )
    })
}

fn takeovers(paths: &Paths) -> Vec<Takeover> {
    receipts::load_all(paths).into_iter().flat_map(|r| r.replaces).collect()
}

fn is_native(family: Family) -> bool {
    (family == Family::PowerShell) == cfg!(windows)
}

/// Whether the generated scripts differ from the receipts, so [`sync`] has work.
/// False while a receipt is unreadable, when `sync` adds and removes no name.
pub fn behind(paths: &Paths) -> bool {
    if !receipts::unreadable(paths).is_empty() {
        return false;
    }
    let takeovers = takeovers(paths);
    [Family::Sh, Family::Fish, Family::PowerShell]
        .into_iter()
        .any(|family| match fs::read(generated(paths, family)) {
            Ok(old) => takeovers.is_empty() || old != script(family, &takeovers).as_bytes(),
            Err(_) => is_native(family) && !takeovers.is_empty(),
        })
}

/// Bring the generated files and profiles in line with the receipts.
/// Returns why replacing cannot take effect yet, if the system prevents it.
pub fn sync(paths: &Paths) -> Result<Option<String>> {
    let here = if paths.isolated { Vec::new() } else { profiles_here() };
    sync_with(paths, here)
}

pub fn check(paths: &Paths) -> Result<(Vec<String>, usize)> {
    let (all, bad) = receipts::scan(paths);
    if let Some(file) = bad.first() {
        bail!("cannot check replacements while {} is unreadable", file.display());
    }
    let mut names = std::collections::BTreeSet::new();
    let mut rows = Vec::new();
    let mut saved = Vec::new();
    for r in all {
        for t in r.replaces {
            if !crate::manifest::is_valid_binary(&t.command) {
                bail!("invalid command in the receipt for {}", r.id);
            }
            let key = if cfg!(windows) {
                t.command.to_ascii_lowercase()
            } else {
                t.command.clone()
            };
            if !names.insert(key) {
                bail!("more than one replacement for {}", t.command);
            }
            let program = Path::new(&t.program);
            let found = if program.is_absolute() {
                crate::pkgmgr::is_executable(program)
            } else {
                crate::manifest::is_valid_binary(&t.program) && which(&t.program).is_some()
            };
            if !found {
                bail!("the program for {} could not be found ({})", t.command, r.id);
            }
            let action = match t.mode {
                Mode::Redirect => "redirected to",
                Mode::Retire => "retired by",
            };
            rows.push(format!("{} {action} {}", t.command, r.id));
            saved.push(t);
        }
    }
    let profiles = if paths.isolated {
        Vec::new()
    } else {
        profiles_here().into_iter().map(|(p, _)| p).collect()
    };
    check_files(paths, &saved, &profiles)?;
    Ok((rows, profiles.len()))
}

fn check_files(paths: &Paths, saved: &[Takeover], profiles: &[Profile]) -> Result<()> {
    for family in [Family::Sh, Family::Fish, Family::PowerShell] {
        let file = generated(paths, family);
        let active = is_native(family) || profiles.iter().any(|p| p.family == family);
        if saved.is_empty() || !active {
            if file.try_exists().map_err(io_at("read", &file))? {
                bail!("{} is no longer needed", file.display());
            }
        } else {
            match fs::read(&file) {
                Ok(bytes) if bytes == script(family, saved).as_bytes() => {}
                Ok(_) => bail!("{} differs from the saved choices", file.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!("{} is missing", file.display()),
                Err(e) => return Err(io_at("read", &file)(e)),
            }
        }
    }
    for profile in profiles {
        if saved.is_empty() {
            if has_line(profile).map_err(io_at("read", &profile.file))? {
                bail!("{} still loads Rustyard", profile.file.display());
            }
        } else {
            let text = match fs::read_to_string(&profile.file) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(io_at("read", &profile.file)(e)),
            };
            let expected = load_line(profile.family, &generated(paths, profile.family));
            let mut lines = text.lines().filter(|l| l.contains(MARKER));
            let Some(line) = lines.next() else {
                let note = if profile.family == Family::PowerShell {
                    " PowerShell's execution policy may prevent Rustyard from adding it."
                } else {
                    ""
                };
                bail!("{} is missing the Rustyard load line.{note}", profile.file.display());
            };
            if line != expected || lines.next().is_some() {
                bail!("{} has a stale or duplicate Rustyard load line", profile.file.display());
            }
        }
    }
    Ok(())
}

fn writing() -> MutexGuard<'static, ()> {
    static WRITING: Mutex<()> = Mutex::new(());
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

fn sync_with(paths: &Paths, here: Vec<(Profile, Allowed)>) -> Result<Option<String>> {
    let any = !takeovers(paths).is_empty();
    let here: Vec<(Profile, bool)> = here
        .into_iter()
        .map(|(p, allowed)| {
            let may_run = p.family != Family::PowerShell || (any && allowed());
            (p, may_run)
        })
        .collect();
    let _writing = writing();
    let takeovers = takeovers(paths);
    if let Some(note) = unreadable_note(paths) {
        edit_scripts(paths, &[], |family, name, old| {
            let new = takeovers.iter().find(|t| t.command == name).map(|t| entry(family, t));
            Some(new.unwrap_or_else(|| old.to_string()))
        })?;
        return Ok(Some(note));
    }
    let mut blocked = None;
    let mut profiles = Vec::new();
    for (p, may_run) in here {
        // EXTERNAL: PowerShell prints an error on every start when a profile exists that its policy forbids.
        if !may_run && !takeovers.is_empty() {
            blocked = Some(BLOCKED.to_string());
            continue;
        }
        profiles.push(p);
    }
    write(paths, &takeovers, &profiles)?;
    Ok(blocked)
}

pub(crate) fn release(paths: &Paths, r: &Receipt) -> Result<bool> {
    let profiles: Vec<Profile> = if paths.isolated {
        Vec::new()
    } else {
        profiles_here().into_iter().map(|(p, _)| p).collect()
    };
    release_in(paths, &gone(paths, r), &profiles)
}

fn gone(paths: &Paths, r: &Receipt) -> Vec<Takeover> {
    let mut programs: Vec<String> = r.executables.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    if let Method::Package { .. } = r.method {
        programs.push(package_command(
            r,
            registry::load(paths, &Config::load(paths).registry_url).app(&r.id),
        ));
    }
    let mut gone = r.replaces.clone();
    gone.extend(programs.into_iter().map(|program| Takeover {
        command: String::new(),
        mode: Mode::Redirect,
        program,
    }));
    gone
}

fn release_in(paths: &Paths, gone: &[Takeover], profiles: &[Profile]) -> Result<bool> {
    let _writing = writing();
    let others = takeovers(paths);
    edit_scripts(paths, profiles, |family, name, old| {
        (!goes(gone, &others, family, name, old)).then(|| old.to_string())
    })
}

/// Takes Rustyard's line out of each profile whose script is gone. `first` is what the
/// first tries said and `said` what the user will read. Returns what to add to that: one
/// note for each profile that cannot be changed.
pub fn clear_lines(paths: &Paths, first: &[String], said: &[String]) -> Vec<String> {
    if paths.isolated {
        return Vec::new();
    }
    let profiles: Vec<Profile> = profiles_here().into_iter().map(|(p, _)| p).collect();
    clear_lines_in(paths, first, said, &profiles)
}

fn clear_lines_in(paths: &Paths, first: &[String], said: &[String], profiles: &[Profile]) -> Vec<String> {
    if !takeovers(paths).is_empty() {
        return Vec::new();
    }
    let tells = |notes: &[String], why: &str| notes.iter().any(|n| n.contains(why));
    let mut out = Vec::new();
    for p in profiles.iter().filter(|p| !generated(paths, p.family).exists()) {
        let line = has_line(p);
        if matches!(line, Ok(false)) {
            continue;
        }
        let Err(why) = edit_profile(&p.file, None) else {
            continue;
        };
        let why = why.to_string();
        let file = p.file.display();
        let tried = tells(first, &format!("{file}:")) || tells(first, &format!("{file} "));
        if tells(said, &why) || (line.is_err() && !tried) {
            continue;
        }
        let is = if line.is_ok() { "is" } else { "may be" };
        out.push(format!(
            "Rustyard's line {is} left in a shell profile, where it loads nothing now: {why}. \
             When nothing blocks that file, remove the line yourself."
        ));
    }
    out
}

fn goes(gone: &[Takeover], others: &[Takeover], family: Family, name: &str, text: &str) -> bool {
    let others_too = || {
        others
            .iter()
            .any(|t| t.command == name && opens(family, name, text, &t.program))
    };
    gone.iter().any(|t| match t.command.as_str() {
        "" => opens(family, name, text, &t.program) && !others_too(),
        command => command == name,
    })
}

fn edit_scripts(
    paths: &Paths,
    profiles: &[Profile],
    change: impl Fn(Family, &str, &str) -> Option<String>,
) -> Result<bool> {
    let mut changed = false;
    let mut done = Vec::new();
    for family in [Family::Sh, Family::Fish, Family::PowerShell] {
        let file = generated(paths, family);
        let old = match fs::read_to_string(&file) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                done.push(Err(io_at("read", &file)(e)));
                continue;
            }
        };
        let new = edited(family, &old, |name, text| change(family, name, text));
        changed |= new != old;
        if new.lines().any(|l| l.starts_with(keyword(family))) {
            if new != old {
                done.push(receipts::write_atomic(&file, new.as_bytes()));
            }
            continue;
        }
        done.push(fs::remove_file(&file).map_err(io_at("remove", &file)));
        for p in profiles.iter().filter(|p| p.family == family) {
            done.push(edit_profile(&p.file, None));
        }
    }
    all(done).map(|()| changed)
}

fn all(done: Vec<Result<()>>) -> Result<()> {
    let failed: Vec<String> = done.into_iter().filter_map(|r| Some(r.err()?.to_string())).collect();
    if failed.is_empty() {
        return Ok(());
    }
    Err(Error::new(failed.join("; ")))
}

fn edited(family: Family, script: &str, change: impl Fn(&str, &str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut helper = "";
    for line in script.split_inclusive('\n') {
        if line.starts_with(HELPER_LINE) {
            helper = line;
            continue;
        }
        let text = format!("{}{line}", std::mem::take(&mut helper));
        match line.strip_prefix(keyword(family)) {
            None => out.push_str(&text),
            Some(rest) => {
                let name = rest.trim_start_matches('\'').split(['=', ';', '\'']).next();
                out.extend(change(name.unwrap_or_default(), &text));
            }
        }
    }
    out
}

fn entry(family: Family, t: &Takeover) -> String {
    script(family, std::slice::from_ref(t)).split_off(script(family, &[]).len())
}

// EXTERNAL: shipped Rustyard versions numbered the PowerShell helpers, so a retired name in an old script
// is known only by its message.
fn opens(family: Family, command: &str, text: &str, program: &str) -> bool {
    let to = |mode| Takeover {
        command: command.into(),
        mode,
        program: program.into(),
    };
    [Mode::Redirect, Mode::Retire]
        .into_iter()
        .any(|m| text == entry(family, &to(m)))
        || text.contains(&ps_quote(&retired(&to(Mode::Retire))))
}

pub const ALLOW_COMMAND: &str = "Set-ExecutionPolicy -Scope CurrentUser RemoteSigned";

const BLOCKED: &str = "Windows PowerShell does not run profile scripts on this computer, so the old name \
    still opens the old program there. To allow your own scripts, run \
    `Set-ExecutionPolicy -Scope CurrentUser RemoteSigned` in PowerShell, then reopen the Rustyard app \
    or run the same `rustyard replace` again.";

/// Whether replacing would work now; `Some` explains what stops it.
pub fn blocked() -> Option<String> {
    profiles_here()
        .iter()
        .any(|(p, allowed)| p.family == Family::PowerShell && !allowed())
        .then(|| BLOCKED.to_string())
}

type Allowed = Box<dyn Fn() -> bool>;

fn profiles_here() -> Vec<(Profile, Allowed)> {
    let mut out: Vec<(Profile, Allowed)> = Vec::new();
    let Some(home) = dirs::home_dir() else { return out };
    let mut add = |family, file, allowed: Allowed| out.push((Profile { family, file }, allowed));
    if cfg!(windows) {
        if let Some(docs) = dirs::document_dir() {
            for (exe, file) in powershells(&docs) {
                if which(exe).is_some() {
                    add(Family::PowerShell, file, Box::new(move || scripts_allowed(exe)));
                }
            }
        }
        if home.join(".bashrc").exists() {
            add(Family::Sh, home.join(".bashrc"), Box::new(|| true));
        }
        return out;
    }
    let dir = |name| std::env::var_os(name).map(PathBuf::from);
    let shells = Shells {
        home,
        shell: std::env::var("SHELL").unwrap_or_default(),
        zdotdir: dir("ZDOTDIR"),
        config: dir("XDG_CONFIG_HOME"),
        macos: cfg!(target_os = "macos"),
    };
    for p in shells.profiles() {
        add(p.family, p.file, Box::new(|| true));
    }
    out
}

struct Shells {
    home: PathBuf,
    shell: String,
    zdotdir: Option<PathBuf>,
    config: Option<PathBuf>,
    macos: bool,
}

impl Shells {
    fn profiles(&self) -> Vec<Profile> {
        let mut out = Vec::new();
        self.bash(&mut out);
        self.zsh(&mut out);
        self.fish(&mut out);
        out
    }

    fn bash(&self, out: &mut Vec<Profile>) {
        let sh = |file| Profile {
            family: Family::Sh,
            file,
        };
        let is_shell = self.shell.ends_with("bash");
        let bashrc = self.home.join(".bashrc");
        let has_bashrc = is_shell || bashrc.exists();
        if has_bashrc {
            out.push(sh(bashrc));
        }
        if !self.macos {
            return;
        }
        // EXTERNAL: terminals on macOS start bash as a login shell, which skips .bashrc.
        let logins = [".bash_profile", ".bash_login", ".profile"].map(|f| self.home.join(f));
        let read = logins.iter().position(|f| f.exists()).unwrap_or(0);
        for (i, file) in logins.into_iter().enumerate() {
            let used = i == read && (is_shell || (i == 0 && file.exists()));
            let loads_bashrc = has_bashrc && runs(&file, ".bashrc");
            let p = sh(file);
            if (used && !loads_bashrc) || has_our_line(&p) {
                out.push(p);
            }
        }
    }

    fn zsh(&self, out: &mut Vec<Profile>) {
        let usual = self.home.join(".zshrc");
        let dir = self.zdotdir.as_ref().filter(|d| d.is_absolute());
        let read = dir.map_or(usual.clone(), |d| d.join(".zshrc"));
        let used = self.shell.ends_with("zsh") || read.exists() || usual.exists();
        add_read(out, Family::Sh, used, read, usual);
    }

    fn fish(&self, out: &mut Vec<Profile>) {
        let usual = self.home.join(".config").join("fish");
        let dir = self.config.as_ref().filter(|d| d.is_absolute());
        let read = dir.map_or(usual.clone(), |d| d.join("fish"));
        let used = self.shell.ends_with("fish") || read.exists() || usual.exists();
        let file = |d: PathBuf| d.join("config.fish");
        add_read(out, Family::Fish, used, file(read), file(usual));
    }
}

fn add_read(out: &mut Vec<Profile>, family: Family, used: bool, read: PathBuf, usual: PathBuf) {
    let moved = read != usual;
    let name = usual.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (read, usual) = (Profile { family, file: read }, Profile { family, file: usual });
    let usual_works = moved && has_our_line(&usual);
    if (used && !(usual_works && runs(&read.file, &name))) || has_our_line(&read) {
        out.push(read);
    }
    if usual_works {
        out.push(usual);
    }
}

fn has_our_line(p: &Profile) -> bool {
    has_line(p).unwrap_or(false)
}

fn runs(file: &Path, name: &str) -> bool {
    let text = fs::read(file).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .any(|l| {
            let words: Vec<&str> = l
                .split(|c: char| c.is_whitespace() || ";&|(){}".contains(c))
                .filter(|w| !w.is_empty())
                .collect();
            words
                .windows(2)
                .any(|w| matches!(w[0], "." | "source") && w[1].trim_matches(['"', '\'']).ends_with(name))
        })
}

fn scripts_allowed(exe: &str) -> bool {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", "Get-ExecutionPolicy"])
        // EXTERNAL: a parent PowerShell passes these on, and they describe that process.
        .env_remove("PSExecutionPolicyPreference")
        .env_remove("PSModulePath");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::platform::CREATE_NO_WINDOW);
    }
    cmd.output().is_ok_and(|o| {
        let policy = String::from_utf8_lossy(&o.stdout).trim().to_lowercase();
        ["remotesigned", "unrestricted", "bypass"].contains(&policy.as_str())
    })
}

fn write(paths: &Paths, takeovers: &[Takeover], profiles: &[Profile]) -> Result<()> {
    let mut done = Vec::new();
    let mut failed = Vec::new();
    for family in [Family::Sh, Family::Fish, Family::PowerShell] {
        let file = generated(paths, family);
        let used = is_native(family) || profiles.iter().any(|p| p.family == family);
        if !takeovers.is_empty() && used {
            let written = receipts::write_atomic(&file, script(family, takeovers).as_bytes());
            if written.is_err() {
                failed.push(family);
            }
            done.push(written);
        } else if file.exists() {
            done.push(fs::remove_file(&file).map_err(io_at("remove", &file)));
        }
    }
    let edit = |p: &Profile| {
        let line = (!takeovers.is_empty()).then(|| load_line(p.family, &generated(paths, p.family)));
        edit_profile(&p.file, line.as_deref())
    };
    done.extend(profiles.iter().filter(|p| !failed.contains(&p.family)).map(edit));
    all(done)
}

pub fn preview(paths: &Paths, app: &App, commands: &[String], mode: Mode) -> Result<Vec<String>> {
    let commands: Vec<_> = commands
        .iter()
        .filter(|c| crate::manifest::is_valid_binary(c))
        .collect();
    if commands.is_empty() {
        bail!("{} has nothing to replace on this computer", app.manifest.name);
    }
    let (mut all, bad) = receipts::scan(paths);
    if let Some(file) = bad.first() {
        bail!("cannot preview while {} is unreadable", file.display());
    }
    let before: Vec<_> = all.iter().flat_map(|r| r.replaces.iter().cloned()).collect();
    let mut lines = Vec::new();
    for r in &mut all {
        r.replaces.retain(|t| {
            let taking = commands.contains(&&t.command);
            if taking && r.id != app.id() {
                lines.push(format!("{} would no longer belong to {}.", t.command, r.id));
            }
            !taking
        });
    }
    let after = if let Some(r) = all.iter_mut().find(|r| r.id == app.id()) {
        let program = launch_command(r, app)?;
        r.replaces.extend(commands.into_iter().map(|c| Takeover {
            command: c.clone(),
            mode,
            program: program.clone(),
        }));
        Some(all.into_iter().flat_map(|r| r.replaces).collect::<Vec<_>>())
    } else {
        lines.push(format!(
            "Rustyard would first try to install {}. The exact command lines depend on that install.",
            app.manifest.name
        ));
        None
    };
    let profiles = if paths.isolated {
        Vec::new()
    } else {
        profiles_here().into_iter().map(|(p, _)| p).collect()
    };
    preview_changes(paths, &profiles, &before, after.as_deref(), lines)
}

fn preview_changes(
    paths: &Paths,
    profiles: &[Profile],
    before: &[Takeover],
    after: Option<&[Takeover]>,
    mut lines: Vec<String>,
) -> Result<Vec<String>> {
    for item in before.iter().chain(after.into_iter().flatten()) {
        let program = &item.program;
        if !crate::manifest::is_valid_binary(&item.command)
            || program.chars().any(char::is_control)
            || (!Path::new(program).is_absolute() && !crate::manifest::is_valid_binary(program))
        {
            bail!("cannot preview an invalid replacement. Check the saved commands and programs.");
        }
    }
    let mut errors = Vec::new();
    let mut powershell = false;
    for p in profiles {
        let line = load_line(p.family, &generated(paths, p.family));
        let (text, existed) = match read_profile(&p.file) {
            Ok(profile) => profile,
            Err(e) => {
                errors.push(e.to_string());
                continue;
            }
        };
        if !text.lines().any(|l| l == line) {
            powershell |= p.family == Family::PowerShell;
            lines.push(format!("{}:", p.file.display()));
            if text.lines().any(|l| l.contains(MARKER)) {
                lines.push("  Replaces the previous Rustyard line.".into());
            }
            if !existed {
                lines.push(format!("+ {CREATED}"));
            }
            lines.push(format!("+ {line}"));
        }
    }
    let notice = lines.len();
    if after == Some(before) {
        lines.push("The command entries already match the saved choices.".into());
    }
    for family in [Family::Sh, Family::Fish, Family::PowerShell] {
        let file = generated(paths, family);
        let existing = match fs::read(&file) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                errors.push(io_at("read", &file)(e).to_string());
                continue;
            }
        };
        if !is_native(family) && !profiles.iter().any(|p| p.family == family) {
            if existing.is_some() {
                lines.push(format!("Would remove the unused script {}.", file.display()));
            }
            continue;
        }
        let Some(after) = after else {
            powershell |= family == Family::PowerShell;
            lines.push(format!("Would update {} after installation.", file.display()));
            continue;
        };
        if existing.as_deref() == Some(script(family, after).as_bytes()) {
            continue;
        }
        powershell |= family == Family::PowerShell;
        lines.push(format!("{}:", file.display()));
        if existing.as_deref() == Some(script(family, before).as_bytes()) {
            let start = lines.len();
            for old in before.iter().filter(|t| !after.contains(t)) {
                lines.extend(entry(family, old).lines().map(|l| format!("- {l}")));
            }
            for next in after.iter().filter(|t| !before.contains(t)) {
                lines.extend(entry(family, next).lines().map(|l| format!("+ {l}")));
            }
            if lines.len() != start {
                continue;
            }
        }
        lines.push("  Would regenerate the script with these entries.".into());
        for next in after {
            lines.extend(entry(family, next).lines().map(|l| format!("+ {l}")));
        }
    }
    if powershell {
        lines.insert(
            notice,
            "PowerShell execution policy may stop the profile or script from running.".into(),
        );
    }
    if !errors.is_empty() {
        lines.insert(0, "Incomplete preview. No files will be changed.".into());
        lines.extend(errors);
        return Err(Error::new(lines.join("\n")));
    }
    Ok(lines)
}

fn read_profile(file: &Path) -> Result<(String, bool)> {
    Ok(match fs::read(file) {
        Ok(b) => {
            let text = String::from_utf8(b).map_err(|_| {
                Error::new(format!(
                    "{} is not UTF-8 text, so Rustyard left it alone",
                    file.display()
                ))
            })?;
            (text, true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), false),
        Err(e) => return Err(io_at("read", file)(e)),
    })
}

fn edit_profile(file: &Path, line: Option<&str>) -> Result<()> {
    let (old, existed) = read_profile(file)?;
    if line.is_some_and(|l| old.lines().any(|x| x == l)) {
        return Ok(());
    }
    let ours = |l: &str| l.contains(MARKER) || (line.is_none() && l.trim_end() == CREATED);
    let mut new: String = old.split_inclusive('\n').filter(|l| !ours(l)).collect();
    if let Some(l) = line {
        if !existed {
            new.push_str(CREATED);
            new.push('\n');
        }
        if !new.is_empty() && !new.ends_with('\n') {
            new.push('\n');
        }
        new.push_str(l);
        new.push('\n');
    }
    if new == old {
        return Ok(());
    }
    let created = old.lines().any(|l| l.trim_end() == CREATED);
    let symlink = fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_symlink());
    if new.is_empty() && created && !symlink {
        // EXTERNAL: zsh starts its setup wizard when there is no .zshrc, so people keep an empty one on purpose.
        fs::remove_file(file).map_err(io_at("remove", file))?;
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(io_at("create", dir))?;
    }
    write_profile(file, new.as_bytes())?;
    Ok(())
}

fn write_profile(file: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    write_profile_with(file, |f| f.write_all(bytes))
}

fn write_profile_with(file: &Path, write: impl FnOnce(&mut fs::File) -> std::io::Result<()>) -> Result<()> {
    let named = |e: Error| Error::new(format!("could not write {}: {e}", file.display()));
    let real = match fs::canonicalize(file) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return write_in_place(file, write).map_err(named);
        }
        Err(e) => return Err(named(e.into())),
    };
    // EXTERNAL: on Unix a rename replaces even a read-only file.
    if let Err(e) = fs::OpenOptions::new().write(true).open(&real) {
        return Err(named(e.into()));
    }
    // EXTERNAL: symlinks need admin rights on Windows, so dotfiles there are often hard links, and replacing
    // one cuts it off from the others.
    if link_count(&real) > 1 {
        backup_once(file, &real);
        return write_in_place(&real, write).map_err(named);
    }
    let meta = fs::metadata(&real).map_err(|e| named(e.into()))?;
    let name = real.file_name().unwrap_or_default().to_string_lossy();
    let tmp = real.with_file_name(format!("{name}.rustyard-tmp{}", std::process::id()));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        opts.mode(meta.permissions().mode() & 0o7777);
    }
    let mut f = match opts.open(&tmp) {
        Ok(f) => f,
        Err(_) => {
            backup_once(file, &real);
            return write_in_place(&real, write).map_err(named);
        }
    };
    let written = (|| -> Result<()> {
        write(&mut f)?;
        f.sync_all()?;
        drop(f);
        // EXTERNAL: the umask clears bits from the mode a file is created with.
        fs::set_permissions(&tmp, meta.permissions())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // EXTERNAL: only root may give a file away.
            let _ = std::os::unix::fs::chown(&tmp, Some(meta.uid()), Some(meta.gid()));
        }
        Ok(())
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(named(e));
    }
    if replace_file(&real, &tmp).is_err() {
        backup_once(file, &real);
        let copied = copy_in_place(&real, &tmp);
        let _ = fs::remove_file(&tmp);
        return copied.map_err(named);
    }
    Ok(())
}

fn backup_once(file: &Path, real: &Path) {
    let mut bak = file.as_os_str().to_owned();
    bak.push(".rustyard-bak");
    if fs::symlink_metadata(&bak).is_err() {
        let _ = fs::copy(real, &bak);
    }
}

fn copy_in_place(real: &Path, tmp: &Path) -> Result<()> {
    let mut from = fs::File::open(tmp)?;
    let mut to = fs::OpenOptions::new().write(true).truncate(true).open(real)?;
    std::io::copy(&mut from, &mut to)?;
    to.sync_all()?;
    Ok(())
}

#[cfg(unix)]
fn link_count(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).map_or(1, |m| m.nlink())
}

#[cfg(windows)]
fn link_count(path: &Path) -> u64 {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let Ok(f) = fs::File::open(path) else { return 1 };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle belongs to `f`, which stays open for the call;
    // `info` is a valid, writable struct.
    let read = unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut info) };
    if read.is_ok() {
        u64::from(info.nNumberOfLinks)
    } else {
        1
    }
}

#[cfg(not(any(unix, windows)))]
fn link_count(_: &Path) -> u64 {
    1
}

fn write_in_place(file: &Path, write: impl FnOnce(&mut fs::File) -> std::io::Result<()>) -> Result<()> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(file)?;
    write(&mut f)?;
    f.sync_all()?;
    Ok(())
}

// EXTERNAL: ReplaceFileW keeps the replaced file's ACL, owner and attributes; a rename does not.
#[cfg(windows)]
fn replace_file(real: &Path, tmp: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};
    use windows::core::PCWSTR;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (r, t) = (wide(real), wide(tmp));
    // SAFETY: both names are NUL-terminated and outlive the call; the
    // backup name and the reserved pointers are null, as the API allows.
    let replaced = unsafe {
        ReplaceFileW(
            PCWSTR(r.as_ptr()),
            PCWSTR(t.as_ptr()),
            PCWSTR::null(),
            REPLACEFILE_IGNORE_MERGE_ERRORS,
            None,
            None,
        )
    };
    if replaced.is_err() {
        fs::rename(tmp, real)?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn replace_file(real: &Path, tmp: &Path) -> Result<()> {
    fs::rename(tmp, real)?;
    Ok(())
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub(crate) fn fish_quote(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn ps_quote(s: &str) -> String {
    // EXTERNAL: PowerShell also treats typographic quotes as quotes.
    let mut out = String::from("'");
    for c in s.chars() {
        if matches!(c, '\'' | '‘' | '’' | '‚' | '‛') {
            out.push(c);
        }
        out.push(c);
    }
    out.push('\'');
    out
}

fn load_line(family: Family, file: &Path) -> String {
    let path = file.to_string_lossy();
    match family {
        Family::Sh => {
            let q = sh_quote(&path.replace('\\', "/"));
            format!("[ -f {q} ] && . {q} {MARKER}")
        }
        Family::Fish => {
            let q = fish_quote(&path);
            format!("test -f {q}; and source {q} {MARKER}")
        }
        Family::PowerShell => {
            // EXTERNAL: Windows PowerShell may misread non-ASCII user names in a profile.
            let local = dirs::data_local_dir().and_then(|d| file.strip_prefix(d).ok().map(Path::to_path_buf));
            let q = match local {
                Some(rest) => format!("\"$env:LOCALAPPDATA\\{}\"", rest.display()),
                None => ps_quote(&path),
            };
            format!("if (Test-Path {q}) {{ . {q} }} {MARKER}")
        }
    }
}

fn keyword(family: Family) -> &'static str {
    match family {
        Family::Sh => "alias ",
        Family::Fish => "function ",
        Family::PowerShell => "Set-Alias -Name ",
    }
}

fn opening(family: Family, command: &str) -> String {
    let start = keyword(family);
    match family {
        Family::Sh => format!("{start}{command}="),
        Family::Fish => format!("{start}{command}; "),
        Family::PowerShell => format!("{start}{} -Value ", ps_quote(command)),
    }
}

// EXTERNAL: a PowerShell alias cannot pass arguments, so a retired name needs a function to print its message.
const HELPER: &str = "__rustyard_retired_";
const HELPER_LINE: &str = "function global:__rustyard_retired_";

fn script(family: Family, takeovers: &[Takeover]) -> String {
    let mut s = String::new();
    match family {
        Family::Sh => {
            s.push_str(
                "# Generated by Rustyard; changes are overwritten. Undo with `rustyard restore <app>`.\n\
                 case $- in *i*) ;; *) return ;; esac\n\
                 __rustyard_retired() { echo \"$1 has been replaced. Use $2 instead.\" >&2; return 127; }\n",
            );
            for t in takeovers {
                let value = match t.mode {
                    Mode::Redirect => sh_quote(&if cfg!(windows) {
                        t.program.replace('\\', "/")
                    } else {
                        t.program.clone()
                    }),
                    Mode::Retire => format!(
                        "__rustyard_retired {} {}",
                        sh_quote(&t.command),
                        sh_quote(&t.new_name())
                    ),
                };
                s.push_str(&format!("{}{}\n", opening(family, &t.command), sh_quote(&value)));
            }
        }
        Family::Fish => {
            s.push_str(
                "# Generated by Rustyard; changes are overwritten. Undo with `rustyard restore <app>`.\n\
                 status is-interactive; or return\n",
            );
            for t in takeovers {
                let body = match t.mode {
                    Mode::Redirect => format!("{} $argv", fish_quote(&t.program)),
                    Mode::Retire => format!("echo {} >&2; return 127", fish_quote(&retired(t))),
                };
                s.push_str(&format!("{}{body}; end\n", opening(family, &t.command)));
            }
        }
        Family::PowerShell => {
            // EXTERNAL: Windows PowerShell reads a script as UTF-8 only when it starts with a byte order mark.
            s.push_str(
                "\u{feff}# Generated by Rustyard; changes are overwritten. Undo with `rustyard restore <app>`.\n\
                 # Only for terminals people type in: scripts keep the original programs.\n\
                 $rustyardArgs = @([Environment]::GetCommandLineArgs() | Select-Object -Skip 1)\n\
                 if (-not ($rustyardArgs -match '^[-/]noe') -and \
                 ($rustyardArgs -match '^[-/](c|co.*|f|fi.*|e|ec|en.*|noni.*)$|\\.ps1$')) { return }\n",
            );
            for t in takeovers {
                let target = match t.mode {
                    Mode::Redirect => ps_quote(&t.program),
                    Mode::Retire => {
                        s.push_str(&format!(
                            "{HELPER_LINE}{} {{ Write-Host {} }}\n",
                            t.command,
                            ps_quote(&retired(t))
                        ));
                        ps_quote(&format!("{HELPER}{}", t.command))
                    }
                };
                // EXTERNAL: PowerShell's built-in aliases, such as `ls`, cannot be changed
                // without their AllScope option.
                s.push_str(&format!(
                    "{}{target} -Option AllScope -Scope Global -Force\n",
                    opening(family, &t.command)
                ));
            }
        }
    }
    s
}

fn retired(t: &Takeover) -> String {
    format!("{} has been replaced. Use {} instead.", t.command, t.new_name())
}

#[cfg(test)]
mod profile_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn takeover(command: &str, mode: Mode) -> Takeover {
        Takeover {
            command: command.into(),
            mode,
            program: if cfg!(windows) {
                r"C:\it's here\eza.exe".into()
            } else {
                "/it's here/eza".into()
            },
        }
    }

    #[test]
    fn the_preview_matches_the_profile_and_command_lines_written_for_each_shell() {
        let dir = crate::archive::tests::temp_dir("preview-profiles");
        let paths = Paths::under(dir.join("data"));
        let profiles = [Family::Sh, Family::Fish, Family::PowerShell].map(|family| Profile {
            family,
            file: dir.join(format!("{family:?}")),
        });
        let original = format!("private text {MARKER}\n");
        fs::write(&profiles[0].file, &original).unwrap();
        let pending = [takeover("ls", Mode::Redirect), takeover("cat", Mode::Retire)];
        let preview = preview_changes(&paths, &profiles, &[], Some(&pending), vec![]).unwrap();
        assert!(preview.iter().all(|l| !l.contains("private text")));
        assert_eq!(fs::read_to_string(&profiles[0].file).unwrap(), original);
        assert!(!profiles[1].file.exists() && !paths.data.exists());

        write(&paths, &pending, &profiles).unwrap();
        let added: Vec<_> = preview.iter().filter_map(|l| l.strip_prefix("+ ")).collect();
        let mut actual = String::new();
        for p in &profiles {
            actual.push_str(&fs::read_to_string(&p.file).unwrap());
        }
        for p in &profiles {
            let text = fs::read_to_string(generated(&paths, p.family)).unwrap();
            actual.push_str(text.strip_prefix(&script(p.family, &[])).unwrap());
        }
        assert_eq!(added, actual.lines().collect::<Vec<_>>());

        let same = preview_changes(&paths, &profiles, &pending, Some(&pending), vec![]).unwrap();
        assert_eq!(same.len(), 1, "{same:?}");
        assert!(same[0].contains("already match"));

        let changed = [takeover("ls", Mode::Retire), takeover("cat", Mode::Redirect)];
        let update = preview_changes(&paths, &profiles, &pending, Some(&changed), vec![]).unwrap();
        assert!(update.iter().any(|line| line.contains("execution policy")));
        for p in &profiles {
            for old in &pending {
                assert!(entry(p.family, old).lines().all(|l| update.contains(&format!("- {l}"))));
            }
            for next in &changed {
                assert!(
                    entry(p.family, next)
                        .lines()
                        .all(|l| update.contains(&format!("+ {l}")))
                );
            }
        }
        let missing = generated(&paths, if cfg!(windows) { Family::Sh } else { Family::PowerShell });
        let detached = preview_changes(&paths, &[], &pending, Some(&pending), vec![]).unwrap();
        assert!(detached.contains(&format!("Would remove the unused script {}.", missing.display())));
        assert!(missing.is_file());
        fs::remove_file(&missing).unwrap();
        let stale = preview_changes(&paths, &profiles, &pending, Some(&pending), vec![]).unwrap();
        assert!(stale.iter().any(|l| l.contains("already match")));
        assert!(stale.contains(&format!("{}:", missing.display())));
        assert!(stale.iter().any(|l| l.starts_with("+ ") && l.contains("ls")));
        assert!(!missing.exists());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_preview_reports_the_other_profiles_even_if_one_cannot_be_read() {
        let dir = crate::archive::tests::temp_dir("preview-unreadable");
        let paths = Paths::under(dir.join("data"));
        let profiles = [
            Profile {
                family: Family::Sh,
                file: dir.join("bad"),
            },
            Profile {
                family: Family::PowerShell,
                file: dir.join("good"),
            },
        ];
        fs::write(&profiles[0].file, [0xff, 0xfe]).unwrap();
        let message = preview_changes(&paths, &profiles, &[], None, vec![])
            .unwrap_err()
            .to_string();
        assert!(message.starts_with("Incomplete preview. No files will be changed."));
        assert!(message.contains("bad") && message.contains("good") && message.contains("replace.ps1"));
        assert!(message.contains("execution policy"));
        assert!(!profiles[1].file.exists() && !paths.data.exists());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_preview_rejects_invalid_programs_in_the_proposed_entries() {
        let dir = crate::archive::tests::temp_dir("preview-invalid-program");
        let paths = Paths::under(dir.join("data"));
        let mut invalid = takeover("ls", Mode::Redirect);
        invalid.program = "not a name".into();
        let message = preview_changes(&paths, &[], &[], Some(&[invalid]), vec![])
            .unwrap_err()
            .to_string();
        assert!(message.contains("invalid replacement"), "{message}");
        assert!(!paths.data.exists());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_preview_needs_a_valid_command() {
        let dir = crate::archive::tests::temp_dir("preview-empty");
        let paths = Paths {
            isolated: true,
            ..Paths::under(dir.clone())
        };
        let app = App {
            manifest: crate::manifest::Manifest::parse(
                "name = \"eza\"\nrepository = \"https://github.com/a/eza\"\nbinaries = [\"eza\"]",
                "eza",
            )
            .unwrap(),
            meta: Default::default(),
        };
        for commands in [vec![], vec!["not a name".into()]] {
            assert!(preview(&paths, &app, &commands, Mode::Redirect).is_err());
        }
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn profile_keeps_everything_else_and_undo_is_exact() {
        let dir = crate::archive::tests::temp_dir("replace-profile");
        let paths = Paths::under(dir.join("data"));
        let file = dir.join("rc");
        let original = "export A=1\r\nalias ls='ls --color'\n";
        fs::write(&file, original).unwrap();
        let profiles = || {
            vec![Profile {
                family: Family::Sh,
                file: file.clone(),
            }]
        };
        let t = [takeover("ls", Mode::Redirect)];
        write(&paths, &t, &profiles()).unwrap();
        write(&paths, &t, &profiles()).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with(original));
        assert_eq!(text.matches(MARKER).count(), 1);
        assert!(generated(&paths, Family::Sh).exists());

        write(&paths, &[], &profiles()).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), original);
        assert!(!generated(&paths, Family::Sh).exists());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_profile_rustyard_created_goes_away_again() {
        let dir = crate::archive::tests::temp_dir("replace-new");
        let file = dir.join("sub").join("profile.ps1");
        edit_profile(&file, Some(&load_line(Family::PowerShell, &dir.join("x.ps1")))).unwrap();
        assert!(file.exists());
        edit_profile(&file, None).unwrap();
        assert!(!file.exists());
        edit_profile(&file, None).unwrap();
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn checking_a_profile_requires_the_current_load_line_and_never_writes_it() {
        let dir = crate::archive::tests::temp_dir("check-profile");
        let paths = Paths::under(dir.join("data"));
        let profiles = [Profile {
            family: Family::PowerShell,
            file: dir.join("profile.ps1"),
        }];
        let file = &profiles[0].file;
        let saved = [takeover("ls", Mode::Retire)];
        write(&paths, &saved, &profiles).unwrap();
        check_files(&paths, &saved, &profiles).unwrap();

        let current = fs::read_to_string(file).unwrap();
        let old = format!(". /old/replace.ps1 {MARKER}\n");
        for stale in [old.clone(), format!("{current}{old}"), format!("{old}{current}")] {
            fs::write(file, &stale).unwrap();
            let err = check_files(&paths, &saved, &profiles).unwrap_err();
            assert!(err.to_string().contains("profile.ps1"), "{err}");
            assert_eq!(fs::read_to_string(file).unwrap(), stale);
        }
        fs::remove_file(file).unwrap();
        let err = check_files(&paths, &saved, &profiles).unwrap_err();
        assert!(err.to_string().contains("policy"), "{err}");
        assert!(!file.exists());

        let script = generated(&paths, Family::PowerShell);
        let err = check_files(&paths, &[], &profiles).unwrap_err();
        assert!(err.to_string().contains("no longer needed") && script.is_file());
        fs::remove_file(&script).unwrap();
        let err = check_files(&paths, &saved, &profiles).unwrap_err();
        assert!(err.to_string().contains("replace.ps1") && !script.exists());
        write(&paths, &[], &profiles).unwrap();
        fs::write(file, &current).unwrap();
        let err = check_files(&paths, &[], &profiles).unwrap_err();
        assert!(err.to_string().contains("still loads Rustyard"));
        assert_eq!(fs::read_to_string(file).unwrap(), current);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_profile_that_was_there_stays_when_emptied() {
        let dir = crate::archive::tests::temp_dir("replace-kept");
        let file = dir.join(".zshrc");
        fs::write(&file, "").unwrap();
        edit_profile(&file, Some(&load_line(Family::Sh, &dir.join("x.sh")))).unwrap();
        edit_profile(&file, None).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_created_profile_stays_marked_when_its_line_changes() {
        let dir = crate::archive::tests::temp_dir("replace-created-moved");
        let file = dir.join(".zshrc");
        edit_profile(&file, Some(&load_line(Family::Sh, &dir.join("x.sh")))).unwrap();
        edit_profile(&file, Some(&load_line(Family::Sh, &dir.join("y.sh")))).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with(CREATED));
        assert_eq!(text.matches(CREATED).count(), 1);
        assert_eq!(text.matches(MARKER).count(), 1);
        edit_profile(&file, None).unwrap();
        assert!(!file.exists());
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_profile_keeps_its_link_when_emptied() {
        let dir = crate::archive::tests::temp_dir("replace-symlink");
        let dotfiles = dir.join("dotfiles");
        fs::create_dir_all(&dotfiles).unwrap();
        let target = dotfiles.join("zshrc");
        fs::write(&target, "").unwrap();
        let link = dir.join(".zshrc");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        edit_profile(&link, Some(&load_line(Family::Sh, &dir.join("x.sh")))).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap().matches(MARKER).count(), 1);
        edit_profile(&link, None).unwrap();

        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&target).unwrap(), "");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn direct_matches_win_over_partial_ones() {
        let (grep, git) = (["grep".to_string()], ["git".to_string()]);
        let all = [(Relation::Partial, &git[..]), (Relation::Direct, &grep[..])];
        assert_eq!(names(all.iter().copied()), ["grep"]);
        assert_eq!(names(all[..1].iter().copied()), ["git"]);
    }

    #[test]
    fn the_relation_is_that_of_the_names_taken_over() {
        let (menu, winget, grep) = ([], ["winget".to_string()], ["grep".to_string()]);
        let all = [(Relation::Direct, &menu[..]), (Relation::Partial, &winget[..])];
        assert_eq!(relation(all.iter().copied()), Some(Relation::Partial));
        assert_eq!(names(all.iter().copied()), ["winget"]);

        let all = [(Relation::Partial, &winget[..]), (Relation::Direct, &grep[..])];
        assert_eq!(relation(all.iter().copied()), Some(Relation::Direct));
        assert_eq!(names(all.iter().copied()), ["grep"]);

        let all = [(Relation::Direct, &menu[..])];
        assert_eq!(relation(all.iter().copied()), None);
        assert!(names(all.iter().copied()).is_empty());
        assert_eq!(relation(all[..0].iter().copied()), None);
    }

    #[test]
    fn paths_are_quoted_as_data() {
        assert_eq!(sh_quote("a'b"), r"'a'\''b'");
        assert_eq!(ps_quote("a'b’c"), "'a''b’’c'");
        assert_eq!(fish_quote(r"a'\"), r"'a\'\\'");
    }

    #[cfg(windows)]
    #[test]
    fn powershell_opens_the_new_app_or_retires_the_name() {
        let dir = crate::archive::tests::temp_dir("replace it's");
        let program = dir.join("eza.cmd");
        fs::write(&program, "@echo NEW %1\r\n").unwrap();
        let t = [
            Takeover {
                command: "ls".into(),
                mode: Mode::Redirect,
                program: program.to_string_lossy().into_owned(),
            },
            takeover("cat", Mode::Retire),
        ];
        let file = dir.join("replace.ps1");
        fs::write(&file, script(Family::PowerShell, &t)).unwrap();
        let load = format!(". {}; ls hi; cat x", ps_quote(&file.to_string_lossy()));
        let run = |extra: &[&str]| {
            let out = std::process::Command::new("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass"])
                .args(extra)
                .args(["-Command", &load])
                .stdin(std::process::Stdio::null())
                .env_remove("PSModulePath")
                .current_dir(&dir)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let typed = run(&["-NoExit"]);
        assert!(typed.contains("NEW hi"), "{typed}");
        assert!(typed.contains("cat has been replaced. Use eza instead."), "{typed}");
        let scripted = run(&[]);
        assert!(!scripted.contains("NEW"), "{scripted}");
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn bash_opens_the_new_app_or_retires_the_name() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::archive::tests::temp_dir("replace it's");
        let program = dir.join("eza");
        fs::write(&program, "#!/bin/sh\necho NEW $1\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let t = [
            Takeover {
                command: "ls".into(),
                mode: Mode::Redirect,
                program: program.to_string_lossy().into_owned(),
            },
            takeover("cat", Mode::Retire),
        ];
        let file = dir.join("replace.sh");
        fs::write(&file, script(Family::Sh, &t)).unwrap();
        let run = |flag: &str| {
            let out = std::process::Command::new("bash")
                .args(["--norc", "--noprofile", flag])
                .arg(format!(
                    "shopt -s expand_aliases\n. {}\nls hi\ncat x",
                    sh_quote(&file.to_string_lossy())
                ))
                .stdin(std::process::Stdio::null())
                .current_dir(&dir)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
        };
        let typed = run("-ic");
        assert!(typed.contains("NEW hi"), "{typed}");
        assert!(typed.contains("cat has been replaced. Use eza instead."), "{typed}");
        assert!(!run("-c").contains("NEW"));
        fs::remove_dir_all(dir).ok();
    }
}

#[cfg(test)]
mod unreadable_tests;

#[cfg(test)]
mod restore_tests;

#[cfg(test)]
mod shells_tests;
