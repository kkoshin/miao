//! Records the build's provenance (time and git commit) for the About dialog.

use std::{
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=../../assets/icons/AppIcon.png");

    emit_git_commit();
    emit_build_time();
}

fn emit_git_commit() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set");
    let repo = PathBuf::from(manifest_dir).join("../..");

    // The reflog changes on every commit and checkout, so a rebuilt binary
    // never embeds a stale hash.
    for tracked in [".git/HEAD", ".git/logs/HEAD"] {
        let path = repo.join(tracked);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }

    let commit = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(&repo)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|commit| !commit.is_empty());

    if let Some(commit) = commit {
        println!("cargo:rustc-env=MIAO_GIT_COMMIT={commit}");
    }
}

fn emit_build_time() {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    println!("cargo:rustc-env=MIAO_BUILD_UNIX={seconds}");
}
