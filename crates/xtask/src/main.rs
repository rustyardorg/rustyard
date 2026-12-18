mod e2e;
mod packages;
mod programs;
mod set_version;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage:
  cargo xtask set-version <version>   set the workspace version in Cargo.toml and Cargo.lock
  cargo xtask e2e <path-to-rustyard>  install, update and remove real applications
  cargo xtask packages <tag> <target> <rustyard> <out-dir>
                                      build the .deb and .rpm packages with nFPM

e2e installs into your own folders unless RUSTYARD_HOME points elsewhere. With CI set
it also tests `replace`, which edits your shell profile, and on Windows `path --add`,
which edits your user PATH.

packages takes nfpm from PATH, or on Linux downloads the pinned version and checks it.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["set-version", version] => set_version::run(&workspace_root(), version),
        ["e2e", rustyard] => e2e::run(Path::new(rustyard)).map_err(|e| format!("FAILED: {e}")),
        ["packages", tag, target, rustyard, out] => {
            packages::run(&workspace_root(), tag, target, Path::new(rustyard), Path::new(out))
        }
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
