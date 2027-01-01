use super::*;
use crate::manifest::{is_commit, is_valid_crate};

const MAX_ICON: u64 = 4 * 1024 * 1024;

/// What Cargo builds: one package of a repository, at one commit.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceCode {
    repository: String,
    commit: String,
    package: String,
}

impl SourceCode {
    pub(super) fn new(app: &App, build: &SourceBuild) -> Result<Self> {
        let Some((owner, repo)) = app.manifest.github() else {
            bail!("{} has no GitHub repository to build from", app.manifest.name);
        };
        if !is_commit(&build.commit) || !is_valid_crate(&build.package) {
            bail!(
                "The registry entry for {} has an invalid source build.",
                app.manifest.name
            );
        }
        Ok(SourceCode {
            repository: format!("https://github.com/{owner}/{repo}"),
            commit: build.commit.clone(),
            package: build.package.clone(),
        })
    }

    pub fn repository(&self) -> &str {
        &self.repository
    }

    pub fn short_commit(&self) -> &str {
        &self.commit[..7]
    }

    pub(super) fn origin(&self) -> String {
        format!("{}/tree/{}", self.repository, self.commit)
    }

    fn args(&self) -> Vec<String> {
        ["install", "--locked", "--git", &self.repository, "--rev", &self.commit]
            .map(str::to_string)
            .to_vec()
    }

    pub(super) fn command_text(&self) -> String {
        format!("cargo {} {}", self.args().join(" "), self.package)
    }

    fn command(&self, root: &Path, target: &Path) -> Result<CommandLine> {
        let cargo = which("cargo").ok_or_else(|| Error::new("Cargo is not installed"))?;
        let mut args = self.args();
        for (option, dir) in [("--root", root), ("--target-dir", target)] {
            args.extend([option.to_string(), dir.to_string_lossy().into_owned()]);
        }
        args.push(self.package.clone());
        Ok(CommandLine {
            env: path_with(&cargo, &root.join("bin")),
            program: cargo,
            args,
        })
    }

    pub(super) fn build(
        &self,
        app: &App,
        os: Os,
        stage: &Path,
        run: impl FnOnce(&CommandLine) -> Result<()>,
    ) -> Result<(PathBuf, Vec<Extracted>)> {
        let name = &app.manifest.name;
        if os == Os::Macos && !has_apple_tools() {
            bail!(
                "Building {name} needs Apple's command line tools. Run `xcode-select --install` in a terminal, and try again when they are installed."
            );
        }
        let root = stage.join("built");
        run(&self.command(&root, &stage.join("target"))?).map_err(|e| {
            Error::new(format!(
                "{name} could not be built, so nothing was installed. Its README at {} says what building it needs. {e}",
                self.repository
            ))
        })?;
        let programs = root.join("bin");
        let files = programs_in(&programs)?;
        if os != Os::Macos || !app.manifest.gui {
            return Ok((programs, files));
        }
        let Some(program) = find_executables(app, &files, &programs, os).into_iter().next() else {
            bail!("Cargo built no program for {name}, so nothing was installed.");
        };
        let content = stage.join("content");
        mac_app(app, &programs.join(program.path), &content)?;
        Ok((content, Vec::new()))
    }
}

// EXTERNAL: an app started from the Finder gets a short PATH, and a Cargo that is not rustup's looks for `rustc` there.
// Cargo also tells people to add the folder it installs into to PATH when it is not there.
fn path_with(cargo: &Path, installs_into: &Path) -> Vec<(String, String)> {
    let old = std::env::var_os("PATH").unwrap_or_default();
    let first = cargo.parent().map(Path::to_path_buf);
    let last = [installs_into.to_path_buf()];
    std::env::join_paths(first.into_iter().chain(std::env::split_paths(&old)).chain(last))
        .ok()
        .and_then(|path| path.into_string().ok())
        .map(|path| ("PATH".to_string(), path))
        .into_iter()
        .collect()
}

// EXTERNAL: macOS has a `cc` also without the tools, which only opens a dialog that offers them.
fn has_apple_tools() -> bool {
    quietly("xcode-select", &["-p".as_ref()])
}

fn quietly(program: &str, args: &[&std::ffi::OsStr]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn programs_in(dir: &Path) -> Result<Vec<Extracted>> {
    let mut files: Vec<Extracted> = fs::read_dir(dir)
        .map_err(io_at("read", dir))?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| Extracted {
            path: PathBuf::from(e.file_name()),
            executable: true,
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

fn mac_app(app: &App, program: &Path, content: &Path) -> Result<()> {
    let bundle = content.join(format!("{}.app", bundle_name(&app.manifest.name)));
    let inside = bundle.join("Contents");
    let (programs, resources) = (inside.join("MacOS"), inside.join("Resources"));
    for dir in [&programs, &resources] {
        fs::create_dir_all(dir).map_err(io_at("create", dir))?;
    }
    let file = program.file_name().unwrap_or_default();
    let exe = programs.join(file);
    fs::rename(program, &exe).map_err(io_at("move the program to", &exe))?;
    make_executable(&exe)?;
    let has_icon = draw_icon(app, content, &resources.join("icon.icns"));
    let plist = inside.join("Info.plist");
    fs::write(&plist, info_plist(app, &file.to_string_lossy(), has_icon)).map_err(io_at("write", &plist))?;
    if !quietly(
        "codesign",
        &["--force".as_ref(), "--sign".as_ref(), "-".as_ref(), bundle.as_os_str()],
    ) {
        bail!(
            "macOS could not sign {} after it was built, so nothing was installed.",
            app.manifest.name
        );
    }
    Ok(())
}

fn bundle_name(name: &str) -> String {
    name.replace(['/', ':'], "-").trim_start_matches('.').to_string()
}

fn draw_icon(app: &App, scratch: &Path, icns: &Path) -> bool {
    let Some(url) = app.manifest.icon.as_deref().or(app.meta.icon.as_deref()) else {
        return false;
    };
    let picture = scratch.with_file_name("icon");
    let fetched = net::get_bytes(url, MAX_ICON).is_ok_and(|bytes| fs::write(&picture, bytes).is_ok());
    // EXTERNAL: an .icns file holds only some sizes, and 512 is one of them.
    let args = ["-s", "format", "icns", "-z", "512", "512"].map(std::ffi::OsStr::new);
    let paths = [picture.as_os_str(), "--out".as_ref(), icns.as_os_str()];
    fetched && quietly("sips", &[&args[..], &paths[..]].concat())
}

fn info_plist(app: &App, program: &str, has_icon: bool) -> String {
    let version = app.meta.latest_version.as_deref().map_or("0", version::display);
    let id = format!("store.rustyard.built.{}", app.id().replace('_', "-"));
    let mut entries = vec![
        ("CFBundleName", app.manifest.name.as_str()),
        ("CFBundleIdentifier", &id),
        ("CFBundleExecutable", program),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", version),
    ];
    if has_icon {
        entries.push(("CFBundleIconFile", "icon"));
    }
    let entries: String = entries
        .into_iter()
        .map(|(key, value)| format!("<key>{key}</key><string>{}</string>\n", escaped(value)))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict>\n{entries}<key>NSHighResolutionCapable</key><true/>\n</dict></plist>\n"
    )
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::temp_dir;
    use crate::manifest::Manifest;
    use crate::platform::Arch;
    use crate::registry::Meta;

    const COMMIT: &str = "03ed0c6c497e325f1511e652828501df2473db51";

    fn app(gui: bool) -> App {
        let text = format!("name = \"Play & Co\"\nrepository = \"https://github.com/a/play_er\"\ngui = {gui}\n");
        App {
            manifest: Manifest::parse(&text, "play_er").unwrap(),
            meta: Meta {
                latest_version: Some("v1.2.0".into()),
                platforms: vec![Os::Windows],
                source_build: Some(SourceBuild {
                    package: "player".into(),
                    commit: COMMIT.into(),
                    platforms: vec![Os::Macos, Os::Linux],
                }),
                ..Meta::default()
            },
        }
    }

    fn host(os: Os, managers: Vec<Manager>) -> Host {
        let platform = Platform { os, arch: Arch::X86_64 };
        Host::with_managers(platform, managers)
    }

    fn planned(app: &App, os: Os, managers: Vec<Manager>) -> Result<Plan> {
        plan::plan_with(app, &host(os, managers), &Config::default(), &|_, _| true)
    }

    #[test]
    fn an_app_without_a_file_for_this_system_is_built_from_its_pinned_commit() {
        let plan = planned(&app(true), Os::Macos, vec![Manager::Cargo]).unwrap();
        assert_eq!(
            plan.command().unwrap(),
            format!("cargo install --locked --git https://github.com/a/play_er --rev {COMMIT} player")
        );
        assert_eq!(plan.verification, Verification::SourceCommit);
        assert!(plan.is_automatic() && !plan.elevated);
        assert!(!unattended(&plan), "code from the project never runs without a yes");
    }

    #[test]
    fn a_source_build_needs_cargo_and_a_system_it_is_listed_for() {
        let why = |os, managers| planned(&app(true), os, managers).unwrap_err().to_string();
        assert!(why(Os::Macos, vec![Manager::Homebrew]).contains("https://rustup.rs"));
        assert!(why(Os::Windows, vec![Manager::Cargo]).contains("cannot be installed automatically"));
    }

    #[test]
    fn a_release_file_and_a_package_come_before_a_source_build() {
        let mut ready = app(false);
        ready.meta.assets = vec![Asset {
            name: "player-x86_64-unknown-linux-gnu.tar.gz".into(),
            url: "https://github.com/a/play_er/releases/download/v1.2.0/player-x86_64-unknown-linux-gnu.tar.gz".into(),
            size: 1,
            digest: None,
        }];
        let plan = planned(&ready, Os::Linux, vec![Manager::Cargo]).unwrap();
        assert!(matches!(plan.action, Action::Download { .. }));
        let mut packaged = app(false);
        packaged.manifest.packages.insert("homebrew".into(), "player".into());
        let plan = planned(&packaged, Os::Macos, vec![Manager::Homebrew, Manager::Cargo]).unwrap();
        assert!(matches!(plan.action, Action::Package { .. }));
    }

    #[test]
    fn a_branch_or_an_option_is_never_built() {
        for (commit, package) in [("main", "player"), (COMMIT, "--config=x"), ("", "player")] {
            let mut wrong = app(false);
            let build = wrong.meta.source_build.as_mut().unwrap();
            (build.commit, build.package) = (commit.into(), package.into());
            assert!(
                planned(&wrong, Os::Linux, vec![Manager::Cargo]).is_err(),
                "{commit} {package}"
            );
        }
    }

    #[test]
    fn a_mac_app_names_its_program_and_escapes_its_name() {
        let plist = info_plist(&app(true), "player", false);
        assert!(plist.contains("<key>CFBundleName</key><string>Play &amp; Co</string>"));
        assert!(plist.contains("<key>CFBundleExecutable</key><string>player</string>"));
        assert!(plist.contains("<string>store.rustyard.built.play-er</string>"));
        assert!(plist.contains("<key>CFBundleShortVersionString</key><string>1.2.0</string>"));
        assert!(!plist.contains("CFBundleIconFile"));
        assert_eq!(bundle_name("../a/b:c"), "-a-b-c");
    }

    #[test]
    fn a_failed_build_says_where_to_read_what_it_needs() {
        if which("cargo").is_none() {
            return;
        }
        let app = app(false);
        let source = SourceCode::new(&app, app.meta.source_build.as_ref().unwrap()).unwrap();
        let dir = Cleanup(temp_dir("build-fails"));
        let why = source
            .build(&app, Os::Linux, &dir.0, |_| Err(Error::new("no alsa")))
            .unwrap_err()
            .to_string();
        assert!(why.contains("nothing was installed") && why.contains("README at https://github.com/a/play_er"));
        assert!(why.ends_with("no alsa"));
    }
}
