//! Configuration files and working folders.
//!
//! Started without `--data`, the server reads the configuration from
//! [`default_config_path`] (or from `--config`):
//!
//! ```toml
//! bind = "127.0.0.1:4321"      # fixed address, so the link stays the same
//! open_browser = true          # at startup opens the browser on the app
//! current = "/home/franz/Scrivistorie"
//!
//! [[folders]]                  # the folders already used, to switch between them
//! path = "/home/franz/Scrivistorie"
//!
//! [ai]                         # AI providers, agents and limits (docs/ai.md)
//! [[ai.fornitori]]
//! id = "ollama"
//! nome = "Ollama (locale)"
//! indirizzo = "http://localhost:11434/v1"
//! ```
//!
//! Entries this version does not know (also `[ai]`, when compiled without the `ai`
//! feature) are preserved: a save does not erase them.
//!
//! If the file is missing or indicates no folder, the first page asks which one to use.
//! The access token sits next to the file (`token`), so it does not change when the
//! folder is changed.

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Default address: this computer only, fixed port.
pub const DEFAULT_BIND: &str = "127.0.0.1:4321";

/// Name of the configuration file.
pub const CONFIG_FILE: &str = "config.toml";

/// The default bind address, parsed from `DEFAULT_BIND`.
///
/// Used as the serde default for [`Config::bind`]; the constant is valid by
/// construction, so the parse cannot fail.
fn default_bind() -> SocketAddr {
    DEFAULT_BIND.parse().expect("indirizzo predefinito valido")
}

/// `true`, default value for `open_browser`.
///
/// The serde default function for [`Config::open_browser`].
fn yes() -> bool {
    true
}

/// The content of the configuration file.
///
/// Every field has a default so hand-written partial files load; unknown entries are
/// kept verbatim in `other` (see the module docs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// The local address and port the server binds to.
    #[serde(default = "default_bind")]
    pub bind: SocketAddr,
    /// Whether to open the browser at startup.
    #[serde(default = "yes")]
    pub open_browser: bool,
    /// The folder opened at startup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<PathBuf>,
    /// The folders already used.
    #[serde(default)]
    pub folders: Vec<FolderEntry>,
    /// The AI: providers, agents, limits.
    #[cfg(feature = "ai")]
    #[serde(default, skip_serializing_if = "cs_ai::AiConfig::is_empty")]
    pub ai: cs_ai::AiConfig,
    /// I pacchetti di lingua (`[lingue]`).
    #[serde(default, skip_serializing_if = "LingueConfig::is_default")]
    pub lingue: LingueConfig,
    /// The unknown entries, kept as they are.
    #[serde(flatten)]
    pub other: toml::Table,
}

/// Default value: the fixed bind address, browser opening enabled, no folders.
impl Default for Config {
    /// Returns the configuration with only the defaults.
    ///
    /// Equivalent to an empty file: `127.0.0.1:4321`, `open_browser = true`, no
    /// folders, current folder or AI settings.
    fn default() -> Self {
        Config {
            bind: default_bind(),
            open_browser: true,
            current: None,
            folders: Vec::new(),
            #[cfg(feature = "ai")]
            ai: Default::default(),
            lingue: Default::default(),
            other: Default::default(),
        }
    }
}

/// La sezione `[lingue]` della configurazione (dell'app e del server). Come il resto della
/// configurazione dell'app, le voci sconosciute si tengono così come sono (`other`); il server
/// le rifiuta con la sua sezione (`cs-server`, `config::LingueServer`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LingueConfig {
    /// L'indirizzo del catalogo firmato delle lingue; vuoto o assente: quello incorporato
    /// (oggi nessuno, dunque «non configurato»).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalogo: Option<String>,
    /// Le voci sconosciute, tenute così come sono.
    #[serde(flatten)]
    pub other: toml::Table,
}

impl LingueConfig {
    /// Niente da scrivere: nessun catalogo scelto e nessuna voce sconosciuta.
    fn is_default(&self) -> bool {
        self.catalogo.is_none() && self.other.is_empty()
    }
}

/// A folder in the `folders` list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderEntry {
    /// The folder's path.
    pub path: PathBuf,
}

impl Config {
    /// Reads the file; if it is missing, the default configuration.
    ///
    /// A TOML parse error becomes `io::ErrorKind::InvalidData` with the file name; any
    /// other I/O error is passed through as-is.
    pub fn load(path: &Path) -> io::Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display()))
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e),
        }
    }

    /// Writes the file (first a temporary file, then it is renamed: never a half-written
    /// file).
    ///
    /// Prepends a comment, serializes with [`toml::to_string_pretty`] and writes
    /// atomically with secret-file permissions via [`cs_crypto::write_secret`]
    /// (the file can contain folders and AI settings).
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = format!(
            "# Configurazione di Scrivistorie: si può modificare a mano, a server spento.\n{}",
            toml::to_string_pretty(self).map_err(io::Error::other)?
        );
        // Come i file con segreti: temporaneo nuovo con i permessi 0600 e rinomina (dentro ci sono
        // cartelle e impostazioni dell'AI; verifica delle correzioni del 30 novembre 2026, 4.1).
        cs_crypto::write_secret(path, text.as_bytes())
    }

    /// Makes `path` the current folder and puts it first in the list.
    ///
    /// Deduplicates: an existing entry with the same path is moved to the front.
    pub fn use_folder(&mut self, path: &Path) {
        self.folders.retain(|f| f.path != path);
        self.folders.insert(0, FolderEntry { path: path.to_path_buf() });
        self.current = Some(path.to_path_buf());
    }

    /// Removes a folder from the list (the folder on disk stays as it is).
    ///
    /// Does not touch the `current` pointer.
    pub fn forget(&mut self, path: &Path) {
        self.folders.retain(|f| f.path != path);
    }
}

/// The Scrivistorie configuration folder, following the system conventions:
/// `$XDG_CONFIG_HOME/scrivistorie` or `~/.config/scrivistorie` on Linux,
/// `~/Library/Application Support/Scrivistorie` on macOS, `%APPDATA%\Scrivistorie` on Windows.
///
/// Falls back to `~/.config/scrivistorie` (or `./.config/scrivistorie` without a home)
/// when the environment gives nothing.
///
/// In a flatpak `$XDG_CONFIG_HOME` is the app's own folder (`~/.var/app/…/config`): there the
/// folder stays `~/.config/scrivistorie`, the same as the app installed otherwise (the flatpak
/// can write it: `--filesystem=xdg-config/scrivistorie:create`).
pub fn config_dir() -> PathBuf {
    if cs_core::ambiente::in_flatpak() {
        if let Some(h) = home_dir() {
            return h.join(".config").join("scrivistorie");
        }
    }
    config_dir_named("Scrivistorie", "scrivistorie")
}

/// The project was called Contastorie until 14 November 2026: the configuration folder had
/// that name.
///
/// Used by [`migrate_old_config_dir`].
fn old_config_dir() -> PathBuf {
    config_dir_named("Contastorie", "contastorie")
}

/// The platform configuration folder for the given application name.
///
/// Windows uses `%APPDATA%\<name>`, macOS `~/Library/Application Support/<name>`, and
/// other Unixes `$XDG_CONFIG_HOME/<lower>` or `~/.config/<lower>`.
fn config_dir_named(name: &str, lower: &str) -> PathBuf {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "windows") {
        if let Some(d) = env("APPDATA") {
            return d.join(name);
        }
    } else if cfg!(target_os = "macos") {
        if let Some(h) = home_dir() {
            return h.join("Library/Application Support").join(name);
        }
    } else if let Some(d) = env("XDG_CONFIG_HOME") {
        return d.join(lower);
    }
    home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".config").join(lower)
}

/// Moves the configuration from the folder with the old name (Contastorie) to the new one,
/// if the new one does not exist yet: configuration, token, AI settings remain as they
/// were. Returns the moved folder, to announce it at startup.
///
/// `None` when there is nothing to move or the move fails (see [`migrate_dir`]).
pub fn migrate_old_config_dir() -> Option<PathBuf> {
    let (old, new) = (old_config_dir(), config_dir());
    migrate_dir(&old, &new).then_some(old)
}

/// Whether the whole `old` directory could be moved to `new`; `false` if the destination
/// already exists, the source is not a directory, or the rename fails.
///
/// Creates the destination's parent folder on the way; rename failures log a warning.
fn migrate_dir(old: &Path, new: &Path) -> bool {
    if new.exists() || !old.is_dir() {
        return false;
    }
    if let Some(parent) = new.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::rename(old, new) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("non riesco a spostare la configurazione da {} a {}: {e}", old.display(), new.display());
            false
        }
    }
}

/// The default path of the configuration file.
///
/// `config_dir()/config.toml`; overridden in the app by `--config`.
pub fn default_config_path() -> PathBuf {
    config_dir().join(CONFIG_FILE)
}

/// The user's home directory from the environment, if set.
///
/// `USERPROFILE` on Windows, `HOME` elsewhere; empty values are ignored.
pub fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(target_os = "windows") { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The folder proposed at the first opening.
///
/// `~/Scrivistorie` (or `./Scrivistorie` without a home).
pub fn suggested_folder() -> PathBuf {
    home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Scrivistorie")
}

/// `~` at the start of the path becomes the home folder.
///
/// Handles `~`, `~/…` and `~\…`; other inputs, or no home folder, come back as plain
/// paths.
pub fn expand_home(path: &str) -> PathBuf {
    let path = path.trim();
    match (path.strip_prefix("~/").or(path.strip_prefix("~\\")), path == "~", home_dir()) {
        (Some(rest), _, Some(home)) => home.join(rest),
        (None, true, Some(home)) => home,
        _ => PathBuf::from(path),
    }
}

/// What is in a folder, before using it for Scrivistorie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderKind {
    /// It does not exist: it can be created.
    Missing,
    /// It exists and is empty.
    Empty,
    /// It is already a Scrivistorie folder (it has `spaces/`).
    Scrivistorie,
    /// It contains other things: Scrivistorie would add its folders in the middle.
    Other,
    /// The path exists but is not a directory.
    NotADirectory,
}

/// What is in a folder, before using it for Scrivistorie.
///
/// The folder kind decides what the first-run page proposes; see [`FolderKind`].
pub fn inspect(path: &Path) -> FolderKind {
    match std::fs::metadata(path) {
        Err(_) => FolderKind::Missing,
        Ok(m) if !m.is_dir() => FolderKind::NotADirectory,
        Ok(_) if path.join("spaces").is_dir() => FolderKind::Scrivistorie,
        Ok(_) => match std::fs::read_dir(path).map(|mut entries| entries.next().is_none()) {
            Ok(true) => FolderKind::Empty,
            _ => FolderKind::Other,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loading a missing file gives the defaults; use, save and forget keep the folders and
    /// the current one in order, and a hand-written partial file loads with defaults.
    #[test]
    fn carica_salva_e_cartelle() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub").join(CONFIG_FILE);
        // Senza file: i predefiniti.
        let mut c = Config::load(&file).unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.bind.to_string(), DEFAULT_BIND);
        c.use_folder(Path::new("/a"));
        c.use_folder(Path::new("/b"));
        c.use_folder(Path::new("/a"));
        assert_eq!(c.current.as_deref(), Some(Path::new("/a")));
        assert_eq!(c.folders.iter().map(|f| f.path.to_str().unwrap()).collect::<Vec<_>>(), ["/a", "/b"]);
        c.save(&file).unwrap();
        assert_eq!(Config::load(&file).unwrap(), c);
        c.forget(Path::new("/b"));
        assert_eq!(c.folders.len(), 1);
        // Un file scritto a mano, con solo alcune voci.
        std::fs::write(&file, "current = \"/x\"\n").unwrap();
        let c = Config::load(&file).unwrap();
        assert_eq!(c.current.as_deref(), Some(Path::new("/x")));
        assert!(c.open_browser);
        std::fs::write(&file, "bind = 12").unwrap();
        assert!(Config::load(&file).is_err());
    }

    /// The `[ai]` section and unknown entries survive a load-save cycle.
    #[test]
    fn sezione_ai_e_voci_sconosciute_conservate() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(CONFIG_FILE);
        std::fs::write(
            &file,
            r#"
current = "/x"
futuro = "sì"

[ai]
predefinito = { motore = "ollama", modello = "llama3" }
nuova_voce = 3

[[ai.fornitori]]
id = "openrouter"
nome = "OpenRouter"
indirizzo = "https://openrouter.ai/api/v1"
chiave = { env = "OPENROUTER_API_KEY" }
intestazioni = { "X-OpenRouter-Title" = "Scrivistorie" }

[ai.limiti]
giri = 4

[sincronizzazione]
remoto = "x"
"#,
        )
        .unwrap();
        let mut c = Config::load(&file).unwrap();
        #[cfg(feature = "ai")]
        {
            let f = c.ai.fornitore("openrouter").unwrap();
            assert_eq!(f.chiave, Some(cs_ai::FonteChiave::Env("OPENROUTER_API_KEY".into())));
            assert_eq!(c.ai.limiti.giri, 4);
            assert_eq!(c.ai.predefinito.as_ref().unwrap().modello.as_deref(), Some("llama3"));
        }
        c.use_folder(Path::new("/y"));
        c.save(&file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        for k in ["futuro", "nuova_voce", "[sincronizzazione]", "OPENROUTER_API_KEY", "giri = 4"] {
            assert!(text.contains(k), "{k} perso:\n{text}");
        }
        assert_eq!(Config::load(&file).unwrap(), c);
    }

    /// Una voce sconosciuta in `[lingue]` non ferma il caricamento (come nel resto del file) e
    /// resta dopo un salvataggio.
    #[test]
    fn sezione_lingue_tiene_le_voci_sconosciute() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(CONFIG_FILE);
        std::fs::write(&file, "[lingue]\ncatalogo = \"https://esempio.org/c.json\"\nrefuso = 1\n").unwrap();
        let c = Config::load(&file).unwrap();
        assert_eq!(c.lingue.catalogo.as_deref(), Some("https://esempio.org/c.json"));
        c.save(&file).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("refuso = 1"));
    }

    /// `inspect` recognizes every folder kind and `expand_home` expands `~`.
    #[test]
    fn tipi_di_cartella() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        assert_eq!(inspect(&p.join("nuova")), FolderKind::Missing);
        std::fs::create_dir(p.join("vuota")).unwrap();
        assert_eq!(inspect(&p.join("vuota")), FolderKind::Empty);
        std::fs::create_dir_all(p.join("cs/spaces")).unwrap();
        assert_eq!(inspect(&p.join("cs")), FolderKind::Scrivistorie);
        std::fs::write(p.join("vuota/nota.txt"), "x").unwrap();
        assert_eq!(inspect(&p.join("vuota")), FolderKind::Other);
        assert_eq!(inspect(&p.join("vuota/nota.txt")), FolderKind::NotADirectory);
        assert!(expand_home("~/Scrittura").ends_with("Scrittura"));
        assert_eq!(expand_home("/assoluto"), PathBuf::from("/assoluto"));
    }

    /// A folder with the old name is migrated once; a second run does nothing and never
    /// touches a new folder that already exists.
    #[test]
    fn migra_la_cartella_con_il_nome_vecchio() {
        let t = tempfile::tempdir().unwrap();
        let (old, new) = (t.path().join("contastorie"), t.path().join("nuova/scrivistorie"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("config.toml"), "bind = \"127.0.0.1:4321\"\n").unwrap();
        assert!(migrate_dir(&old, &new));
        assert!(new.join("config.toml").is_file() && !old.exists());
        // Una seconda volta non fa nulla, e non tocca una cartella nuova che c'è già.
        std::fs::create_dir_all(&old).unwrap();
        assert!(!migrate_dir(&old, &new));
        assert!(old.exists());
    }
}
