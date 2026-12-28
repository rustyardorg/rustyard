#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn temp_user(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rustyard-test-path-{tag}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn add_to_path(user: &Path, shell: &str, vars: &[(&str, &Path)]) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rustyard"));
    cmd.args(["path", "--add"])
        .env("RUSTYARD_HOME", user.join("rustyard"))
        .env("HOME", user)
        .env("SHELL", shell)
        .env_remove("ZDOTDIR")
        .env_remove("XDG_CONFIG_HOME")
        .stdin(Stdio::null());
    for (name, value) in vars {
        cmd.env(name, value);
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

fn add_to_path_in_zsh(user: &Path, zdotdir: Option<&Path>) {
    let vars: Vec<(&str, &Path)> = zdotdir.map(|d| ("ZDOTDIR", d)).into_iter().collect();
    add_to_path(user, "/bin/zsh", &vars);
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

fn fish_adds_bin(file: &Path, user: &Path) -> bool {
    let bin = format!("'{}'", user.join("rustyard").join("bin").display());
    std::fs::read_to_string(file).is_ok_and(|text| {
        text.lines().any(|l| l == format!("if not contains -- {bin} $PATH"))
            && text.lines().any(|l| l.trim() == format!("set -gx PATH {bin} $PATH"))
    })
}

#[test]
fn fish_gets_the_path_in_its_conf_d() {
    let user = temp_user("fish");
    add_to_path(&user, "/usr/bin/fish", &[]);
    assert!(fish_adds_bin(&user.join(".config/fish/conf.d/rustyard.fish"), &user));
    assert!(adds_bin(&user.join(".profile"), &user));
    std::fs::remove_dir_all(user).ok();
}

#[test]
fn fish_gets_the_path_where_xdg_config_home_points() {
    let user = temp_user("fish-xdg");
    let config = user.join("dots");
    add_to_path(&user, "/usr/bin/fish", &[("XDG_CONFIG_HOME", &config)]);
    assert!(fish_adds_bin(&config.join("fish/conf.d/rustyard.fish"), &user));
    assert!(!user.join(".config").exists());
    std::fs::remove_dir_all(user).ok();
}

#[test]
fn fish_gets_the_path_when_another_shell_logs_in() {
    let user = temp_user("fish-not-login");
    std::fs::create_dir_all(user.join(".config/fish")).unwrap();
    add_to_path(&user, "/bin/bash", &[]);
    assert!(fish_adds_bin(&user.join(".config/fish/conf.d/rustyard.fish"), &user));
    std::fs::remove_dir_all(user).ok();
}

#[test]
fn no_fish_file_without_fish() {
    let user = temp_user("no-fish");
    add_to_path(&user, "/bin/bash", &[]);
    assert!(!user.join(".config").exists());
    std::fs::remove_dir_all(user).ok();
}

#[test]
fn fish_gets_the_lines_once() {
    let user = temp_user("fish-twice");
    add_to_path(&user, "/usr/bin/fish", &[]);
    add_to_path(&user, "/usr/bin/fish", &[]);
    let text = std::fs::read_to_string(user.join(".config/fish/conf.d/rustyard.fish")).unwrap();
    assert_eq!(text.matches("set -gx PATH").count(), 1, "{text}");
    std::fs::remove_dir_all(user).ok();
}
