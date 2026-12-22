//! `system.db`: lo schema e le sue versioni.
//!
//! È l'unico posto con dati che non si ricostruiscono dai file (account, sessioni, chiavi,
//! inviti, registro): va salvato insieme alla cartella dei dati. Ogni versione dello schema è
//! un passo in [`STEPS`]; `PRAGMA user_version` dice a che punto è il file.

use std::path::Path;

use rusqlite::Connection;

use crate::{Result, UsersError};

/// The schema steps, in order. They are never changed: new ones are appended.
const STEPS: &[&str] = &[
    // 1 — fase 10.1: account con mail, sessioni, chiavi API, inviti e link, registro.
    "CREATE TABLE users (
        id              BLOB PRIMARY KEY,
        username        TEXT NOT NULL UNIQUE,
        email           TEXT,
        email_confirmed INTEGER NOT NULL DEFAULT 0,
        name            TEXT NOT NULL,
        password        TEXT NOT NULL,             -- PHC Argon2id
        admin           INTEGER NOT NULL DEFAULT 0,
        disabled        INTEGER NOT NULL DEFAULT 0,
        created         INTEGER NOT NULL,          -- secondi Unix
        last_login      INTEGER
    );
    CREATE UNIQUE INDEX users_email ON users (email) WHERE email IS NOT NULL;
    CREATE TABLE sessions (
        hash    TEXT PRIMARY KEY,                  -- BLAKE3 del token
        user    BLOB NOT NULL REFERENCES users (id) ON DELETE CASCADE,
        created INTEGER NOT NULL,
        expires INTEGER NOT NULL
    );
    CREATE INDEX sessions_user ON sessions (user);
    CREATE TABLE api_keys (
        id        BLOB PRIMARY KEY,
        user      BLOB NOT NULL REFERENCES users (id) ON DELETE CASCADE,
        name      TEXT NOT NULL,
        hash      TEXT NOT NULL UNIQUE,
        created   INTEGER NOT NULL,
        last_used INTEGER
    );
    CREATE INDEX api_keys_user ON api_keys (user);
    -- Link con un segreto: inviti, password nuova (e, dalla 10.2, conferma della mail).
    CREATE TABLE tokens (
        hash    TEXT PRIMARY KEY,
        kind    TEXT NOT NULL,                     -- invito | password
        user    BLOB REFERENCES users (id) ON DELETE CASCADE,
        admin   INTEGER NOT NULL DEFAULT 0,
        by      BLOB,
        created INTEGER NOT NULL,
        expires INTEGER NOT NULL
    );
    -- Chi ha fatto cosa sugli account: resta anche quando l'account non c'è più.
    CREATE TABLE audit (
        id      INTEGER PRIMARY KEY,
        at      INTEGER NOT NULL,
        user    BLOB,
        by      BLOB,
        action  TEXT NOT NULL,
        details TEXT
    );",
    // 2 — fase 10.2: stato dell'account (iscrizione), dati dei link, impostazioni, consensi,
    // coda delle mail.
    "ALTER TABLE users ADD COLUMN status TEXT NOT NULL DEFAULT 'attivo';   -- attivo | in_attesa | da_approvare
    ALTER TABLE tokens ADD COLUMN data TEXT;
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    CREATE TABLE consents (
        user    BLOB NOT NULL REFERENCES users (id) ON DELETE CASCADE,
        kind    TEXT NOT NULL,                     -- termini | privacy | clausole | mail_servizio | mail_commerciali
        version TEXT,                              -- l'indirizzo o il testo accettato; «sì»/«no» per i revocabili
        at      INTEGER NOT NULL,
        address TEXT
    );
    CREATE TABLE outbox (
        id        INTEGER PRIMARY KEY,
        recipient TEXT NOT NULL,
        subject   TEXT NOT NULL,
        body      TEXT NOT NULL,
        created   INTEGER NOT NULL,
        attempts  INTEGER NOT NULL DEFAULT 0,
        next_at   INTEGER NOT NULL,
        sent_at   INTEGER,
        error     TEXT
    );
    CREATE INDEX outbox_due ON outbox (next_at) WHERE sent_at IS NULL;",
    // 3 — fase 10.3: eliminazione con 30 giorni per ripensarci; da dove si è aperta una
    // sessione e quando si è usata l'ultima volta.
    "ALTER TABLE users ADD COLUMN delete_at INTEGER;             -- con status = 'in_eliminazione'
    ALTER TABLE sessions ADD COLUMN agent TEXT;
    ALTER TABLE sessions ADD COLUMN address TEXT;
    ALTER TABLE sessions ADD COLUMN last_seen INTEGER;",
    // 4 — fase 10.7: collegare l'app al server (docs/fase10-piano.md §7). Le chiavi API dei
    // dispositivi collegati si distinguono da quelle fatte a mano; il collegamento in corso
    // vive in `device_links` finché l'app non ritira la chiave (o scade).
    "ALTER TABLE api_keys ADD COLUMN device INTEGER NOT NULL DEFAULT 0;
    CREATE TABLE device_links (
        code    TEXT PRIMARY KEY,                  -- ABCD-1234, da scrivere o confermare
        secret  TEXT NOT NULL UNIQUE,              -- BLAKE3 del segreto che ha solo l'app
        device  TEXT NOT NULL,
        created INTEGER NOT NULL,
        expires INTEGER NOT NULL,
        user    BLOB REFERENCES users (id) ON DELETE CASCADE,
        status  TEXT NOT NULL DEFAULT 'attesa'     -- attesa | confermato | rifiutato
    );",
    // 5 — un collegamento si conferma solo dalla sessione aperta apposta per lui (con la
    // password, dopo che l'app ha chiesto il codice): chi era già dentro nel browser non
    // collega a sé, senza volerlo, l'app di un'altra persona sullo stesso computer.
    "ALTER TABLE device_links ADD COLUMN session TEXT;            -- BLAKE3 di quella sessione",
];

/// Opens `system.db` at the given path, restricting its permissions, enabling
/// WAL (with `synchronous = FULL`) and foreign keys, and applying any pending migrations.
///
/// Sets a busy timeout before enabling WAL (the CLI and the server can share the file), then
/// runs [`migrate`]. Failures wrap in [`UsersError::Db`] with the path in the message.
pub(crate) fn open(path: &Path) -> Result<Connection> {
    let sql = |e: rusqlite::Error| UsersError::Db(format!("{}: {e}", path.display()));
    let mut conn = Connection::open(path).map_err(sql)?;
    // Prima del WAL: i file `-wal` e `-shm` prendono i permessi del database.
    restrict(path);
    conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(sql)?;
    // `synchronous = FULL` (revisione EN 1.10): con WAL e NORMAL le ultime scritture (un cambio
    // di password, una sessione chiusa) si possono perdere se manca la corrente; le scritture
    // qui sono poche, e FULL non costa quasi niente.
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")
        .map_err(sql)?;
    migrate(&mut conn).map_err(sql)?;
    Ok(conn)
}

/// Restricts the database file and its `-wal`/`-shm` companions to the owner
/// (0600), on every open and not only when the file is created: it holds
/// password and token hashes and email addresses.
///
/// Runs before the WAL is enabled, so the companion files inherit the 0600 permissions.
/// Unix-only (a no-op elsewhere); permission errors are ignored.
pub(crate) fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut all = vec![path.to_path_buf()];
        for ext in ["-wal", "-shm"] {
            let mut p = path.as_os_str().to_owned();
            p.push(ext);
            all.push(p.into());
        }
        for p in all.iter().filter(|p| p.exists()) {
            let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Applies each pending schema step (from `PRAGMA user_version` up to the last
/// one in [`STEPS`]) inside its own transaction, bumping the version after
/// each step; a file from a newer version than [`STEPS`] is refused.
///
/// Each step is its own transaction, so a partially-applied step rolls back as a whole and the
/// version always reflects the steps actually applied.
fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version as usize > STEPS.len() {
        return Err(rusqlite::Error::InvalidParameterName(cs_i18n::tr!("users-system-db-versione-piu-nuova", version = version, v1 = STEPS.len())));
    }
    for (i, step) in STEPS.iter().enumerate().skip(version as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(step)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// A fresh database is created at the latest schema version, is restricted
    /// to the owner, reopens without reapplying steps, and a file whose version
    /// is newer than the known steps is refused by `open`.
    #[test]
    fn schema_nuovo_e_versione() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("system.db");
        let c = super::open(&p).unwrap();
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v as usize, super::STEPS.len());
        drop(c);
        // Riaperto: nessun passo rifatto.
        super::open(&p).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // Un file di una versione futura non si apre.
        let c = rusqlite::Connection::open(&p).unwrap();
        c.pragma_update(None, "user_version", 99).unwrap();
        drop(c);
        assert!(super::open(&p).is_err());
    }

    /// Revisione EN 1.10: `system.db` (password, sessioni, chiavi) scrive con
    /// `synchronous = FULL`: anche con WAL, una modifica confermata non si perde se manca la
    /// corrente subito dopo. Le scritture sono poche, il costo trascurabile.
    #[test]
    fn system_db_synchronous_full() {
        let t = tempfile::tempdir().unwrap();
        let c = super::open(&t.path().join("system.db")).unwrap();
        let modo: i64 = c.query_row("PRAGMA synchronous", [], |r| r.get(0)).unwrap();
        assert_eq!(modo, 2, "2 = FULL");
    }
}
