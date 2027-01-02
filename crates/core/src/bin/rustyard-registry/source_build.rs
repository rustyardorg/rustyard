use rustyard_core::github;
use rustyard_core::manifest::{Build, Manifest};
use rustyard_core::registry::SourceBuild;
use serde::Deserialize;

pub(super) trait Source {
    fn tag_commit(&mut self, owner: &str, repo: &str, tag: &str) -> Result<Option<String>, String>;
    fn cargo_lock(&mut self, owner: &str, repo: &str, commit: &str) -> Result<Option<String>, String>;
}

pub(super) struct GitHub;

impl Source for GitHub {
    fn tag_commit(&mut self, owner: &str, repo: &str, tag: &str) -> Result<Option<String>, String> {
        github::tag_commit(owner, repo, tag).map_err(|e| e.to_string())
    }
    fn cargo_lock(&mut self, owner: &str, repo: &str, commit: &str) -> Result<Option<String>, String> {
        github::raw_file(owner, repo, commit, "Cargo.lock").map_err(|e| e.to_string())
    }
}

pub(super) fn pin(m: &Manifest, tag: Option<&str>, source: &mut dyn Source) -> Result<Option<SourceBuild>, String> {
    let (Some(build), Some((owner, repo))) = (&m.build, m.github()) else {
        return Ok(None);
    };
    let at = |why: String| -> String { format!("{}: [build]: {why}", m.id) };
    let tag = tag.ok_or_else(|| at("the repository has no release to build".into()))?;
    let commit = source
        .tag_commit(owner, repo, tag)
        .map_err(at)?
        .ok_or_else(|| at(format!("GitHub has no tag {tag}")))?;
    let lock = source.cargo_lock(owner, repo, &commit).map_err(at)?.ok_or_else(|| {
        at(format!(
            "{tag} has no Cargo.lock in its top folder, which a locked build needs"
        ))
    })?;
    if !has_own_package(&lock, build) {
        return Err(at(format!(
            "the Cargo.lock of {tag} has no package `{}` of its own",
            build.package
        )));
    }
    Ok(Some(SourceBuild {
        package: build.package.clone(),
        commit,
        platforms: build.platforms.clone(),
    }))
}

// EXTERNAL: Cargo.lock names a `source` for every package that comes from outside the workspace.
fn has_own_package(lock: &str, build: &Build) -> bool {
    #[derive(Deserialize)]
    struct Lock {
        #[serde(default)]
        package: Vec<Package>,
    }
    #[derive(Deserialize)]
    struct Package {
        name: String,
        source: Option<String>,
    }
    toml::from_str::<Lock>(lock).is_ok_and(|l| l.package.iter().any(|p| p.source.is_none() && p.name == build.package))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyard_core::platform::Os;

    struct Fake {
        commit: Option<&'static str>,
        lock: Option<&'static str>,
    }

    impl Source for Fake {
        fn tag_commit(&mut self, _: &str, _: &str, _: &str) -> Result<Option<String>, String> {
            Ok(self.commit.map(str::to_string))
        }
        fn cargo_lock(&mut self, _: &str, _: &str, commit: &str) -> Result<Option<String>, String> {
            assert_eq!(Some(commit), self.commit);
            Ok(self.lock.map(str::to_string))
        }
    }

    const COMMIT: &str = "03ed0c6c497e325f1511e652828501df2473db51";
    const LOCK: &str = "version = 4\n[[package]]\nname = \"player\"\nversion = \"1.0.0\"\n\
                        [[package]]\nname = \"serde\"\nversion = \"1.0.0\"\nsource = \"registry+x\"\n";

    fn manifest(build: &str) -> Manifest {
        let text = format!("name = \"Player\"\nrepository = \"https://github.com/a/player\"\n{build}");
        Manifest::parse(&text, "player").unwrap()
    }

    fn building(package: &str) -> Manifest {
        manifest(&format!("[build]\npackage = \"{package}\"\nplatforms = [\"macos\"]\n"))
    }

    #[test]
    fn a_release_is_pinned_to_the_commit_of_its_tag() {
        let mut source = Fake {
            commit: Some(COMMIT),
            lock: Some(LOCK),
        };
        let pinned = pin(&building("player"), Some("v1"), &mut source).unwrap().unwrap();
        assert_eq!((pinned.commit.as_str(), pinned.platforms), (COMMIT, vec![Os::Macos]));
        assert_eq!(pin(&manifest(""), Some("v1"), &mut source), Ok(None));
    }

    #[test]
    fn what_cannot_be_built_is_refused() {
        let found = |commit, lock| Fake { commit, lock };
        let why = |m: &Manifest, tag, mut source: Fake| pin(m, tag, &mut source).unwrap_err();
        let m = building("player");
        assert!(why(&m, None, found(Some(COMMIT), Some(LOCK))).contains("no release"));
        assert!(why(&m, Some("v1"), found(None, Some(LOCK))).contains("no tag v1"));
        assert!(why(&m, Some("v1"), found(Some(COMMIT), None)).contains("no Cargo.lock"));
        let outside = why(&building("serde"), Some("v1"), found(Some(COMMIT), Some(LOCK)));
        assert!(outside.contains("no package `serde` of its own"), "{outside}");
    }
}
