use crate::paths::Paths;
use crate::{Result, bail};
use std::path::Path;
#[cfg(not(windows))]
use std::path::PathBuf;

pub fn bin_on_path(paths: &Paths) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| same_dir(&d, &paths.bin)))
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches(['/', '\\']).to_lowercase();
    if cfg!(windows) { norm(a) == norm(b) } else { a == b }
}

#[cfg(not(windows))]
const MARKER: &str = "# Added by Rustyard";

/// Returns a sentence describing what changed.
pub fn add_bin_to_path(paths: &Paths) -> Result<String> {
    let bin = paths.bin.to_string_lossy().into_owned();
    add_dir(&bin)
}

#[cfg(windows)]
fn add_dir(bin: &str) -> Result<String> {
    if let Some(updated) = with_dir(&user_path::read(user_path::ENVIRONMENT)?, bin)? {
        user_path::write(user_path::ENVIRONMENT, &updated)?;
        user_path::announce();
    }
    Ok(format!(
        "Added {bin} to your user PATH. Newly opened terminals will find installed programs."
    ))
}

#[cfg(not(windows))]
fn add_dir(bin: &str) -> Result<String> {
    let home = dirs::home_dir().ok_or_else(|| crate::Error::new("no home directory"))?;
    let mut changed = Vec::new();
    for (file, line) in profile_lines(&home, bin) {
        let existing = std::fs::read(&file).unwrap_or_default();
        if String::from_utf8_lossy(&existing).lines().any(|l| l.trim() == line) {
            continue;
        }
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        use std::io::Write;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)?
            .write_all(format!("\n{MARKER}\n{line}\n").as_bytes())?;
        changed.push(file.display().to_string());
    }
    Ok(if changed.is_empty() {
        "Your shell profile already adds Rustyard's bin directory to PATH.".into()
    } else {
        format!(
            "Added {bin} to PATH in {}. Open a new terminal (or log in again) to use it.",
            changed.join(", ")
        )
    })
}

#[cfg(not(windows))]
fn profile_lines(home: &Path, bin: &str) -> Vec<(PathBuf, String)> {
    let shell = std::env::var("SHELL").unwrap_or_default();
    let export = format!("export PATH=\"{}:$PATH\"", escaped_in_double_quotes(bin));
    let mut out = vec![(home.join(".profile"), export.clone())];
    if cfg!(target_os = "macos") || shell.ends_with("zsh") {
        let dir = folder_from_env("ZDOTDIR").unwrap_or_else(|| home.to_path_buf());
        out.push((dir.join(".zprofile"), export.clone()));
    }
    if shell.ends_with("bash") {
        out.extend(bash_login_file(home).map(|file| (file, export)));
    }
    if shell.ends_with("fish") {
        let config = folder_from_env("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let dir = crate::replace::fish_quote(bin);
        out.push((
            config.join("fish").join("config.fish"),
            format!("contains -- {dir} $PATH; or set -gx PATH {dir} $PATH"),
        ));
    }
    out
}

// EXTERNAL: bash reads only the first of these that exists, and .profile when there is neither.
#[cfg(not(windows))]
fn bash_login_file(home: &Path) -> Option<PathBuf> {
    [".bash_profile", ".bash_login"]
        .map(|name| home.join(name))
        .into_iter()
        .find(|file| file.exists())
}

// EXTERNAL: zsh and fish read their startup files from the folder in ZDOTDIR and XDG_CONFIG_HOME when it is set.
#[cfg(not(windows))]
fn folder_from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|d| d.is_absolute())
}

#[cfg(not(windows))]
fn escaped_in_double_quotes(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if matches!(c, '\\' | '"' | '$' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

// EXTERNAL: Windows ignores case and a trailing `\` in PATH entries.
fn same_entry(entry: &str, dir: &str) -> bool {
    let norm = |s: &str| s.trim_end_matches(['\\', '/']).to_lowercase();
    !entry.is_empty() && norm(entry) == norm(dir)
}

/// `path` with `dir` appended, or `None` when it is already there. Windows
/// compares PATH entries without regard to case. Everything else stays as it
/// was, a trailing `;` included.
pub fn with_dir(path: &str, dir: &str) -> Result<Option<String>> {
    with_dir_expanded(path, dir, &|e| e.to_owned())
}

/// [`with_dir`], where an entry counts as `dir` once `expand` has filled in
/// its `%NAME%` variables.
pub fn with_dir_expanded(path: &str, dir: &str, expand: &dyn Fn(&str) -> String) -> Result<Option<String>> {
    if dir.contains(';') {
        bail!("the directory path contains a `;`, which would split it in PATH");
    }
    if path.split(';').any(|entry| same_entry(&expand(entry), dir)) {
        return Ok(None);
    }
    Ok(Some(if path.is_empty() {
        dir.to_owned()
    } else if path.ends_with(';') {
        format!("{path}{dir};")
    } else {
        format!("{path};{dir}")
    }))
}

/// `path` without `dir`, or `None` when `dir` is not in it. Each match goes
/// with the `;` after it, or as the last entry with the `;` before it.
/// Nothing else changes, empty entries and unexpanded variables included.
pub fn without_dir(path: &str, dir: &str) -> Option<String> {
    without_dir_expanded(path, dir, &|e| e.to_owned())
}

/// [`without_dir`], matching entries after `expand` as in [`with_dir_expanded`].
pub fn without_dir_expanded(path: &str, dir: &str, expand: &dyn Fn(&str) -> String) -> Option<String> {
    let matches = |entry: &str| same_entry(&expand(entry), dir);
    if !path.split(';').any(matches) {
        return None;
    }
    let kept: Vec<&str> = path.split(';').filter(|entry| !matches(entry)).collect();
    Some(kept.join(";"))
}

// EXTERNAL: Windows expands entries such as `%USERPROFILE%\bin` only in a REG_EXPAND_SZ value.
#[cfg(windows)]
pub(crate) mod user_path {
    use crate::{Error, Result};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, LPARAM, WIN32_ERROR, WPARAM};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    use windows::core::PCWSTR;

    pub const ENVIRONMENT: &str = "Environment";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn check(code: WIN32_ERROR, doing: &str) -> Result<()> {
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(Error::new(format!(
                "could not {doing} the user PATH (Windows error {})",
                code.0
            )))
        }
    }

    struct Environment(HKEY);

    impl Environment {
        fn open(name: &str, access: REG_SAM_FLAGS) -> Result<Environment> {
            let name = wide(name);
            let mut key = HKEY::default();
            // SAFETY: `name` is NUL-terminated and outlives the call; `key`
            // is written only on success and closed by Drop.
            let code = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(name.as_ptr()), None, access, &mut key) };
            check(code, "open")?;
            Ok(Environment(key))
        }
    }

    impl Drop for Environment {
        fn drop(&mut self) {
            // SAFETY: the key was opened by `open` and is closed only here.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    pub fn read(key: &str) -> Result<String> {
        let key = Environment::open(key, KEY_QUERY_VALUE)?;
        let name = wide("Path");
        let mut kind = REG_VALUE_TYPE::default();
        let mut bytes = 0u32;
        // SAFETY: a size query: no data pointer, and both out-pointers are
        // valid locals.
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                Some(&mut kind),
                None,
                Some(&mut bytes),
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(String::new());
        }
        check(code, "read")?;
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            return Err(Error::new("the user PATH is not text, so Rustyard leaves it alone"));
        }
        let mut data = vec![0u16; (bytes as usize).div_ceil(2)];
        let mut len = (data.len() * 2) as u32;
        // SAFETY: `data` holds `len` bytes, the size Windows just reported.
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                PCWSTR(name.as_ptr()),
                None,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        check(code, "read")?;
        data.truncate(len as usize / 2);
        while data.last() == Some(&0) {
            data.pop();
        }
        String::from_utf16(&data)
            .map_err(|_| Error::new("the user PATH holds text Rustyard cannot read, so it leaves it alone"))
    }

    pub fn write(key: &str, value: &str) -> Result<()> {
        let key = Environment::open(key, KEY_SET_VALUE)?;
        let name = wide("Path");
        let data: Vec<u8> = wide(value).iter().flat_map(|c| c.to_le_bytes()).collect();
        // SAFETY: `name` is NUL-terminated and `data` is the NUL-terminated
        // UTF-16 value as bytes.
        let code = unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_EXPAND_SZ, Some(&data)) };
        check(code, "update")
    }

    // EXTERNAL: Explorer, and terminals opened from it, take over a changed environment only after this broadcast.
    pub fn announce() {
        let area = wide(ENVIRONMENT);
        // SAFETY: `area` is NUL-terminated and outlives the call, which
        // returns within the timeout even if a window hangs.
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(area.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                5000,
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::with_dir;

    #[test]
    fn appends_to_the_user_path() {
        assert_eq!(
            with_dir("C:\\a;C:\\b", "C:\\bin").unwrap().as_deref(),
            Some("C:\\a;C:\\b;C:\\bin")
        );
        assert_eq!(
            with_dir("C:\\a;", "C:\\bin").unwrap().as_deref(),
            Some("C:\\a;C:\\bin;")
        );
        assert_eq!(with_dir("", "C:\\bin").unwrap().as_deref(), Some("C:\\bin"));
    }

    #[test]
    fn keeps_unexpanded_entries() {
        assert_eq!(
            with_dir("%USERPROFILE%\\go\\bin", "C:\\bin").unwrap().as_deref(),
            Some("%USERPROFILE%\\go\\bin;C:\\bin")
        );
    }

    #[test]
    fn adds_nothing_when_already_there_in_any_case() {
        assert_eq!(with_dir("C:\\a;c:\\BIN", "C:\\bin").unwrap(), None);
    }

    #[test]
    fn refuses_a_directory_that_would_split() {
        assert!(with_dir("C:\\a", "C:\\x;y").is_err());
    }
}
