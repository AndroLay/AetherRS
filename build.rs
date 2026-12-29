//! Build script: links the AetherRSShell manifest (DPI PerMonitorV2, Common Controls v6, supportedOS)
//! into the `aethershell` bin via windres. Source: `aethershell.rc` from the C++ project only holds the manifest
//! (RT_MANIFEST, ID 1) and has no icon.
//! `assets/aethersettings.rc` (icon + manifest + version) is linked into the `aethersettings` bin.
//! Link args are set per bin (`rustc-link-arg-bin`), so other bins are unaffected.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=aethershell.rc");
    println!("cargo:rerun-if-changed=aethershell.manifest");
    for f in [
        "aethersettings.rc", "aethersettings.manifest", "aethersettings.ico",
        "aethertaskmgr.rc", "aethertaskmgr.manifest",
        "aetherphotos.rc", "aetherphotos.manifest",
        "aethermedia.rc", "aethermedia.manifest",
        "aethercleanup.rc", "aethercleanup.manifest",
        "aethernotepad.rc", "aethernotepad.manifest",
        "aethercalc.rc", "aethercalc.manifest",
        "aetherclock.rc", "aetherclock.manifest",
        "aethersnip.rc", "aethersnip.manifest",
        "aethervolmixer.rc", "aethervolmixer.manifest",
        "aetherwall.rc", "aetherwall.manifest",
        "aethercopy.rc", "aethercopy.manifest",
        "aetheradmin.rc", "aetheradmin.manifest",
        "aethersearch.rc", "aethersearch.manifest",
        "aethercam.rc", "aethercam.manifest",
        "aetherrecorder.rc", "aetherrecorder.manifest",
        "aethersetup.rc", "aethersetup.manifest",
    ] {
        println!("cargo:rerun-if-changed=assets/{f}");
    }
    println!("cargo:rerun-if-changed=assets/logo/aetherrs.ico");
    for ico in [
        "aetherfiles.ico", "aethertaskmgr.ico", "aetherphotos.ico", "aethermedia.ico",
        "aethercleanup.ico", "aethernotepad.ico", "aethercalc.ico", "aetherclock.ico",
        "aethersnip.ico", "aethervolmixer.ico", "aethercopy.ico",
        "aetheradmin.ico", "aethersearch.ico", "aethercam.ico", "aetherrecorder.ico", "aethersetup.ico", "aetherstore.ico",
    ] {
        println!("cargo:rerun-if-changed=assets/icons/{ico}");
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is not set"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is not set"));
    let obj = out_dir.join("aethershell_res.o");

    // Can be overridden with the WINDRES env var when windres is not on PATH.
    let windres = env::var("WINDRES").unwrap_or_else(|_| "windres".to_string());

    let is_fresh = |out: &PathBuf, inputs: &[PathBuf]| -> bool {
        let Ok(om) = std::fs::metadata(out).and_then(|m| m.modified()) else {
            return false;
        };
        inputs.iter().all(|p| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .map(|im| om >= im)
                .unwrap_or(false)
        })
    };
    let build_rs_path = manifest_dir.join("build.rs");
    let cargo_toml_path = manifest_dir.join("Cargo.toml");

    // Run from the project folder so `1 24 "aethershell.manifest"` resolves (cached if up-to-date).
    if !is_fresh(&obj, &[build_rs_path.clone(), manifest_dir.join("aethershell.rc"), manifest_dir.join("aethershell.manifest")]) {
        let status = Command::new(&windres)
            .current_dir(&manifest_dir)
            .args(["-O", "coff", "-i", "aethershell.rc", "-o"])
            .arg(&obj)
            .status()
            .unwrap_or_else(|e| panic!("failed to run {windres}: {e} (install MinGW/msys64 or set the WINDRES env var)"));
        if !status.success() {
            panic!("windres failed to process aethershell.rc (status: {status})");
        }
    }

    println!("cargo:rustc-link-arg-bin=aethershell={}", obj.display());
    // Embed Common Controls v6 manifest into integration tests so comctl32 v6 imports
    // (TaskDialogIndirect, SetWindowSubclass) from lib w12 resolve at test startup.
    println!("cargo:rustc-link-arg-tests={}", obj.display());

    let pkg_maj = env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_else(|_| "0".into());
    let pkg_min = env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_else(|_| "7".into());
    let pkg_pat = env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_else(|_| "0".into());

    // Single-source build metadata: build number, short commit SHA, UTC date, and release channel.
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
        .unwrap_or_else(|| "2026-12-26".into());
    let channel = env::var("AETHER_CHANNEL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if env::var("CARGO_PKG_VERSION").unwrap_or_default().contains("-dev") {
                "dev".into()
            } else {
                "preview".into()
            }
        });
    println!("cargo:rustc-env=AETHER_BUILD_NUM={build_num}");
    println!("cargo:rustc-env=AETHER_GIT_SHA={git_sha}");
    println!("cargo:rustc-env=AETHER_BUILD_DATE={build_date}");
    println!("cargo:rustc-env=AETHER_CHANNEL={channel}");
    println!("cargo:rerun-if-env-changed=AETHER_CHANNEL");
    let build_u16 = build_num.min(u16::MAX as u32);
    let ver_comma = format!("{pkg_maj},{pkg_min},{pkg_pat},{build_u16}");
    let ver_dot = format!("{pkg_maj}.{pkg_min}.{pkg_pat}.{build_u16}");

    // Helper: stamp dynamic CARGO_PKG_VERSION into an assets/*.rc file and compile via windres.
    let assets_dir = manifest_dir.join("assets");
    let compile_asset_rc = |bin: &str, rc_name: &str| {
        let raw = std::fs::read_to_string(assets_dir.join(rc_name))
            .unwrap_or_else(|e| panic!("failed to read assets/{rc_name}: {e}"));
        let stamped: String = raw
            .lines()
            .map(|line| {
                let tr = line.trim_start();
                if tr.starts_with("FILEVERSION ") {
                    format!("FILEVERSION {ver_comma}")
                } else if tr.starts_with("PRODUCTVERSION ") {
                    format!("PRODUCTVERSION {ver_comma}")
                } else if tr.starts_with("VALUE \"FileVersion\"") {
                    format!("      VALUE \"FileVersion\", \"{ver_dot}\"")
                } else if tr.starts_with("VALUE \"ProductVersion\"") {
                    format!("      VALUE \"ProductVersion\", \"{ver_dot}\"")
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let dyn_rc = out_dir.join(format!("{bin}_dyn.rc"));
        let obj = out_dir.join(format!("{bin}_res.o"));
        let mut inputs = vec![build_rs_path.clone(), cargo_toml_path.clone(), assets_dir.join(rc_name)];
        for line in raw.lines() {
            let tr = line.trim();
            if tr.starts_with("//") {
                continue;
            }
            if tr.contains(" ICON ") || tr.contains(" 24 ") {
                if let (Some(s), Some(e)) = (tr.find('"'), tr.rfind('"')) {
                    if e > s + 1 {
                        inputs.push(assets_dir.join(&tr[s + 1..e]));
                    }
                }
            }
        }
        let content_same = std::fs::read_to_string(&dyn_rc).ok().as_deref() == Some(stamped.as_str());
        if !content_same || !is_fresh(&obj, &inputs) {
            if !content_same {
                std::fs::write(&dyn_rc, &stamped).expect("failed to write stamped rc");
            }
            let status = Command::new(&windres)
                .current_dir(&assets_dir)
                .args(["-O", "coff", "-i"])
                .arg(&dyn_rc)
                .arg("-o")
                .arg(&obj)
                .status()
                .unwrap_or_else(|e| panic!("failed to run {windres}: {e}"));
            if !status.success() {
                panic!("windres failed to process assets/{rc_name} (status: {status})");
            }
        }
        println!("cargo:rustc-link-arg-bin={bin}={}", obj.display());
    };

    // AetherRS Settings + 15 native replacement apps: dynamic CARGO_PKG_VERSION stamped into every resource.
    for bin in [
        "aethersettings",
        "aethertaskmgr",
        "aetherphotos",
        "aethermedia",
        "aethercleanup",
        "aethernotepad",
        "aethercalc",
        "aetherwall",
        "aetherclock",
        "aethersnip",
        "aethervolmixer",
        "aethercopy",
        "aetheradmin",
        "aethersearch",
        "aethercam",
        "aetherrecorder",
        "aethersetup",
    ] {
        compile_asset_rc(bin, &format!("{bin}.rc"));
    }

    // Version info (FileDescription) for bins without their own .rc, so Task Manager (Windows or
    // AetherRS) shows the proper name instead of the internal exe name "aetherrs...".
    for (bin, desc) in [
        ("aethershell", "AetherRS Shell"),
        ("aetherfiles", "File Explorer"),
        // Shown in Windows "Startup apps" (Run entry), where the user expects just "AetherRS".
        ("aetherboot", "AetherRS"),
        ("aetherguard", "AetherRS Guard"),
        ("aethergov", "AetherRS Governor"),
        ("aetherisland", "Aether Island"),
        ("aetherwidgets", "AetherRS Desktop Widgets"),
        ("aethertools", "AetherRS Daily Tools"),
        ("aether", "AetherRS command for terminals and AI agents"),
    ] {
        let rc = out_dir.join(format!("{bin}_ver.rc"));
        // File Explorer has an icon of its own; other shell binaries get the AetherRS logo.
        let ico = if bin == "aetherfiles" {
            manifest_dir.join("assets").join("icons").join("aetherfiles.ico")
        } else {
            manifest_dir.join("assets").join("logo").join("aetherrs.ico")
        };
        // CLI `aether.exe` is headless and does not need a 47 KB multi-resolution icon resource.
        let icon = if bin == "aether" {
            String::new()
        } else {
            format!("1 ICON \"{}\"\n", ico.display().to_string().replace('\\', "/"))
        };
        let manifest_path = manifest_dir.join("aethershell.manifest");
        let manifest_line = if bin == "aethershell" {
            String::new()
        } else {
            format!("1 24 \"{}\"\n", manifest_path.display().to_string().replace('\\', "/"))
        };
        let text = icon + &manifest_line + &format!(
            "1 VERSIONINFO\nFILEVERSION {ver_comma}\nPRODUCTVERSION {ver_comma}\nFILEOS 0x40004\nFILETYPE 0x1\nBEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904B0\"\n    BEGIN\n      VALUE \"FileDescription\", \"{desc}\"\n      VALUE \"ProductName\", \"AetherRS\"\n      VALUE \"CompanyName\", \"AetherRS\"\n      VALUE \"FileVersion\", \"{ver_dot}\"\n      VALUE \"ProductVersion\", \"{ver_dot}\"\n      VALUE \"OriginalFilename\", \"{bin}.exe\"\n    END\n  END\n  BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n  END\nEND\n"
        );
        let o = out_dir.join(format!("{bin}_ver.o"));
        let content_same = std::fs::read_to_string(&rc).ok().as_deref() == Some(text.as_str());
        if !content_same || !is_fresh(&o, &[build_rs_path.clone(), cargo_toml_path.clone(), ico.clone(), manifest_path]) {
            if !content_same {
                std::fs::write(&rc, &text).expect("failed to write the version rc");
            }
            let status = Command::new(&windres)
                .args(["-O", "coff", "-i"])
                .arg(&rc)
                .arg("-o")
                .arg(&o)
                .status()
                .unwrap_or_else(|e| panic!("failed to run {windres}: {e}"));
            if !status.success() {
                panic!("windres failed to process the version for {bin} (status: {status})");
            }
        }
        println!("cargo:rustc-link-arg-bin={bin}={}", o.display());
    }
}
