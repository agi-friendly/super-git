fn main() {
    assert!(matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("macos" | "windows")
    ));
    println!("cargo:rerun-if-changed=web/dist");
    let manifest = tauri_build::AppManifest::new().commands(&["status", "compare", "report"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("Build Changes Practice");
}
