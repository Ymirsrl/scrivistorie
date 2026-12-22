//! The `scrivistorie-app` executable: everything is in the library, which phones load without
//! an executable (`docs/mobile.md`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Starts the app in its window and returns its exit code.
#[cfg(desktop)]
fn main() -> std::process::ExitCode {
    cs_app::avvia()
}

/// On a phone the system loads the library: this executable is not used.
#[cfg(mobile)]
fn main() {}
