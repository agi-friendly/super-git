// Every trial has its own launch protocol, permissions and profile scope.
#[cfg(any(
    all(
        feature = "primary-logs",
        any(
            feature = "workspace-write-lab",
            feature = "fetch-practice",
            feature = "manager-branches",
            feature = "organizer-changes",
            feature = "selected-files-lab"
        )
    ),
    all(feature = "workspace-write-lab", feature = "fetch-practice"),
    all(
        feature = "manager-branches",
        any(
            feature = "selected-files-lab",
            feature = "workspace-write-lab",
            feature = "fetch-practice"
        )
    ),
    all(
        feature = "organizer-changes",
        any(
            feature = "manager-branches",
            feature = "workspace-write-lab",
            feature = "fetch-practice",
            feature = "selected-files-lab"
        )
    ),
    all(
        feature = "selected-files-lab",
        any(feature = "workspace-write-lab", feature = "fetch-practice")
    )
))]
compile_error!("Build each isolated trial separately.");

fn main() {
    #[cfg(feature = "primary-logs")]
    {
        println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
        println!("cargo:rerun-if-changed=primary-logs-config.json");
        assert_eq!(std::env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("macos"));
        assert_eq!(
            std::env::var("TAURI_CONFIG").unwrap_or_default().trim(),
            include_str!("primary-logs-config.json").trim(),
            "Use the isolated Primary Logs configuration."
        );
    }
    // A reused target directory must not carry another role's IPC grants.
    #[cfg(any(feature = "manager-branches", feature = "organizer-changes"))]
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    #[cfg(feature = "manager-branches")]
    {
        println!("cargo:rerun-if-changed=branch-manager-config.json");
        let supplied = std::env::var("TAURI_CONFIG").unwrap_or_default();
        assert!(
            supplied.trim() == include_str!("branch-manager-config.json").trim(),
            "Use the private Branch Manager configuration."
        );
    }
    #[cfg(feature = "organizer-changes")]
    {
        println!("cargo:rerun-if-changed=work-changes-config.json");
        assert!(matches!(
            std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
            Ok("macos" | "windows")
        ));
        let supplied = std::env::var("TAURI_CONFIG").unwrap_or_default();
        assert!(
            supplied.trim() == include_str!("work-changes-config.json").trim(),
            "Use the private Work Changes configuration."
        );
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build_panel("src/patch_export/picker.m", "patch-save.o");
        build_panel("native/MainPicker.m", "main-picker.o");
        if cfg!(feature = "fetch-practice") {
            build_panel("native/FetchConsent.m", "fetch-consent.o");
        }
        if cfg!(feature = "workspace-write-lab") {
            build_panel("native/WriterConsent.m", "writer-consent.o");
        }
    } else if cfg!(any(
        feature = "workspace-write-lab",
        feature = "fetch-practice",
        feature = "manager-branches",
        feature = "selected-files-lab"
    )) {
        panic!("The isolated trials require macOS.");
    }
    println!("cargo:rerun-if-changed=web/dist");
    println!("cargo:rerun-if-changed=permissions/log.toml");
    let manifest = tauri_build::AppManifest::new().commands(&[
        #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
        "fetch_review",
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        "write_review",
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        "work_history",
        #[cfg(all(target_os = "macos", feature = "manager-branches"))]
        "manager_branches",
        "catalog",
        "history",
        "cancel",
        "report",
        "second",
        "organize",
        "dismiss",
        "remember",
        "inspect_revision",
        "selected_files",
        "committed_patch",
        "file_statistics",
        "cancel_panel",
        "log_signals",
        "track_family",
        "overview_tab",
        "combined_history",
        "linked_work",
        "commit_bookmarks",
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
