use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    let machine = args.contains(&"--json");
    let mut directory = None;
    let result = execute(root, args, machine, &mut directory);
    if machine {
        match &result {
            Ok(report) => println!("{report}"),
            Err(error) => println!("{}", failure(directory.as_deref(), error)),
        }
    } else if let Ok(report) = &result
        && let Some(png) = report["png"].as_str()
    {
        println!("PNG: {png}");
    }
    result.map(|_| ())
}

fn execute(root: &Path, args: &[&str], machine: bool, directory: &mut Option<PathBuf>) -> Result<Value, String> {
    let (output, forwarded) = options(args)?;
    let args = serde_json::to_string(&forwarded).map_err(|e| e.to_string())?;
    let base = std::path::absolute(root.join(output)).map_err(|e| e.to_string())?;
    fs::create_dir_all(&base).map_err(|e| format!("{}: {e}", base.display()))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let out = base.join(format!("run-{nanos}-{}", std::process::id()));
    fs::create_dir(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    *directory = Some(out.clone());
    let home = out.join("home");
    fs::create_dir(&home).map_err(|e| format!("{}: {e}", home.display()))?;

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut test = Command::new(cargo);
    if machine {
        test.stdout(std::io::stderr());
    } else {
        println!("GUI preview: {}", out.display());
    }
    test.current_dir(root)
        .args(["test", "--offline", "--locked", "-p", "rustyard", "--bin", "rustyard"]);
    for package in [
        "tiny-skia",
        "tiny-skia-path",
        "iced_tiny_skia",
        "iced_graphics",
        "cosmic-text",
        "fdeflate",
        "png",
    ] {
        test.arg("--config")
            .arg(format!("profile.test.package.{package}.opt-level=2"));
    }
    let status = test
        .args([
            "--",
            "gui::flow_tests::preview::run",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env_remove("RUSTYARD_INDEX")
        .env_remove("RUSTYARD_LANG")
        .env("RUSTYARD_HOME", &home)
        .env("RUSTYARD_PREVIEW_OUT", &out)
        .env("RUSTYARD_PREVIEW_ARGS", args)
        .status();
    fs::remove_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    let status = status.map_err(|e| format!("cargo test: {e}"))?;
    if !status.success() {
        return Err(format!("GUI preview failed ({status}): {}", out.display()));
    }
    let file = out.join("success.json");
    let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let report = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    success(&out, report)
}

fn frame(out: &Path, name: &str) -> Value {
    json!({
        "name": name,
        "png": out.join(format!("{name}.png")),
        "metadata": out.join(format!("{name}.json"))
    })
}

fn attach_doctor(out: &Path, report: &mut Value) -> Result<(), String> {
    let path = out.join("doctor.json");
    if path.is_file() {
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        report["doctor"] = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        report["doctor_report"] = json!(path);
    }
    Ok(())
}

fn success(out: &Path, mut report: Value) -> Result<Value, String> {
    let Some(names) = report.get("frames") else {
        return Ok(report);
    };
    let mut frames = Vec::new();
    for name in names.as_array().ok_or("expected an array of preview frames")? {
        frames.push(frame(out, name.as_str().ok_or("expected a frame name")?));
    }
    let last = frames.last().ok_or("GUI preview produced no frames")?;
    report["ok"] = json!(true);
    attach_doctor(out, &mut report)?;
    report["directory"] = json!(out);
    report["events"] = json!(out.join("events.jsonl"));
    attach_diff(out, &mut report)?;
    report["png"] = last["png"].clone();
    report["metadata"] = last["metadata"].clone();
    report["frames"] = Value::Array(frames);
    let path = out.join("capture.json");
    if path.is_file() {
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        report["capture"] = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(report)
}

fn attach_diff(out: &Path, report: &mut Value) -> Result<(), String> {
    let path = out.join("diff.json");
    if path.is_file() {
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        report["diff"] = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        report["diff_report"] = json!(path);
    }
    Ok(())
}

fn failure(out: Option<&Path>, error: &str) -> Value {
    let mut report = json!({"ok":false, "error":error});
    let Some(out) = out else { return report };
    if let Err(e) = attach_diff(out, &mut report) {
        report["diff_error"] = json!(e);
    }
    report["directory"] = json!(out);
    let file = out.join("events.jsonl");
    if let Ok(events) = fs::read_to_string(&file) {
        report["events"] = json!(file);
        if let Some(event) = events
            .lines()
            .next_back()
            .and_then(|line| serde_json::from_str::<Value>(line).ok())
        {
            if event["error"].is_string() {
                report["error"] = event["error"].clone();
            }
            if let Some(manifest) = event.get("manifest") {
                report["manifest"] = manifest.clone();
            }
            if let Some(last) = event["last"].as_str().or_else(|| event["frame"].as_str()) {
                let paths = frame(out, last);
                report["last"] = json!(last);
                report["png"] = paths["png"].clone();
                report["metadata"] = paths["metadata"].clone();
            }
        }
    }
    if let Err(e) = attach_doctor(out, &mut report) {
        report["doctor_error"] = json!(e);
    }
    report
}

fn options<'a>(args: &[&'a str]) -> Result<(&'a str, Vec<&'a str>), String> {
    let mut out = None;
    let mut forwarded = Vec::new();
    let mut args = args.iter().copied();
    while let Some(arg) = args.next() {
        if arg == "--json" {
            continue;
        }
        let value = if arg == "--out" {
            args.next()
                .filter(|v| !v.starts_with('-'))
                .ok_or("--out needs a directory")?
        } else if let Some(value) = arg.strip_prefix("--out=") {
            value
        } else {
            forwarded.push(arg);
            continue;
        };
        if value.is_empty() || out.replace(value).is_some() {
            return Err("give --out a single nonempty directory".into());
        }
    }
    Ok((out.unwrap_or("target/gui-preview"), forwarded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runner_options_are_not_forwarded() {
        let args = [
            "--scenario",
            "language-switch",
            "--json",
            "--out",
            "my previews",
            "--theme",
            "dark",
        ];
        let (out, forwarded) = options(&args).unwrap();
        assert_eq!(out, "my previews");
        assert_eq!(forwarded, ["--scenario", "language-switch", "--theme", "dark"]);
        assert_eq!(options(&["--out=frames"]).unwrap().0, "frames");
        assert_eq!(options(&[]).unwrap().0, "target/gui-preview");
        assert!(options(&["--out", "--matrix"]).is_err());
        assert!(options(&["--out="]).is_err());
        assert!(options(&["--out", "a", "--out=b"]).is_err());
    }

    #[test]
    fn report_links_to_all_frames_and_the_last_one() {
        let out = std::env::temp_dir().join("test frames");
        let report = success(&out, json!({"frames":["before","after"], "elapsed_ms":12})).unwrap();
        assert_eq!(report["ok"], true);
        assert_eq!(report["elapsed_ms"], 12);
        assert_eq!(report["directory"], json!(out));
        assert_eq!(report["events"], json!(out.join("events.jsonl")));
        assert_eq!(report["frames"][0]["png"], json!(out.join("before.png")));
        assert_eq!(report["png"], json!(out.join("after.png")));
        assert_eq!(report["metadata"], report["frames"][1]["metadata"]);
        assert!(success(&out, json!({"frames":[]})).is_err());
    }

    #[test]
    fn layout_report_is_returned_even_when_issues_fail_the_run() {
        let out = std::env::temp_dir().join(format!("preview-doctor-{}", std::process::id()));
        fs::create_dir(&out).unwrap();
        let path = out.join("doctor.json");
        let data = json!({"issues":1,"frames":[{"name":"settings","issues":[{"kind":"text-overflow"}]}]});
        fs::write(&path, data.to_string()).unwrap();
        let pass = success(&out, json!({"frames":["settings"]})).unwrap();
        let fail = failure(Some(&out), "layout issue");
        assert_eq!(pass["doctor_report"], json!(path));
        assert_eq!(pass["doctor"], data);
        assert_eq!(fail["doctor"], data);
        assert_eq!(fail["ok"], false);
        assert_eq!(fail["error"], "layout issue");
        fs::remove_file(path).unwrap();
        fs::remove_dir(out).unwrap();
    }

    #[test]
    fn catalog_and_help_pass_through_unchanged() {
        for value in [json!({"screens":["settings"],"apps":["bat"]}), json!({"help":true})] {
            assert_eq!(success(Path::new("."), value.clone()).unwrap(), value);
        }
        assert_eq!(
            failure(None, "invalid options"),
            json!({"ok":false,"error":"invalid options"})
        );
    }

    #[test]
    fn pixel_differences_survive_a_strict_failure() {
        let out = std::env::temp_dir().join(format!("preview-diff-{}", std::process::id()));
        fs::create_dir(&out).unwrap();
        let path = out.join("diff.json");
        let diff = json!({"changed_frames":1,"frames":[{"name":"settings","changed_pixels":4}]});
        fs::write(&path, diff.to_string()).unwrap();
        let passed = success(&out, json!({"frames":["settings"]})).unwrap();
        let failed = failure(Some(&out), "pixels differ");
        assert_eq!(passed["diff_report"], json!(path));
        assert_eq!(passed["diff"], diff);
        assert_eq!(failed["diff"], diff);
        assert_eq!(failed["ok"], false);
        fs::remove_file(path).unwrap();
        fs::remove_dir(out).unwrap();
    }

    #[test]
    fn last_event_explains_the_failed_run() {
        let out = std::env::temp_dir().join(format!("preview-error-{}", std::process::id()));
        fs::create_dir(&out).unwrap();
        let events = out.join("events.jsonl");
        fs::write(
            &events,
            "{\"frame\":\"start\"}\n{\"error\":\"timeout\",\"last\":\"before\",\"manifest\":{\"id\":\"example\"}}\n",
        )
        .unwrap();
        let report = failure(Some(&out), "test failed");
        fs::remove_file(events).unwrap();
        fs::remove_dir(&out).unwrap();
        assert_eq!(report["ok"], false);
        assert_eq!(report["error"], "timeout");
        assert_eq!(report["manifest"]["id"], "example");
        assert_eq!(report["last"], "before");
        assert_eq!(report["png"], json!(out.join("before.png")));
        assert_eq!(report["metadata"], json!(out.join("before.json")));
    }
}
