use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=Build.ps1");
    println!("cargo:rerun-if-changed=ConPTY-LICENSE.txt");
    if env::var("TARGET").unwrap() != "x86_64-pc-windows-msvc" {
        return;
    }
    // Cargo versions differ in how they nest package hashes under build/.
    // portable-pty needs ConPTY beside the executable even outside cargo run.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let profile = out
        .ancestors()
        .find(|dir| dir.ends_with("build"))
        .and_then(|dir| dir.parent())
        .expect("missing Cargo profile directory");
    println!("cargo:rustc-link-search=native={}", profile.display());
    // Refresh a missing runtime even when the Rust sources are unchanged.
    for name in [
        "conpty.dll",
        "OpenConsole.exe",
        "vcruntime140.dll",
        "vcruntime140_1.dll",
        "ConPTY-LICENSE.txt",
    ] {
        println!("cargo:rerun-if-changed={}", profile.join(name).display());
    }
    let status = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
        ])
        .args(["-File", "Build.ps1", "-RuntimeDirectory"])
        .arg(profile)
        .status()
        .expect("failed to run Build.ps1");
    assert!(status.success(), "failed to prepare ConPTY");
}
