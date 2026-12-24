#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn temp_user(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rustyard-test-path-{tag}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn add_to_path_in_zsh(user: &Path, zdotdir: Option<&Path>) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rustyard"));
    cmd.args(["path", "--add"])
        .env("RUSTYARD_HOME", user.join("rustyard"))
        .env("HOME", user)
        .env("SHELL", "/bin/zsh")
        .env_remove("ZDOTDIR")
        .stdin(Stdio::null());
    if let Some(dir) = zdotdir {
        cmd.env("ZDOTDIR", dir);
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

fn adds_bin(profile: &Path, user: &Path) -> bool {
    let line = format!("export PATH=\"{}:$PATH\"", user.join("rustyard").join("bin").display());
    std::fs::read_to_string(profile).is_ok_and(|text| text.lines().any(|l| l == line))
}

#[test]
fn zsh_gets_the_path_where_zdotdir_points() {
    let user = temp_user("zdotdir");
    let dots = user.join("dots").join("zsh");
    add_to_path_in_zsh(&user, Some(&dots));
    assert!(adds_bin(&dots.join(".zprofile"), &user));
    assert!(!user.join(".zprofile").exists());
    std::fs::remove_dir_all(user).ok();
}

#[test]
fn zsh_gets_the_path_in_the_home_folder_without_zdotdir() {
    let user = temp_user("home");
    add_to_path_in_zsh(&user, None);
    assert!(adds_bin(&user.join(".zprofile"), &user));
    std::fs::remove_dir_all(user).ok();
}
