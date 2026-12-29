use super::*;
use std::io;

pub(super) fn open_installer(file: &Path, format: Format) -> Result<()> {
    let mut cmd = match format {
        Format::Msi => {
            let mut c = Command::new("msiexec");
            c.arg("/i").arg(file);
            c
        }
        Format::Installer => Command::new(file),
        Format::Pkg => {
            let mut c = Command::new("open");
            c.arg(file);
            c
        }
        _ => {
            let mut c = Command::new("xdg-open");
            c.arg(file);
            c
        }
    };
    cmd.stdin(Stdio::null()).spawn()?;
    Ok(())
}

/// Start an installed application. Windowed apps open directly; terminal
/// tools open in a new terminal window showing their version. The application
/// does not inherit the environment variables in `own_variables`.
pub fn launch(r: &Receipt, app: Option<&App>, own_variables: &[&str]) -> Result<()> {
    let target = match &r.launch {
        Some(p) => p.clone(),
        None => {
            let names: Vec<String> = app
                .map(|a| a.manifest.binaries.clone())
                .filter(|b| !b.is_empty())
                .unwrap_or_else(|| vec![r.id.clone()]);
            names
                .iter()
                .find_map(|n| which(n).or_else(|| registered(n)))
                .ok_or_else(|| Error::new(format!("Rustyard cannot find how to start {}.", r.name)))?
        }
    };
    if r.launch.is_some() && fs::symlink_metadata(&target).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
        bail!(
            "{} cannot open, because {} is gone. An antivirus may have removed it. Look there first, then install {} again.",
            r.name,
            target.display(),
            r.name
        );
    }
    let detached = |c: &mut Command| -> Result<()> {
        detach(c, own_variables).spawn()?;
        Ok(())
    };
    if r.gui {
        if target.extension().is_some_and(|x| x == "app") {
            return detached(Command::new("open").arg(&target));
        }
        return detached(&mut Command::new(&target));
    }
    open_in_terminal(&target, detached)
}

pub(super) fn detach<'a>(cmd: &'a mut Command, own_variables: &[&str]) -> &'a mut Command {
    for name in own_variables {
        cmd.env_remove(name);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
}

// EXTERNAL: Windows installers register a program under App Paths instead of adding its folder to the PATH.
#[cfg(windows)]
fn registered(name: &str) -> Option<PathBuf> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::{HSTRING, PCWSTR};

    let key = HSTRING::from(format!(
        r"Software\Microsoft\Windows\CurrentVersion\App Paths\{name}.exe"
    ));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| {
        let mut text = [0u16; 1024];
        let mut bytes = size_of_val(&text) as u32;
        // SAFETY: `text` holds `bytes` bytes, and every pointer outlives the call.
        let code = unsafe {
            RegGetValueW(
                root,
                &key,
                PCWSTR::null(),
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if code != ERROR_SUCCESS {
            return None;
        }
        let end = text.iter().position(|&unit| unit == 0)?;
        existing_program(&String::from_utf16(&text[..end]).ok()?)
    })
}

#[cfg(not(windows))]
fn registered(_: &str) -> Option<PathBuf> {
    None
}

#[cfg(any(windows, test))]
pub(super) fn existing_program(registered: &str) -> Option<PathBuf> {
    let path = PathBuf::from(registered.trim().trim_matches('"'));
    path.is_file().then_some(path)
}

pub(super) fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub(super) fn open_in_terminal(exe: &Path, detached: impl Fn(&mut Command) -> Result<()>) -> Result<()> {
    let p = exe.to_string_lossy();
    if cfg!(windows) {
        let mut c = Command::new("cmd");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.raw_arg(format!("/C start \"Rustyard\" cmd /K \"\"{p}\" --version\""));
        }
        return detached(&mut c);
    }
    let script = format!("{} --version; exec \"${{SHELL:-sh}}\"", sh_quote(&p));
    if cfg!(target_os = "macos") {
        let apple = script.replace('\\', "\\\\").replace('"', "\\\"");
        return detached(Command::new("osascript").args([
            "-e",
            &format!("tell application \"Terminal\" to do script \"{apple}\""),
            "-e",
            "tell application \"Terminal\" to activate",
        ]));
    }
    for term in [
        "x-terminal-emulator",
        "gnome-terminal",
        "konsole",
        "xfce4-terminal",
        "kitty",
        "alacritty",
        "wezterm",
        "xterm",
    ] {
        if let Some(t) = which(term) {
            let mut c = Command::new(t);
            if term == "gnome-terminal" {
                c.arg("--");
            } else if term == "wezterm" {
                c.args(["start", "--"]);
            } else {
                c.arg("-e");
            }
            c.args(["sh", "-c", &script]);
            return detached(&mut c);
        }
    }
    bail!("No terminal emulator found. Run {} from a terminal.", p)
}
