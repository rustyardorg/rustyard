use super::*;
use crate::manifest::Manifest;
use crate::platform::Arch;
use crate::registry::Meta;

const ELF: &[u8] = b"\x7fELF program";
const MACH_O: &[u8] = b"\xcf\xfa\xed\xfe program";

fn app(binaries: &[&str]) -> App {
    let manifest = format!("name = \"Tool\"\nrepository = \"https://github.com/a/tool\"\nbinaries = {binaries:?}");
    App {
        manifest: Manifest::parse(&manifest, "tool").unwrap(),
        meta: Meta::default(),
    }
}

fn host(os: Os) -> Host {
    Host::with_managers(Platform { os, arch: Arch::X86_64 }, Vec::new())
}

fn receipt() -> Receipt {
    Receipt {
        id: "tool".into(),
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
    }
}

type File<'a> = (&'a str, bool, &'a [u8]);

fn unpack(content: &Path, files: &[File]) -> Vec<Extracted> {
    files
        .iter()
        .map(|(path, executable, data)| {
            let file = content.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, data).unwrap();
            Extracted {
                path: PathBuf::from(path),
                executable: *executable,
            }
        })
        .collect()
}

fn on_path(binaries: &[&str], os: Os, files: &[File]) -> Result<Vec<String>> {
    let dir = crate::archive::tests::temp_dir("layout");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir.join("home"));
    let content = dir.join("content");
    let files = unpack(&content, files);
    let r = place(&app(binaries), &host(os), &paths, &content, &files, receipt())?;
    Ok(r.executables
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect())
}

#[test]
fn a_program_named_after_its_platform_gets_its_own_name() {
    for (file, os) in [
        ("tool-linux-amd64", Os::Linux),
        ("tool-aarch64-unknown-linux-musl", Os::Linux),
        ("tool-x86_64-apple-darwin", Os::Macos),
        ("tool-v1.2.3-x86_64-linux", Os::Linux),
        ("tool_linux_x64", Os::Linux),
    ] {
        assert_eq!(
            on_path(&["tool"], os, &[(file, true, ELF)]).unwrap(),
            ["tool"],
            "{file}"
        );
    }
    let windows = [("tool-x86_64-pc-windows-msvc.exe", false, &b"MZ"[..])];
    assert_eq!(on_path(&["tool"], Os::Windows, &windows).unwrap(), ["tool.exe"]);
}

#[test]
fn a_program_with_another_name_is_not_taken_for_the_one_in_the_registry() {
    for file in ["krokiet", "tool-helper-x86_64-apple-darwin", "toolbox", "tool-gui"] {
        assert!(on_path(&["tool"], Os::Linux, &[(file, true, ELF)]).is_err(), "{file}");
    }
}

#[test]
fn the_exact_name_wins_over_a_similar_one() {
    let files = [("tool-linux-amd64", true, ELF), ("bin/tool", true, &b"exact"[..])];
    let dir = crate::archive::tests::temp_dir("layout exact");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir.join("home"));
    let content = dir.join("content");
    let files = unpack(&content, &files);
    let r = place(&app(&["tool"]), &host(Os::Linux), &paths, &content, &files, receipt()).unwrap();
    assert_eq!(r.executables, [paths.bin.join("tool")]);
    assert_eq!(fs::read(&r.executables[0]).unwrap(), b"exact");
}

fn launcher(category: &str, files: &[File]) -> (String, PathBuf, Cleanup) {
    let dir = crate::archive::tests::temp_dir("launcher");
    let cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir.join("home"));
    let content = dir.join("content");
    let files = unpack(&content, files);
    let mut app = app(&["tool"]);
    app.manifest.category = Some(category.into());
    let gui = Receipt { gui: true, ..receipt() };
    place(&app, &host(Os::Linux), &paths, &content, &files, gui).unwrap();
    let text = fs::read_to_string(paths.desktop_entries.join("rustyard-tool.desktop")).unwrap();
    (text, paths.apps.join("tool"), cleanup)
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    data.extend(width.to_be_bytes());
    data.extend(height.to_be_bytes());
    data
}

fn icon_line(icon: &Path) -> String {
    format!("Icon={}", icon.to_string_lossy().replace('\\', "\\\\"))
}

fn has_line(text: &str, line: &str) -> bool {
    text.lines().any(|l| l == line)
}

#[test]
fn a_launcher_uses_the_icon_and_categories_the_app_ships() {
    let shipped = b"[Desktop Entry]\nType=Application\nName=Tool\nExec=tool %F\nIcon=org.example.tool\n\
        Categories=Office;WordProcessor;\n[Desktop Action new]\nIcon=other\nCategories=Game;\n";
    let (text, target, _cleanup) = launcher(
        "productivity",
        &[
            ("tool-1/bin/tool", true, ELF),
            ("tool-1/share/applications/org.example.tool.desktop", false, shipped),
            (
                "tool-1/share/icons/hicolor/64x64/apps/org.example.tool.png",
                false,
                b"png",
            ),
            (
                "tool-1/share/icons/hicolor/256x256/apps/org.example.tool.png",
                false,
                b"png",
            ),
            ("tool-1/share/icons/hicolor/512x512/apps/other.png", false, b"png"),
        ],
    );
    let icon = target.join("tool-1/share/icons/hicolor/256x256/apps/org.example.tool.png");
    assert!(has_line(&text, &icon_line(&icon)), "{text}");
    assert!(has_line(&text, "Categories=Office;WordProcessor;"), "{text}");
}

#[test]
fn a_shipped_entry_may_quote_its_program_and_give_its_icon_as_a_file() {
    for exec in ["/usr/bin/tool", "\"/opt/my app/tool\" --new"] {
        for icon in ["org.a.tool", "org.a.tool.png", "/usr/share/pixmaps/org.a.tool.svg"] {
            let shipped = format!("[Desktop Entry]\nExec={exec}\nIcon={icon}\nCategories=Office;\n");
            let (text, target, _cleanup) = launcher(
                "system",
                &[
                    ("tool", true, ELF),
                    ("share/applications/org.a.tool.desktop", false, shipped.as_bytes()),
                    ("share/icons/hicolor/64x64/apps/org.a.tool.png", false, b"png"),
                    ("share/icons/hicolor/64x64/apps/org.a.other.png", false, b"png"),
                ],
            );
            let shown = target.join("share/icons/hicolor/64x64/apps/org.a.tool.png");
            assert!(has_line(&text, &icon_line(&shown)), "{exec} {icon}: {text}");
            assert!(has_line(&text, "Categories=Office;"), "{exec} {icon}: {text}");
        }
    }
}

#[test]
fn an_icon_the_shipped_entry_names_is_found_outside_the_icon_theme() {
    let entry = b"[Desktop Entry]\nExec=tool %u\nIcon=org.a.Tool\n";
    for icon in ["extras/org.a.Tool.svg", "assets/org.a.Tool.png"] {
        let (text, target, _cleanup) = launcher(
            "system",
            &[
                ("tool", true, ELF),
                ("extras/org.a.Tool.desktop", false, entry),
                (icon, false, &png(256, 256)),
                ("assets/other.svg", false, b"svg"),
            ],
        );
        assert!(has_line(&text, &icon_line(&target.join(icon))), "{icon}: {text}");
    }
}

#[test]
fn a_picture_that_is_not_the_named_icon_is_not_used() {
    let entry = b"[Desktop Entry]\nExec=tool\nIcon=tool\n";
    let wide = png(1280, 720);
    let square = png(256, 256);
    for (path, data) in [
        ("docs/tool.png", &wide[..]),
        ("docs/tool.png", b"not a png"),
        ("docs/usage.png", &square),
        ("icons/tool-symbolic.svg", b"svg"),
        ("icons/symbolic/tool.svg", b"svg"),
    ] {
        let (text, _, _cleanup) = launcher(
            "system",
            &[("tool", true, ELF), ("tool.desktop", false, entry), (path, false, data)],
        );
        assert!(!text.contains("Icon="), "{path}: {text}");
    }
}

#[test]
fn an_icon_in_the_theme_wins_over_one_elsewhere() {
    let (text, target, _cleanup) = launcher(
        "system",
        &[
            ("tool", true, ELF),
            ("tool.desktop", false, b"[Desktop Entry]\nExec=tool\nIcon=tool\n"),
            ("assets/tool.svg", false, b"svg"),
            ("share/icons/hicolor/64x64/apps/tool.png", false, b"png"),
        ],
    );
    let icon = target.join("share/icons/hicolor/64x64/apps/tool.png");
    assert!(has_line(&text, &icon_line(&icon)), "{text}");
}

#[test]
fn shipped_categories_may_leave_out_the_last_semicolon() {
    let entry = b"[Desktop Entry]\nExec=tool\nCategories=AudioVideo;Player;Game\n";
    let (text, _, _cleanup) = launcher("system", &[("tool", true, ELF), ("tool.desktop", false, entry)]);
    assert!(has_line(&text, "Categories=AudioVideo;Player;Game;"), "{text}");
}

#[test]
fn a_launcher_keeps_the_keywords_and_window_class_the_app_ships() {
    let entry = b"[Desktop Entry]\nExec=tool\nKeywords=IRC;Chat\nStartupWMClass=org.a.Tool\n\
        MimeType=text/plain;\n[Desktop Action new]\nKeywords=other;\n";
    let (text, _, _cleanup) = launcher("system", &[("tool", true, ELF), ("tool.desktop", false, entry)]);
    assert!(has_line(&text, "Keywords=IRC;Chat;"), "{text}");
    assert!(has_line(&text, "StartupWMClass=org.a.Tool"), "{text}");
    assert!(!text.contains("MimeType"), "{text}");
}

#[test]
fn a_launcher_leaves_out_keywords_and_window_class_the_app_does_not_ship() {
    let odd = b"[Desktop Entry]\nExec=tool\nKeywords=\nStartupWMClass=a\x07b\n";
    let other = b"[Desktop Entry]\nExec=helper\nKeywords=x;\nStartupWMClass=helper\n";
    for shipped in [&odd[..], other] {
        let (text, _, _cleanup) = launcher("system", &[("tool", true, ELF), ("a.desktop", false, shipped)]);
        assert!(!text.contains("Keywords") && !text.contains("StartupWMClass"), "{text}");
    }
}

#[test]
fn a_launcher_without_a_shipped_entry_uses_the_registry_category() {
    let (text, target, _cleanup) = launcher(
        "games",
        &[
            ("bin/tool", true, ELF),
            ("share/icons/hicolor/512x512/apps/tool.png", false, b"png"),
            ("share/icons/hicolor/scalable/apps/tool.svg", false, b"svg"),
            ("share/icons/hicolor/symbolic/apps/tool-symbolic.svg", false, b"svg"),
        ],
    );
    let icon = target.join("share/icons/hicolor/scalable/apps/tool.svg");
    assert!(has_line(&text, &icon_line(&icon)), "{text}");
    assert!(has_line(&text, "Categories=Game;"), "{text}");
}

#[test]
fn a_launcher_does_not_guess_between_icons() {
    let (text, _, _cleanup) = launcher(
        "terminal",
        &[
            ("tool", true, ELF),
            ("share/icons/hicolor/64x64/apps/one.png", false, b"png"),
            ("share/icons/hicolor/64x64/apps/two.png", false, b"png"),
            ("docs/screenshot.png", false, b"png"),
        ],
    );
    assert!(!text.contains("Icon="), "{text}");
    assert!(has_line(&text, "Categories=Utility;"), "{text}");
}

#[test]
fn a_shipped_entry_for_another_program_or_with_odd_categories_is_not_used() {
    let other = b"[Desktop Entry]\nExec=helper\nCategories=Game;\n";
    let odd = b"[Desktop Entry]\nExec=/usr/bin/tool\nCategories=Off ice\\n;\n";
    for shipped in [&other[..], odd] {
        let files = [("tool", true, ELF), ("a.desktop", false, shipped)];
        let (text, _, _cleanup) = launcher("system", &files);
        assert!(has_line(&text, "Categories=System;"), "{text}");
    }
}

#[test]
fn letter_case_does_not_hide_a_program() {
    let windows = [("TopicBench.exe", false, &b"MZ"[..])];
    assert_eq!(
        on_path(&["topicbench"], Os::Windows, &windows).unwrap(),
        ["topicbench.exe"]
    );
}

#[test]
fn an_appimage_goes_by_the_names_in_the_registry() {
    let image = [("wezterm-gui.AppImage", true, ELF)];
    assert_eq!(
        on_path(&["wezterm-gui", "wezterm"], Os::Linux, &image).unwrap(),
        ["wezterm-gui"]
    );
    assert_eq!(
        on_path(&[], Os::Linux, &[("tool.AppImage", true, ELF)]).unwrap(),
        ["tool.AppImage"]
    );
}

#[test]
fn a_program_without_its_executable_bit_is_found() {
    let files = [
        ("tool-1/LICENSE", false, &b"MIT"[..]),
        ("tool-1/libtool.so", false, ELF),
        ("tool-1/tool", false, ELF),
    ];
    assert_eq!(on_path(&[], Os::Linux, &files).unwrap(), ["tool"]);
    assert_eq!(on_path(&[], Os::Macos, &[("tool", false, MACH_O)]).unwrap(), ["tool"]);
}

#[test]
fn a_named_program_wins_over_its_manual_or_completion_script() {
    use std::io::Write;

    let bash = &b"#!/usr/bin/env bash\ncomplete -F _tool tool\n"[..];
    let script = &b"#!/bin/sh\necho tool\n"[..];
    let cases = [
        (
            Os::Linux,
            "tool.1",
            &b".ie \\n(.g .ds Aq \\(aq\n.TH TOOL 1\n"[..],
            "bin/tool-x86_64-unknown-linux-musl",
            ELF,
        ),
        (
            Os::Macos,
            "tool.1",
            &b".nh\n.TH TOOL 1\n"[..],
            "bin/tool-aarch64-apple-darwin",
            MACH_O,
        ),
        (Os::Linux, "completions/tool", bash, "usr/bin/tool", ELF),
        (
            Os::Linux,
            "vendor_completions.d/tool",
            bash,
            "bin/tool-linux-amd64",
            script,
        ),
        (
            Os::Macos,
            "share/zsh/site-functions/tool",
            bash,
            "tool-1/usr/bin/tool",
            MACH_O,
        ),
    ];
    let mut wrong = Vec::new();
    for (os, extra, data, program, body) in cases {
        for executable in [true, false] {
            let dir = crate::archive::tests::temp_dir("layout shell files");
            let _cleanup = Cleanup(dir.clone());
            let archive = dir.join("tool.zip");
            let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
            for (file, bytes, bit) in [(extra, data, !executable), (program, body, executable)] {
                let opts = zip::write::SimpleFileOptions::default().unix_permissions(if bit { 0o755 } else { 0o644 });
                zip.start_file(file, opts).unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap();
            let content = dir.join("content");
            let files = archive::extract(&archive, Format::Zip, &content).unwrap();
            let paths = Paths::under(dir.join("home"));
            let r = place(&app(&["tool"]), &host(os), &paths, &content, &files, receipt()).unwrap();
            assert_eq!(fs::read(paths.apps.join("tool").join(extra)).unwrap(), data);
            if fs::read(&r.executables[0]).unwrap() != body {
                wrong.push((extra, program, executable));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_support_file_name_alone_does_not_disqualify_a_program() {
    let script = &b"#!/bin/sh\necho tool\n"[..];
    for (file, data) in [("tool.1", ELF), ("tool.1", script), ("tool-completion/tool", script)] {
        let dir = crate::archive::tests::temp_dir("layout versioned");
        let _cleanup = Cleanup(dir.clone());
        let entries = unpack(&dir, &[(file, true, data), ("usr/bin/tool-linux-amd64", true, ELF)]);
        let chosen = place::find_executables(&app(&["tool"]), &entries, &dir, Os::Linux);
        assert_eq!(chosen[0].path, Path::new(file));
    }
    for (path, data) in [("tool-v3.1", &b"echo tool\n"[..]), ("autocomplete/tool", script)] {
        assert_eq!(on_path(&["tool"], Os::Linux, &[(path, true, data)]).unwrap(), ["tool"]);
    }
    assert_eq!(
        on_path(&["tool"], Os::Windows, &[("completions/tool.exe", false, b"MZ")]).unwrap(),
        ["tool.exe"]
    );
}

#[test]
fn executable_documents_and_macos_leftovers_are_not_programs() {
    let files = [
        ("._tool", true, &b"\x00\x05\x16\x07"[..]),
        ("tool-1/LICENSE-APACHE", true, b"Apache"),
        ("tool-1/autocomplete/_tool", true, b"#compdef tool"),
        ("tool-1/tool", true, ELF),
        ("tool-1/tool-helper", true, b"#!/bin/sh\n"),
    ];
    assert_eq!(on_path(&[], Os::Linux, &files).unwrap(), ["tool", "tool-helper"]);
}

#[cfg(unix)]
#[test]
fn a_placed_program_can_be_run() {
    use std::os::unix::fs::PermissionsExt;
    let dir = crate::archive::tests::temp_dir("layout mode");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir.join("home"));
    let content = dir.join("content");
    let files = unpack(&content, &[("tool", false, ELF)]);
    fs::set_permissions(content.join("tool"), fs::Permissions::from_mode(0o644)).unwrap();
    place(&app(&["tool"]), &host(Os::Linux), &paths, &content, &files, receipt()).unwrap();
    let mode = fs::metadata(paths.bin.join("tool")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[cfg(windows)]
#[test]
fn a_launcher_works_below_a_folder_with_any_letters() {
    let dir = crate::archive::tests::temp_dir("layout Bjørn 日本");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir.join("home"));
    let content = dir.join("content");
    let cmd = std::env::var_os("ComSpec").unwrap();
    let mut placed = Vec::new();
    for _ in 0..2 {
        let files = unpack(&content, &[("tool.dll", false, b"dll"), ("tool.exe", false, b"")]);
        fs::copy(&cmd, content.join("tool.exe")).unwrap();
        let r = place(&app(&["tool"]), &host(Os::Windows), &paths, &content, &files, receipt()).unwrap();
        receipts::save(&paths, &r).unwrap();
        placed.push(r);
    }
    let r = placed.pop().unwrap();
    assert_eq!(r.executables, [paths.bin.join("tool.cmd")]);
    for name in ["tool", "\"tool\""] {
        use std::os::windows::process::CommandExt;
        let status = Command::new(&cmd)
            .raw_arg(format!("/d /s /c \"{name} /c exit 7\""))
            .env("PATH", &paths.bin)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(7), "{name}");
    }
    assert!(uninstall(&r, &paths, false).unwrap().kept.is_empty());
    assert!(!paths.bin.join("tool.cmd").exists());
}

#[cfg(windows)]
#[test]
fn uninstall_after_an_unfinished_update_removes_the_new_program() {
    let dir = crate::archive::tests::temp_dir("layout unfinished");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir.join("home"));
    let content = dir.join("content");
    let place_version = |data: &[u8]| {
        let files = unpack(&content, &[("tool.exe", false, data)]);
        place(&app(&["tool"]), &host(Os::Windows), &paths, &content, &files, receipt()).unwrap()
    };
    let old = place_version(b"one");
    receipts::save(&paths, &old).unwrap();
    settle(&paths, "tool");
    place_version(b"two");

    let out = uninstall(&old, &paths, false).unwrap();
    assert_eq!(out.kept, Vec::<PathBuf>::new());
    assert!(!paths.bin.join("tool.exe").exists());
}

#[test]
fn a_launcher_needs_its_header_and_any_recorded_checksum() {
    let dir = crate::archive::tests::temp_dir("launcher checks");
    let _cleanup = Cleanup(dir.clone());
    let target = dir.join("tool");
    let owned = |name: &str, bytes: &[u8], saved: &[(&str, &[u8])]| {
        let link = dir.join(name);
        fs::write(&link, bytes).unwrap();
        let mut r = receipt();
        for (file, data) in saved {
            r.copies.insert(file.to_string(), net::sha256(data));
        }
        still_ours(&r, &link, &target)
    };
    let script = format!("@echo off\r\n\"{}\" %*\r\n", target.join("tool.exe").display());
    let original = script.as_bytes();
    let edited = [original, b"rem local changes\r\n"].concat();
    let invalid = [original, b"\xff"].concat();
    let recorded = [("tool.cmd", original)];

    assert!(owned("tool.cmd", original, &[]));
    assert!(!owned("tool.cmd", b"other", &[]));
    assert!(owned("tool.cmd", original, &recorded));
    assert!(!owned("tool.cmd", &edited, &recorded));
    assert!(!owned("tool.cmd", b"other", &[("tool.cmd", b"other")]));
    assert!(!owned("tool.cmd", &invalid, &[("tool.cmd", &invalid)]));

    if cfg!(windows) {
        for name in ["Tool.cmd", "Tool.CMD"] {
            assert!(!owned(name, &edited, &recorded));
            assert!(owned(name, original, &recorded));
            assert!(!owned(name, original, &[(name, original), ("tool.cmd", &edited)]));
        }
        let mixed = [("Tool.CMD", original)];
        assert!(owned("tool.cmd", original, &mixed));
        assert!(owned("tool.CMD", original, &mixed));
        assert!(!owned("tool.cmd", &edited, &mixed));
        assert!(!owned(
            "tool.cmd",
            original,
            &[("Tool.cmd", original), ("tool.cmd", original)]
        ));
        assert!(!owned(
            "tool.cmd",
            original,
            &[("Tool.cmd", &edited), ("tool.cmd", original)]
        ));
        let saved = [("BjØrn.CmD", original)];
        assert!(owned("bjørn.cmd", original, &saved));
        assert!(owned("bjørn.CMD", original, &saved));
        assert!(!owned("bjørn.cmd", &edited, &saved));
        let unicode = [("bjørn.cmd", original)];
        assert!(owned("BJØRN.CmD", original, &unicode));
        assert!(!owned("BJØRN.cmd", &edited, &unicode));
        assert!(!owned("tool.CMD", original, &[]));
        assert!(!owned("tool.CMD", b"other", &[("tool.CMD", b"other")]));
    }
}

#[cfg(windows)]
#[test]
fn an_edited_launcher_survives_an_update_and_removal() {
    let dir = crate::archive::tests::temp_dir("layout edited");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir.join("home"));
    let content = dir.join("content");
    let put = |data: &[u8]| {
        let files = unpack(&content, &[("tool.exe", false, data), ("tool.dll", false, b"library")]);
        place(&app(&["tool"]), &host(Os::Windows), &paths, &content, &files, receipt())
    };
    let old = put(b"one").unwrap();
    receipts::save(&paths, &old).unwrap();
    settle(&paths, "tool");
    let link = paths.bin.join("tool.cmd");
    let original = fs::read_to_string(&link).unwrap();
    assert_eq!(old.copies["tool.cmd"], net::sha256(original.as_bytes()));
    let edited = original + "rem local changes\r\n";
    fs::write(&link, &edited).unwrap();

    let err = put(b"two").unwrap_err();
    assert!(err.to_string().contains("was changed"), "{err}");
    assert_eq!(fs::read(paths.apps.join("tool/tool.exe")).unwrap(), b"one");
    let removal = remove(&old, &paths, false).unwrap();
    assert!(removal.kept.contains(&link));
    assert_eq!(fs::read_to_string(&link).unwrap(), edited);
}

#[cfg(windows)]
#[test]
fn recovery_keeps_the_planned_launcher_checksum() {
    let dir = crate::archive::tests::temp_dir("layout recovery Bjørn 日本");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir.join("home"));
    let content = dir.join("content");
    let link = paths.bin.join("tool.cmd");
    for version in ["one", "two"] {
        let exe = format!("{version}/tool.exe");
        let dll = format!("{version}/tool.dll");
        let files = unpack(
            &content,
            &[(&exe, false, version.as_bytes()), (&dll, false, b"library")],
        );
        let placed = place(&app(&["tool"]), &host(Os::Windows), &paths, &content, &files, receipt()).unwrap();
        let original = fs::read_to_string(&link).unwrap();
        let edited = format!("{original}rem local changes\r\n");
        fs::write(&link, &edited).unwrap();

        recover(&paths, "tool");
        let saved = receipts::load(&paths, "tool").unwrap();
        assert_eq!(saved.launch, placed.launch);
        assert_eq!(saved.copies["tool.cmd"], net::sha256(original.as_bytes()));
        assert!(!still_ours(&saved, &link, &paths.apps.join("tool")));
        assert_eq!(fs::read_to_string(&link).unwrap(), edited);
        fs::write(&link, original).unwrap();
    }
}

struct Updates {
    paths: Paths,
    content: PathBuf,
    _cleanup: Cleanup,
}

impl Updates {
    fn new(name: &str) -> Updates {
        let dir = crate::archive::tests::temp_dir(name);
        Updates {
            paths: Paths::under(dir.join("home")),
            content: dir.join("content"),
            _cleanup: Cleanup(dir),
        }
    }

    fn place(&self, files: &[File]) -> Result<Receipt> {
        let files = unpack(&self.content, files);
        let app = app(&["tool"]);
        let r = place(&app, &host(Os::Linux), &self.paths, &self.content, &files, receipt())?;
        receipts::save(&self.paths, &r).unwrap();
        settle(&self.paths, "tool");
        Ok(r)
    }

    fn file(&self, path: &str) -> PathBuf {
        self.paths.apps.join("tool").join(path)
    }

    fn add(&self, path: &str, data: &[u8]) {
        let file = self.file(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, data).unwrap();
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        fs::read(self.file(path)).ok()
    }
}

#[test]
fn an_update_keeps_the_files_added_to_the_app_folder() {
    let app = Updates::new("layout added files");
    app.place(&[
        ("tool", true, b"one"),
        ("lib/old.so", false, b"old"),
        ("data/a", false, b"1"),
    ])
    .unwrap();
    app.add("config.yaml", b"mine");
    app.add("data/save", b"level 9");
    fs::create_dir_all(app.file("user")).unwrap();

    for version in [b"two", b"six"] {
        app.place(&[("tool", true, version), ("data/a", false, b"2")]).unwrap();
        assert_eq!(app.read("tool").unwrap(), version);
        assert_eq!(app.read("data/a").unwrap(), b"2");
        assert_eq!(app.read("config.yaml").unwrap(), b"mine");
        assert_eq!(app.read("data/save").unwrap(), b"level 9");
        assert!(app.file("user").is_dir());
        assert!(!app.file("lib").exists());
    }
}

#[test]
fn added_files_stay_beside_a_program_whose_folder_is_renamed() {
    let app = Updates::new("layout renamed folder");
    app.place(&[("tool-1/tool", true, b"one"), ("tool-1/old.txt", false, b"old")])
        .unwrap();
    app.add("tool-1/portable/save", b"level 9");
    app.add("notes.txt", b"mine");

    app.place(&[("tool-2/tool", true, b"two")]).unwrap();
    assert_eq!(app.read("tool-2/portable/save").unwrap(), b"level 9");
    assert_eq!(app.read("notes.txt").unwrap(), b"mine");
    assert!(!app.file("tool-1").exists());
}

#[test]
fn an_app_from_before_the_list_keeps_everything_but_its_old_program() {
    let app = Updates::new("layout no list");
    app.place(&[("tool-linux-amd64", true, ELF)]).unwrap();
    fs::remove_file(app.file(".rustyard-files")).unwrap();
    app.add("save", b"level 9");

    app.place(&[("tool", true, ELF)]).unwrap();
    assert_eq!(app.read("save").unwrap(), b"level 9");
    assert_eq!(app.read("tool-linux-amd64"), None);
}

#[cfg(unix)]
#[test]
fn an_added_link_is_kept_as_a_link() {
    let app = Updates::new("layout added link");
    app.place(&[("tool", true, b"one")]).unwrap();
    std::os::unix::fs::symlink("/nowhere/saves", app.file("saves")).unwrap();

    app.place(&[("tool", true, b"two")]).unwrap();
    assert_eq!(fs::read_link(app.file("saves")).unwrap(), Path::new("/nowhere/saves"));
}

#[test]
fn files_come_from_the_index_and_never_from_github() {
    let manifest = "name = \"ripgrep\"\nrepository = \"https://github.com/BurntSushi/ripgrep\"";
    let mut a = App {
        manifest: Manifest::parse(manifest, "ripgrep").unwrap(),
        meta: Meta::default(),
    };
    a.meta.latest_version = Some("1.0.0".into());
    let e = plan(&a, &host(Os::Linux), &Config::default(), &[]).unwrap_err();
    assert!(e.0.contains("no release asset for"), "{e}");
}

#[test]
fn a_pulled_file_is_refused_by_its_pinned_checksum() {
    let mut a = app(&[]);
    let pin = "a".repeat(64);
    let route = format!("type = \"zip\"\nurl = \"https://example.com/tool.zip\"\nsha256 = \"{pin}\"");
    a.manifest.install.insert(Os::Linux, toml::from_str(&route).unwrap());
    let block = crate::policy::Block {
        app: "tool".into(),
        versions: Vec::new(),
        sha256: vec![pin],
        reason: "Compromised.".into(),
        date: "2026-12-17".into(),
    };
    let e = plan(&a, &host(Os::Linux), &Config::default(), &[block]).unwrap_err();
    assert!(e.0.contains("was pulled from Rustyard"), "{e}");
}

#[test]
fn a_file_pulled_after_planning_shows_only_in_its_hash() {
    let mut a = app(&[]);
    a.meta.latest_version = Some("1.0.0".into());
    a.meta.assets = vec![Asset {
        name: "tool-x86_64-unknown-linux-musl.tar.gz".into(),
        url: "https://github.com/a/tool/releases/download/1.0.0/tool-x86_64-unknown-linux-musl.tar.gz".into(),
        size: 1,
        digest: None,
    }];
    let bad = "b".repeat(64);
    let block = |app: &str| crate::policy::Block {
        app: app.into(),
        versions: Vec::new(),
        sha256: vec![bad.clone()],
        reason: "Compromised.".into(),
        date: "2026-12-17".into(),
    };
    let blocked = [block("tool"), block("other")];
    let p = plan(&a, &host(Os::Linux), &Config::default(), &blocked).unwrap();
    let Action::Download { check, .. } = &p.action else {
        panic!("not a download: {:?}", p.action);
    };
    assert_eq!(check.pulled, [block("tool")]);
    assert!(check.refuse_pulled("Tool", &"a".repeat(64)).is_ok());
    let e = check.refuse_pulled("Tool", &bad.to_uppercase()).unwrap_err();
    assert_eq!(e.0, "Tool was pulled from Rustyard on 2026-12-17: Compromised.");
}

#[test]
fn an_app_only_in_package_managers_is_planned_without_files() {
    let mut a = app(&[]);
    a.manifest.packages.insert("homebrew".into(), "tool".into());
    let h = Host::with_managers(host(Os::Macos).platform, vec![Manager::Homebrew]);
    for version in [None, Some("v2".to_string())] {
        a.meta.latest_version = version;
        let p = plan_with(&a, &h, &Config::default(), &|_, _| true).unwrap();
        assert!(matches!(p.action, Action::Package { .. }), "{:?}", p.action);
    }
}

#[test]
fn an_archive_that_only_holds_another_is_opened_too() {
    use crate::archive::tests::{tar_gz, temp_dir};
    let dir = temp_dir("layout nested");
    let _cleanup = Cleanup(dir.clone());
    let open = |outer: &[u8], to: &str| {
        let (file, content) = (dir.join("dl"), dir.join(to));
        fs::write(&file, outer).unwrap();
        let files = archive::extract(&file, Format::TarGz, &content).unwrap();
        open_nested(content, files, dir.join(to).join("inner")).unwrap()
    };
    let program = tar_gz(&[("tool", ELF, 0o755)]);
    let (content, files) = open(&tar_gz(&[("x86_64-linux-tool.tar.gz", &program, 0o644)]), "nested");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, Path::new("tool"));
    assert_eq!(fs::read(content.join("tool")).unwrap(), ELF);

    let (content, files) = open(&program, "plain");
    assert_eq!((content, files.len()), (dir.join("plain"), 1));
}

#[test]
fn a_change_to_a_system_installer_keeps_the_old_files_on_record() {
    let dir = crate::archive::tests::temp_dir("layout assisted");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir.join("home"));
    let content = dir.join("content");
    let h = Host::with_managers(Platform::current().unwrap(), Vec::new());
    let name = format!("tool{}", h.platform.exe_suffix());
    let files = unpack(&content, &[(&name, true, ELF)]);
    let old = place(&app(&["tool"]), &h, &paths, &content, &files, receipt()).unwrap();
    receipts::save(&paths, &old).unwrap();
    settle(&paths, "tool");

    let downloads = paths.downloads.join("tool");
    fs::create_dir_all(&downloads).unwrap();
    let mut new = Receipt {
        method: Method::Assisted { format: Format::Deb },
        files: vec![downloads.clone()],
        ..receipt()
    };
    keep_old_files(&paths, &mut new);
    receipts::save(&paths, &new).unwrap();
    assert!(old.executables[0].exists(), "the installer may still be cancelled");

    assert!(uninstall(&new, &paths, false).unwrap().kept.is_empty());
    for p in [&downloads, &old.executables[0], &paths.apps.join("tool")] {
        assert!(!p.exists(), "{}", p.display());
    }
}

#[test]
fn two_rustyards_take_turns_with_files() {
    let dir = crate::archive::tests::temp_dir("layout turns");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir.join("home"));
    let r = receipt();
    receipts::save(&paths, &r).unwrap();
    let turn = take_turn(&paths).unwrap();
    thread::scope(|s| {
        let other = s.spawn(|| remove(&r, &paths, false).unwrap());
        thread::sleep(Duration::from_millis(300));
        assert!(!other.is_finished());
        assert!(receipts::load(&paths, "tool").is_some());
        drop(turn);
        other.join().unwrap();
    });
    assert!(receipts::load(&paths, "tool").is_none());
}

#[test]
fn czkawka_installs_its_terminal_program_and_not_its_window_app() {
    let manifest = include_str!("../../../../registry/apps/czkawka.toml");
    let mut a = App {
        manifest: Manifest::parse(manifest, "czkawka").unwrap(),
        meta: Meta::default(),
    };
    a.meta.latest_version = Some("12.0.2".into());
    a.meta.assets = [
        "linux_czkawka_cli_arm64",
        "linux_czkawka_cli_heif_raw_avif_arm64",
        "linux_czkawka_cli_heif_raw_avif_x86_64",
        "linux_czkawka_cli_musl",
        "linux_czkawka_cli_x86_64",
        "linux_krokiet_all_backends_arm64.zip",
        "linux_krokiet_all_backends_x86_64.zip",
        "windows_czkawka_cli.exe",
    ]
    .map(|name| Asset {
        name: name.into(),
        url: format!("https://github.com/qarmin/czkawka/releases/download/12.0.2/{name}"),
        size: 1,
        digest: None,
    })
    .to_vec();
    for (arch, wanted) in [
        (Arch::X86_64, "linux_czkawka_cli_x86_64"),
        (Arch::Aarch64, "linux_czkawka_cli_arm64"),
    ] {
        let h = Host::with_managers(Platform { os: Os::Linux, arch }, Vec::new());
        let p = plan(&a, &h, &Config::default(), &[]).unwrap();
        assert!(
            matches!(&p.action, Action::Download { file_name, format: Format::Binary, .. } if file_name == wanted),
            "{:?}",
            p.action
        );
    }
}

#[test]
fn storage_counts_unique_managed_files_and_unshared_launcher_copies() {
    let dir = crate::archive::tests::temp_dir("storage");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir);
    let mut r = receipt();
    let app = paths.apps.join(&r.id);
    let program = app.join("sub/tool");
    let hard = paths.bin.join("tool");
    let copy = paths.bin.join("tool-copy");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::create_dir_all(&paths.bin).unwrap();
    fs::write(&program, b"abc").unwrap();
    fs::write(app.join("notes"), b"de").unwrap();
    fs::hard_link(&program, &hard).unwrap();
    fs::copy(&program, &copy).unwrap();
    r.files = vec![app.clone(), app.join("sub"), program.clone()];
    r.executables = vec![hard, copy.clone()];
    r.copies.insert("tool-copy".into(), net::sha256_file(&copy).unwrap());
    let mut other = receipt();
    other.id = "other".into();
    let second = paths.apps.join(&other.id);
    fs::create_dir_all(&second).unwrap();
    fs::hard_link(&program, second.join("shared")).unwrap();
    fs::write(second.join("extra"), b"f").unwrap();
    other.files = vec![second];
    let sizes = storage::measure(&paths, &[r.clone(), other]);
    assert_eq!(sizes.by_app["tool"].bytes, 8);
    assert_eq!(sizes.by_app["other"].bytes, 4);
    assert_eq!(sizes.total.known_bytes(), Some(9));
    assert!(!sizes.total.partial);

    fs::write(&copy, b"replacement").unwrap();
    let sizes = storage::measure(&paths, &[r]);
    assert_eq!(sizes.total.known_bytes(), Some(5));
    assert!(sizes.total.partial);
}

#[test]
fn storage_skips_external_managers_missing_files_and_other_apps() {
    let dir = crate::archive::tests::temp_dir("storage-scope");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir);
    let other = paths.apps.join("someone-else");
    let mut r = receipt();
    let app = paths.apps.join(&r.id);
    fs::create_dir_all(&app).unwrap();
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("private"), b"foreign").unwrap();
    fs::write(app.join("tool"), b"ours").unwrap();
    r.files = vec![
        app.clone(),
        other,
        paths.apps.clone(),
        app.join("missing"),
        paths.data.clone(),
    ];
    let mut assisted = r.clone();
    assisted.id = "installer".into();
    assisted.method = Method::Assisted {
        format: Format::Installer,
    };
    let mut package = r.clone();
    package.id = "external".into();
    package.method = Method::Package {
        manager: Manager::Scoop,
        package: "external".into(),
        installed_by: None,
    };
    let sizes = storage::measure(&paths, &[r, assisted, package]);
    assert_eq!(sizes.by_app.len(), 1);
    assert_eq!(sizes.total.known_bytes(), Some(4));
    assert!(sizes.total.partial);
}

#[test]
fn storage_distinguishes_an_empty_bundle_from_an_unknown_size() {
    let dir = crate::archive::tests::temp_dir("storage-bundle");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir);
    let mut r = receipt();
    let bundle = paths.mac_apps.join("Tool.app");
    let count = |r: &Receipt| storage::measure(&paths, std::slice::from_ref(r)).total.known_bytes();
    assert_eq!(count(&r), None);
    r.files.push(bundle.clone());
    r.launch = Some(bundle.clone());
    fs::create_dir_all(&bundle).unwrap();
    assert_eq!(count(&r), Some(0));
    fs::write(bundle.join("Tool"), b"abcd").unwrap();
    assert_eq!(count(&r), Some(4));
    r.launch = None;
    assert_eq!(count(&r), None);
}

#[cfg(unix)]
#[test]
fn storage_never_follows_a_link_from_an_app_or_a_receipt() {
    let dir = crate::archive::tests::temp_dir("storage-links");
    let _cleanup = Cleanup(dir.clone());
    let paths = Paths::under(dir);
    let mut r = receipt();
    let app = paths.apps.join(&r.id);
    fs::create_dir_all(&app).unwrap();
    fs::write(paths.data.join("outside"), b"secret").unwrap();
    fs::write(app.join("tool"), b"ok").unwrap();
    std::os::unix::fs::symlink(&paths.data, app.join("link")).unwrap();
    r.files = vec![app.clone()];
    let size = storage::measure(&paths, std::slice::from_ref(&r)).total;
    assert_eq!(size.known_bytes(), Some(2));
    assert!(!size.partial);
    r.files = vec![app.join("link/outside")];
    assert_eq!(
        storage::measure(&paths, std::slice::from_ref(&r)).total.known_bytes(),
        None
    );
    r.files = vec![app.join("link")];
    assert_eq!(storage::measure(&paths, &[r]).total.known_bytes(), None);
}

#[test]
fn a_registered_program_is_used_only_while_its_file_exists() {
    let dir = crate::archive::tests::temp_dir("registered program");
    let _cleanup = Cleanup(dir.clone());
    let exe = dir.join("tool.exe");
    fs::write(&exe, b"MZ").unwrap();
    let path = exe.to_string_lossy();
    assert_eq!(launch::existing_program(&path), Some(exe.clone()));
    assert_eq!(launch::existing_program(&format!("\"{path}\"")), Some(exe.clone()));
    assert_eq!(launch::existing_program(&dir.join("gone.exe").to_string_lossy()), None);
    assert_eq!(launch::existing_program(""), None);
}

#[test]
fn an_opened_app_does_not_inherit_the_variables_rustyard_set() {
    let mut cmd = Command::new("tool");
    launch::detach(&mut cmd, &["WGPU_BACKEND", "ICED_BACKEND"]);
    let removed: Vec<_> = cmd.get_envs().collect();
    assert_eq!(
        removed,
        [("ICED_BACKEND".as_ref(), None), ("WGPU_BACKEND".as_ref(), None)]
    );
}
