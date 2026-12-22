//! Ricondividere dei documenti ricevuti («può condividere», 29 novembre 2026).
//!
//! Chi riceve dei documenti non ha la chiave dello spazio, quindi non può dare a un'altra
//! persona le chiavi degli oggetti: può solo **chiedere** al proprietario di farlo. Con il
//! permesso `condivide` nel suo file di condivisione scrive sul server
//! `richieste/<persona>.json`, una busta con la chiave della sua condivisione (il server non la
//! apre, e accetta il file solo da lei e solo con il permesso). Dentro: chi aggiungere, a
//! quale documento, con che ruolo.
//!
//! L'app del proprietario, al suo giro, legge le richieste firmate da chi le ha scritte (una
//! richiesta senza la firma di quella persona non vale: il server non può fingersi lei), le
//! controlla (un ruolo al più come il suo su quel documento, l'esportazione solo se ce l'ha lei,
//! l'impronta della chiave della persona nuova uguale a quella che vede chi chiede), le applica
//! come una condivisione sua ed elimina il file. Come è andata lo scrive nel file di
//! condivisione di chi ha chiesto (`esiti`, in una busta con la stessa chiave).
//!
//! Finché l'app del proprietario non fa un giro (è spenta, o senza rete) la richiesta aspetta:
//! le chiavi le ha solo lei.

use super::*;

/// Maps a `richieste/<person>.json` key back to the person.
///
/// Strips the `richieste/` prefix and the `.json` suffix and parses the middle as a [`Uuid`];
/// every step must succeed, so malformed keys yield `None`. The inverse of [`request_file_key`].
pub fn request_user(key: &str) -> Option<Uuid> {
    key.strip_prefix("richieste/")?.strip_suffix(".json")?.parse().ok()
}

/// The sync key of a person's pending-requests file on the server.
///
/// The inverse of [`request_user`]: `richieste/{user}.json`, under the space the sync stores.
pub fn request_file_key(user: Uuid) -> String {
    format!("richieste/{user}.json")
}

/// How many outcomes are kept in a share file.
const ESITI: usize = 30;
/// The maximum number of pending requests.
const MAX: usize = 50;

/// Authenticated-encryption binding for a requests file.
///
/// Domain-separates the encrypted requests of `user` in `space` from any other encrypted
/// content on the server: the space and the `richieste/{user}` label enter the AAD.
fn request_aad(space: Uuid, user: Uuid) -> Vec<u8> {
    aad(space, None, &format!("richieste/{user}"))
}

/// Authenticated-encryption binding for the outcomes stored in a share file.
///
/// Like [`request_aad`], but with the `condivisione/esiti/{user}` label: the outcomes of
/// `user` cannot be swapped with content encrypted for other parts of the space.
fn results_aad(space: Uuid, user: Uuid) -> Vec<u8> {
    aad(space, None, &format!("condivisione/esiti/{user}"))
}

/// A request: give `radice` (with everything it contains) to `utente` with the `ruolo`.
///
/// The recipient writes it, sealed, into their `richieste/` file on the server; the owner
/// applies it on their next round. A new request for the same person and root replaces the old.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Richiesta {
    /// The id of the request; the outcomes reference it back.
    pub id: Uuid,
    /// The root object to share, with everything it contains.
    pub radice: Uuid,
    /// The person to share with.
    pub utente: Uuid,
    /// The username of the person, as the requester sees it.
    pub nome: String,
    /// The requested role key (`editor`, `commentatore`, otherwise a reader).
    pub ruolo: String,
    /// Whether the person may export the documents.
    #[serde(default)]
    pub esporta: bool,
    /// Whether the person may re-share with others.
    #[serde(default)]
    pub condivide: bool,
    /// The fingerprint of the person's public key as the requester sees it; the owner applies
    /// the request only when it matches the key they see themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impronta: Option<String>,
    /// When the request was written (Unix seconds).
    pub quando: u64,
}

/// How a request went: `esito` is `ok`, or the short reason why it was not done.
///
/// The owner stores one outcome per request in the requester's share file (the `esiti`
/// envelope), so the requester can see what happened to each of their requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Esito {
    /// The id of the request this outcome answers.
    pub id: Uuid,
    /// The root object the request was about.
    pub radice: Uuid,
    /// The person the request was for.
    pub utente: Uuid,
    /// The person's username, as the requester wrote it.
    pub nome: String,
    /// The role that was asked (and possibly granted).
    pub ruolo: String,
    /// `ok`, or the reason the request was not done (e.g. `ruolo`, `sconosciuto`,
    /// `chiave_diversa`).
    pub esito: String,
    /// When the outcome was written (Unix seconds).
    pub quando: u64,
}

/// The file the server stores for one person: a format version and the sealed requests.
#[derive(Serialize, Deserialize)]
struct RequestFile {
    /// File format version (1).
    formato: u32,
    /// The sealed [`Richieste`] envelope, with the requester's key.
    busta: Envelope,
}

/// The pending requests of one person, as stored inside the sealed envelope.
#[derive(Default, Serialize, Deserialize)]
struct Richieste {
    /// The pending requests, in writing order.
    #[serde(default)]
    richieste: Vec<Richiesta>,
}

/// Seals the pending requests into the file the server stores for `user`.
///
/// Wraps the list in a [`Richieste`] envelope sealed with `sk` and the requests AAD, then
/// serializes the `formato: 1` [`RequestFile`] the server keeps. Errors map to an internal
/// [`ApiError`]; the server never opens this envelope (it does not have the key).
fn seal_requests(space: Uuid, user: Uuid, sk: &ShareKey, list: &[Richiesta]) -> Result<Vec<u8>, ApiError> {
    let busta = Envelope::seal_json(sk.key(), &request_aad(space, user), &Richieste { richieste: list.to_vec() });
    serde_json::to_vec(&RequestFile { formato: 1, busta }).map_err(internal)
}

/// Opens a requests file written by `user`, returning the pending requests.
///
/// Parses a [`RequestFile`] and opens its envelope with `sk` and the requests AAD; `None` when
/// the bytes are not a valid file or the envelope does not open (e.g. it was not written by
/// `user`, who holds the key).
fn open_requests(space: Uuid, user: Uuid, sk: &ShareKey, bytes: &[u8]) -> Option<Vec<Richiesta>> {
    let f: RequestFile = serde_json::from_slice(bytes).ok()?;
    f.busta.open_json::<Richieste>(sk.key(), &request_aad(space, user)).ok().map(|r| r.richieste)
}

/// The outcomes stored in a person's share file.
///
/// Reads `f.esiti` (the sealed outcomes of `f.utente`) and opens it with `sk`; an envelope
/// that is missing or does not open yields the empty list rather than an error.
pub(crate) fn results_of(space: Uuid, sk: &ShareKey, f: &ShareFile) -> Vec<Esito> {
    f.esiti.as_ref().and_then(|e| e.open_json::<Vec<Esito>>(sk.key(), &results_aad(space, f.utente)).ok()).unwrap_or_default()
}

/// Stores the outcomes in a share file, keeping at most [`ESITI`] of them.
///
/// Replaces `f.esiti` with the last `ESITI` entries of `list`, sealed for `f.utente`. The
/// oldest outcomes drop off; each request keeps its own `id`, so a done request is never
/// recorded twice.
fn set_results(space: Uuid, sk: &ShareKey, f: &mut ShareFile, list: &[Esito]) {
    let start = list.len().saturating_sub(ESITI);
    f.esiti = Some(Envelope::seal_json(sk.key(), &results_aad(space, f.utente), &list[start..].to_vec()));
}

/// The requests still on the server for whoever wrote them, with the file revision (0: it
/// never existed).
///
/// Lists the `richieste/{me}.json` key via `list_changes`: if it does not exist or is marked
/// deleted, returns an empty list. Otherwise it downloads the file and [`open_requests`] its
/// bytes. `remote` is the server, `sk` the key of the requester's share file.
async fn pending_on_server(remote: &Remote, space: Uuid, me: Uuid, sk: &ShareKey) -> Result<(Vec<Richiesta>, u64), ApiError> {
    let key = request_file_key(me);
    let (listed, _) = list_changes(remote, space, 0).await?;
    let Some(v) = listed.get(&key) else { return Ok((Vec::new(), 0)) };
    let rev = v["rev"].as_u64().unwrap_or(0);
    if v["eliminato"] == json!(true) {
        return Ok((Vec::new(), rev));
    }
    let got = sincro::download(remote, space, &[key.as_str()]).await?;
    let list = got.get(&key).and_then(|g| open_requests(space, me, sk, &g.bytes)).unwrap_or_default();
    Ok((list, rev))
}

/// The received share file (as stored here) and the share key.
///
/// Reads the share file of `state.utente` from the local copy and opens the keyring. Errors:
/// `CONFLICT` (`not_synced`) when the space has not been received here yet, `LOCKED`
/// (`keyring_locked`) when the keyring is closed.
fn received(st: &AppState, space: Uuid, state: &SpaceState) -> Result<(ShareFile, ShareKey), ApiError> {
    let core = st.core();
    let f: ShareFile = std::fs::read(base_path(&core, space, &share_file_key(state.utente)))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "not_synced", cs_i18n::tr!("web-richiesta-non-ancora-ricevuto")))?;
    let sk = recipient_key(st, space, state, None)
        .ok_or_else(|| ApiError::new(StatusCode::LOCKED, "keyring_locked", cs_i18n::tr!("web-apri-portachiavi-serve-sua-password")))?;
    Ok((f, sk))
}

/// For someone who received the documents: what they can do with this object and their requests.
///
/// Builds the `ricevuto` JSON view for `obj`: the role from the share file, the pending
/// requests and the outcomes that concern this object (queries the server only when the
/// recipient may share). Errors propagate from [`received`] (not synced, keyring locked).
pub(crate) async fn recipient_view(st: &AppState, space: Uuid, obj: Uuid, state: &SpaceState) -> Result<Value, ApiError> {
    let core = st.core();
    let (f, sk) = received(st, space, state)?;
    let ruolo = covering(&core, space, &f, obj).map(|(_, r)| r);
    let mut richieste = Vec::new();
    if f.permessi.condivide {
        if let Ok((_, remote)) = remote_of(st).await {
            if let Ok((list, _)) = pending_on_server(&remote, space, state.utente, &sk).await {
                richieste = list.into_iter().filter(|r| r.radice == obj).collect();
            }
        }
    }
    let esiti: Vec<Esito> = results_of(space, &sk, &f).into_iter().filter(|e| e.radice == obj).collect();
    let owner = state.documenti.as_ref().map(|d| d.proprietario);
    Ok(json!({
        "ricevuto": true,
        "sincronizzato": true,
        "persone": [],
        "condivide": f.permessi.condivide,
        "esporta": f.permessi.esporta,
        "ruolo": ruolo,
        "proprietario": owner.and_then(|o| crate::persone::nome(st, o)),
        "richieste": richieste,
        "esiti": esiti,
    }))
}

/// The localized label of a role key (`editor`, `commentatore`, otherwise reader).
///
/// Returns the translated label used in error messages when a request is not allowed.
fn role_label(r: &str) -> String {
    match r {
        "editor" => cs_i18n::tr("web-ruolo-editor"),
        "commentatore" => cs_i18n::tr("web-ruolo-commentatore"),
        _ => cs_i18n::tr("web-ruolo-lettore"),
    }
}

/// A recipient asks the owner to share one of the documents with another person.
///
/// Takes the sync lock and validates permission (`condivide`), the role rank, the export
/// permission and the person — their public key and its trust — then writes (or replaces) the
/// request in the requester's `richieste` file on the server, retrying on concurrent writes.
/// Returns the JSON describing the request and the person. Fails with `FORBIDDEN` without the
/// `condivide` permission and with `CONFLICT` when too many requests are pending or the write
/// does not land; a key that is no longer the remembered one fails with [`cond::key_changed`].
pub(crate) async fn ask(st: &AppState, space: Uuid, obj: Uuid, b: &ShareBody) -> Result<Json<Value>, ApiError> {
    let _guard = st.sincro.running.lock().await;
    let (link, remote) = remote_of(st).await?;
    let core = st.core();
    let state = sincro::linked_state(&core, space, &link).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-spazio-non-sincronizza-prima-sincronizza")))?;
    let owner = state.documenti.as_ref().map(|d| d.proprietario).unwrap_or_default();
    let (f, sk) = received(st, space, &state)?;
    if !f.permessi.condivide {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "not_allowed", cs_i18n::tr!("web-richiesta-senza-permesso")));
    }
    let Some((_, mine)) = covering(&core, space, &f, obj) else {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-documenti-oggetto-sconosciuto")));
    };
    if rank(&b.ruolo) > rank(&mine) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-richiesta-ruolo-alto", ruolo = role_label(&mine))));
    }
    let esporta = b.esporta.unwrap_or(false);
    if esporta && !f.permessi.esporta {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-richiesta-esporta-no")));
    }
    let p = cond::find_person(&remote, &b.nome).await?;
    if p.id == state.utente {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-documenti-non-con-te")));
    }
    if p.id == owner {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-richiesta-proprietario", username = p.username)));
    }
    let key = p.chiave.clone().ok_or_else(|| {
        ApiError::new(StatusCode::CONFLICT, "no_public_key", cs_i18n::tr!("web-non-ha-ancora-collegato-app", v0 = p.username))
    })?;
    let trust = cond::check_key(st, &link.server, p.id, &p.username, &p.nome, &key)?;
    if let Trust::Changed(old) = &trust {
        return Err(cond::key_changed(&p.username, old, &key));
    }
    let r = Richiesta {
        id: Uuid::now_v7(),
        radice: obj,
        utente: p.id,
        nome: p.username.clone(),
        ruolo: b.ruolo.clone(),
        esporta,
        condivide: b.condivide.unwrap_or(false),
        impronta: Some(key.fingerprint()),
        quando: sincro::now(),
    };
    let rkey = request_file_key(state.utente);
    let mut written = false;
    for _ in 0..3 {
        let (mut list, rev) = pending_on_server(&remote, space, state.utente, &sk).await?;
        // Una richiesta nuova per lo stesso documento e la stessa persona sostituisce la vecchia.
        list.retain(|x| !(x.radice == r.radice && x.utente == r.utente));
        if list.len() >= MAX {
            return Err(ApiError::new(StatusCode::CONFLICT, "too_many", cs_i18n::tr!("web-richiesta-troppe")));
        }
        list.push(r.clone());
        let bytes = seal_requests(space, state.utente, &sk, &list)?;
        match send(st, &remote, space, &[(rkey.clone(), rev, Some(bytes))]).await?.remove(&rkey) {
            Some(Ok(_)) => {
                written = true;
                break;
            }
            Some(Err(m)) if m == "conflitto" => continue,
            Some(Err(m)) => return Err(ApiError::new(StatusCode::BAD_GATEWAY, "request_not_written", m)),
            None => return Err(ApiError::new(StatusCode::BAD_GATEWAY, "request_not_written", cs_i18n::tr!("web-documenti-nessuna-risposta"))),
        }
    }
    if !written {
        return Err(ApiError::new(StatusCode::CONFLICT, "request_not_written", cs_i18n::tr!("web-documenti-non-scritto")));
    }
    tracing::info!(%space, %obj, persona = %p.username, ruolo = %b.ruolo, "richiesta di condivisione mandata al proprietario");
    Ok(Json(json!({
        "richiesta": true, "utente": p.id, "username": p.username, "nome": p.nome, "ruolo": b.ruolo,
        "impronta": key.fingerprint(), "prima_volta": trust == Trust::New,
        "proprietario": crate::persone::nome(st, owner),
    })))
}

/// Whoever asked withdraws a request still pending.
///
/// Removes the request `id` from the requester's `richieste` file (deleting the file when it
/// becomes empty), retrying up to three times on concurrent writes. Succeeds silently when the
/// request is no longer there; `CONFLICT` when the write never lands.
pub(crate) async fn withdraw(st: &AppState, space: Uuid, id: Uuid) -> Result<(), ApiError> {
    let _guard = st.sincro.running.lock().await;
    let (link, remote) = remote_of(st).await?;
    let core = st.core();
    let state = sincro::linked_state(&core, space, &link).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-spazio-non-sincronizza-prima-sincronizza")))?;
    let (_, sk) = received(st, space, &state)?;
    let rkey = request_file_key(state.utente);
    for _ in 0..3 {
        let (mut list, rev) = pending_on_server(&remote, space, state.utente, &sk).await?;
        let before = list.len();
        list.retain(|x| x.id != id);
        if list.len() == before {
            return Ok(());
        }
        let data = if list.is_empty() { None } else { Some(seal_requests(space, state.utente, &sk, &list)?) };
        match send(st, &remote, space, &[(rkey.clone(), rev, data)]).await?.remove(&rkey) {
            Some(Ok(_)) => return Ok(()),
            Some(Err(m)) if m == "conflitto" => continue,
            Some(Err(m)) => return Err(ApiError::new(StatusCode::BAD_GATEWAY, "request_not_written", m)),
            None => break,
        }
    }
    Err(ApiError::new(StatusCode::CONFLICT, "request_not_written", cs_i18n::tr!("web-documenti-non-scritto")))
}

// --- dalla parte del proprietario -----------------------------------------------------------

/// Checks a request: the reason it cannot be done, or the person with their key.
///
/// On the owner's side: the role must be known and not higher than the requester's on
/// `r.radice`, exporting can be given only by who has that permission, the person must exist with the same id and username the requester saw (and not be the
/// owner, the requester or a member already), a public key is needed, its fingerprint must match the one recorded in
/// the request, and the key must be trusted. Returns `Ok(Err(reason))` with a short reason key
/// (`ruolo`, `non_condiviso`, `permesso`, `sconosciuto`, `vede_spazio`, `senza_chiave`,
/// `chiave_diversa`, `chiave_cambiata`), or `Ok(Ok(person))` when the request can be granted.
async fn check(st: &AppState, remote: &Remote, server: &str, space: Uuid, state: &SpaceState, from: &ShareFile, r: &Richiesta) -> Result<Result<cond::Person, &'static str>, ApiError> {
    let core = st.core();
    if !RUOLI.contains(&r.ruolo.as_str()) {
        return Ok(Err("ruolo"));
    }
    let Some((_, mine)) = covering(&core, space, from, r.radice) else { return Ok(Err("non_condiviso")) };
    if rank(&r.ruolo) > rank(&mine) {
        return Ok(Err("ruolo"));
    }
    if r.esporta && !from.permessi.esporta {
        return Ok(Err("permesso"));
    }
    let p = match cond::find_person(remote, &r.nome).await {
        Ok(p) => p,
        Err(e) if e.error == "person_not_found" => return Ok(Err("sconosciuto")),
        Err(e) => return Err(e),
    };
    if p.id != r.utente {
        return Ok(Err("sconosciuto"));
    }
    if p.id == state.utente || p.id == from.utente {
        return Ok(Err("sconosciuto"));
    }
    if cond::members(remote, space).await?.iter().any(|(u, ..)| *u == p.id) {
        return Ok(Err("vede_spazio"));
    }
    let Some(key) = p.chiave.clone() else { return Ok(Err("senza_chiave")) };
    // La chiave che vede chi chiede e quella che vede il proprietario: devono essere la stessa.
    if r.impronta.as_deref().is_some_and(|i| i != key.fingerprint()) {
        return Ok(Err("chiave_diversa"));
    }
    if let Trust::Changed(_) = cond::check_key(st, server, p.id, &p.username, &p.nome, &key)? {
        return Ok(Err("chiave_cambiata"));
    }
    Ok(Ok(p))
}

/// On the owner's round: applies the requests that arrived (`state.richieste`: person → revision).
///
/// Downloads every pending file and for each one: checks it is signed by the requester (an
/// unsigned file is discarded), opens it, runs [`check`] on every request, records the outcome
/// in the requester's share file, and deletes the server file with the revision it was read at.
/// Returns the people whose share files must be rewritten (those who got new shares plus the
/// requesters), sorted and deduplicated.
pub(crate) async fn apply_requests(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState, dek: &SpaceKey) -> Result<Vec<Uuid>, ApiError> {
    if state.richieste.is_empty() {
        return Ok(Vec::new());
    }
    let server = state.server.clone();
    let keys: Vec<String> = state.richieste.keys().map(|u| request_file_key(*u)).collect();
    let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    let got = sincro::download(remote, space, &refs).await?;
    sincro::ensure_signers(st, remote, state, got.values()).await;
    let mut force = Vec::new();
    let mut done: Vec<(String, u64)> = Vec::new();
    for (u, rev) in state.richieste.clone() {
        let key = request_file_key(u);
        let Some(g) = got.get(&key) else {
            // Già eliminato.
            state.richieste.remove(&u);
            continue;
        };
        let rev = g.rev.max(rev);
        let Some(from) = state.condivisioni.get(&u).cloned().filter(|f| f.permessi.condivide) else {
            // Non ha (più) il permesso: la richiesta si toglie e basta.
            done.push((key, rev));
            continue;
        };
        // Solo se l'ha firmata lei.
        if !matches!(sincro::check_signature(st, space, state, &key, g), Ok(Some(s)) if s == u) {
            tracing::warn!(%space, persona = %u, "richiesta di condivisione senza la firma di chi la manda: ignorata");
            done.push((key, rev));
            continue;
        }
        let sk = dek.share_key(space, from.condivisione);
        let Some(list) = open_requests(space, u, &sk, &g.bytes) else {
            done.push((key, rev));
            continue;
        };
        let mut results = results_of(space, &sk, &from);
        for r in list {
            if results.iter().any(|e| e.id == r.id) {
                continue;
            }
            let esito = match check(st, remote, &server, space, state, &from, &r).await? {
                Err(why) => why.to_owned(),
                Ok(p) => {
                    let full = grant(&st.core(), dek, space, state, &from, &p, &r)?;
                    force.push(p.id);
                    tracing::info!(%space, da = %u, persona = %p.username, ruolo = %r.ruolo, "condivisione chiesta applicata");
                    if full { "ok".to_owned() } else { "ok_senza_permessi".to_owned() }
                }
            };
            results.push(Esito { id: r.id, radice: r.radice, utente: r.utente, nome: r.nome.clone(), ruolo: r.ruolo.clone(), esito, quando: sincro::now() });
        }
        if let Some(f) = state.condivisioni.get_mut(&u) {
            set_results(space, &sk, f, &results);
        }
        force.push(u);
        done.push((key, rev));
    }
    if !done.is_empty() {
        let items: Vec<(String, u64, Option<Vec<u8>>)> = done.iter().map(|(k, r)| (k.clone(), *r, None)).collect();
        let res = send(st, remote, space, &items).await?;
        for (k, _) in &done {
            // Riscritta nel frattempo: si rilegge al giro dopo (gli esiti dicono ciò che è fatto).
            if matches!(res.get(k), Some(Ok(_))) {
                if let Some(u) = request_user(k) {
                    state.richieste.remove(&u);
                }
            }
        }
    }
    force.sort();
    force.dedup();
    Ok(force)
}

/// Gives the document to the person, like the owner's "Share…": a role and permissions only
/// higher than the ones they already have.
///
/// Raises the role (never downgrades it) and sets the `esporta`/`condivide` permissions on an
/// existing share file, or creates a new one sealed for the person's public key when they had
/// none. The permissions are per person, so they cover everything shared with them in the
/// space: they are raised only when the requester (`from`) has all of it too, otherwise the
/// request would give them on documents the requester may not even know; the owner can still do
/// it. Returns whether everything asked was given (`false`: the document yes, the permissions
/// no). A person without a public key is left untouched. `state` is the owner's live space
/// state, `dek` the space key used to build new share keys.
fn grant(core: &Core, dek: &SpaceKey, space: Uuid, state: &mut SpaceState, from: &ShareFile, p: &cond::Person, r: &Richiesta) -> Result<bool, ApiError> {
    let Some(key) = p.chiave.as_ref() else { return Ok(true) };
    match state.condivisioni.get_mut(&p.id) {
        Some(f) => {
            let more = (r.esporta && !f.permessi.esporta) || (r.condivide && !f.permessi.condivide);
            let known = !more || f.radici.iter().all(|x| covering(core, space, from, *x).is_some());
            if !f.radici.contains(&r.radice) || rank(f.root_role(r.radice)) < rank(&r.ruolo) {
                f.set_root_role(r.radice, &r.ruolo);
            }
            if known {
                f.permessi.esporta |= r.esporta;
                f.permessi.condivide |= r.condivide;
            }
            Ok(known)
        }
        None => {
            let share = Uuid::now_v7();
            let sk = dek.share_key(space, share);
            let chiave = sk.seal_for(key, space, share, p.id).map_err(internal)?;
            state.condivisioni.insert(
                p.id,
                ShareFile {
                    formato: 1,
                    condivisione: share,
                    utente: p.id,
                    ruolo: r.ruolo.clone(),
                    modo: state.modo.clone(),
                    radici: vec![r.radice],
                    ruoli: BTreeMap::from([(r.radice, r.ruolo.clone())]),
                    chiave,
                    nome: None,
                    oggetti: BTreeMap::new(),
                    immagini: BTreeMap::new(),
                    permessi: Permessi { esporta: r.esporta, condivide: r.condivide },
                    esiti: None,
                    versione: 0,
                },
            );
            Ok(true)
        }
    }
}
