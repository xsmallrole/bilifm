fn main() {
    #[cfg(feature = "desktop")]
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(
            tauri_build::AppManifest::new().commands(&[
                "set_drawer_expanded",
                "set_mini_mode",
                "set_window_layer",
                "get_desktop_prefs",
                "hide_to_tray",
                "update_tray_state",
            ]),
        ),
    )
    .expect("failed to run tauri-build");
}
