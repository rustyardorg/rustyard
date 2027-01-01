use super::*;
use iced::widget::column;
use rustyard_core::good_to_know::GoodToKnow;
use rustyard_core::languages::Languages;
use rustyard_core::manifest::{Manifest, is_valid_id};
use std::io::Read;
use std::path::Path;

const LIMIT: u64 = 1024 * 1024;

fn read(path: &Path) -> Result<App, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return Err("expected a local manifest file".into());
        }
    }
    if path.extension().is_none_or(|ext| ext != "toml") {
        return Err("expected a .toml manifest".into());
    }
    let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    if !is_valid_id(id) || id == self_update::ID {
        return Err(format!("invalid or reserved app ID {id:?} in manifest file name"));
    }
    let io_error = |e| format!("cannot read {id}.toml: {e}");
    let metadata = path.symlink_metadata().map_err(io_error)?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err("expected a regular manifest file up to 1 MiB".into());
    }
    let file = fs::File::open(&path).map_err(io_error)?;
    if !file.metadata().map_err(io_error)?.is_file() {
        return Err("expected a regular manifest file".into());
    }
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text).map_err(io_error)?;
    if text.len() as u64 > LIMIT {
        return Err("expected a manifest file up to 1 MiB".into());
    }
    let manifest = Manifest::parse(&text, id).map_err(|e| format!("{id}.toml: {e}"))?;
    if manifest.id != id {
        return Err(format!("{id}.toml: id {:?} must match the file name", manifest.id));
    }
    Languages::parse(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../registry/languages.toml"
    )))
    .map_err(|e| e.to_string())?
    .of(&manifest)?;
    let meta = registry::Meta {
        language: manifest.language.clone(),
        good_to_know: manifest
            .good_to_know
            .as_deref()
            .map(|points| GoodToKnow::new(None, points)),
        ..Default::default()
    };
    Ok(App { manifest, meta })
}

pub(super) fn prepare(app: &mut Rustyard, path: &Path) -> Result<Value, String> {
    let entry = read(path)?;
    let id = entry.id();
    let source = json!({
        "source":"local", "file":format!("{id}.toml"), "id":id,
        "replaces_bundled":app.index.app(id).is_some(),
        "unknown":["stars","license","rust_percent","latest_version","released_at","platforms","assets","verified_build","tested"]
    });
    app.detail = Some(id.to_owned());
    app.local_manifest = Some(Box::new(entry));
    Ok(source)
}

impl Rustyard {
    pub(in crate::gui) fn manifest_summary<'a>(&self, app: &'a App) -> Element<'a, Message> {
        let t = self.t();
        let mut summary = column![
            t.text(t.apps_manifest_preview(format!("{}.toml", app.id())))
                .font(t.semibold_font())
                .size(14)
                .wrapping(text::Wrapping::WordOrGlyph),
            muted(t, format!("{} · {}", app.language(), app.manifest.repository))
                .size(13)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(8);
        let managers = app.manifest.managers();
        if !managers.is_empty() {
            let names = managers.iter().map(|m| m.label()).collect::<Vec<_>>().join(", ");
            summary = summary.push(muted(t, format!("{} · {names}", t.apps_detail_pkg_managers())).size(13));
        }
        summary.into()
    }
}

#[test]
fn local_manifest_rejects_bad_files_before_rendering() {
    let (home, _) = opened("manifest-errors");
    fs::create_dir_all(&home.0).unwrap();
    let valid = "name = 'Example'\nrepository = 'https://github.com/example/tool'\n";
    for (name, text, error) in [
        ("bad.toml", "name = [".to_owned(), "TOML"),
        ("Upper.toml", valid.into(), "invalid or reserved"),
        ("rustyard.toml", valid.into(), "invalid or reserved"),
        ("wrong.toml", format!("{valid}id = 'different'"), "must match"),
        ("icon.toml", format!("{valid}icon = 'file:///local.png'"), "icon"),
        ("huge.toml", " ".repeat(LIMIT as usize + 1), "1 MiB"),
        ("plain.txt", valid.into(), ".toml"),
    ] {
        let path = home.0.join(name);
        fs::write(&path, text).unwrap();
        let message = read(&path).unwrap_err();
        assert!(message.contains(error), "{message}");
    }
    let directory = home.0.join("folder.toml");
    fs::create_dir(&directory).unwrap();
    assert!(read(&directory).is_err());
    #[cfg(unix)]
    {
        let link = home.0.join("linked.toml");
        std::os::unix::fs::symlink(home.0.join("plain.txt"), &link).unwrap();
        assert!(read(&link).is_err());
    }
}

#[test]
fn local_manifest_replaces_only_the_card_and_never_uses_release_data() {
    let (home, mut app) = opened("manifest-overlay");
    fs::create_dir_all(&home.0).unwrap();
    let original = app.index.app("ripgrep").unwrap().clone();
    let path = home.0.join("ripgrep.toml");
    let draft =
        "name = 'Edited local tool'\nrepository = 'https://github.com/example/edited'\ngood_to_know = ['goes-online']";
    fs::write(&path, draft).unwrap();
    let report = prepare(&mut app, &path).unwrap();
    assert_eq!(report["replaces_bundled"], true);
    assert_eq!(report["source"], "local");
    assert_eq!(app.detail.as_deref(), Some("ripgrep"));
    let entry = app.local_manifest.as_deref().unwrap();
    assert_eq!(entry.manifest.name, "Edited local tool");
    assert!(entry.good_to_know().is_some());
    assert!(entry.meta.latest_version.is_none());
    assert!(entry.meta.verified_build.is_none());
    assert!(entry.meta.platforms.is_empty());
    assert!(app.plans.is_empty());
    assert_eq!(app.runs, 0);
    assert_eq!(app.index.app("ripgrep"), Some(&original));
    assert_eq!(fs::read_to_string(path).unwrap(), draft);
}

#[test]
fn local_manifest_previews_an_unlisted_app_at_the_minimum_size() -> Result<(), String> {
    let (home, app) = opened("manifest-new");
    fs::create_dir_all(&home.0).unwrap();
    let path = home.0.join("preview-example.toml");
    let title = "W".repeat(64);
    fs::write(
        &path,
        format!("name = '{title}'\nrepository = 'https://github.com/example/tool'"),
    )
    .unwrap();
    let opts = Options::try_parse_from([
        "gui-preview",
        "--screen",
        "card",
        "--manifest",
        path.to_str().unwrap(),
        "--locale",
        "en",
        "--size",
        "860x560",
        "--doctor",
        "--fail-on-issues",
    ])
    .unwrap();
    let mut run = Run::new(app.index.clone(), opts, home.0.clone())?;
    run.execute()?;
    let frame = read_json(home.0.join("card.json"))?;
    assert_eq!(frame["state"]["card"], "preview-example");
    assert_eq!(frame["state"]["manifest"]["replaces_bundled"], false);
    assert_eq!(frame["state"]["manifest"], *run.manifest.as_ref().unwrap());
    let labels = frame["geometry"]["texts"].as_array().unwrap();
    assert_eq!(labels.iter().filter(|label| label["text"] == title).count(), 2);
    assert!(
        labels
            .iter()
            .any(|label| label["text"].as_str().unwrap().contains("preview-example.toml"))
    );
    assert!(app.index.app("preview-example").is_none());
    let next = run.app(run.opts.system, run.opts.theme, run.opts.size);
    assert!(next.local_manifest.is_none());
    assert!(next.index.app("preview-example").is_none());
    Ok(())
}

#[test]
fn local_manifest_requires_its_own_card() {
    let args = ["gui-preview", "--manifest", "app.toml"];
    assert!(Options::try_parse_from(args).is_err());
    assert!(Options::try_parse_from(args.into_iter().chain(["--screen", "card", "--app", "bat"])).is_err());
    let (home, app) = opened("manifest-screen");
    fs::create_dir_all(&home.0).unwrap();
    let opts = Options::try_parse_from(args.into_iter().chain(["--screen", "discover"])).unwrap();
    let mut run = Run::new(app.index.clone(), opts, home.0.clone()).unwrap();
    assert_eq!(run.execute().unwrap_err(), "--manifest requires --screen card");
}
