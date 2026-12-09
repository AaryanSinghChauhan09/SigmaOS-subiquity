//! SigmaOS-subiquity — Debian subiquity/curtin compatibility layer.
//!
//! Two halves: (1) backend dispatch to real `subiquity`/`curtin` tools
//! when present, and (2) SigmaOS-native parsers for the autoinstall YAML
//! schema and curtin row-based storage configs — the mechanism half of
//! unattended Debian/Ubuntu Server installs.
#![forbid(unsafe_code)]

pub mod autoinstall;
pub mod curtin;
pub mod yaml;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, ExitStatus};

/// Locate a backend binary on PATH or in sbin dirs.
pub fn find_backend(name: &str) -> Option<String> {
    let mut cands = vec![name.to_string()];
    for d in [
        "/usr/sbin",
        "/sbin",
        "/usr/bin",
        "/usr/local/sbin",
        "/usr/local/bin",
    ] {
        cands.push(format!("{d}/{name}"));
    }
    cands.into_iter().find(|c| PathBuf::from(c).exists())
}

/// Run backend with args.
pub fn run_backend(name: &str, args: &[OsString]) -> std::io::Result<Option<ExitStatus>> {
    match find_backend(name) {
        Some(b) => Ok(Some(Command::new(b).args(args).status()?)),
        None => Ok(None),
    }
}
