use super::{Download, Installed, Method, Paths, Plan, Receipt, Removal, Result, bail, is_valid_id, receipts};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, TryLockError};
use std::io::{ErrorKind, Read};
use std::time::Duration;

pub const LIMIT: usize = 50;
const MAX_BYTES: u64 = 32 * 1024;
const HISTORY: &str = "activity.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Install,
    Update,
    AutomaticUpdate,
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    Assisted,
    Partial,
    DownloadFailed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub at: u64,
    pub id: String,
    pub operation: Operation,
    pub before: Option<String>,
    pub after: Option<String>,
    pub outcome: Outcome,
}

fn valid_version(v: &str) -> bool {
    v.len() <= 64
        && v.starts_with(|c: char| c.is_ascii_alphanumeric())
        && v.chars().all(|c| c.is_ascii_alphanumeric() || "._-+~".contains(c))
}

pub fn read(paths: &Paths) -> Result<Vec<Entry>> {
    let path = paths.data.join(HISTORY);
    let metadata = match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        bail!("invalid app history file");
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    let entries: Vec<Entry> = serde_json::from_slice(&bytes)?;
    if bytes.len() as u64 > MAX_BYTES
        || entries.len() > LIMIT
        || entries.iter().any(|e| {
            !is_valid_id(&e.id)
                || !e.before.as_deref().is_none_or(valid_version)
                || !e.after.as_deref().is_none_or(valid_version)
        })
    {
        bail!("invalid app history");
    }
    Ok(entries)
}

fn lock(paths: &Paths) -> Result<File> {
    fs::create_dir_all(&paths.data)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(paths.data.join("activity.lock"))?;
    for _ in 0..50 {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
    }
    bail!("app history is busy");
}

pub fn clear(paths: &Paths) -> Result<()> {
    let _guard = lock(paths)?;
    match fs::remove_file(paths.data.join(HISTORY)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        other => Ok(other?),
    }
}

fn record(
    paths: &Paths,
    id: &str,
    operation: Operation,
    before: Option<&Receipt>,
    after: Option<&Receipt>,
    outcome: Outcome,
) -> Result<()> {
    if !is_valid_id(id) {
        bail!("invalid app id");
    }
    let version = |r: &Receipt| valid_version(&r.version).then(|| r.version.clone());
    let _guard = lock(paths)?;
    let mut entries = read(paths)?;
    entries.truncate(LIMIT - 1);
    entries.insert(
        0,
        Entry {
            at: receipts::now(),
            id: id.into(),
            operation,
            before: before.and_then(version),
            after: after.and_then(version),
            outcome,
        },
    );
    receipts::write_atomic(&paths.data.join(HISTORY), &serde_json::to_vec(&entries)?)
}

pub fn after_fetch(
    paths: &Paths,
    plan: &Plan,
    automatic: bool,
    download: Result<Option<Download>>,
    install: impl FnOnce(Option<Download>) -> Result<Installed>,
) -> Result<Installed> {
    if plan.adopts() {
        return download.and_then(install);
    }
    let before = receipts::load(paths, &plan.id);
    let operation = if automatic {
        Operation::AutomaticUpdate
    } else if before.is_some() {
        Operation::Update
    } else {
        Operation::Install
    };
    let failed_download = download.is_err();
    let result = download.and_then(install);
    let outcome = match &result {
        Ok(done) if matches!(done.receipt.method, Method::Assisted { .. }) => Outcome::Assisted,
        Ok(_) => Outcome::Done,
        Err(_) if failed_download => Outcome::DownloadFailed,
        Err(_) => Outcome::Failed,
    };
    let after = result.as_ref().ok().map(|done| &done.receipt);
    let _ = record(paths, &plan.id, operation, before.as_ref(), after, outcome);
    result
}

pub(super) fn removed(paths: &Paths, r: &Receipt, result: &Result<Removal>) {
    let outcome = match result {
        Err(_) => Outcome::Failed,
        Ok(out) if out.partial || !out.kept.is_empty() => Outcome::Partial,
        Ok(_) if matches!(r.method, Method::Assisted { .. }) => Outcome::Assisted,
        Ok(_) => Outcome::Done,
    };
    let _ = record(paths, &r.id, Operation::Remove, Some(r), None, outcome);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::temp_dir;

    #[test]
    fn concurrent_writers_keep_each_others_entries_and_drop_the_oldest_first() {
        let dir = temp_dir("activity-writers");
        let paths = Paths::under(dir.clone());
        let add = |i| {
            record(
                &paths,
                &format!("tool-{i}"),
                Operation::Install,
                None,
                None,
                Outcome::Done,
            )
            .unwrap()
        };
        for i in 0..LIMIT {
            add(i);
        }
        std::thread::scope(|scope| {
            for i in LIMIT..LIMIT + 4 {
                scope.spawn(move || add(i));
            }
        });
        let entries = read(&paths).unwrap();
        assert_eq!(entries.len(), LIMIT);
        assert_eq!(entries.last().unwrap().id, "tool-4");
        for i in 4..LIMIT + 4 {
            assert!(entries.iter().any(|e| e.id == format!("tool-{i}")));
        }
        clear(&paths).unwrap();
        clear(&paths).unwrap();
        assert!(read(&paths).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn broken_or_oversized_history_can_be_cleared_without_silently_overwriting_it() {
        let dir = temp_dir("activity-damaged");
        let paths = Paths::under(dir.clone());
        let file = paths.data.join(HISTORY);
        for bytes in [b"invalid".to_vec(), vec![b' '; MAX_BYTES as usize + 1]] {
            fs::write(&file, &bytes).unwrap();
            assert!(read(&paths).is_err());
            assert!(record(&paths, "tool", Operation::Install, None, None, Outcome::Done).is_err());
            assert_eq!(fs::read(&file).unwrap(), bytes);
            clear(&paths).unwrap();
        }
        assert!(record(&paths, "../tool", Operation::Install, None, None, Outcome::Done).is_err());
        assert!(!file.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
