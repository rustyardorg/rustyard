#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct User {
    home: PathBuf,
    rustyard: PathBuf,
    shell: &'static str,
    moved: Option<(&'static str, PathBuf)>,
}

impl User {
    fn new(tag: &str, shell: &'static str) -> User {
        let home = std::env::temp_dir().join(format!("rustyard-test-path-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&home).ok();
        std::fs::create_dir_all(&home).unwrap();
        User {
            rustyard: home.join("rustyard"),
            home,
            shell,
            moved: None,
        }
    }

    fn add_to_path(&self) -> String {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rustyard"));
        cmd.args(["path", "--add"])
            .env("RUSTYARD_HOME", &self.rustyard)
            .env("HOME", &self.home)
            .env("SHELL", self.shell)
            .env_remove("ZDOTDIR")
            .env_remove("XDG_CONFIG_HOME")
            .stdin(Stdio::null());
        if let Some((name, dir)) = &self.moved {
            cmd.env(name, dir);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn bin(&self) -> String {
        self.rustyard.join("bin").display().to_string()
    }

    fn times_added(&self, profile: &str) -> usize {
        let line = format!("export PATH=\"{}:$PATH\"", self.bin());
        count(&self.home.join(profile), &line)
    }

    fn times_added_in_fish(&self, config: &str) -> usize {
        let line = format!("contains -- '{0}' $PATH; or set -gx PATH '{0}' $PATH", self.bin());
        count(&self.home.join(config), &line)
    }
}

impl Drop for User {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.home).ok();
    }
}

fn count(file: &Path, line: &str) -> usize {
    std::fs::read_to_string(file).map_or(0, |text| text.lines().filter(|l| *l == line).count())
}

#[test]
fn zsh_gets_the_path_where_zdotdir_points() {
    let mut user = User::new("zdotdir", "/bin/zsh");
    user.moved = Some(("ZDOTDIR", user.home.join("dots/zsh")));
    user.add_to_path();
    assert_eq!(user.times_added("dots/zsh/.zprofile"), 1);
    assert!(!user.home.join(".zprofile").exists());
}

#[test]
fn zsh_gets_the_path_in_the_home_folder_without_zdotdir() {
    let user = User::new("home", "/bin/zsh");
    user.add_to_path();
    assert_eq!(user.times_added(".zprofile"), 1);
}

#[test]
fn fish_gets_the_path_once_in_its_config() {
    let user = User::new("fish", "/usr/bin/fish");
    user.add_to_path();
    user.add_to_path();
    assert_eq!(user.times_added_in_fish(".config/fish/config.fish"), 1);
}

#[test]
fn fish_gets_the_path_where_xdg_config_home_points() {
    let mut user = User::new("fish-xdg", "/usr/bin/fish");
    user.moved = Some(("XDG_CONFIG_HOME", user.home.join("xdg")));
    user.add_to_path();
    assert_eq!(user.times_added_in_fish("xdg/fish/config.fish"), 1);
    assert!(!user.home.join(".config/fish").exists());
}

#[test]
fn bash_gets_the_path_in_the_login_file_it_reads() {
    for (there, read) in [
        (&[".bash_login"][..], ".bash_login"),
        (&[".bash_profile", ".bash_login"], ".bash_profile"),
        (&[], ".profile"),
    ] {
        let user = User::new("bash", "/bin/bash");
        for file in there {
            std::fs::write(user.home.join(file), "mine\n").unwrap();
        }
        user.add_to_path();
        for file in [".bash_profile", ".bash_login"] {
            assert_eq!(user.times_added(file), usize::from(file == read), "{there:?}: {file}");
        }
        assert_eq!(user.times_added(".profile"), 1);
    }
}

#[test]
fn a_moved_rustyard_home_is_added_too() {
    let mut user = User::new("moved", "/bin/bash");
    user.add_to_path();
    user.rustyard = user.home.join("elsewhere");
    assert!(user.add_to_path().contains("Added "));
    assert_eq!(user.times_added(".profile"), 1);
    assert!(user.add_to_path().contains("already adds"));
    assert_eq!(user.times_added(".profile"), 1);
}

#[test]
fn a_shell_reads_back_a_folder_name_with_special_characters() {
    let mut user = User::new("special", "/bin/sh");
    user.rustyard = user.home.join(r#"a$b `c` "d" \e"#);
    user.add_to_path();
    let out = Command::new("/bin/sh")
        .args(["-c", r#". "$HOME/.profile"; printf %s "$PATH""#])
        .env("HOME", &user.home)
        .env("PATH", "/usr/bin")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), format!("{}:/usr/bin", user.bin()));
}
