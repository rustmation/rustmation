use std::{env, path::Path, process::Command};

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn watch_git_path(name: &str) {
    if let Some(path) = git(&["rev-parse", "--path-format=absolute", "--git-path", name])
        && Path::new(&path).is_file()
    {
        println!("cargo:rerun-if-changed={path}");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RUSTMATION_BUILD_COMMIT");

    let commit = env::var("RUSTMATION_BUILD_COMMIT")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            watch_git_path("HEAD");
            if let Some(reference) = git(&["symbolic-ref", "-q", "HEAD"]) {
                watch_git_path(&reference);
                watch_git_path("packed-refs");
            }
            git(&["rev-parse", "HEAD"])
        });
    if let Some(commit) = commit
        && matches!(commit.len(), 40 | 64)
        && commit.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        println!("cargo:rustc-env=RUSTMATION_COMPILED_COMMIT={commit}");
    }
}
