#[cfg(all(feature = "workspace-write-lab", feature = "fetch-practice"))]
compile_error!("Build Writer Lab and Fetch Practice separately.");

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build_panel("src/patch_export/picker.m", "patch-save.o");
        if cfg!(feature = "fetch-practice") {
            build_panel("native/FetchConsent.m", "fetch-consent.o");
        }
        if cfg!(feature = "workspace-write-lab") {
            build_panel("native/WriterConsent.m", "writer-consent.o");
        }
    } else if cfg!(any(
        feature = "workspace-write-lab",
        feature = "fetch-practice"
    )) {
        panic!("The two isolated labs require macOS.");
    }
    println!("cargo:rerun-if-changed=web/dist");
    println!("cargo:rerun-if-changed=permissions/log.toml");
    let manifest = tauri_build::AppManifest::new().commands(&[
        #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
        "fetch_review",
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        "write_review",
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
fn build_panel(source: &str, name: &str) {
    use std::{env, path::PathBuf, process::Command};
    let object = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(name);
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("Unsupported macOS build architecture"),
    };
    println!("cargo:rerun-if-changed={source}");
    let status = Command::new("/usr/bin/xcrun")
        .args([
            "--sdk",
            "macosx",
            "clang",
            "-arch",
            arch,
            "-fobjc-arc",
            "-fblocks",
            "-Werror",
            "-c",
            source,
            "-o",
        ])
        .arg(&object)
        .status()
        .expect("Compile the native macOS panel");
    assert!(status.success(), "Could not compile {source}");
    println!("cargo:rustc-link-arg={}", object.display());
    println!("cargo:rustc-link-lib=framework=AppKit");
}
