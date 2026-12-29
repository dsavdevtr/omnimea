//! The build's commit and date (`OMNIMEA_BUILD`): several builds share a version, and a host has to tell
//! which build started an agent (two of different days ran one conversation twice, 2026-12-17).
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=OMNIMEA_BUILD");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs/heads");
    let build = std::env::var("OMNIMEA_BUILD").ok().filter(|b| !b.is_empty()).unwrap_or_else(|| {
        Command::new("git")
            .args(["log", "-1", "--format=%h.%cs"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "dev".into())
    });
    // It goes into HTTP headers (Codex puts the client's version in its user agent, and with a "·"
    // there its WebSocket fails): plain ASCII only.
    let build: String =
        build.chars().map(|c| if c.is_ascii_alphanumeric() || "-._".contains(c) { c } else { '.' }).collect();
    println!("cargo:rustc-env=OMNIMEA_BUILD={build}");
}
