//! "Show in folder": opens the system file manager on a file's folder, with the file
//! selected when the system allows it.
//!
//! - Linux: the D-Bus interface `org.freedesktop.FileManager1.ShowItems` (Nautilus, Dolphin,
//!   Nemo, Caja, Thunar…), which selects the file; if it does not answer, `xdg-open` on the
//!   folder.
//! - macOS: `open -R`, which selects the file in the Finder.
//! - Windows: `explorer /select,`.

use std::path::Path;
use std::process::{Command, Stdio};

/// How it went: the file was selected, or only the folder was opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Revealed {
    /// The file manager selected the file.
    Selected,
    /// Only the folder was opened (the file manager could not select).
    Folder,
}

/// `file://` with the characters outside the safe set percent-encoded.
///
/// Bytes outside `[A-Za-z0-9/-_.~]` are percent-encoded (the path is taken as lossy text),
/// so every path yields a valid URI, usable by D-Bus.
pub fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Runs `cmd` with all streams discarded, reporting whether it exited successfully.
///
/// Returns `false` on any failure: spawn error, non-zero status or signal termination.
fn run(cmd: &mut Command) -> bool {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// Opens the file manager. `path` is a file (selected) or a folder (opened).
///
/// Uses the platform-specific selection mechanism. On Linux, when it fails, falls back to
/// opening the containing folder with `xdg-open`, without waiting for it; on macOS and
/// Windows there is no fallback, and a failure is the error of [`finish`].
pub fn reveal(path: &Path) -> std::io::Result<Revealed> {
    let is_dir = path.is_dir();
    let folder = if is_dir { path } else { path.parent().unwrap_or(path) };
    if cfg!(target_os = "macos") {
        let ok = if is_dir { run(Command::new("open").arg(path)) } else { run(Command::new("open").arg("-R").arg(path)) };
        return finish(ok, if is_dir { Revealed::Folder } else { Revealed::Selected });
    }
    if cfg!(target_os = "windows") {
        let ok = if is_dir {
            run(Command::new("explorer").arg(path))
        } else {
            // explorer restituisce 1 anche quando riesce: conta solo che sia partito.
            Command::new("explorer").arg(format!("/select,{}", path.display())).spawn().is_ok()
        };
        return finish(ok, if is_dir { Revealed::Folder } else { Revealed::Selected });
    }
    if !is_dir {
        let ok = run(cs_core::ambiente::per_il_sistema(Command::new("dbus-send").args([
            "--session",
            "--print-reply",
            "--dest=org.freedesktop.FileManager1",
            "--type=method_call",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
            &format!("array:string:{}", file_uri(path)),
            "string:",
        ])));
        if ok {
            return Ok(Revealed::Selected);
        }
    }
    // xdg-open resta in vita quanto il programma che apre: non lo si aspetta.
    cs_core::ambiente::per_il_sistema(&mut Command::new("xdg-open"))
        .arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| Revealed::Folder)
}

/// Opens an address in the default browser (at startup, from the app). Does not wait for it.
///
/// The correct native opener for the current OS is spawned with stdout, stderr and stdin
/// discarded; errors when the process cannot be spawned.
pub fn open_url(url: &str) -> std::io::Result<()> {
    let mut c = url_opener(std::env::consts::OS, url);
    cs_core::ambiente::per_il_sistema(&mut c).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ())
}

/// The command that opens `url` in the browser of system `os`. Never through a shell: on
/// Windows `cmd /C start` would read `&`, `|`, `^` and `%…%` of the address as commands (a
/// `https://x/?a=1&calc` link would launch `calc`); `url.dll` passes it to the browser as is.
fn url_opener(os: &str, url: &str) -> Command {
    let mut c = match os {
        "macos" => Command::new("open"),
        "windows" => {
            let mut c = Command::new("rundll32");
            c.arg("url.dll,FileProtocolHandler");
            c
        }
        _ => Command::new("xdg-open"),
    };
    c.arg(url);
    c
}

/// Maps the outcome to `Ok(how)` or an error when the file manager did not open.
///
/// If `ok` the kind is returned as-is; otherwise a translated `web-gestore-file-non-aperto`
/// error is returned.
fn finish(ok: bool, how: Revealed) -> std::io::Result<Revealed> {
    if ok {
        Ok(how)
    } else {
        Err(std::io::Error::other(cs_i18n::tr!("web-gestore-file-non-aperto")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `file://` URI percent-encodes spaces and non-ASCII characters.
    #[test]
    fn uri_codificato() {
        assert_eq!(
            file_uri(Path::new("/home/franz/Scrivistorie/spaces/a b/città.json")),
            "file:///home/franz/Scrivistorie/spaces/a%20b/citt%C3%A0.json"
        );
    }

    /// Opening a URL never goes through a shell: the program is a native opener and the
    /// whole untrusted address is a single argument.
    #[test]
    fn un_link_non_passa_da_una_shell() {
        let url = "https://esempio.org/?a=1&calc|x^y%PATH%";
        for os in ["windows", "macos", "linux"] {
            let c = url_opener(os, url);
            let program = c.get_program().to_string_lossy().to_lowercase();
            assert!(!["cmd", "cmd.exe", "sh", "bash", "powershell"].contains(&program.as_str()), "{os}: {program}");
            let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
            assert_eq!(args.last().map(String::as_str), Some(url), "{os}: l'indirizzo è un argomento solo, intero");
        }
    }
}
