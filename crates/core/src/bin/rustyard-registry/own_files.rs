use super::review::{File, Scanned, Scanner, Verdict, VirusTotal, look_up_or_upload};
use rustyard_core::net;
use rustyard_core::virustotal::{Lookup, Scan, report_url};
use std::path::Path;
use std::time::Duration;

const POLLS: u32 = 20;
const NEW_SCANS: u32 = 3;
const REQUESTS: u32 = 80;
const TIME: Duration = Duration::from_secs(25 * 60);

struct OnDisk(VirusTotal);

impl Scanner for OnDisk {
    fn lookup(&mut self, sha256: &str) -> Result<Lookup, String> {
        self.0.lookup(sha256)
    }
    fn download(&mut self, path: &str) -> Result<Vec<u8>, String> {
        std::fs::read(path).map_err(|e| format!("could not read {path}: {e}"))
    }
    fn upload(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.upload(name, bytes)
    }
    fn scan_again(&mut self, sha256: &str) -> Result<(), String> {
        self.0.scan_again(sha256)
    }
    fn wait(&mut self) {
        self.0.wait();
    }
    fn spent(&self) -> bool {
        self.0.spent()
    }
}

pub(crate) fn scan_own_files(paths: &[&str]) -> Result<(), Vec<String>> {
    if paths.is_empty() {
        return Err(vec!["name at least one file".into()]);
    }
    let mut files = Vec::new();
    for path in paths {
        let bytes = std::fs::read(path).map_err(|e| vec![format!("could not read {path}: {e}")])?;
        let name = Path::new(path).file_name().unwrap_or_default().to_string_lossy();
        files.push(File {
            name: name.into_owned(),
            url: path.to_string(),
            sha256: Some(net::hex(&<sha2::Sha256 as sha2::Digest>::digest(&bytes))),
        });
    }
    let Some(vt) = VirusTotal::with_limits(REQUESTS, TIME) else {
        println!("::warning::VIRUSTOTAL_API_KEY is not set, so no file was scanned.");
        return Ok(());
    };
    let scans = scan(&files, &mut OnDisk(vt));
    let (lines, flagged) = report(&files, &scans);
    println!("{lines}");
    if flagged.is_empty() { Ok(()) } else { Err(flagged) }
}

fn scan(files: &[File], vt: &mut dyn Scanner) -> Vec<Scanned> {
    let mut scans: Vec<Scanned> = files.iter().map(|f| look_up_or_upload(f, vt)).collect();
    let mut flags: Vec<(u32, Option<Scan>)> = vec![(0, None); files.len()];
    for _ in 0..POLLS {
        for ((_, verdict), (tries, flag)) in scans.iter_mut().zip(&mut flags) {
            let Verdict::Done(found) = &*verdict else { continue };
            if found.clean() {
                *flag = None;
            } else {
                *flag = Some(found.clone());
                if *tries < NEW_SCANS && !vt.spent() && vt.scan_again(&found.sha256).is_ok() {
                    *tries += 1;
                    *verdict = Verdict::Pending;
                }
            }
        }
        if vt.spent() || !scans.iter().any(|(_, v)| *v == Verdict::Pending) {
            break;
        }
        vt.wait();
        for ((sha, verdict), (_, flag)) in scans.iter_mut().zip(&flags) {
            let Some(sha) = sha.as_deref().filter(|_| *verdict == Verdict::Pending) else {
                continue;
            };
            if vt.spent() {
                break;
            }
            if let Ok(Lookup::Done(new)) = vt.lookup(sha)
                && flag.as_ref().is_none_or(|old| new.scanned_at > old.scanned_at)
            {
                *verdict = Verdict::Done(new);
            }
        }
    }
    for ((_, verdict), (_, flag)) in scans.iter_mut().zip(flags) {
        if let (Verdict::Pending, Some(flag)) = (&*verdict, flag) {
            *verdict = Verdict::Done(flag);
        }
    }
    scans
}

fn report(files: &[File], scans: &[Scanned]) -> (String, Vec<String>) {
    let mut lines = vec![
        "### VirusTotal".to_string(),
        String::new(),
        "| File | Result |".into(),
        "|---|---|".into(),
    ];
    let mut warnings = Vec::new();
    let mut flagged = Vec::new();
    for (file, (sha, verdict)) in files.iter().zip(scans) {
        let name = &file.name;
        let told = match verdict {
            Verdict::Done(scan) => {
                let by: Vec<String> = scan.flagged_by.iter().map(|(e, l)| format!("{e} ({l})")).collect();
                let count = format!("{} of {} engines flag it", scan.flagged, scan.engines);
                let told = if by.is_empty() {
                    count
                } else {
                    format!("{count}: {}", by.join(", "))
                };
                if !scan.clean() {
                    flagged.push(format!("{name}: {told}. {}", report_url(&scan.sha256)));
                }
                told
            }
            Verdict::Pending | Verdict::OutOfBudget => "not scanned in time".to_string(),
            Verdict::Failed(why) => format!("not scanned: {why}"),
        };
        if !matches!(verdict, Verdict::Done(_)) {
            warnings.push(format!("::warning::{name}: {told}"));
        }
        let link = sha
            .as_deref()
            .map_or_else(String::new, |s| format!(" ([report]({}))", report_url(s)));
        lines.push(format!("| `{name}` | {told}{link} |"));
    }
    lines.push(String::new());
    lines.extend(warnings);
    (lines.join("\n"), flagged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[derive(Default)]
    struct Fake {
        answers: Vec<Result<Lookup, String>>,
        uploads: u32,
        new_scans: u32,
        waits: u32,
        spent_after: Option<u32>,
    }

    impl Scanner for Fake {
        fn lookup(&mut self, _: &str) -> Result<Lookup, String> {
            if self.answers.is_empty() {
                Ok(Lookup::Pending)
            } else {
                self.answers.remove(0)
            }
        }
        fn download(&mut self, _: &str) -> Result<Vec<u8>, String> {
            Ok(b"program".to_vec())
        }
        fn upload(&mut self, _: &str, _: &[u8]) -> Result<(), String> {
            self.uploads += 1;
            Ok(())
        }
        fn scan_again(&mut self, _: &str) -> Result<(), String> {
            self.new_scans += 1;
            Ok(())
        }
        fn wait(&mut self) {
            self.waits += 1;
        }
        fn spent(&self) -> bool {
            self.spent_after.is_some_and(|n| self.waits >= n)
        }
    }

    fn found(defender: bool, at: u64) -> Result<Lookup, String> {
        let flagged_by = if defender {
            BTreeMap::from([(
                "Microsoft Defender".to_string(),
                "Trojan:Win32/Wacatac.B!ml".to_string(),
            )])
        } else {
            BTreeMap::new()
        };
        Ok(Lookup::Done(Scan {
            sha256: SHA.into(),
            flagged: u32::from(defender),
            engines: 70,
            defender,
            flagged_by,
            scanned_at: Some(at),
        }))
    }

    fn setup() -> Vec<File> {
        vec![File {
            name: "rustyard-setup.exe".into(),
            url: "dist/rustyard-setup.exe".into(),
            sha256: Some(SHA.into()),
        }]
    }

    fn run(vt: &mut Fake) -> (String, Vec<String>) {
        report(&setup(), &scan(&setup(), vt))
    }

    #[test]
    fn a_new_file_is_uploaded_and_waited_for() {
        let mut vt = Fake {
            answers: vec![Ok(Lookup::Unknown), Ok(Lookup::Pending), found(false, 1)],
            ..Fake::default()
        };
        let (lines, flagged) = run(&mut vt);
        assert_eq!((vt.uploads, vt.waits, vt.new_scans), (1, 2, 0));
        assert!(flagged.is_empty() && lines.contains("0 of 70 engines"), "{lines}");
    }

    #[test]
    fn a_flag_that_a_new_scan_takes_back_is_no_alert() {
        let mut vt = Fake {
            answers: vec![found(true, 1), found(true, 1), found(false, 2)],
            ..Fake::default()
        };
        let (lines, flagged) = run(&mut vt);
        assert_eq!((vt.new_scans, vt.waits), (1, 2), "the old answer is not the new scan");
        assert!(flagged.is_empty() && !lines.contains("::warning::"), "{lines}");
    }

    #[test]
    fn a_flag_that_stays_is_an_alert_with_the_name_and_the_report() {
        let mut vt = Fake {
            answers: (1..9).map(|at| found(true, at)).collect(),
            ..Fake::default()
        };
        let (_, flagged) = run(&mut vt);
        assert_eq!(vt.new_scans, NEW_SCANS);
        assert_eq!(flagged.len(), 1);
        assert!(
            flagged[0].contains("Wacatac") && flagged[0].contains(&report_url(SHA)),
            "{flagged:?}"
        );
    }

    #[test]
    fn a_flag_counts_when_the_new_scan_does_not_finish() {
        for spent_after in [None, Some(1)] {
            let mut vt = Fake {
                answers: vec![found(true, 1)],
                spent_after,
                ..Fake::default()
            };
            assert_eq!(run(&mut vt).1.len(), 1, "{spent_after:?}");
        }
    }

    #[test]
    fn a_scan_that_does_not_work_is_a_warning_only() {
        for answers in [vec![], vec![Err("HTTP 503".to_string())]] {
            let (lines, flagged) = run(&mut Fake {
                answers,
                ..Fake::default()
            });
            assert!(
                flagged.is_empty() && lines.contains("::warning::rustyard-setup.exe"),
                "{lines}"
            );
        }
    }
}
