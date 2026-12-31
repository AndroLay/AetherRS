//! Shared build-script helper for AetherRS workspace crates and apps.
//!
//! Automatically selects `windres` on `x86_64-pc-windows-gnu` and `rc.exe` / `llvm-rc`
//! on `x86_64-pc-windows-msvc`, stamps dynamic `CARGO_PKG_VERSION`, and caches compiled
//! resource objects so incremental builds stay fast.

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Parsed build metadata emitted as compile-time environment variables.
#[derive(Clone, Debug)]
pub struct BuildMeta {
    pub ver_comma: String,
    pub ver_dot: String,
}

/// Emit `AETHER_BUILD_NUM`, `AETHER_GIT_SHA`, `AETHER_BUILD_DATE`, and `AETHER_CHANNEL`
/// and return the formatted version strings for Windows `VERSIONINFO` resources.
pub fn emit_build_metadata() -> BuildMeta {
    println!("cargo:rerun-if-env-changed=AETHER_CHANNEL");
    let pkg_maj = env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_else(|_| "0".into());
    let pkg_min = env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_else(|_| "8".into());
    let pkg_pat = env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_else(|_| "0".into());

    let build_num: u32 = Command::new("git")
        .args(["rev-list", "--count", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u32>().ok())
        .unwrap_or(0);
    let git_sha = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "dev".into());
    let build_date = Command::new("git")
        .args(["log", "-1", "--format=%cs"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| s.len() == 10)
        .unwrap_or_else(|| "2026-12-30".into());
    let channel = env::var("AETHER_CHANNEL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "beta".into());

    println!("cargo:rustc-env=AETHER_BUILD_NUM={build_num}");
    println!("cargo:rustc-env=AETHER_GIT_SHA={git_sha}");
    println!("cargo:rustc-env=AETHER_BUILD_DATE={build_date}");
    println!("cargo:rustc-env=AETHER_CHANNEL={channel}");

    let build_u16 = build_num.min(u16::MAX as u32);
    BuildMeta {
        ver_comma: format!("{pkg_maj},{pkg_min},{pkg_pat},{build_u16}"),
        ver_dot: format!("{pkg_maj}.{pkg_min}.{pkg_pat}.{build_u16}"),
    }
}

/// Stamp dynamic `CARGO_PKG_VERSION` into an existing `.rc` file, compile it using the
/// active toolchain's resource compiler (`windres` on GNU, `rc.exe`/`llvm-rc` on MSVC),
/// and pass the compiled resource to the linker.
///
/// Pass `bin = Some("name")` in multi-binary crates or `bin = None` in single-binary app crates.
pub fn embed_rc(bin: Option<&str>, rc_path: &Path, meta: &BuildMeta) {
    println!("cargo:rerun-if-changed={}", rc_path.display());
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let stem = bin.unwrap_or_else(|| {
        rc_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("app")
    });
    let raw = fs::read_to_string(rc_path)
        .unwrap_or_else(|e| panic!("aether-build: failed to read {}: {e}", rc_path.display()));
    let stamped = stamp_version(&raw, meta);

    let dyn_rc = out_dir.join(format!("{stem}_dyn.rc"));
    let is_msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let obj = out_dir.join(if is_msvc {
        format!("{stem}_res.res")
    } else {
        format!("{stem}_res.o")
    });

    let work_dir = rc_path.parent().unwrap_or_else(|| Path::new("."));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));
    let mut inputs = vec![
        manifest_dir.join("build.rs"),
        manifest_dir.join("Cargo.toml"),
        rc_path.to_path_buf(),
    ];
    for line in raw.lines() {
        let tr = line.trim();
        if tr.starts_with("//") {
            continue;
        }
        if tr.contains(" ICON ") || tr.contains(" 24 ") {
            if let (Some(s), Some(e)) = (tr.find('"'), tr.rfind('"')) {
                if e > s + 1 {
                    let dep = work_dir.join(&tr[s + 1..e]);
                    println!("cargo:rerun-if-changed={}", dep.display());
                    inputs.push(dep);
                }
            }
        }
    }
    let content_same = fs::read_to_string(&dyn_rc).ok().as_deref() == Some(stamped.as_str());
    if !content_same || !is_fresh(&obj, &inputs) {
        if !content_same {
            fs::write(&dyn_rc, &stamped).expect("aether-build: failed to write stamped .rc");
        }
        compile_rc(&dyn_rc, &obj, work_dir, is_msvc);
    }
    emit_link_arg(bin, &obj);
}

/// Compile a raw `.rc` file as-is (e.g., manifest-only `aethershell.rc`) and optionally link it into tests.
pub fn embed_raw_rc(bin: Option<&str>, rc_path: &Path, extra_deps: &[&Path], also_tests: bool) {
    println!("cargo:rerun-if-changed={}", rc_path.display());
    for d in extra_deps {
        println!("cargo:rerun-if-changed={}", d.display());
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let stem = bin.unwrap_or_else(|| rc_path.file_stem().and_then(|s| s.to_str()).unwrap_or("app"));
    let is_msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let obj = out_dir.join(if is_msvc {
        format!("{stem}_raw.res")
    } else {
        format!("{stem}_raw.o")
    });
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));
    let mut deps = vec![manifest_dir.join("build.rs"), rc_path.to_path_buf()];
    deps.extend(extra_deps.iter().map(|p| p.to_path_buf()));
    let work_dir = rc_path.parent().unwrap_or_else(|| Path::new("."));
    if !is_fresh(&obj, &deps) {
        compile_rc(rc_path, &obj, work_dir, is_msvc);
    }
    emit_link_arg(bin, &obj);
    if also_tests {
        println!("cargo:rustc-link-arg-tests={}", obj.display());
    }
}

/// Compile a raw `.rc` file and link it into integration tests only (used by library-only root crate).
pub fn embed_tests_rc(rc_path: &Path, extra_deps: &[&Path]) {
    println!("cargo:rerun-if-changed={}", rc_path.display());
    for d in extra_deps {
        println!("cargo:rerun-if-changed={}", d.display());
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let is_msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let obj = out_dir.join(if is_msvc { "tests_raw.res" } else { "tests_raw.o" });
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));
    let mut deps = vec![manifest_dir.join("build.rs"), rc_path.to_path_buf()];
    deps.extend(extra_deps.iter().map(|p| p.to_path_buf()));
    let work_dir = rc_path.parent().unwrap_or_else(|| Path::new("."));
    if !is_fresh(&obj, &deps) {
        compile_rc(rc_path, &obj, work_dir, is_msvc);
    }
    println!("cargo:rustc-link-arg-tests={}", obj.display());
}

/// Generate and embed a standard `VERSIONINFO` + optional icon + optional DPI/ComCtl6 manifest resource.
pub fn embed_version_manifest_opt(
    bin: Option<&str>,
    original_exe: &str,
    description: &str,
    icon: Option<&Path>,
    manifest: Option<&Path>,
    meta: &BuildMeta,
) {
    if let Some(ic) = icon {
        println!("cargo:rerun-if-changed={}", ic.display());
    }
    if let Some(m) = manifest {
        println!("cargo:rerun-if-changed={}", m.display());
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let stem = bin.unwrap_or(original_exe.trim_end_matches(".exe"));
    let rc_file = out_dir.join(format!("{stem}_ver.rc"));
    let is_msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let obj = out_dir.join(if is_msvc {
        format!("{stem}_ver.res")
    } else {
        format!("{stem}_ver.o")
    });

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));
    let mut deps = vec![manifest_dir.join("build.rs"), manifest_dir.join("Cargo.toml")];
    if let Some(ic) = icon {
        deps.push(ic.to_path_buf());
    }
    if let Some(m) = manifest {
        deps.push(m.to_path_buf());
    }
    let icon_line = icon
        .map(|ic| format!("1 ICON \"{}\"\n", ic.display().to_string().replace('\\', "/")))
        .unwrap_or_default();
    let manifest_line = manifest
        .map(|m| format!("1 24 \"{}\"\n", m.display().to_string().replace('\\', "/")))
        .unwrap_or_default();
    let text = format!(
        "{icon_line}{manifest_line}1 VERSIONINFO\n\
         FILEVERSION {}\nPRODUCTVERSION {}\nFILEOS 0x40004\nFILETYPE 0x1\n\
         BEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904B0\"\n    BEGIN\n\
               VALUE \"FileDescription\", \"{description}\"\n\
               VALUE \"ProductName\", \"AetherRS\"\n\
               VALUE \"CompanyName\", \"AetherRS\"\n\
               VALUE \"FileVersion\", \"{}\"\n\
               VALUE \"ProductVersion\", \"{}\"\n\
               VALUE \"OriginalFilename\", \"{original_exe}\"\n\
         \x20   END\n  END\n  BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n  END\nEND\n",
        meta.ver_comma, meta.ver_comma, meta.ver_dot, meta.ver_dot
    );
    let content_same = fs::read_to_string(&rc_file).ok().as_deref() == Some(text.as_str());
    if !content_same || !is_fresh(&obj, &deps) {
        if !content_same {
            fs::write(&rc_file, &text).expect("aether-build: failed to write generated .rc");
        }
        let work_dir = icon
            .and_then(|p| p.parent())
            .or_else(|| manifest.and_then(|p| p.parent()))
            .unwrap_or_else(|| Path::new("."));
        compile_rc(&rc_file, &obj, work_dir, is_msvc);
    }
    emit_link_arg(bin, &obj);
}

/// A copy of `icon` in `OUT_DIR` with only its pictures up to `most` pixels. For programs that nobody ever sees large:
/// they have no window with a frame and no shortcut, and the pictures of 64 pixels and more take 35 KB in each of them.
pub fn small_icon(icon: &Path, most: usize) -> PathBuf {
    println!("cargo:rerun-if-changed={}", icon.display());
    let all = fs::read(icon).unwrap_or_else(|e| panic!("aether-build: {}: {e}", icon.display()));
    let number = |at: usize| u32::from_le_bytes([all[at], all[at + 1], all[at + 2], all[at + 3]]) as usize;
    // Six bytes of header, then 16 for each picture: width (0 = 256), ..., length and place of its data.
    let count = u16::from_le_bytes([all[4], all[5]]) as usize;
    let kept: Vec<usize> = (0..count).map(|i| 6 + 16 * i).filter(|&at| (1..=most).contains(&(all[at] as usize))).collect();
    assert!(!kept.is_empty(), "aether-build: {} has no small pictures", icon.display());
    let mut out = vec![0, 0, 1, 0, kept.len() as u8, 0];
    let mut place = 6 + 16 * kept.len();
    for &at in &kept {
        out.extend_from_slice(&all[at..at + 12]);
        out.extend_from_slice(&(place as u32).to_le_bytes());
        place += number(at + 8);
    }
    for &at in &kept {
        out.extend_from_slice(&all[number(at + 12)..][..number(at + 8)]);
    }
    let path = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set")).join("small.ico");
    if fs::read(&path).ok().as_deref() != Some(&out[..]) {
        fs::write(&path, &out).expect("aether-build: failed to write the small icon");
    }
    path
}

/// Generate and embed a standard `VERSIONINFO` + icon + optional DPI/ComCtl6 manifest resource.
pub fn embed_version_manifest(
    bin: Option<&str>,
    original_exe: &str,
    description: &str,
    icon: &Path,
    manifest: Option<&Path>,
    meta: &BuildMeta,
) {
    embed_version_manifest_opt(bin, original_exe, description, Some(icon), manifest, meta);
}

fn stamp_version(raw: &str, meta: &BuildMeta) -> String {
    let mut out = String::with_capacity(raw.len() + 64);
    for line in raw.lines() {
        let tr = line.trim_start();
        if tr.starts_with("FILEVERSION ") {
            out.push_str("FILEVERSION ");
            out.push_str(&meta.ver_comma);
        } else if tr.starts_with("PRODUCTVERSION ") {
            out.push_str("PRODUCTVERSION ");
            out.push_str(&meta.ver_comma);
        } else if tr.starts_with("VALUE \"FileVersion\"") {
            out.push_str("      VALUE \"FileVersion\", \"");
            out.push_str(&meta.ver_dot);
            out.push('"');
        } else if tr.starts_with("VALUE \"ProductVersion\"") {
            out.push_str("      VALUE \"ProductVersion\", \"");
            out.push_str(&meta.ver_dot);
            out.push('"');
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn is_fresh(out: &Path, inputs: &[PathBuf]) -> bool {
    let Ok(om) = fs::metadata(out).and_then(|m| m.modified()) else {
        return false;
    };
    inputs.iter().all(|p| {
        fs::metadata(p)
            .and_then(|m| m.modified())
            .map(|im| om >= im)
            .unwrap_or(false)
    })
}

fn emit_link_arg(bin: Option<&str>, obj: &Path) {
    if let Some(name) = bin {
        println!("cargo:rustc-link-arg-bin={name}={}", obj.display());
    } else {
        println!("cargo:rustc-link-arg={}", obj.display());
    }
}

fn compile_rc(rc: &Path, out: &Path, work_dir: &Path, is_msvc: bool) {
    if is_msvc {
        let tool = find_msvc_rc();
        let status = Command::new(&tool)
            .current_dir(work_dir)
            .arg("/nologo")
            .arg("/fo")
            .arg(out)
            .arg(rc)
            .status()
            .unwrap_or_else(|e| panic!("aether-build: failed to run {}: {e}", tool.display()));
        assert!(
            status.success(),
            "aether-build: {} failed on {} (status: {status})",
            tool.display(),
            rc.display()
        );
    } else {
        let windres = env::var("WINDRES").unwrap_or_else(|_| "windres".to_string());
        let status = Command::new(&windres)
            .current_dir(work_dir)
            .args(["-O", "coff", "-i"])
            .arg(rc)
            .arg("-o")
            .arg(out)
            .status()
            .unwrap_or_else(|e| {
                panic!("aether-build: failed to run {windres}: {e} (install MSYS2/MinGW or set WINDRES)")
            });
        assert!(
            status.success(),
            "aether-build: {windres} failed on {} (status: {status})",
            rc.display()
        );
    }
}

fn find_msvc_rc() -> PathBuf {
    if let Ok(explicit) = env::var("RC") {
        if !explicit.trim().is_empty() {
            return PathBuf::from(explicit);
        }
    }
    if command_exists("rc.exe") {
        return PathBuf::from("rc.exe");
    }
    // Search standard Windows 10/11 SDK locations so MSVC builds work outside Developer Prompt.
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = fs::read_dir(kits) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path().join("x64").join("rc.exe"))
            .filter(|p| p.is_file())
            .collect();
        versions.sort();
        if let Some(latest) = versions.pop() {
            return latest;
        }
    }
    if command_exists("llvm-rc.exe") {
        return PathBuf::from("llvm-rc.exe");
    }
    PathBuf::from("rc.exe")
}

fn command_exists(name: &str) -> bool {
    let Some(path) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path).any(|dir| dir.join(name).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_all_version_fields() {
        let meta = BuildMeta {
            ver_comma: "0,8,0,42".into(),
            ver_dot: "0.8.0.42".into(),
        };
        let src = "FILEVERSION 0,7,1,0\nPRODUCTVERSION 0,7,1,0\n      VALUE \"FileVersion\", \"0.7.1.0\"\n      VALUE \"ProductVersion\", \"0.7.1.0\"\n";
        let out = stamp_version(src, &meta);
        assert!(out.contains("FILEVERSION 0,8,0,42"));
        assert!(out.contains("PRODUCTVERSION 0,8,0,42"));
        assert!(out.contains("VALUE \"FileVersion\", \"0.8.0.42\""));
        assert!(out.contains("VALUE \"ProductVersion\", \"0.8.0.42\""));
    }
}
