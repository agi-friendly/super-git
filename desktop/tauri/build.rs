fn main() {
    println!("cargo:rerun-if-changed=web/dist");
    println!("cargo:rerun-if-changed=permissions/log.toml");
    let manifest = tauri_build::AppManifest::new().commands(&[
        "catalog",
        "history",
        "cancel",
        "report",
        "second",
        "organize",
        "dismiss",
        "remember",
        "inspect_revision",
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
