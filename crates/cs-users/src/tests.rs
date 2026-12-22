use std::fs;

use super::*;

const PW: &str = "neve sul rifugio";
const PW2: &str = "una baita più in alto";

/// A `NewAccount` with the given fields, for a quick registration in the tests.
///
/// All four fields are passed through as-is; `accept_invite`/`register` apply any normalization
/// and validation on top.
fn new<'a>(username: &'a str, name: &'a str, email: &'a str, password: &'a str) -> NewAccount<'a> {
    NewAccount { username, name, email, password }
}

/// Invite flow, login, email/username normalization, API keys, password change and the audit log.
#[test]
fn invito_accesso_chiavi() {
    let dir = tempfile::tempdir().unwrap();
    let users = Users::open(dir.path()).unwrap();
    assert!(users.is_empty());
    let inv = users.create_invite(None, true).unwrap();
    assert!(users.invite(&inv).unwrap().admin);
    assert!(users.accept_invite(&inv, &new("A", "Anna", "", "corta")).is_err(), "password corta");
    assert!(users.accept_invite(&inv, &new("A", "Anna", "", "password1234")).is_err(), "password comune");
    assert!(users.accept_invite(&inv, &new("an na", "Anna", "", PW)).is_err(), "nome utente");
    assert!(users.accept_invite(&inv, &new("anna", "Anna", "non-una-mail", PW)).is_err(), "mail");
    let (anna, s1) = users.accept_invite(&inv, &new("Anna", "Anna Rossi", " Anna@Esempio.IT ", PW)).unwrap();
    assert!(anna.admin && anna.username == "anna");
    assert_eq!(anna.email.as_deref(), Some("anna@esempio.it"));
    assert!(!anna.email_confirmed);
    assert!(users.invite(&inv).is_none(), "un invito si usa una volta");
    assert_eq!(users.session_user(&s1).unwrap().id, anna.id);
    // Entrare, anche con la mail.
    assert!(matches!(users.login("anna", "sbagliata"), Err(UsersError::BadCredentials)));
    assert!(matches!(users.login("nessuno", PW), Err(UsersError::BadCredentials)));
    let (_, s2) = users.login("ANNA", PW).unwrap();
    let (u, _) = users.login("anna@ESEMPIO.it", PW).unwrap();
    assert_eq!(u.id, anna.id);
    assert!(users.get(anna.id).unwrap().last_login.is_some());
    // Chiavi API.
    let (key, secret) = users.create_api_key(anna.id, "sync").unwrap();
    assert!(secret.starts_with(KEY_PREFIX));
    assert_eq!(users.api_key_user(&secret).unwrap().id, anna.id);
    assert!(users.session_user(&secret).is_none());
    // Tutto sopravvive alla riapertura; nessun segreto è nel database.
    drop(users);
    let users = Users::open(dir.path()).unwrap();
    assert_eq!(users.session_user(&s2).unwrap().id, anna.id);
    assert_eq!(users.api_key_user(&secret).unwrap().api_keys[0].id, key.id);
    let bytes = fs::read(dir.path().join(DB_FILE)).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains(&secret) && !text.contains(&s2) && !text.contains(PW));
    users.revoke_api_key(anna.id, key.id).unwrap();
    assert!(users.api_key_user(&secret).is_none());
    // Cambio password: le altre sessioni si chiudono.
    assert!(users.change_password(anna.id, "sbagliata", PW2, None).is_err());
    assert!(users.change_password(anna.id, PW, "anna rossi sul monte", None).is_err(), "contiene il nome");
    users.change_password(anna.id, PW, PW2, Some(&s2)).unwrap();
    assert!(users.session_user(&s1).is_none());
    assert!(users.session_user(&s2).is_some());
    users.logout(&s2).unwrap();
    assert!(users.session_user(&s2).is_none());
    // Un secondo utente, non amministratore; l'ultimo amministratore resta.
    let inv = users.create_invite(Some(anna.id), false).unwrap();
    let (bruno, _) = users.accept_invite(&inv, &new("bruno", "", "", PW)).unwrap();
    assert!(!bruno.admin && bruno.name == "bruno" && bruno.email.is_none());
    let inv2 = users.create_invite(None, false).unwrap();
    assert!(users.accept_invite(&inv2, &new("Bruno", "", "", PW)).is_err(), "nome già usato");
    assert!(users.accept_invite(&inv2, &new("carla", "", "ANNA@esempio.it", PW)).is_err(), "mail già usata");
    assert!(users.set_admin(anna.id, false, None).is_err());
    assert!(users.set_disabled(anna.id, true, None).is_err());
    // La mail si aggiunge e si cambia; una già usata no.
    assert!(users.set_email(bruno.id, "anna@esempio.it").is_err());
    let b = users.set_email(bruno.id, "bruno@esempio.it").unwrap();
    assert_eq!(users.find_login("Bruno@Esempio.it").unwrap().id, b.id);
    assert!(users.set_email(bruno.id, "").unwrap().email.is_none());
    // Disattivato: non entra più.
    users.set_disabled(bruno.id, true, None).unwrap();
    assert!(users.login("bruno", PW).is_err());
    users.set_disabled(bruno.id, false, None).unwrap();
    // Password dimenticata.
    let reset = users.create_reset(Some(anna.id), bruno.id).unwrap();
    assert_eq!(users.invite(&reset).unwrap().reset, Some(bruno.id));
    let (b, _) = users.accept_invite(&reset, &new("ignorato", "", "", "nuova password lunga")).unwrap();
    assert_eq!(b.id, bruno.id);
    assert!(users.login("bruno", "nuova password lunga").is_ok());
    assert_eq!(users.list().len(), 2);
    assert_eq!(users.pending_invites(), 1);
    // Il registro.
    let log: Vec<String> = users.audit_log(50).into_iter().map(|e| e.action).collect();
    for a in ["account creato", "password cambiata", "disattivato", "riattivato", "password nuova da un link", "mail cambiata"] {
        assert!(log.iter().any(|x| x == a), "{a} non è nel registro: {log:?}");
    }
}

/// Changing the password invalidates previously-sent password links.
#[test]
fn cambiare_password_annulla_i_link_per_sceglierne_una_nuova() {
    let dir = tempfile::tempdir().unwrap();
    let users = Users::open(dir.path()).unwrap();
    let inv = users.create_invite(None, true).unwrap();
    let (anna, _) = users.accept_invite(&inv, &new("anna", "Anna", "", PW)).unwrap();
    // Un link mandato prima, poi la password cambiata a mano: il link non vale più.
    let vecchio = users.create_reset(None, anna.id).unwrap();
    users.change_password(anna.id, PW, PW2, None).unwrap();
    assert!(users.invite(&vecchio).is_none(), "il link di prima del cambio vale ancora");
    assert!(users.accept_invite(&vecchio, &new("", "", "", "una terza password lunga")).is_err());
    assert!(users.login("anna", PW2).is_ok());
    // Due link: usato uno, l'altro non vale più. Un invito per un altro account resta.
    let primo = users.create_reset(None, anna.id).unwrap();
    let secondo = users.create_reset(None, anna.id).unwrap();
    let invito = users.create_invite(Some(anna.id), false).unwrap();
    users.accept_invite(&primo, &new("", "", "", "una terza password lunga")).unwrap();
    assert!(users.invite(&secondo).is_none(), "l'altro link vale ancora");
    assert!(users.invite(&invito).is_some(), "l'invito non c'entra");
}

/// The audit log records which admin changed an account.
#[test]
fn il_registro_dice_quale_amministratore_cambia_un_account() {
    let dir = tempfile::tempdir().unwrap();
    let users = Users::open(dir.path()).unwrap();
    let inv = users.create_invite(None, true).unwrap();
    let (anna, _) = users.accept_invite(&inv, &new("anna", "Anna", "", PW)).unwrap();
    let inv = users.create_invite(Some(anna.id), false).unwrap();
    let (bruno, _) = users.accept_invite(&inv, &new("bruno", "Bruno", "", PW)).unwrap();
    users.set_admin(bruno.id, true, Some(anna.id)).unwrap();
    users.set_disabled(bruno.id, true, Some(anna.id)).unwrap();
    for azione in ["amministratore", "disattivato"] {
        let e = users.audit_log(50).into_iter().find(|e| e.action == azione).unwrap();
        assert_eq!((e.user, e.by), (Some(bruno.id), Some(anna.id)), "{azione}");
    }
}

/// Accounts, sessions, invites and API keys migrate from the phase-8 JSON files to the database.
#[test]
fn dai_file_della_fase_8_al_database() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("users");
    fs::create_dir_all(&old).unwrap();
    let id = Uuid::now_v7();
    let hash = hash_password("vecchia").unwrap();
    let account = serde_json::json!({
        "id": id, "username": "anna", "name": "Anna", "admin": true, "created": 1700000000u64,
        "password": hash,
        "api_keys": [{ "id": Uuid::now_v7(), "name": "sync", "created": 1700000000u64, "hash": digest("csk_vecchia") }]
    });
    fs::write(old.join(format!("{id}.json")), account.to_string()).unwrap();
    let far = now() + 86_400;
    fs::write(
        old.join("sessions.json"),
        serde_json::json!({ digest("sessione"): { "user": id, "created": 1, "expires": far }, digest("scaduta"): { "user": id, "created": 1, "expires": 2 } }).to_string(),
    )
    .unwrap();
    fs::write(old.join("invites.json"), serde_json::json!({ digest("invito"): { "admin": false, "created": 1, "expires": far } }).to_string()).unwrap();

    let users = Users::open(dir.path()).unwrap();
    let anna = users.find("anna").unwrap();
    assert!(anna.admin && anna.email.is_none());
    // La password di prima vale ancora, anche se oggi sarebbe troppo corta.
    assert!(users.login("anna", "vecchia").is_ok());
    assert_eq!(users.session_user("sessione").unwrap().id, id);
    assert!(users.session_user("scaduta").is_none());
    assert_eq!(users.api_key_user("csk_vecchia").unwrap().id, id);
    assert!(users.invite("invito").is_some());
    assert!(!old.exists() && dir.path().join("users.bak").is_dir());
    // Una seconda apertura non rifà niente.
    drop(users);
    let users = Users::open(dir.path()).unwrap();
    assert_eq!(users.list().len(), 1);
    assert!(users.audit_log(10).iter().any(|e| e.action == "migrazione"));
    // La copia si riapre ed è completa.
    let copy = tempfile::tempdir().unwrap();
    users.backup(&copy.path().join(DB_FILE)).unwrap();
    assert!(users.backup(&copy.path().join(DB_FILE)).is_err(), "non sovrascrive");
    assert_eq!(Users::open(copy.path()).unwrap().find("anna").unwrap().id, id);
}

/// Email addresses are normalized; invalid ones are rejected.
#[test]
fn mail() {
    assert_eq!(normalize_email(" Anna.Rossi+libri@Esempio.IT ").unwrap(), "anna.rossi+libri@esempio.it");
    for bad in ["", "anna", "anna@", "@esempio.it", "anna@esempio", "anna@.it", "anna@esempio..it", "an na@esempio.it", "a@b@c.it"] {
        assert!(normalize_email(bad).is_err(), "{bad}");
    }
}

/// Two processes can open the same database (the CLI while the server is running).
#[test]
fn due_processi_sullo_stesso_database() {
    // La riga di comando (utenti invito) apre il file mentre il server è acceso.
    let dir = tempfile::tempdir().unwrap();
    let server = Users::open(dir.path()).unwrap();
    let cli = Users::open(dir.path()).unwrap();
    let inv = cli.create_invite(None, true).unwrap();
    assert!(server.invite(&inv).is_some());
    let (anna, _) = server.accept_invite(&inv, &new("anna", "", "", PW)).unwrap();
    assert_eq!(cli.get(anna.id).unwrap().username, "anna");
}

mod iscrizione {
    use super::*;
    use crate::iscrizione::{Consent, Mode, Registered};

    /// Two sample consents (service mail and terms) for a registration.
    fn consents() -> Vec<Consent> {
        vec![Consent { kind: "mail_servizio".into(), version: None }, Consent { kind: "termini".into(), version: Some("https://esempio.it/termini".into()) }]
    }

    /// Signup modes persist and `Mode::parse` accepts the defined names.
    #[test]
    fn modalita() {
        let dir = tempfile::tempdir().unwrap();
        let users = Users::open(dir.path()).unwrap();
        assert_eq!(users.mode(), Mode::Invito);
        users.set_mode(Mode::Approvazione, None).unwrap();
        drop(users);
        assert_eq!(Users::open(dir.path()).unwrap().mode(), Mode::Approvazione);
        assert_eq!(Mode::parse("libera"), Some(Mode::Libera));
        assert!(Mode::parse("aperta").is_none());
    }

    /// Open registration: email confirmation, re-sending it, and login only after confirming.
    #[test]
    fn libera_conferma_e_accesso() {
        let dir = tempfile::tempdir().unwrap();
        let users = Users::open(dir.path()).unwrap();
        assert!(users.register(&new("carla", "Carla", "", PW), false, &[], None).is_err(), "serve la mail");
        let Registered::New { user, token } = users.register(&new("carla", "Carla", "Carla@Esempio.it", PW), false, &consents(), Some("192.0.2.1")).unwrap() else { panic!() };
        assert_eq!(user.status, Status::InAttesa);
        assert_eq!(users.consents(user.id).len(), 2);
        // Prima della conferma non entra, e lo sa solo chi ha la password giusta.
        assert!(matches!(users.login("carla", "sbagliata"), Err(UsersError::BadCredentials)));
        assert!(matches!(users.login("carla", PW), Err(UsersError::NotActive(Status::InAttesa))));
        // Stessa mail di nuovo: nessun account nuovo, si scrive a lei.
        assert!(matches!(users.register(&new("carla2", "", "carla@esempio.it", PW), false, &[], None).unwrap(), Registered::EmailTaken { .. }));
        // Rimandare la conferma.
        let (_, token2, approval) = users.resend_confirmation("CARLA@esempio.it", true).unwrap();
        assert!(!approval, "vale il modo dell'iscrizione, non quello di adesso");
        assert!(users.resend_confirmation("nessuno@esempio.it", false).is_none());
        let (u, session) = users.confirm_email(&token).unwrap();
        assert_eq!(u.status, Status::Attivo);
        assert!(u.email_confirmed && session.is_some());
        assert!(users.confirm_email(&token).is_err(), "una volta sola");
        // L'altro link è ancora valido ma non cambia più nulla.
        assert_eq!(users.confirm_email(&token2).unwrap().0.status, Status::Attivo);
        assert!(users.login("carla@esempio.it", PW).is_ok());
    }

    /// Registrations pending approval: login is blocked until an admin approves or rejects.
    #[test]
    fn approvazione_e_rifiuto() {
        let dir = tempfile::tempdir().unwrap();
        let users = Users::open(dir.path()).unwrap();
        let inv = users.create_invite(None, true).unwrap();
        let (admin, _) = users.accept_invite(&inv, &new("anna", "", "", PW)).unwrap();
        let Registered::New { user: dario, token } = users.register(&new("dario", "", "dario@esempio.it", PW), true, &[], None).unwrap() else { panic!() };
        assert!(users.approve(dario.id, admin.id).is_err(), "prima la mail");
        let (u, session) = users.confirm_email(&token).unwrap();
        assert_eq!(u.status, Status::DaApprovare);
        assert!(session.is_none());
        assert!(matches!(users.login("dario", PW), Err(UsersError::NotActive(Status::DaApprovare))));
        assert_eq!(users.pending_approval().len(), 1);
        users.approve(dario.id, admin.id).unwrap();
        assert!(users.login("dario", PW).is_ok());
        assert!(users.reject(dario.id, admin.id).is_err(), "un account attivo non si rifiuta");
        // Un'iscrizione rifiutata libera mail e nome.
        let Registered::New { user: elio, .. } = users.register(&new("elio", "", "elio@esempio.it", PW), true, &[], None).unwrap() else { panic!() };
        users.reject(elio.id, admin.id).unwrap();
        assert!(users.get(elio.id).is_none());
        assert!(matches!(users.register(&new("elio", "", "elio@esempio.it", PW), true, &[], None).unwrap(), Registered::New { .. }));
        let log: Vec<String> = users.audit_log(50).into_iter().map(|e| e.action).collect();
        assert!(log.contains(&"approvato".to_string()) && log.contains(&"iscrizione rifiutata".to_string()));
    }

    /// An account waiting for approval stays so when the link is asked again after the first
    /// one expired and was removed: the new link must not make it active on its own.
    #[test]
    fn conferma_rimandata_non_salta_l_approvazione() {
        let dir = tempfile::tempdir().unwrap();
        let users = Users::open(dir.path()).unwrap();
        let Registered::New { user: dario, .. } = users.register(&new("dario", "", "dario@esempio.it", PW), true, &[], None).unwrap() else { panic!() };
        // Finché il primo link c'è, vale il suo modo.
        assert!(users.resend_confirmation("dario@esempio.it", false).unwrap().2);
        // Scaduti e tolti tutti i link.
        users.conn().execute("DELETE FROM tokens WHERE user = ?1", [dario.id]).unwrap();
        let (_, token, approval) = users.resend_confirmation("dario@esempio.it", true).unwrap();
        assert!(approval);
        let (u, session) = users.confirm_email(&token).unwrap();
        assert_eq!(u.status, Status::DaApprovare);
        assert!(session.is_none());
    }

    /// Changing email invalidates the old confirmation link; forgotten-password links work by mail or name.
    #[test]
    fn mail_cambiata_e_password_dimenticata() {
        let dir = tempfile::tempdir().unwrap();
        let users = Users::open(dir.path()).unwrap();
        let inv = users.create_invite(None, true).unwrap();
        let (anna, _) = users.accept_invite(&inv, &new("anna", "", "anna@esempio.it", PW)).unwrap();
        let t1 = users.email_change_token(anna.id).unwrap();
        users.set_email(anna.id, "anna@altro.it").unwrap();
        assert!(users.confirm_email(&t1).is_err(), "il link era per la mail di prima");
        let t2 = users.email_change_token(anna.id).unwrap();
        let (u, _) = users.confirm_email(&t2).unwrap();
        assert!(u.email_confirmed && u.email.as_deref() == Some("anna@altro.it"));
        // Password dimenticata: per mail o nome; nessun indizio se non c'è.
        assert!(users.forgot_password("nessuno@esempio.it").is_none());
        let (_, link) = users.forgot_password("anna@altro.it").unwrap();
        assert_eq!(users.invite(&link).unwrap().reset, Some(anna.id));
        users.accept_invite(&link, &new("", "", "", "un'altra password lunga")).unwrap();
        assert!(users.login("anna", "un'altra password lunga").is_ok());
    }

    /// The mail queue: due mails, retried on failure, body cleared once sent.
    #[test]
    fn coda_delle_mail() {
        let dir = tempfile::tempdir().unwrap();
        let users = Users::open(dir.path()).unwrap();
        let id = users.enqueue_mail("anna@esempio.it", "Ciao", "link segreto").unwrap();
        assert_eq!(users.due_mail(10).len(), 1);
        users.mail_failed(id, "server SMTP non raggiungibile").unwrap();
        assert!(users.due_mail(10).is_empty(), "si riprova più tardi");
        let m = &users.recent_mail(5)[0];
        assert_eq!((m.attempts, m.error.as_deref()), (1, Some("server SMTP non raggiungibile")));
        users.mail_sent(id).unwrap();
        let m = &users.recent_mail(5)[0];
        assert!(m.sent_at.is_some() && m.body.is_empty(), "il testo con i link non resta");
    }
}

/// Account deletion: sessions and keys revoked, a grace period, cancellation, and final purge.
#[test]
fn eliminazione_con_ripensamento() {
    let dir = tempfile::tempdir().unwrap();
    let users = Users::open(dir.path()).unwrap();
    let inv = users.create_invite(None, true).unwrap();
    let (anna, _) = users.accept_invite(&inv, &new("anna", "Anna", "anna@esempio.it", PW)).unwrap();
    let inv = users.create_invite(Some(anna.id), false).unwrap();
    let (bruno, s1) = users.accept_invite(&inv, &new("bruno", "Bruno", "bruno@esempio.it", PW)).unwrap();
    // Sessioni: l'elenco, con quella di chi chiede.
    let (_, s2) = users.login("bruno", PW).unwrap();
    users.describe_session(&s2, Some("Firefox"), Some("192.0.2.9"));
    let list = users.sessions(bruno.id, Some(&s2));
    assert_eq!(list.len(), 2);
    let me = list.iter().find(|s| s.current).unwrap();
    assert_eq!((me.agent.as_deref(), me.address.as_deref()), (Some("Firefox"), Some("192.0.2.9")));
    let other = list.iter().find(|s| !s.current).unwrap().id.clone();
    users.close_session(bruno.id, &other).unwrap();
    assert!(users.session_user(&s1).is_none());
    assert!(users.close_session(anna.id, &me.id).is_err(), "non le sessioni degli altri");
    let (_, key) = users.create_api_key(bruno.id, "sync").unwrap();

    // L'ultimo amministratore non si elimina; serve password e nome utente.
    assert!(users.request_deletion(anna.id, PW, "anna").is_err());
    assert!(users.request_deletion(bruno.id, "sbagliata", "bruno").is_err());
    assert!(users.request_deletion(bruno.id, PW, "brun").is_err());
    let (b, token) = users.request_deletion(bruno.id, PW, " Bruno ").unwrap();
    assert_eq!(b.status, Status::InEliminazione);
    assert!(b.delete_at.unwrap() > now() + 29 * 86_400);
    assert!(users.session_user(&s2).is_none() && users.api_key_user(&key).is_none(), "sessioni e chiavi revocate");
    assert!(users.get(bruno.id).unwrap().api_keys.is_empty());
    assert!(matches!(users.login("bruno", PW), Err(UsersError::NotActive(Status::InEliminazione))));
    assert_eq!(users.deleting(), [bruno.id].into());
    assert!(users.due_deletions().is_empty(), "non ancora");
    // La mail e il nome restano riservati.
    assert!(users.find_by_email("bruno@esempio.it").is_some());
    // Annulla.
    let (b, session) = users.cancel_deletion(&token).unwrap();
    assert_eq!((b.status, b.delete_at), (Status::Attivo, None));
    assert_eq!(users.session_user(&session).unwrap().id, bruno.id);
    assert!(users.cancel_deletion(&token).is_err(), "il link vale una volta");

    // Di nuovo, e il tempo passa.
    users.request_deletion(bruno.id, PW, "bruno").unwrap();
    users.conn().execute("UPDATE users SET delete_at = 1 WHERE id = ?1", [bruno.id]).unwrap();
    assert_eq!(users.due_deletions().iter().map(|u| u.id).collect::<Vec<_>>(), vec![bruno.id]);
    users.purge_user(bruno.id, None).unwrap();
    assert!(users.get(bruno.id).is_none() && users.find_by_email("bruno@esempio.it").is_none());
    let last = &users.audit_log(1)[0];
    assert_eq!((last.action.as_str(), last.details.as_deref()), ("account eliminato", Some("bruno")));
    assert!(users.audit_of(bruno.id).iter().any(|e| e.action == "eliminazione richiesta"));
}

/// Linking a device with a code: normalization, confirmation, polling, and revocation.
#[test]
fn collegare_un_dispositivo() {
    use crate::collega::{normalize_code, LinkPoll};
    let dir = tempfile::tempdir().unwrap();
    let users = Users::open(dir.path()).unwrap();
    let inv = users.create_invite(None, true).unwrap();
    let (anna, _) = users.accept_invite(&inv, &new("anna", "Anna", "", PW)).unwrap();
    let link = users.start_link("Scrivistorie sul portatile di Anna").unwrap();
    assert_eq!(link.code.len(), 9);
    assert!(matches!(users.poll_link(&link.secret).unwrap(), LinkPoll::Pending));
    // La persona lo scrive come capita: minuscole, senza trattino.
    let typed = link.code.replace('-', " ").to_lowercase();
    assert_eq!(normalize_code(&typed), link.code);
    let info = users.link_info(&typed).unwrap().unwrap();
    assert_eq!(info.device, "Scrivistorie sul portatile di Anna");
    users.confirm_link(&typed, anna.id, true).unwrap();
    assert!(users.confirm_link(&link.code, anna.id, true).is_err(), "una volta sola");
    let LinkPoll::Done { key, token, user } = users.poll_link(&link.secret).unwrap() else { panic!() };
    assert_eq!((user.id, key.device), (anna.id, true));
    assert_eq!(users.api_key_user(&token).unwrap().id, anna.id);
    // Ritirata una volta: poi il collegamento non c'è più.
    assert!(matches!(users.poll_link(&link.secret).unwrap(), LinkPoll::Expired));
    assert!(users.get(anna.id).unwrap().api_keys.iter().any(|k| k.device));
    // Segreto sbagliato, o rifiutato.
    assert!(matches!(users.poll_link("cslink_finto").unwrap(), LinkPoll::Expired));
    let no = users.start_link("Altro").unwrap();
    users.confirm_link(&no.code, anna.id, false).unwrap();
    assert!(matches!(users.poll_link(&no.secret).unwrap(), LinkPoll::Denied));
}

/// `system.db` (with its WAL) stays 0600 for the owner only, even if it already existed with
/// wider permissions (verification of the fixes of 30 November 2026, 3.2).
#[cfg(unix)]
#[test]
fn permessi_del_database() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("system.db");
    {
        let users = Users::open(dir.path()).unwrap();
        users.create_invite(None, true).unwrap();
    }
    for p in [db.clone(), dir.path().join("system.db-wal")] {
        if p.exists() {
            fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        }
    }
    let users = Users::open(dir.path()).unwrap();
    users.create_invite(None, true).unwrap();
    for p in [db, dir.path().join("system.db-wal"), dir.path().join("system.db-shm")] {
        if p.exists() {
            assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600, "{}", p.display());
        }
    }
}
