//! Fetch the release archives of micro (editor) and fzf (fuzzy finder) for
//! the target platform, check them against pinned SHA-256 sums, and let
//! `src/tools.rs` embed them. On an unsupported platform, offline, or with
//! TUIDESK_NO_BUNDLE set, tuidesk builds without them and uses whatever
//! micro and fzf are installed.
//!
//! For offline builds, put the archives in a folder and point
//! TUIDESK_TOOLS_DIR at it.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use sha2::{Digest, Sha256};

const MICRO: &str = "https://github.com/zyedidia/micro/releases/download/v2.0.15";
const FZF: &str = "https://github.com/junegunn/fzf/releases/download/v0.76.0";

/// (target arch, os) -> [(base url, archive, sha256); micro then fzf]
fn archives(arch: &str, os: &str) -> Option<[(&'static str, &'static str, &'static str); 2]> {
    Some(match (arch, os) {
        ("x86_64", "linux") => [
            (
                MICRO,
                "micro-2.0.15-linux64-static.tar.gz",
                "267d238eac1e26ed053d13d4d48bd421b87f9eb538b604f0b2f74a85598b6cc2",
            ),
            (
                FZF,
                "fzf-0.76.0-linux_amd64.tar.gz",
                "7eb7b8db41cd3d996979cc816e79221613aa841ab895943b4156fca44177d4a5",
            ),
        ],
        ("aarch64", "linux") => [
            (
                MICRO,
                "micro-2.0.15-linux-arm64.tar.gz",
                "5ca127857bf5500be3879f1a70b27556e737a49da04a1be5334de9e8e8781ad9",
            ),
            (
                FZF,
                "fzf-0.76.0-linux_arm64.tar.gz",
                "1c392676742a34bbadbfd8d8b5223836016a6da9afdc35e6785e32d57d5e85b4",
            ),
        ],
        ("x86_64", "macos") => [
            (
                MICRO,
                "micro-2.0.15-osx.tar.gz",
                "d765b9bdd6478c4f5a3cbd5a93ebe7bab2b9cec30b5350016975cf1045855cee",
            ),
            (
                FZF,
                "fzf-0.76.0-darwin_amd64.tar.gz",
                "bd9bda839b8c317845f3e1175cf061ec5c2ddf20a29211b3785a866538814bba",
            ),
        ],
        ("aarch64", "macos") => [
            (
                MICRO,
                "micro-2.0.15-macos-arm64.tar.gz",
                "2ff285cc49f2ac3f7a6e9110e2dabd3c848b73eed56a8396d627c0af80a34624",
            ),
            (
                FZF,
                "fzf-0.76.0-darwin_arm64.tar.gz",
                "f081dc20c9f255b9ad1d4258f4b0cbb62a394783047202c0782f9c1497de1b0a",
            ),
        ],
        _ => return None,
    })
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The archive's bytes, from the cache, TUIDESK_TOOLS_DIR or the network,
/// only if they match the pinned sum.
fn fetch(out: &Path, base: &str, file: &str, sum: &str) -> Result<PathBuf, String> {
    let dest = out.join(file);
    let ok = |p: &PathBuf| fs::read(p).is_ok_and(|b| sha256(&b) == sum);
    if ok(&dest) {
        return Ok(dest);
    }
    if let Some(dir) = env::var_os("TUIDESK_TOOLS_DIR") {
        let src = PathBuf::from(dir).join(file);
        if ok(&src) {
            fs::copy(&src, &dest).map_err(|e| e.to_string())?;
            return Ok(dest);
        }
    }
    let status = Command::new("curl")
        .args(["-fsSL", "--retry", "3", "-o"])
        .arg(&dest)
        .arg(format!("{base}/{file}"))
        .status()
        .map_err(|e| format!("curl: {e}"))?;
    if !status.success() {
        return Err(format!("could not download {file}"));
    }
    if ok(&dest) {
        Ok(dest)
    } else {
        let _ = fs::remove_file(&dest);
        Err(format!("{file} does not match its pinned checksum"))
    }
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(bundled_tools)");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=TUIDESK_NO_BUNDLE");
    println!("cargo:rerun-if-env-changed=TUIDESK_TOOLS_DIR");
    if env::var_os("TUIDESK_NO_BUNDLE").is_some() {
        return;
    }
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let Some(list) = archives(&arch, &os) else {
        println!(
            "cargo:warning=no bundled micro/fzf for {arch}-{os}; tuidesk will use installed ones"
        );
        return;
    };
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let mut paths = Vec::new();
    for (base, file, sum) in list {
        match fetch(&out, base, file, sum) {
            Ok(p) => paths.push(p),
            Err(e) => {
                println!("cargo:warning={e}; building without bundled micro/fzf");
                return;
            }
        }
    }
    println!(
        "cargo:rustc-env=TUIDESK_MICRO_ARCHIVE={}",
        paths[0].display()
    );
    println!("cargo:rustc-env=TUIDESK_FZF_ARCHIVE={}", paths[1].display());
    println!("cargo:rustc-cfg=bundled_tools");
}
