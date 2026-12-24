fn main() {
  // The page may call only these commands. Windows get them through capabilities/*.json.
  tauri_build::try_build(
    tauri_build::Attributes::new().app_manifest(
      tauri_build::AppManifest::new().commands(&["server_info", "connect_server", "test_server", "choose_server", "save_file", "kiosk_state", "set_kiosk"]),
    ),
  )
  .expect("tauri build failed");
}
