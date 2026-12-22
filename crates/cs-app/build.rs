//! The build script of `cs-app`: prepares the resources of the native app.

/// Delegates to `tauri_build::build()`, which checks `tauri.conf.json`, prepares what depends
/// on it (permissions, the icon on Windows) and tells Cargo when to run it again.
fn main() {
    tauri_build::build()
}
