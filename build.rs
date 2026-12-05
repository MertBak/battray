use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(path) = env::var("RC_EXE") {
        let p = PathBuf::from(path);
        if p.is_file() {
            return Some(p);
        }
    }

    // Check WindowsSdkDir / WindowsSdkVerBinPath first (set inside VS Developer Prompts & GitHub Actions)
    for var in ["WindowsSdkVerBinPath", "WindowsSdkDir"] {
        if let Ok(base) = env::var(var) {
            for rel in ["x64\\rc.exe", "bin\\x64\\rc.exe"] {
                let candidate = Path::new(&base).join(rel);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    // Standard Windows 10/11 SDK location
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = fs::read_dir(kits_bin) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        for ver_dir in versions.into_iter().rev() {
            let candidate = ver_dir.join("x64").join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // Fallback to PATH
    Some(PathBuf::from("rc.exe"))
}

fn main() {
    println!("cargo:rerun-if-changed=assets/battray.rc");
    println!("cargo:rerun-if-changed=assets/battray.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let rc_file = manifest_dir.join("assets").join("battray.rc");
    let ico_file = manifest_dir.join("assets").join("battray.ico");
    if !rc_file.is_file() || !ico_file.is_file() {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res_file = out_dir.join("battray.res");

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=rc.exe not found; skipping Windows icon/version resource");
        return;
    };

    let status = Command::new(&rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_file)
        .arg(&rc_file)
        .status();

    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg={}", res_file.display());
        }
        Ok(s) => {
            println!("cargo:warning=rc.exe exited with status {}", s);
        }
        Err(e) => {
            println!(
                "cargo:warning=failed to run rc.exe ({}): {}",
                rc_exe.display(),
                e
            );
        }
    }
}
