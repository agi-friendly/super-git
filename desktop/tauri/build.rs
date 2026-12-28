fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build_save_panel();
        if std::env::var_os("CARGO_FEATURE_FETCH_PRACTICE").is_some() {
            build_fetch_consent();
        }
    }
    println!("cargo:rerun-if-changed=web/dist");
    println!("cargo:rerun-if-changed=permissions/log.toml");
    let manifest = tauri_build::AppManifest::new().commands(&[
        #[cfg(target_os = "macos")]
        "fetch_review",
        "catalog",
        "history",
        "cancel",
        "report",
        "second",
        "organize",
        "dismiss",
        "remember",
        "inspect_revision",
        "committed_patch",
        "cancel_panel",
        "log_signals",
        "track_family",
        "overview_tab",
        "combined_history",
        "linked_work",
        "stop_review",
        "sample_preview",
        "inspect_changes",
        "save_columns",
        "draft",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("build the read-only Tauri application");
}

// Compile only the system AppKit boundary. No shell, script evaluator or
// file-dialog plugin is exposed to the webview.
fn build_save_panel() {
    use std::{env, path::PathBuf, process::Command};
    let object = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("patch-save.o");
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("Unsupported macOS build architecture"),
    };
    println!("cargo:rerun-if-changed=src/patch_export/picker.m");
    let status = Command::new("/usr/bin/xcrun")
        .args([
            "--sdk",
            "macosx",
            "clang",
            "-arch",
            arch,
            "-fobjc-arc",
            "-c",
            "src/patch_export/picker.m",
            "-o",
        ])
        .arg(&object)
        .status()
        .expect("Compile the native macOS Save panel");
    assert!(status.success(), "Could not compile the macOS Save panel");
    println!("cargo:rustc-link-arg={}", object.display());
    println!("cargo:rustc-link-lib=framework=AppKit");
}

fn build_fetch_consent() {
    use std::{env, path::PathBuf, process::Command};
    let object = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("fetch-consent.o");
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("Unsupported macOS build architecture"),
    };
    println!("cargo:rerun-if-changed=native/FetchConsent.m");
    let status = Command::new("/usr/bin/xcrun")
        .args([
            "--sdk",
            "macosx",
            "clang",
            "-arch",
            arch,
            "-fobjc-arc",
            "-fblocks",
            "-c",
            "native/FetchConsent.m",
            "-o",
        ])
        .arg(&object)
        .status()
        .expect("Compile the native macOS Fetch consent sheet");
    assert!(
        status.success(),
        "Could not compile the macOS Fetch consent sheet"
    );
    println!("cargo:rustc-link-arg={}", object.display());
    println!("cargo:rustc-link-lib=framework=AppKit");
}
