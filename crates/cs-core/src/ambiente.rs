//! I programmi del sistema lanciati dall'app (gestore dei file, browser, git, agenti AI)
//! quando l'app gira dentro un'AppImage (6 dicembre 2026).
//!
//! Il lanciatore dell'AppImage (`AppRun` e i suoi hook) imposta per l'app `LD_LIBRARY_PATH`,
//! `XDG_DATA_DIRS`, `QT_PLUGIN_PATH`, `GTK_PATH`, `GIO_MODULE_DIR` e simili, che puntano alle
//! librerie dentro l'AppImage. Un programma del sistema che le eredita carica quelle librerie
//! al posto delle sue (per esempio Dolphin con le Qt e la glib di Ubuntu 22.04) e non parte.
//! I valori di prima non si conservano da nessuna parte: si tolgono dalle variabili i percorsi
//! dentro l'AppImage (`$APPDIR`), e le variabili che restano vuote; via anche le variabili
//! dell'AppImage stessa e il tema GTK imposto dall'hook. Fuori da un'AppImage non cambia niente.
//!
//! In un flatpak (20 dicembre 2026) l'app è in una sandbox: i programmi dell'utente che
//! stanno sul sistema (agenti AI, il comando della chiave di un servizio AI) si lanciano con
//! `flatpak-spawn --host` ([`sul_sistema`], [`cerca_sul_sistema`]); git, il gestore dei file
//! e il browser restano nella sandbox (git è nel flatpak, gli altri passano per i portali).

use std::ffi::{OsStr, OsString};
use std::sync::OnceLock;

/// Variabili che il lanciatore imposta senza percorsi, da togliere per i programmi lanciati.
const SOLO_APPIMAGE: [&str; 7] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_THEME", "APPIMAGE_GTK_THEME", "PYTHONDONTWRITEBYTECODE"];

/// Le correzioni da applicare all'ambiente di un programma del sistema: variabile e valore
/// nuovo (`None`: da togliere). Vuoto fuori da un'AppImage.
pub fn ambiente_host() -> &'static [(OsString, Option<OsString>)] {
    /// Le correzioni, calcolate una volta sola.
    static FIX: OnceLock<Vec<(OsString, Option<OsString>)>> = OnceLock::new();
    FIX.get_or_init(|| match std::env::var_os("APPDIR").filter(|d| !d.is_empty()) {
        Some(dir) => correzioni(std::env::vars_os(), &dir),
        None => Vec::new(),
    })
}

/// Applica [`ambiente_host`] a un comando (`std::process::Command`).
pub fn per_il_sistema(cmd: &mut std::process::Command) -> &mut std::process::Command {
    for (k, v) in ambiente_host() {
        match v {
            Some(v) => cmd.env(k, v),
            None => cmd.env_remove(k),
        };
    }
    cmd
}

/// Se l'app gira in un flatpak (20 dicembre 2026): c'è `/.flatpak-info`, che flatpak mette
/// in ogni sandbox e che da dentro non si può creare né togliere.
pub fn in_flatpak() -> bool {
    /// La risposta, calcolata una volta sola.
    static SI: OnceLock<bool> = OnceLock::new();
    *SI.get_or_init(|| std::path::Path::new("/.flatpak-info").is_file())
}

/// Un comando da far girare sul sistema, non nella sandbox: dentro un flatpak diventa
/// `flatpak-spawn --host`, con la stessa cartella e le variabili date al comando (le altre
/// sono quelle della sessione del sistema, non della sandbox); fuori, resta com'è.
///
/// Si usa per i programmi dell'utente che stanno sul sistema: gli agenti AI e il comando che
/// dà la chiave di un servizio AI. Gli stdin, stdout e stderr si impostano dopo: passano per
/// `flatpak-spawn`. `--watch-bus`: se `flatpak-spawn` muore (l'app che lo chiude o esce), il
/// programma sul sistema viene chiuso.
pub fn sul_sistema(cmd: std::process::Command) -> std::process::Command {
    if in_flatpak() {
        con_flatpak_spawn(&cmd)
    } else {
        cmd
    }
}

/// [`sul_sistema`] dentro un flatpak: `cmd` riscritto come argomenti di `flatpak-spawn --host`.
fn con_flatpak_spawn(cmd: &std::process::Command) -> std::process::Command {
    let mut out = std::process::Command::new("flatpak-spawn");
    out.arg("--host").arg("--watch-bus");
    if let Some(d) = cmd.get_current_dir() {
        let mut a = OsString::from("--directory=");
        a.push(d);
        out.arg(a);
    }
    for (k, v) in cmd.get_envs() {
        let mut a = OsString::from(if v.is_some() { "--env=" } else { "--unset-env=" });
        a.push(k);
        if let Some(v) = v {
            a.push("=");
            a.push(v);
        }
        out.arg(a);
    }
    // Un programma che comincia con «-» sarebbe preso per un'opzione di flatpak-spawn.
    let prog = cmd.get_program();
    if prog.to_string_lossy().starts_with('-') {
        out.arg(std::path::Path::new(".").join(prog));
    } else {
        out.arg(prog);
    }
    out.args(cmd.get_args());
    out
}

/// Cerca un comando nel `PATH` del sistema, da dentro un flatpak (`command -v` di `sh` lanciato
/// con [`sul_sistema`]): il percorso sul sistema, che dalla sandbox può non vedersi. `None` se
/// non c'è o se `flatpak-spawn` non risponde.
pub fn cerca_sul_sistema(comando: &str) -> Option<std::path::PathBuf> {
    let mut c = std::process::Command::new("sh");
    // Il nome come argomento, non dentro lo script: niente da interpretare.
    c.args(["-c", "command -v -- \"$1\"", "sh", comando]);
    let out = sul_sistema(c).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
    let riga = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or_default().trim().to_owned();
    // `command -v` dà anche alias e funzioni: solo un percorso.
    (out.status.success() && riga.starts_with('/')).then(|| riga.into())
}

/// Le correzioni per un ambiente dato, con la cartella dell'AppImage `appdir`.
fn correzioni(vars: impl Iterator<Item = (OsString, OsString)>, appdir: &OsStr) -> Vec<(OsString, Option<OsString>)> {
    let dir = appdir.to_string_lossy().trim_end_matches('/').to_owned();
    let dentro = |p: &str| {
        let p = p.trim();
        p == dir || p.starts_with(&format!("{dir}/"))
    };
    let mut out = Vec::new();
    for (k, v) in vars {
        let name = k.to_string_lossy();
        if SOLO_APPIMAGE.contains(&name.as_ref()) {
            out.push((k, None));
            continue;
        }
        let Some(val) = v.to_str() else { continue };
        if !val.contains(&dir) {
            continue;
        }
        if !val.split(':').any(dentro) {
            continue;
        }
        let resto: Vec<&str> = val.split(':').filter(|p| !p.is_empty() && !dentro(p)).collect();
        out.push((k, if resto.is_empty() { None } else { Some(resto.join(":").into()) }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn via_i_percorsi_dell_appimage() {
        let vars = [
            ("LD_LIBRARY_PATH", "/tmp/.mount_Scri/usr/lib/:/tmp/.mount_Scri/usr/lib64/:"),
            ("XDG_DATA_DIRS", "/tmp/.mount_Scri/usr/share:/usr/share:/usr/local/share"),
            ("GIO_MODULE_DIR", "/tmp/.mount_Scri//usr/lib/gio/modules"),
            ("PATH", "/usr/bin:/bin"),
            ("HOME", "/home/anna"),
            ("APPIMAGE", "/home/anna/Scrivistorie.AppImage"),
            ("GTK_THEME", "Adwaita:dark"),
            ("ALTRO", "/tmp/.mount_Scrivistorie/x"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let mut fix = correzioni(vars.into_iter(), OsStr::new("/tmp/.mount_Scri"));
        fix.sort();
        let fix: Vec<(String, Option<String>)> =
            fix.into_iter().map(|(k, v)| (k.into_string().unwrap(), v.map(|v| v.into_string().unwrap()))).collect();
        assert_eq!(
            fix,
            [
                // `ALTRO` no: un'altra cartella che comincia allo stesso modo.
                ("APPIMAGE".into(), None),
                ("GIO_MODULE_DIR".into(), None),
                ("GTK_THEME".into(), None),
                ("LD_LIBRARY_PATH".into(), None),
                ("XDG_DATA_DIRS".into(), Some("/usr/share:/usr/local/share".into())),
            ]
        );
    }

    #[test]
    fn flatpak_spawn_con_cartella_e_variabili() {
        let mut c = std::process::Command::new("/home/anna/.local/bin/agente");
        c.args(["--acp", "a b"]).current_dir("/home/anna/storie").env("X", "1").env_remove("Y");
        let f = con_flatpak_spawn(&c);
        assert_eq!(f.get_program(), "flatpak-spawn");
        let args: Vec<_> = f.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(
            args,
            [
                "--host",
                "--watch-bus",
                "--directory=/home/anna/storie",
                "--env=X=1",
                "--unset-env=Y",
                "/home/anna/.local/bin/agente",
                "--acp",
                "a b"
            ]
        );
        // Un programma che sembra un'opzione non diventa un'opzione.
        let f = con_flatpak_spawn(&std::process::Command::new("--help"));
        assert_eq!(f.get_args().last().unwrap(), "./--help");
    }

    #[test]
    fn fuori_da_un_appimage_niente() {
        if std::env::var_os("APPDIR").is_none() {
            assert!(ambiente_host().is_empty());
        }
    }
}
