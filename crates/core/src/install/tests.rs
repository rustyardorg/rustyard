use super::plan::Offers;
use super::*;
use crate::manifest::Manifest;
use crate::platform::Arch;
use crate::registry::Meta;

fn app(binaries: &[&str]) -> App {
    App {
        manifest: Manifest::parse(
            &format!(
                "name = \"Tool\"\nrepository = \"https://github.com/a/tool\"\nbinaries = [{}]",
                binaries
                    .iter()
                    .map(|b| format!("\"{b}\""))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            "tool",
        )
        .unwrap(),
        meta: Meta::default(),
    }
}

fn ex(p: &str, x: bool) -> Extracted {
    Extracted {
        path: PathBuf::from(p),
        executable: x,
    }
}

#[test]
fn finds_programs() {
    let find_executables = |app: &App, files: &[Extracted], os| -> Vec<PathBuf> {
        let found = place::find_executables(app, files, Path::new("missing"), os);
        found.into_iter().map(|p| p.path).collect()
    };
    let files = [
        ex("tool-1.0/doc/README.md", false),
        ex("tool-1.0/complete/tool.bash", true),
        ex("tool-1.0/tool", true),
        ex("tool-1.0/libfoo.so", true),
    ];
    assert_eq!(
        find_executables(&app(&[]), &files, Os::Linux),
        [PathBuf::from("tool-1.0/tool")]
    );
    let win = [
        ex("t/tool.exe", false),
        ex("t/uninstall.exe", false),
        ex("t/x.dll", false),
    ];
    assert_eq!(
        find_executables(&app(&[]), &win, Os::Windows),
        [PathBuf::from("t/tool.exe")]
    );
    let named = [ex("t/rg", false), ex("t/other", true)];
    assert_eq!(
        find_executables(&app(&["rg"]), &named, Os::Linux),
        [PathBuf::from("t/rg")]
    );
}

#[test]
fn verify_checks() {
    let h = "a".repeat(64);
    let pin = Check {
        pinned: Some(h.clone()),
        ..Check::default()
    };
    assert_eq!(verify_with(&pin, None, "f", &h).unwrap(), Verification::RegistryPin);
    assert!(verify_with(&pin, None, "f", &"b".repeat(64)).is_err());
    let dig = Check {
        digest: Some(format!("sha256:{h}")),
        ..Check::default()
    };
    assert_eq!(verify_with(&dig, None, "f", &h).unwrap(), Verification::GithubDigest);
    assert!(verify_with(&dig, None, "f", &"b".repeat(64)).is_err());
    assert_eq!(
        verify_with(&Check::default(), None, "f", &h).unwrap(),
        Verification::Unverified
    );
}

#[test]
fn publisher_checksum_is_checked_next_to_the_digest() {
    let h = "a".repeat(64);
    let both = Check {
        checksum_file: Some(("https://example.com/f.sha256".into(), false)),
        digest: Some(format!("sha256:{h}")),
        ..Check::default()
    };
    let sums = format!("{h}  f\n");
    assert_eq!(
        verify_with(&both, Some(&sums), "f", &h).unwrap(),
        Verification::PublisherChecksum
    );
    let other = format!("{}  f\n", "b".repeat(64));
    assert!(verify_with(&both, Some(&other), "f", &h).is_err());
    let got = verify_with(&both, None, "f", &h).unwrap();
    assert_eq!(got, Verification::GithubDigest);
    let only_file = Check {
        digest: None,
        ..both.clone()
    };
    let got = verify_with(&only_file, None, "f", &h).unwrap();
    assert!(keeps_promise(Verification::PublisherChecksum, got, "f").is_err());
    let pinned = Check {
        pinned: Some(h.clone()),
        ..both
    };
    let fetch = ChecksumFetch::start(&pinned);
    assert!(fetch.0.is_none());
    assert_eq!(fetch.verify(&pinned, "f", &h).unwrap(), Verification::RegistryPin);
}

#[test]
fn stem_checksum_file_needs_the_asset_named() {
    let names = [
        "zellij-x86_64-pc-windows-msvc.zip",
        "zellij-x86_64-pc-windows-msvc.sha256sum",
    ];
    let assets: Vec<Asset> = names
        .iter()
        .map(|n| Asset {
            name: n.to_string(),
            url: format!("https://example.com/{n}"),
            size: 1,
            digest: None,
        })
        .collect();
    let (action, verification) = download_action(&assets, &assets[0], Format::Zip, &mut Vec::new());
    let Action::Download { check, .. } = action else {
        panic!("not a download");
    };
    assert_eq!(verification, Verification::PublisherChecksum);
    assert_eq!(
        check.checksum_file,
        Some((
            "https://example.com/zellij-x86_64-pc-windows-msvc.sha256sum".into(),
            false
        ))
    );
}

#[test]
fn plans_from_index_without_network() {
    let mut a = app(&[]);
    a.meta.latest_version = Some("v1.2.0".into());
    a.meta.assets = vec![
        Asset {
            name: "tool-x86_64-unknown-linux-musl.tar.gz".into(),
            url: "https://github.com/a/tool/releases/download/v1.2.0/tool-x86_64-unknown-linux-musl.tar.gz".into(),
            size: 10,
            digest: Some(format!("sha256:{}", "c".repeat(64))),
        },
        Asset {
            name: "tool-x86_64-pc-windows-msvc.zip".into(),
            url: "https://github.com/a/tool/releases/download/v1.2.0/tool-x86_64-pc-windows-msvc.zip".into(),
            size: 10,
            digest: None,
        },
    ];
    let host = host(Os::Linux, &[]);
    let p = plan(&a, &host, &Config::default(), &[]).unwrap();
    assert_eq!(p.version, "v1.2.0");
    let block = |versions: &[&str], sha256: &[&str]| crate::policy::Block {
        app: "tool".into(),
        versions: versions.iter().map(|v| v.to_string()).collect(),
        sha256: sha256.iter().map(|v| v.to_string()).collect(),
        reason: "Compromised.".into(),
        date: "2026-12-17".into(),
    };
    let err = plan(&a, &host, &Config::default(), &[block(&["1.2.0"], &[])]).unwrap_err();
    assert_eq!(err.0, "Tool 1.2.0 was pulled from Rustyard on 2026-12-17: Compromised.");
    assert!(plan(&a, &host, &Config::default(), &[block(&[], &[&"c".repeat(64)])]).is_err());
    assert!(plan(&a, &host, &Config::default(), &[block(&[], &[])]).is_err());
    assert!(plan(&a, &host, &Config::default(), &[block(&["1.1.0"], &[&"d".repeat(64)])]).is_ok());
    assert_eq!(p.verification, Verification::GithubDigest);
    assert!(p.is_automatic());
    let mac_arm = Platform {
        os: Os::Macos,
        arch: Arch::Aarch64,
    };
    let mac = Host::with_managers(mac_arm, vec![]);
    assert!(plan(&a, &mac, &Config::default(), &[]).is_err());
    a.meta.crate_name = Some("tool".into());
    let mac_cargo = Host::with_managers(mac_arm, vec![Manager::Cargo, Manager::CargoBinstall]);
    assert!(plan(&a, &mac_cargo, &Config::default(), &[]).is_err());
    let with_cargo = Config {
        install_with: Some(Manager::Cargo),
        ..Config::default()
    };
    assert!(plan(&a, &mac_cargo, &with_cargo, &[]).is_err());
    a.manifest.packages.insert("cargo".into(), "tool".into());
    let mut release_only = a.clone();
    release_only.manifest.install.insert(
        Os::Macos,
        crate::manifest::InstallOverride {
            kind: "github-release".into(),
            url: None,
            asset_pattern: None,
            arches: Vec::new(),
            emulation: true,
            sha256: None,
            package: None,
        },
    );
    assert!(plan(&release_only, &mac_cargo, &Config::default(), &[]).is_err());
    let mac_cargo = Host::with_managers(mac_arm, vec![Manager::Cargo]);
    let p = plan(&a, &mac_cargo, &Config::default(), &[]).unwrap();
    assert!(matches!(
        p.action,
        Action::Package {
            manager: Manager::Cargo,
            ..
        }
    ));
}

#[test]
fn a_missing_check_stops_the_installation() {
    use Verification::*;
    assert!(keeps_promise(PublisherChecksum, Unverified, "x").is_err());
    assert!(keeps_promise(PublisherChecksum, GithubDigest, "x").is_ok());
    assert!(keeps_promise(Unverified, Unverified, "x").is_ok());
}

#[test]
fn someone_elses_program_is_never_removed_or_overwritten() {
    let dir = crate::archive::tests::temp_dir("ours");
    let paths = Paths::under(dir.clone());
    let host = Host::with_managers(Platform::current().unwrap(), Vec::new());
    let name = format!("tool{}", host.platform.exe_suffix());
    let app = app(&["tool"]);
    let install = |data: &str| {
        let content = dir.join("content");
        fs::create_dir_all(&content).unwrap();
        fs::write(content.join(&name), data).unwrap();
        let r = Receipt {
            id: app.id().into(),
            name: "Tool".into(),
            version: "1".into(),
            method: Method::Managed { format: Format::Zip },
            source: String::new(),
            verification: Verification::GithubDigest,
            installed_at: 0,
            files: Vec::new(),
            executables: Vec::new(),
            launch: None,
            gui: false,
            replaces: Vec::new(),
            copies: Default::default(),
            sha256: None,
        };
        let r = place(&app, &host, &paths, &content, &[ex(&name, true)], r)?;
        receipts::save(&paths, &r)?;
        Ok::<_, Error>(r)
    };
    install("one").unwrap();
    let r = install("two").unwrap();
    let link = paths.bin.join(&name);
    assert_eq!(fs::read_to_string(&link).unwrap(), "two");

    let own = paths.apps.join(app.id()).join(&name);
    fs::remove_file(&own).unwrap();
    fs::write(&own, "updated itself").unwrap();
    install("two").unwrap();

    fs::remove_file(&link).unwrap();
    fs::write(&link, "own").unwrap();
    assert!(install("three").unwrap_err().0.contains("was changed"));
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(&link).unwrap();
        let said = install("three").unwrap_err().0;
        assert!(
            said.contains("could not read") && !said.contains("was changed"),
            "{said}"
        );
        drop(held);
    }
    let out = uninstall(&r, &paths, false).unwrap();
    assert_eq!(out.kept, std::slice::from_ref(&link));
    assert_eq!(fs::read_to_string(&link).unwrap(), "own");
    assert!(!paths.apps.join(app.id()).exists());

    fs::remove_file(&link).unwrap();
    let r = install("four").unwrap();
    let left = paths.apps.join(format!(".{}.old-123", app.id()));
    let mine = paths.apps.join(format!(".{}.old-mine", app.id()));
    fs::create_dir_all(&left).unwrap();
    fs::create_dir_all(&mine).unwrap();
    let running = paths.bin.join("tool.old-1797530285");
    fs::write(&running, "two").unwrap();
    let backups = ["tool.old-1", "tool.old-20261217193000"].map(|n| paths.bin.join(n));
    for b in &backups {
        fs::write(b, "own").unwrap();
    }
    let folder = paths.bin.join("tool.old-1797530286");
    fs::create_dir_all(&folder).unwrap();
    assert!(uninstall(&r, &paths, false).unwrap().kept.is_empty());
    assert!(!link.exists() && !left.exists() && mine.exists());
    assert_eq!(running.exists(), !cfg!(windows));
    assert!(backups.iter().all(|b| b.exists()) && folder.exists());
    fs::remove_dir_all(dir).ok();
}

#[cfg(unix)]
#[test]
fn apps_are_not_taken_from_behind_links() {
    let dir = crate::archive::tests::temp_dir("bundle");
    fs::create_dir_all(dir.join("system/Other.app")).unwrap();
    fs::create_dir_all(dir.join("image")).unwrap();
    std::os::unix::fs::symlink(dir.join("system"), dir.join("image/Applications")).unwrap();
    assert_eq!(find_app_bundle(&dir.join("image")), None);
    fs::create_dir_all(dir.join("image/Tool.app")).unwrap();
    assert_eq!(find_app_bundle(&dir.join("image")), Some(dir.join("image/Tool.app")));
    fs::remove_dir_all(dir).ok();
}

#[test]
fn libraries_are_not_installed() {
    let mut a = app(&[]);
    a.manifest.kind = Kind::Library;
    let host = Host::detect().unwrap();
    assert!(
        plan(&a, &host, &Config::default(), &[])
            .unwrap_err()
            .0
            .contains("cargo add")
    );
}

#[test]
fn updates_compare_versions() {
    let mut a = app(&[]);
    a.meta.latest_version = Some("v2.0.0".into());
    let index = Index {
        schema: 1,
        generated_at: String::new(),
        apps: vec![a],
        sections: Vec::new(),
        incumbents: vec![],
        rustyard: None,
        blocked: vec![],
        accepted: vec![],
        features: vec![],
    };
    let r = Receipt {
        id: "tool".into(),
        name: "Tool".into(),
        version: "v1.0.0".into(),
        method: Method::Managed { format: Format::Zip },
        source: String::new(),
        verification: Verification::Unverified,
        installed_at: 0,
        files: vec![],
        executables: vec![],
        launch: None,
        gui: false,
        replaces: vec![],
        copies: Default::default(),
        sha256: None,
    };
    assert_eq!(updates(&index, std::slice::from_ref(&r)).len(), 1);
    let current = Receipt {
        version: "2.0.0".into(),
        ..r.clone()
    };
    assert!(updates(&index, &[current]).is_empty());
    let mut pulled = index.clone();
    pulled.blocked.push(crate::policy::Block {
        app: "tool".into(),
        versions: vec!["2.0.0".into()],
        sha256: vec![],
        reason: "x".into(),
        date: "2026-12-17".into(),
    });
    assert!(updates(&pulled, std::slice::from_ref(&r)).is_empty());
}

#[test]
fn package_installs_update_through_their_manager() {
    let mut a = app(&[]);
    a.meta.latest_version = Some("v2.0.0".into());
    let mac_arm = Platform {
        os: Os::Macos,
        arch: Arch::Aarch64,
    };
    let host = Host::with_managers(mac_arm, vec![Manager::Homebrew]);
    let r = Receipt {
        id: "tool".into(),
        name: "Tool".into(),
        version: "v1.0.0".into(),
        method: Method::Package {
            manager: Manager::Homebrew,
            package: "tool".into(),
            installed_by: Some(InstalledBy::Rustyard),
        },
        source: "homebrew:tool".into(),
        verification: Verification::PackageManager,
        installed_at: 0,
        files: vec![],
        executables: vec![],
        launch: None,
        gui: false,
        replaces: vec![],
        copies: Default::default(),
        sha256: None,
    };
    let index = Index {
        schema: 1,
        generated_at: String::new(),
        apps: vec![a.clone()],
        sections: Vec::new(),
        incumbents: vec![],
        rustyard: None,
        blocked: vec![],
        accepted: vec![],
        features: vec![],
    };
    assert_eq!(updates(&index, std::slice::from_ref(&r)).len(), 1);

    let p = plan_for(&a, &host, &Config::default(), Some(&r), &[]).unwrap();
    assert_eq!(
        p.action,
        Action::Package {
            manager: Manager::Homebrew,
            package: "tool".into(),
            job: PackageJob::Update,
        }
    );
    assert_eq!(p.version, "v2.0.0");
    assert!(
        p.summary().starts_with("Ask Homebrew to update `tool`"),
        "{}",
        p.summary()
    );
    assert!(!unattended(&p), "a package manager never runs unasked");

    let old = Receipt {
        version: "1.5.0".into(),
        ..r.clone()
    };
    let said = behind(&old, "v2.0.0").unwrap();
    assert!(said.starts_with("Homebrew does not have 2.0.0 yet"), "{said}");
    assert!(
        behind(
            &Receipt {
                version: "2.0.0".into(),
                ..r.clone()
            },
            "v2.0.0"
        )
        .is_none()
    );
    assert!(updates(&index, std::slice::from_ref(&old)).len() == 1, "still offered");

    let gone = Host::with_managers(mac_arm, vec![]);
    let err = plan_for(&a, &gone, &Config::default(), Some(&r), &[]).unwrap_err();
    assert!(err.0.contains("not available on this computer"), "{err}");

    let pulled = crate::policy::Block {
        app: "tool".into(),
        versions: vec![],
        sha256: vec![],
        reason: "Compromised.".into(),
        date: "2026-12-17".into(),
    };
    let err = plan_for(&a, &host, &Config::default(), Some(&r), &[pulled]).unwrap_err();
    assert!(err.0.contains("was pulled from Rustyard"), "{err}");
}

fn packaged(binaries: &[&str]) -> App {
    let mut a = app(binaries);
    a.meta.latest_version = Some("v2.0.0".into());
    a.meta.assets = vec![Asset {
        name: "tool-x86_64-unknown-linux-musl.tar.gz".into(),
        url: "https://github.com/a/tool/releases/download/v2.0.0/tool-x86_64-unknown-linux-musl.tar.gz".into(),
        size: 10,
        digest: Some(format!("sha256:{}", "c".repeat(64))),
    }];
    for (k, v) in [("winget", "A.Tool"), ("apt", "tool"), ("homebrew-cask", "tool-app")] {
        a.manifest.packages.insert(k.into(), v.into());
    }
    a
}

fn host(os: Os, managers: &[Manager]) -> Host {
    Host::with_managers(Platform { os, arch: Arch::X86_64 }, managers.to_vec())
}

fn with(choice: Manager) -> Config {
    Config {
        install_with: Some(choice),
        ..Config::default()
    }
}

fn receipt(method: Method) -> Receipt {
    Receipt {
        id: "tool".into(),
        name: "Tool".into(),
        version: "v1.0.0".into(),
        method,
        source: String::new(),
        verification: Verification::GithubDigest,
        installed_at: 0,
        files: vec![],
        executables: vec![],
        launch: None,
        gui: false,
        replaces: vec![],
        copies: Default::default(),
        sha256: None,
    }
}

fn via(p: &Plan) -> Option<(Manager, &str, bool)> {
    match &p.action {
        Action::Package { manager, package, job } => Some((*manager, package, *job == PackageJob::Update)),
        Action::Download { .. } | Action::Build(_) => None,
    }
}

const ALL: Offers = &|_, _| true;

#[test]
fn direct_download_stays_the_default() {
    let h = host(Os::Linux, &[Manager::Apt, Manager::Cargo]);
    let p = plan_with(&packaged(&[]), &h, &Config::default(), ALL).unwrap();
    assert_eq!(via(&p), None);
    assert!(p.notes.is_empty());
}

#[test]
fn what_the_manager_already_has_is_taken_over_not_installed_again() {
    let h = host(Os::Linux, &[Manager::Apt]);
    let planned = || plan_with(&packaged(&[]), &h, &with(Manager::Apt), ALL).unwrap();
    let none: Offers = &|_, _| false;
    assert_eq!(adopt_if_present(planned(), none), planned());

    let p = adopt_if_present(planned(), ALL);
    assert!(matches!(
        p.action,
        Action::Package {
            job: PackageJob::Adopt,
            ..
        }
    ));
    assert_eq!(p.command(), None);
    assert!(p.summary().contains("Nothing is reinstalled"));
    assert!(p.notes[0].contains("not by Rustyard"));
    assert_eq!(p.notes.len(), 1);

    let update = plan_for(
        &packaged(&[]),
        &h,
        &Config::default(),
        Some(&receipt(Method::Package {
            manager: Manager::Apt,
            package: "tool".into(),
            installed_by: Some(InstalledBy::Rustyard),
        })),
        &[],
    )
    .unwrap();
    assert_eq!(adopt_if_present(update.clone(), ALL), update);
}

#[test]
fn an_app_found_here_is_taken_over_even_when_a_download_fits() {
    let a = packaged(&[]);
    let h = host(Os::Linux, &[Manager::Apt]);
    let download = plan_with(&a, &h, &Config::default(), ALL).unwrap();
    assert!(matches!(download.action, Action::Download { .. }));

    let here = Present {
        id: a.id().into(),
        manager: Manager::Apt,
        package: "tool".into(),
    };
    let p = adopt(&a, &here, &[]).unwrap();
    assert!(p.adopts());
    assert_eq!(via(&p), Some((Manager::Apt, "tool", false)));
    assert_eq!(p.command(), None);
    assert!(!p.elevated, "nothing runs, so no password is asked for");

    let pulled = Block {
        app: a.id().into(),
        versions: Vec::new(),
        sha256: Vec::new(),
        reason: "Malware.".into(),
        date: "2026-12-01".into(),
    };
    assert!(adopt(&a, &here, &[pulled]).is_err(), "not when it was pulled");
}

#[test]
fn the_chosen_manager_is_used_when_it_has_the_app() {
    let h = host(Os::Linux, &[Manager::Apt, Manager::Cargo]);
    let p = plan_with(&packaged(&[]), &h, &with(Manager::Apt), ALL).unwrap();
    assert_eq!(via(&p), Some((Manager::Apt, "tool", false)));
    assert_eq!(p.version, "v2.0.0");
    assert_eq!(p.verification, Verification::PackageManager);
    assert!(p.elevated && !unattended(&p));
    let only = Config {
        use_package_managers: false,
        ..with(Manager::Apt)
    };
    assert!(via(&plan_with(&packaged(&[]), &h, &only, ALL).unwrap()).is_some());
    let mac = host(Os::Macos, &[Manager::Homebrew, Manager::HomebrewCask]);
    let p = plan_with(&packaged(&[]), &mac, &with(Manager::Homebrew), ALL).unwrap();
    assert_eq!(via(&p), Some((Manager::HomebrewCask, "tool-app", false)));
    let mut both = packaged(&[]);
    both.manifest.packages.insert("homebrew".into(), "tool".into());
    for (gui, pkg) in [(false, "tool"), (true, "tool-app")] {
        both.manifest.gui = gui;
        let p = plan_with(&both, &mac, &with(Manager::Homebrew), ALL).unwrap();
        assert_eq!(via(&p).unwrap().1, pkg);
    }
    both.manifest.packages.insert("cargo".into(), "tool".into());
    both.meta.platforms = vec![Os::Linux];
    assert!(plan_with(&both, &host(Os::Macos, &[Manager::Cargo]), &with(Manager::Cargo), ALL).is_err());
    assert!(plan_with(&both, &h, &with(Manager::Cargo), ALL).is_ok());
}

#[test]
fn falls_back_and_says_so() {
    let a = packaged(&[]);
    let note = |h: &Host, choice, offers| {
        let p = plan_with(&a, h, &with(choice), offers).unwrap();
        assert_eq!(via(&p), None);
        assert_eq!(p.verification, Verification::GithubDigest);
        p.notes[0].clone()
    };
    let h = host(Os::Linux, &[Manager::Apt, Manager::Pacman]);
    assert_eq!(
        note(&h, Manager::Dnf, ALL),
        "DNF is not on this computer. It will be downloaded directly instead."
    );
    assert_eq!(
        note(&h, Manager::Pacman, ALL),
        "Rustyard knows of no pacman package for Tool. It will be downloaded directly instead."
    );
    assert_eq!(
        note(&h, Manager::Apt, &|_, _| false),
        "APT on this computer does not have Tool. It will be downloaded directly instead."
    );
    let win = host(Os::Windows, &[Manager::Winget, Manager::Scoop]);
    let p = plan_with(&a, &win, &with(Manager::Scoop), ALL).unwrap();
    assert_eq!(via(&p), Some((Manager::Winget, "A.Tool", false)));
    assert!(
        p.notes[0].ends_with("It will be installed with WinGet instead."),
        "{:?}",
        p.notes
    );
    let never = Config {
        use_package_managers: false,
        ..with(Manager::Scoop)
    };
    let e = plan_with(&a, &win, &never, ALL).unwrap_err().0;
    assert!(
        e.contains("no Scoop package") && e.contains("cannot be installed"),
        "{e}"
    );
}

fn release_route(a: &mut App, pattern: &str) {
    let text = format!("type = \"github-release\"\nasset_pattern = \"{pattern}\"");
    a.manifest.install.insert(Os::Macos, toml::from_str(&text).unwrap());
}

#[test]
fn a_release_route_without_a_file_does_not_fall_back() {
    let mut a = packaged(&[]);
    a.manifest.packages.insert("cargo".into(), "tool".into());
    let mac = host(Os::Macos, &[Manager::CargoBinstall, Manager::Cargo]);
    let p = plan_with(&a, &mac, &Config::default(), ALL).unwrap();
    assert_eq!(via(&p), Some((Manager::CargoBinstall, "tool", false)));
    release_route(&mut a, "tool-*-apple-darwin.tar.gz");
    let e = plan_with(&a, &mac, &Config::default(), ALL).unwrap_err().0;
    assert!(e.contains("cannot be installed here"), "{e}");
    for name in ["tool-macos-cli.tar.gz", "tool-macos-gui.tar.gz"] {
        a.meta.assets.push(Asset {
            name: name.into(),
            url: format!("https://github.com/a/tool/releases/download/v2.0.0/{name}"),
            size: 10,
            digest: None,
        });
    }
    release_route(&mut a, "tool-macos-*");
    let e = plan_with(&a, &mac, &Config::default(), ALL).unwrap_err().0;
    assert!(e.contains("needs a more specific asset_pattern"), "{e}");
}

#[test]
fn crates_are_not_offered_for_other_systems() {
    let mut a = packaged(&[]);
    a.manifest.packages.insert("cargo".into(), "tool".into());
    a.meta.platforms = vec![Os::Linux];
    let cargo = [Manager::CargoBinstall, Manager::Cargo];
    for os in [Os::Windows, Os::Macos] {
        let h = host(os, &cargo);
        assert!(plan_with(&a, &h, &Config::default(), ALL).is_err(), "{os:?}");
        for m in cargo {
            let p = plan_with(&a, &h, &with(m), ALL);
            assert!(p.is_err(), "{os:?} {m:?}: {p:?}");
        }
    }
    a.meta.platforms.clear();
    let p = plan_with(&a, &host(Os::Macos, &cargo), &Config::default(), ALL).unwrap();
    assert_eq!(via(&p), Some((Manager::CargoBinstall, "tool", false)));
}

#[test]
fn updates_stay_with_what_installed_the_app() {
    let a = packaged(&[]);
    let h = host(Os::Linux, &[Manager::Apt, Manager::Cargo]);
    let direct = receipt(Method::Managed { format: Format::TarGz });
    let p = plan_for(&a, &h, &with(Manager::Apt), Some(&direct), &[]).unwrap();
    assert_eq!(via(&p), None);
    assert!(p.notes.is_empty() && unattended(&p));
    let apt = receipt(Method::Package {
        manager: Manager::Apt,
        package: "tool-old".into(),
        installed_by: Some(InstalledBy::Rustyard),
    });
    for config in [Config::default(), with(Manager::Cargo)] {
        let p = plan_for(&a, &h, &config, Some(&apt), &[]).unwrap();
        assert_eq!(via(&p), Some((Manager::Apt, "tool-old", true)));
        assert!(!unattended(&p));
    }
    let e = plan_for(&a, &host(Os::Linux, &[]), &Config::default(), Some(&apt), &[]).unwrap_err();
    assert!(e.0.contains("installed with APT"), "{e}");
    let mut moved = a.clone();
    moved.meta.assets.clear();
    moved.meta.assets.push(Asset {
        name: "tool.txt".into(),
        url: "https://github.com/a/tool/releases/download/v3/tool.txt".into(),
        size: 1,
        digest: None,
    });
    assert!(plan_for(&moved, &h, &Config::default(), Some(&direct), &[]).is_err());
    let text = "type = \"apt\"\npackage = \"tool\"";
    moved.manifest.install.insert(Os::Linux, toml::from_str(text).unwrap());
    let e = plan_for(&moved, &h, &Config::default(), Some(&direct), &[]).unwrap_err();
    assert!(e.0.contains("uninstall it and install it again"), "{e}");
}

#[test]
fn activity_records_actual_versions_and_keeps_private_data_out() {
    use activity::{Operation, Outcome};
    let dir = crate::archive::tests::temp_dir("activity-versions");
    let paths = Paths::under(dir.clone());
    let h = host(Os::Linux, &[Manager::Apt]);
    let p = plan_with(&packaged(&[]), &h, &with(Manager::Apt), ALL).unwrap();
    let mut r = receipt(Method::Managed { format: Format::Binary });
    r.source = "https://private.invalid/download".into();
    r.version = "1.0.0-rc.3+build".into();
    let done = |r: &Receipt| {
        Ok(Installed {
            receipt: r.clone(),
            note: Some("private output".into()),
            still_running: None,
        })
    };
    let run = |p: &Plan, r: &Receipt| activity::after_fetch(&paths, p, false, Ok(None), |_| done(r)).unwrap();
    run(&adopt_if_present(p.clone(), ALL), &r);
    assert!(activity::read(&paths).unwrap().is_empty());
    run(&p, &r);
    receipts::save(&paths, &r).unwrap();
    r.version = "/private/path --flag".into();
    r.method = Method::Assisted {
        format: Format::Installer,
    };
    run(&p, &r);
    let entries = activity::read(&paths).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].operation, Operation::Install);
    assert_eq!(entries[1].after.as_deref(), Some("1.0.0-rc.3+build"));
    assert_eq!(entries[0].operation, Operation::Update);
    assert_eq!(entries[0].outcome, Outcome::Assisted);
    assert_eq!(entries[0].before, entries[1].after);
    assert_eq!(entries[0].after, None);
    assert!(
        !fs::read_to_string(paths.data.join("activity.json"))
            .unwrap()
            .contains("private")
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn history_failures_never_fail_a_removal_or_hide_the_original_error() {
    let dir = crate::archive::tests::temp_dir("activity-offline");
    let paths = Paths::under(dir.clone());
    let r = receipt(Method::Managed { format: Format::Binary });
    receipts::save(&paths, &r).unwrap();
    fs::create_dir(paths.data.join("activity.lock")).unwrap();
    uninstall(&r, &paths, false).unwrap();
    assert!(receipts::load(&paths, &r.id).is_none());
    assert!(activity::read(&paths).unwrap().is_empty());
    let p = plan_with(&packaged(&[]), &host(Os::Linux, &[]), &Config::default(), ALL).unwrap();
    let failure = Error::new("network unavailable");
    let result = activity::after_fetch(&paths, &p, true, Err(failure.clone()), |_| unreachable!());
    assert_eq!(result.unwrap_err(), failure);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn uninstall_asks_the_manager_in_the_receipt() {
    let dir = crate::archive::tests::temp_dir("pkg-remove");
    let paths = Paths::under(dir.clone());
    let r = receipt(Method::Package {
        manager: Manager::Apt,
        package: "--bad".into(),
        installed_by: Some(InstalledBy::Rustyard),
    });
    receipts::save(&paths, &r).unwrap();
    let e = uninstall(&r, &paths, false).unwrap_err();
    assert!(e.0.contains("invalid package name"), "{e}");
    let entries = activity::read(&paths).unwrap();
    assert_eq!(entries[0].operation, activity::Operation::Remove);
    assert_eq!(entries[0].outcome, activity::Outcome::Failed);
    assert!(
        receipts::load(&paths, "tool").is_some(),
        "a failed removal keeps the receipt"
    );
    fs::remove_dir_all(dir).ok();
}

#[test]
fn the_receipt_remembers_who_installed_a_package() {
    let by = |who| {
        receipt(Method::Package {
            manager: Manager::Apt,
            package: "tool".into(),
            installed_by: who,
        })
    };
    let (rustyard, user) = (Some(InstalledBy::Rustyard), Some(InstalledBy::User));
    assert_eq!(installed_by(PackageJob::Install, None), rustyard);
    assert_eq!(installed_by(PackageJob::Adopt, None), user);
    for who in [rustyard, user, None] {
        assert_eq!(installed_by(PackageJob::Update, Some(&by(who))), who);
    }
}

#[test]
fn stopping_to_manage_an_app_leaves_it_to_its_package_manager() {
    let dir = crate::archive::tests::temp_dir("stop managing");
    let paths = Paths {
        isolated: true,
        ..Paths::under(dir.clone())
    };
    let mut r = receipt(Method::Package {
        manager: Manager::Apt,
        package: "--bad".into(),
        installed_by: Some(InstalledBy::User),
    });
    r.replaces = vec![crate::replace::Takeover {
        command: "ls".into(),
        mode: crate::replace::Mode::Redirect,
        program: "tool".into(),
    }];
    receipts::save(&paths, &r).unwrap();
    crate::replace::sync(&paths).unwrap();
    assert!(crate::replace::has_names(&paths, &r));
    let said = stop_managing(&r, &paths).unwrap();
    assert!(said.contains("no longer manages") && said.contains("APT"), "{said}");
    assert!(receipts::load(&paths, "tool").is_none());
    assert!(!crate::replace::has_names(&paths, &r), "`ls` is the old one again");

    let own = receipt(Method::Managed { format: Format::Zip });
    receipts::save(&paths, &own).unwrap();
    let e = stop_managing(&own, &paths).unwrap_err();
    assert!(e.0.contains("Uninstall it instead"), "{e}");
    assert!(receipts::load(&paths, "tool").is_some());
    fs::remove_dir_all(dir).ok();
}

#[test]
fn another_failed_swap_keeps_the_only_copy_from_an_interrupted_update() {
    let dir = crate::archive::tests::temp_dir("swap interrupted");
    let dst = dir.join("app");
    let previous = dir.join(format!(".app.old-{}", std::process::id()));
    fs::create_dir(&previous).unwrap();
    fs::write(previous.join("v"), "old").unwrap();
    let unrelated = dir.join(".other.old-123");
    fs::write(&unrelated, "other").unwrap();

    assert!(swap_into(&dir.join("missing"), &dst).is_err());
    assert_eq!(fs::read_to_string(previous.join("v")).unwrap(), "old");
    assert!(!dst.exists());

    let staged = dir.join("next");
    fs::create_dir(&staged).unwrap();
    fs::write(staged.join("v"), "next").unwrap();
    swap_into(&staged, &dst).unwrap();
    assert_eq!(fs::read_to_string(dst.join("v")).unwrap(), "next");
    assert!(!previous.exists());
    assert_eq!(fs::read_to_string(unrelated).unwrap(), "other");
    fs::remove_dir_all(dir).ok();
}

#[test]
fn a_failed_swap_keeps_the_old_version() {
    let dir = crate::archive::tests::temp_dir("swap fails");
    let dst = dir.join("app");
    fs::create_dir_all(&dst).unwrap();
    fs::write(dst.join("v"), "old").unwrap();
    assert!(swap_into(&dir.join("missing"), &dst).is_err());
    assert_eq!(fs::read_to_string(dst.join("v")).unwrap(), "old");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "nothing left beside it");
    fs::remove_dir_all(dir).ok();
}

#[cfg(windows)]
#[test]
fn swaps_in_files_that_are_open() {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ: u32 = 1;
    let dir = crate::archive::tests::temp_dir("swap open");
    let (src, dst) = (dir.join("staged"), dir.join("app"));
    for (d, v) in [(&src, "new"), (&dst, "old")] {
        fs::create_dir_all(d).unwrap();
        fs::write(d.join("v"), v).unwrap();
    }
    let open = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(src.join("v"))
        .unwrap();
    swap_into(&src, &dst).unwrap();
    assert_eq!(fs::read_to_string(dst.join("v")).unwrap(), "new");
    drop(open);
    fs::remove_dir_all(dir).ok();
}

#[test]
fn an_install_stopped_before_its_receipt_is_finished_next_time() {
    let dir = crate::archive::tests::temp_dir("stopped");
    let paths = Paths::under(dir.clone());
    let host = Host::with_managers(Platform::current().unwrap(), Vec::new());
    let name = format!("tool{}", host.platform.exe_suffix());
    let app = app(&["tool"]);
    let place_only = |data: &str| {
        let content = dir.join("content");
        fs::create_dir_all(&content).unwrap();
        fs::write(content.join(&name), data).unwrap();
        let r = receipt(Method::Managed { format: Format::Zip });
        place(&app, &host, &paths, &content, &[ex(&name, true)], r)
    };
    let install = |data: &str| {
        let r = place_only(data)?;
        receipts::save(&paths, &r)?;
        settle(&paths, &r.id);
        Ok::<_, Error>(r)
    };
    let link = paths.bin.join(&name);
    let pending = paths.receipts.join("tool.pending");

    place_only("one").unwrap();
    assert!(receipts::load(&paths, "tool").is_none() && pending.exists());
    install("two").unwrap();
    assert!(!pending.exists());

    place_only("three").unwrap();
    install("four").unwrap();
    assert_eq!(fs::read_to_string(&link).unwrap(), "four");

    place_only("five").unwrap();
    if cfg!(windows) {
        fs::remove_file(&link).unwrap();
        fs::write(&link, "four").unwrap();
    }
    install("six").unwrap();
    assert_eq!(fs::read_to_string(&link).unwrap(), "six");

    place_only("seven").unwrap();
    fs::remove_file(&link).unwrap();
    fs::write(&link, "own").unwrap();
    assert!(install("eight").unwrap_err().0.contains("was changed"));
    assert_eq!(fs::read_to_string(&link).unwrap(), "own");

    let fresh = Paths::under(dir.join("fresh"));
    let content = dir.join("content");
    fs::create_dir_all(&content).unwrap();
    fs::write(content.join(&name), "nine").unwrap();
    let r = receipt(Method::Managed { format: Format::Zip });
    place(&app, &host, &fresh, &content, &[ex(&name, true)], r.clone()).unwrap();
    let own = fresh.apps.join("tool").join(&name);
    fs::remove_file(&own).unwrap();
    fs::write(&own, "mine").unwrap();
    fs::create_dir_all(&content).unwrap();
    fs::write(content.join(&name), "ten").unwrap();
    let err = place(&app, &host, &fresh, &content, &[ex(&name, true)], r).unwrap_err();
    assert!(err.0.contains("not recorded as Rustyard's"), "{err}");
    assert_eq!(fs::read_to_string(&own).unwrap(), "mine");
    assert!(!fresh.receipts.join("tool.pending").exists());
    fs::remove_dir_all(dir).ok();
}

#[test]
fn tidies_what_interrupted_installs_left() {
    let dir = crate::archive::tests::temp_dir("tidy");
    let paths = Paths::under(dir.clone());
    let now = 1_700_000_000;
    let stage = |name: String| {
        let d = paths.staging.join(name);
        fs::create_dir_all(d.join("dl")).unwrap();
        fs::write(d.join("dl").join("a.zip"), "x").unwrap();
        d
    };
    let old = now - 2 * 24 * 60 * 60;
    let gone = [
        stage(format!("tool-12-{old}")),
        stage(format!("rustyard-12-{old}")),
        stage(format!("my-tool-12-0-{old}")),
        stage(format!("my-tool-12-2-{old}")),
        stage(format!("{}-12-1-{old}", "a".repeat(64))),
    ];
    let keep = [
        stage(format!("rustyard-13-{}", now - 60)),
        stage(format!("my-tool-13-0-{}", now - 60)),
        stage("notes".into()),
        stage("notes-2026".into()),
        stage("notes-2026-01".into()),
        stage("backup-2026-04-01".into()),
        stage("backup-1-20260401".into()),
        stage("release-1-2".into()),
        stage(format!("tool-0-{old}")),
        stage(format!("tool-01-{old}")),
        stage(format!("tool-0-0-{old}")),
        stage(format!("tool-01-0-{old}")),
        stage(format!("tool-12-00-{old}")),
        stage(format!("tool-12-01-{old}")),
        stage(format!("tool-4294967296-{old}")),
        stage(format!("tool-4294967296-0-{old}")),
        stage(format!("tool-12-4294967296-{old}")),
        stage(format!("tool-12-0{old}")),
        stage(format!("my-tool-copy-{old}")),
        stage(format!("café-12-{old}")),
        stage(format!("tool-+12-{old}")),
        stage(format!("tool-12-+{old}")),
    ];
    let file = paths.staging.join(format!("tool-12-1-{old}"));
    fs::write(&file, "keep").unwrap();
    let installer = |id: &str, age: u64| {
        let d = paths.downloads.join(id);
        fs::create_dir_all(&d).unwrap();
        let f = d.join("setup.msi");
        fs::write(&f, "x").unwrap();
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(now - age);
        fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(when)
            .unwrap();
        d
    };
    let expired = installer("old", 8 * 24 * 60 * 60);
    let recent = installer("new", 24 * 60 * 60);
    tidy_at(&paths, now);
    assert!(!expired.exists() && recent.exists() && file.is_file());
    for dir in gone {
        assert!(!dir.exists(), "kept {}", dir.display());
    }
    for dir in keep {
        assert!(dir.is_dir(), "removed {}", dir.display());
    }
    fs::remove_dir_all(dir).ok();
}

#[test]
#[cfg(windows)]
fn a_file_the_antivirus_blocked_is_not_called_changed() {
    let path = Path::new(r"C:\bin\tool.exe");
    for code in [225, 226] {
        let said = place::unreadable("Tool", path, &std::io::Error::from_raw_os_error(code)).0;
        assert!(said.starts_with(r"your antivirus blocked C:\bin\tool.exe."), "{said}");
    }
    let said = place::unreadable("Tool", path, &std::io::Error::from_raw_os_error(5)).0;
    assert!(said.starts_with(r"could not read C:\bin\tool.exe"), "{said}");
}

#[test]
fn only_known_windows_launch_failures_explain_a_block() {
    use crate::{BlockReason, LaunchTarget};
    use std::io;

    let failed = |e: &io::Error| LaunchTarget::App("工具 Kit".into()).failed(e);
    for (code, expected) in [
        (4551, Some(BlockReason::ApplicationControl)),
        (1260, Some(BlockReason::Policy)),
        (577, Some(BlockReason::Signature)),
        (225, Some(BlockReason::Antivirus)),
        (226, Some(BlockReason::Removed)),
        (5, None),
        (2, None),
        (3, None),
        (32, None),
        (98765, None),
    ] {
        let os = io::Error::from_raw_os_error(code);
        assert!(Error::from(io::Error::from_raw_os_error(code)).launch_block().is_none());
        let error = failed(&os);
        assert!(!error.is_network());
        if let Some(reason) = expected.filter(|_| cfg!(windows)) {
            let block = error.launch_block().unwrap();
            assert_eq!((block.code, block.reason), (code, reason));
            assert_eq!(error.0.matches(&code.to_string()).count(), 1);
            assert_eq!(error.0.contains("Smart App Control"), code == 4551);
            assert!(error.0.contains("工具 Kit"));
        } else {
            assert_eq!(error, Error::new(os.to_string()));
        }
    }
    assert_eq!(failed(&io::Error::other("os error 4551")), Error::new("os error 4551"));
    assert!(Error::network("timeout").is_network());
}

#[cfg(windows)]
#[test]
fn a_launch_block_names_the_program_windows_was_asked_to_start() {
    use crate::LaunchTarget;
    let program = std::env::current_exe().unwrap();
    let mut r = Receipt {
        name: "工具 Kit".into(),
        launch: Some(program.clone()),
        gui: true,
        ..receipt(Method::Managed { format: Format::Binary })
    };
    let blocked = |_: &mut Command| Err(std::io::Error::from_raw_os_error(4551));
    let target = |e: Error| e.launch_block().unwrap().target.clone();
    let app = launch::launch_with(&r, None, &[], blocked).unwrap_err();
    assert_eq!(target(app), LaunchTarget::App(r.name.clone()));
    launch::launch_with(&r, None, &[], |cmd| {
        assert_eq!(cmd.get_program(), program);
        Ok(())
    })
    .unwrap();
    r.gui = false;
    let terminal = launch::launch_with(&r, None, &[], blocked).unwrap_err();
    assert_eq!(target(terminal), LaunchTarget::Helper("cmd".into()));

    let file = Path::new("工具 Kit Setup.exe");
    let installer = open_installer(file, Format::Installer, blocked).unwrap_err();
    assert_eq!(target(installer), LaunchTarget::Installer("工具 Kit Setup.exe".into()));
    let msi = open_installer(Path::new("Kit.msi"), Format::Msi, blocked).unwrap_err();
    assert!(!msi.0.contains("Kit.msi"));
    assert_eq!(target(msi), LaunchTarget::Helper("msiexec".into()));
}

#[test]
fn opening_an_app_whose_program_is_gone_says_so() {
    let dir = crate::archive::tests::temp_dir("gone");
    let program = dir.join("tool.exe");
    let r = Receipt {
        launch: Some(program.clone()),
        gui: true,
        ..receipt(Method::Managed { format: Format::Binary })
    };
    let said = launch(&r, None, &[]).unwrap_err().0;
    assert!(
        said.contains("antivirus") && said.contains(&program.display().to_string()),
        "{said}"
    );
    fs::remove_dir_all(dir).ok();
}

#[test]
fn an_install_error_names_the_path() {
    let mut a = app(&[]);
    a.meta.latest_version = Some("v1.2.0".into());
    a.meta.assets = vec![Asset {
        name: "tool-x86_64-unknown-linux-musl.tar.gz".into(),
        url: "https://example.invalid/tool-x86_64-unknown-linux-musl.tar.gz".into(),
        size: 10,
        digest: Some(format!("sha256:{}", "c".repeat(64))),
    }];
    let host = host(Os::Linux, &[]);
    let p = plan(&a, &host, &Config::default(), &[]).unwrap();
    assert!(matches!(p.action, Action::Download { .. }));
    let dir = crate::archive::tests::temp_dir("error-path");
    let mut paths = Paths::under(dir.clone());
    paths.staging = dir.join("staging-is-a-file");
    fs::write(&paths.staging, "not a folder").unwrap();
    let err = execute(&p, &a, &host, &paths, Console::Detached, &mut |_| {}).unwrap_err();
    assert!(
        err.0.contains(&paths.staging.display().to_string()),
        "the error does not name {}: {}",
        paths.staging.display(),
        err.0
    );
}

#[test]
fn a_failed_test_here_is_a_note_and_nothing_more() {
    use crate::compat::{Outcome, Report};
    let mut a = packaged(&[]);
    let h = host(Os::Linux, &[]);
    let test = |platform, outcome| Report {
        platform,
        version: "v2.0.0".into(),
        sha256: Some("c".repeat(64)),
        outcome,
        tested_at: "2026-12-18T10:00:00Z".into(),
        detail: Some("tool did not start: exit code 127".into()),
    };
    a.meta.tested = vec![test(h.platform, Outcome::Starts)];
    assert!(plan(&a, &h, &Config::default(), &[]).unwrap().notes.is_empty());

    let elsewhere = Platform {
        os: Os::Linux,
        arch: Arch::Aarch64,
    };
    a.meta.tested = vec![test(elsewhere, Outcome::Fails)];
    assert!(plan(&a, &h, &Config::default(), &[]).unwrap().notes.is_empty());

    a.meta.tested = vec![test(h.platform, Outcome::Fails)];
    let p = plan(&a, &h, &Config::default(), &[]).unwrap();
    assert_eq!(p.notes.len(), 1);
    assert!(p.notes[0].starts_with("Did not install or start in Rustyard's install check on Linux x86-64"));
    assert!(unattended(&p), "auto-update still applies");
}

#[test]
fn cargo_leaves_builds_from_a_path_or_repository_alone() {
    use crate::pkgmgr::cargo_copy;

    let list = "tool v1.0.0:\n    tool\nother v2.0.0 (/tmp/other):\n    other\n";
    assert_eq!(cargo_copy(list, "tool"), Ok(true));
    assert_eq!(cargo_copy(list, "missing"), Ok(false));
    for manager in [Manager::Cargo, Manager::CargoBinstall] {
        let h = host(Os::Linux, &[manager]);
        let mut app = packaged(&[]);
        app.manifest.packages.insert("cargo".into(), "tool".into());
        let planned = || plan_with(&app, &h, &with(manager), ALL).unwrap();
        for source in [r"C:\src\tool", "https://example.org/tool#abc"] {
            let local = format!("tool v2.0.0 ({source}):\n    tool\n");
            let ask = |_: Manager, pkg: &str| cargo_copy(&local, pkg);
            let e = adopting(planned(), &ask).unwrap_err();
            assert!(e.to_string().contains("another source"), "{e}");
            for job in [PackageJob::Install, PackageJob::Adopt, PackageJob::Update] {
                let e = check_copy(job, "Tool", manager, || cargo_copy(&local, "tool")).unwrap_err();
                assert!(e.to_string().contains("another source"), "{job:?}: {e}");
            }
        }
        let published = |_: Manager, pkg: &str| cargo_copy(list, pkg);
        assert!(adopting(planned(), &published).unwrap().adopts());
        let missing = |_: Manager, pkg: &str| cargo_copy("", pkg);
        assert_eq!(adopting(planned(), &missing).unwrap(), planned());
        assert!(check_copy(PackageJob::Update, "Tool", manager, || published(manager, "tool")).is_ok());
        assert!(check_copy(PackageJob::Update, "Tool", manager, || Ok(false)).is_ok());
        let e = check_copy(PackageJob::Update, "Tool", manager, || Err(CopyError::TimedOut)).unwrap_err();
        assert!(e.to_string().contains("gave no answer"), "{e}");
    }
}

#[test]
fn a_failed_cargo_listing_stops_installation_and_adoption() {
    use PackageJob::{Adopt, Install, Update};

    let mut app = packaged(&[]);
    app.manifest.packages.insert("cargo".into(), "tool".into());
    for manager in [Manager::Cargo, Manager::CargoBinstall] {
        let host = host(Os::Linux, &[manager]);
        let config = with(manager);
        let old = plan_for_asking(&app, &host, &config, None, &[], &|_, _| Ok(true)).unwrap();
        assert!(old.adopts());
        for why in [CopyError::OtherSource, CopyError::Unavailable, CopyError::NoCargo] {
            let standalone = manager == Manager::CargoBinstall && why == CopyError::NoCargo;
            let plan = plan_for_checking(&app, &host, &config, None, &[], &|_, _| Err(why));
            if standalone {
                assert_eq!(via(&plan.unwrap()), Some((manager, "tool", false)));
            } else {
                assert!(plan.is_err(), "{manager:?} {why:?}");
            }
            for job in [Install, Adopt, Update] {
                let result = check_copy(job, "Tool", manager, || Err(why));
                assert_eq!(
                    result.is_ok(),
                    standalone && job != Adopt,
                    "{manager:?} {job:?} {why:?}"
                );
            }
        }
    }
}

#[test]
fn planning_an_update_or_a_pulled_install_does_not_ask_the_manager() {
    let mut app = packaged(&[]);
    app.manifest.packages.insert("cargo".into(), "tool".into());
    let blocked = Block {
        app: "tool".into(),
        versions: vec!["2.0.0".into()],
        sha256: vec![],
        reason: "Pulled.".into(),
        date: "2026-12-17".into(),
    };
    let _: Asks = &Manager::has_installed;
    let _: CheckCopy = &Manager::matching_copy;
    for manager in [Manager::Cargo, Manager::CargoBinstall, Manager::Apt] {
        let h = host(Os::Linux, &[manager]);
        let r = receipt(Method::Package {
            manager,
            package: "tool".into(),
            installed_by: None,
        });
        let config = with(manager);
        let pulled = std::slice::from_ref(&blocked);
        let never = |_, _: &str| panic!("unexpected package query");
        let e = plan_for_checking(&app, &h, &config, Some(&r), pulled, &never).unwrap_err();
        assert!(e.to_string().contains("was pulled from Rustyard"), "{e}");
        let update = plan_for_checking(&app, &h, &config, Some(&r), &[], &never).unwrap();
        assert_eq!(via(&update), Some((manager, "tool", true)));
        if manager == Manager::Apt {
            assert!(check_copy(PackageJob::Update, "Tool", manager, || panic!()).is_ok());
        } else {
            let e = plan_for_checking(&app, &h, &config, None, pulled, &never).unwrap_err();
            assert!(e.to_string().contains("was pulled from Rustyard"), "{e}");
        }
        assert!(plan_for_asking(&app, &h, &config, Some(&r), &[], &|_, _| panic!()).is_ok());
    }
}

#[test]
fn a_package_install_or_adoption_stops_when_its_manager_gives_no_answer() {
    let no_answer = || Err(crate::pkgmgr::TimedOut.into());
    for job in [PackageJob::Install, PackageJob::Adopt] {
        let e = check_copy(job, "Tool", Manager::Winget, no_answer)
            .unwrap_err()
            .to_string();
        assert!(e.contains("WinGet gave no answer"), "{job:?}: {e}");
        assert!(e.contains("nothing was changed"), "{job:?}: {e}");
        assert!(!e.contains("no longer installed"), "{job:?}: {e}");
    }
    let e = check_copy(PackageJob::Install, "Tool", Manager::Winget, || Ok(true))
        .unwrap_err()
        .to_string();
    assert!(e.contains("already installed with WinGet"), "{e}");
    assert!(check_copy(PackageJob::Install, "Tool", Manager::Winget, || Ok(false)).is_ok());
    let e = check_copy(PackageJob::Adopt, "Tool", Manager::Winget, || Ok(false))
        .unwrap_err()
        .to_string();
    assert!(e.contains("no longer installed"), "{e}");
    assert!(check_copy(PackageJob::Adopt, "Tool", Manager::Winget, || Ok(true)).is_ok());
    assert!(
        check_copy(
            PackageJob::Update,
            "Tool",
            Manager::Winget,
            || -> std::result::Result<bool, _> { panic!("an update does not ask") }
        )
        .is_ok()
    );
}

#[test]
fn a_plan_to_install_a_package_stops_when_its_manager_gives_no_answer() {
    let h = host(Os::Linux, &[Manager::Apt]);
    let planned = || plan_with(&packaged(&[]), &h, &with(Manager::Apt), ALL).unwrap();

    let e = adopting(planned(), &|_, _| Err(crate::pkgmgr::TimedOut.into()))
        .unwrap_err()
        .to_string();
    assert!(e.contains("APT gave no answer"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    assert_eq!(adopting(planned(), &|_, _| Ok(false)).unwrap(), planned());
    assert!(adopting(planned(), &|_, _| Ok(true)).unwrap().adopts());
}

#[test]
fn winget_and_scoop_can_be_answered_on_windows() {
    let detached = |os| -> Vec<Manager> {
        Manager::ALL
            .into_iter()
            .filter(|m| Console::Watched.fit_for(*m, os) == Console::Detached)
            .collect()
    };
    assert_eq!(detached(Os::Windows), [Manager::Winget, Manager::Scoop]);
    assert!(detached(Os::Macos).is_empty());
    assert!(detached(Os::Linux).is_empty());
    for manager in Manager::ALL {
        assert_eq!(Console::Terminal.fit_for(manager, Os::Windows), Console::Terminal);
    }
}

#[cfg(unix)]
#[test]
fn a_watched_manager_is_heard_and_a_detached_one_is_not() {
    let dir = crate::archive::tests::temp_dir("watched");
    let paths = Paths::under(dir.clone());
    let echo = CommandLine {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "echo pouring".into()],
        env: Vec::new(),
    };
    let heard = |console| {
        let mut lines = Vec::new();
        run_manager(&echo, console, &paths, &mut |p| {
            if let Progress::Output(out) = p {
                lines.extend(out.lines);
            }
        })
        .unwrap();
        lines
    };
    assert_eq!(heard(Console::Watched), ["pouring"]);
    assert!(heard(Console::Detached).is_empty());
    fs::remove_dir_all(dir).ok();
}
