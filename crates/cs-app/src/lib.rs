//! Scrivistorie in a native window (Tauri), on two kinds of device:
//!
//! - **computers** (`computer`): the `scrivistorie-app` executable, `docs/app.md`;
//! - **phones and tablets** (`telefono`): the library loaded by the Android app,
//!   `docs/mobile.md`.
//!
//! On both the window shows the same local server, which runs in this process.

#[cfg(desktop)]
mod computer;
#[cfg(mobile)]
mod telefono;

#[cfg(desktop)]
pub use computer::avvia;
#[cfg(mobile)]
pub use telefono::avvia;
