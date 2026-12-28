fn main() {
    assert_eq!(std::env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("macos"));
    println!("cargo:rerun-if-changed=web/dist");
    let manifest = tauri_build::AppManifest::new().commands(&["snapshot", "report"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("Build the isolated branch inspector");
}
