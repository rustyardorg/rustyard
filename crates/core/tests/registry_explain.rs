use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Run(PathBuf);

impl Run {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("rustyard explain {name} {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Run(dir)
    }

    fn explain(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rustyard-registry"))
            .current_dir(&self.0)
            .arg("explain")
            .args(args)
            .output()
            .unwrap()
    }

    fn read(&self, args: &[&str]) -> String {
        let out = self.explain(args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(out.stderr.is_empty());
        String::from_utf8(out.stdout).unwrap()
    }

    fn error(&self, args: &[&str], expected: &str) {
        let out = self.explain(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(out.stdout.is_empty());
        let message = String::from_utf8(out.stderr).unwrap();
        assert!(message.contains(expected), "{args:?}: {message}");
        assert!(!message.contains('\x1b'));
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn both_formats_read_the_same_run_without_writing_or_printing_terminal_controls() {
    let run = Run::new("one");
    let asset = "Кот\n\u{009b}1m\u{202e}\x1b[31m.dmg";
    let report = json!({
        "schema_version": 1, "generated_at": "2027-01-01T10:00:00Z",
        "alerts": [{
            "id": "tool", "previous_version": "v1", "candidate_version": "v2",
            "offered_version": "v1", "outcome": "kept_previous",
            "reasons": [{"kind": "architecture_unknown", "target": "macos-x86_64", "assets": [asset]},
                        {"kind": "file_replaced", "asset": "tool.zip", "previous_digest": null, "candidate_digest": "sha256:bb"}]
        }, {
            "id": "unlisted", "previous_version": null, "candidate_version": null,
            "offered_version": null, "outcome": "left_out",
            "reasons": [{"kind": "language_check", "language": "Rust", "percent": 24, "minimum": 30, "larger_languages": 1}]
        }]
    });
    let path = run.0.join("alerts.json");
    let original = report.to_string();
    fs::write(&path, &original).unwrap();
    let text = run.read(&["tool"]);
    assert!(text.contains("Кот") && text.contains("macos-x86_64"));
    assert!(text.contains("tool.zip") && text.contains("unknown") && text.contains("sha256:bb"));
    let other = run.read(&["unlisted"]);
    assert!(other.contains("Candidate: unknown") && other.contains("Offered: none (left out)"));
    assert!(other.contains("24%") && other.contains("30%") && !other.contains("tool.zip"));
    assert!(other.contains("Languages with more code: 1"));
    let file = "отчёт 1.json";
    fs::rename(&path, run.0.join(file)).unwrap();
    let output = run.read(&["tool", "--json", "--report", file]);
    assert_eq!(output, run.read(&["tool", "--report", file, "--json"]));
    for data in [&output, &text] {
        assert!(!data.contains(['\x1b', '\u{009b}', '\u{202e}']));
        assert!(!data.contains("Кот\n"));
    }
    let query: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(query["alert"], report["alerts"][0]);
    assert_eq!(query["next_checks"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read_to_string(run.0.join(file)).unwrap(), original);
    assert_eq!(fs::read_dir(&run.0).unwrap().count(), 1);
}

#[test]
fn no_recorded_alert_is_a_success_even_in_a_partial_run() {
    let run = Run::new("empty");
    fs::write(
        run.0.join("alerts.json"),
        r#"{"schema_version":1,"generated_at":"2027-01-01T10:00:00Z","alerts":[]}"#,
    )
    .unwrap();
    let output: Value = serde_json::from_str(&run.read(&["other", "--json"])).unwrap();
    assert_eq!(output["id"], "other");
    assert!(output["alert"].is_null());
    let message = output["message"].as_str().unwrap();
    assert!(message.contains("No alert") && run.read(&["other"]).contains(message));
}

#[test]
fn invalid_input_fails_without_writing_to_stdout() {
    let run = Run::new("errors");
    for args in [
        &[][..],
        &["--json"],
        &["bad/id", "--json"],
        &["one", "two"],
        &["one", "--json", "--json"],
        &["one", "--report", "a", "--report", "b"],
        &["one", "--report", "--json"],
        &["one", "--report", ""],
        &["one", "--report"],
        &["one", "--online"],
    ] {
        run.error(args, "usage:");
    }
    let args = ["one", "--json"];
    run.error(&args, "alerts.json");
    for (report, why) in [
        ("", "invalid"),
        ("{", "invalid"),
        (r#"{"schema_version":1,"alerts":[]}"#, "invalid"),
        (
            r#"{"schema_version":1,"generated_at":"t","alerts":[],"alerts":[]}"#,
            "invalid",
        ),
        (
            r#"{"schema_version":1,"generated_at":"t","alerts":"\u001b[0m"}"#,
            "invalid",
        ),
        (r#"{"schema_version":2,"another_format":true}"#, "unsupported"),
    ] {
        fs::write(run.0.join("alerts.json"), report).unwrap();
        run.error(&args, why);
    }
    for outcome in ["left_out", "kept_previous"] {
        let report = json!({
            "schema_version": 1, "generated_at": "2027-01-01T10:00:00Z",
            "alerts": [{"id": "one", "outcome": outcome, "previous_version": "v1",
                "offered_version": "v2", "reasons": [{"kind": "lookup_failed"}]}]
        });
        fs::write(run.0.join("alerts.json"), report.to_string()).unwrap();
        run.error(&args, "invalid");
    }
}
