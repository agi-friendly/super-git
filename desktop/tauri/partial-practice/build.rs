fn main() {
    assert_eq!(std::env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("macos"));
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    assert!(
        std::env::var_os("TAURI_CONFIG").is_none(),
        "Use the sealed practice configuration"
    );
    build_panel("native/Consent.m", "partial-consent.o");
    println!("cargo:rerun-if-changed=web/dist");
    let manifest = tauri_build::AppManifest::new().commands(&[
        "start",
        "select_example",
        "next_page",
        "clear_example",
        "report",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("Build the isolated partial reader");
}

// Only the owner-bound review sheet is linked into this application.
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
