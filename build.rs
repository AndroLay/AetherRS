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
        "aetherpaint.rc", "aetherpaint.manifest",
        "aethervolmixer.rc", "aethervolmixer.manifest",
        "aethercopy.rc", "aethercopy.manifest",
        "aetheradmin.rc", "aetheradmin.manifest",
        "aethersearch.rc", "aethersearch.manifest",
        "aethercam.rc", "aethercam.manifest",
        "aethersetup.rc", "aethersetup.manifest",
    ] {
        println!("cargo:rerun-if-changed=assets/{f}");
    }
    println!("cargo:rerun-if-changed=assets/logo/aetherrs.ico");
    for ico in [
        "aetherfiles.ico", "aethertaskmgr.ico", "aetherphotos.ico", "aethermedia.ico",
        "aethercleanup.ico", "aethernotepad.ico", "aethercalc.ico", "aetherclock.ico",
        "aethersnip.ico", "aetherpaint.ico", "aethervolmixer.ico", "aethercopy.ico",
        "aetheradmin.ico", "aethersearch.ico", "aethercam.ico", "aethersetup.ico",
    ] {
        println!("cargo:rerun-if-changed=assets/icons/{ico}");
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is not set"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is not set"));
    let obj = out_dir.join("aethershell_res.o");

    // Can be overridden with the WINDRES env var when windres is not on PATH.
    let windres = env::var("WINDRES").unwrap_or_else(|_| "windres".to_string());

    // Run from the project folder so `1 24 "aethershell.manifest"` resolves.
    let status = Command::new(&windres)
        .current_dir(&manifest_dir)
        .args(["-O", "coff", "-i", "aethershell.rc", "-o"])
        .arg(&obj)
        .status()
        .unwrap_or_else(|e| panic!("failed to run {windres}: {e} (install MinGW/msys64 or set the WINDRES env var)"));
    if !status.success() {
        panic!("windres failed to process aethershell.rc (status: {status})");
    }

    println!("cargo:rustc-link-arg-bin=aethershell={}", obj.display());
    // Embed Common Controls v6 manifest into integration tests so comctl32 v6 imports
    // (TaskDialogIndirect, SetWindowSubclass) from lib w12 resolve at test startup.
    println!("cargo:rustc-link-arg-tests={}", obj.display());

    // AetherRS Settings: run from assets/ so relative icon and manifest paths resolve.
    let obj2 = out_dir.join("aethersettings_res.o");
    let status = Command::new(&windres)
        .current_dir(manifest_dir.join("assets"))
        .args(["-O", "coff", "-i", "aethersettings.rc", "-o"])
        .arg(&obj2)
        .status()
        .unwrap_or_else(|e| panic!("failed to run {windres}: {e}"));
    if !status.success() {
        panic!("windres failed to process assets/aethersettings.rc (status: {status})");
    }
    println!("cargo:rustc-link-arg-bin=aethersettings={}", obj2.display());

    // AetherRS replacements for Windows apps: each has its own manifest + version resource.
    for bin in [
        "aethertaskmgr",
        "aetherphotos",
        "aethermedia",
        "aethercleanup",
        "aethernotepad",
        "aethercalc",
        "aetherclock",
        "aethersnip",
        "aetherpaint",
        "aethervolmixer",
        "aethercopy",
        "aetheradmin",
        "aethersearch",
        "aethercam",
        "aethersetup",
    ] {
        let obj = out_dir.join(format!("{bin}_res.o"));
        let rc = format!("{bin}.rc");
        let status = Command::new(&windres)
            .current_dir(manifest_dir.join("assets"))
            .args(["-O", "coff", "-i", &rc, "-o"])
            .arg(&obj)
            .status()
            .unwrap_or_else(|e| panic!("failed to run {windres}: {e}"));
        if !status.success() {
            panic!("windres failed to process assets/{rc} (status: {status})");
        }
        println!("cargo:rustc-link-arg-bin={bin}={}", obj.display());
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
    ] {
        let rc = out_dir.join(format!("{bin}_ver.rc"));
        // File Explorer gets the authentic Windows File Explorer folder icon; other shell binaries get the AetherRS logo.
        let ico = if bin == "aetherfiles" {
            manifest_dir.join("assets").join("icons").join("aetherfiles.ico")
        } else {
            manifest_dir.join("assets").join("logo").join("aetherrs.ico")
        };
        let icon = format!("1 ICON \"{}\"\n", ico.display().to_string().replace('\\', "/"));
        let text = icon + &format!(
            "1 VERSIONINFO\nFILEVERSION 1,0,0,0\nPRODUCTVERSION 1,0,0,0\nFILEOS 0x40004\nFILETYPE 0x1\nBEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904B0\"\n    BEGIN\n      VALUE \"FileDescription\", \"{desc}\"\n      VALUE \"ProductName\", \"AetherRS\"\n      VALUE \"CompanyName\", \"AetherRS\"\n      VALUE \"FileVersion\", \"1.0.0.0\"\n      VALUE \"ProductVersion\", \"1.0.0.0\"\n      VALUE \"OriginalFilename\", \"{bin}.exe\"\n    END\n  END\n  BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n  END\nEND\n"
        );
        std::fs::write(&rc, text).expect("failed to write the version rc");
        let o = out_dir.join(format!("{bin}_ver.o"));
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
        println!("cargo:rustc-link-arg-bin={bin}={}", o.display());
    }
}
