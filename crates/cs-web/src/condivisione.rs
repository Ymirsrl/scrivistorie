//! Sharing a synchronized space with other people (phase 10.8, `docs/condivisione.md`).
//!
//! - **Share**: the person's public key from the server, checked against the one remembered
//!   here (**trust on first use**: if it changed, sharing is refused until the new one is
//!   accepted), then a «utente» slot in the server's `space.json` (the space key
//!   encapsulated for them with X-Wing) and finally the role on the server. In this order: by
//!   the time the person sees the space, the slot is already there.
//! - **Remove access**: first the role on the server (they download nothing more), then a new
//!   space key with the slots of those who remain, and everything is sent again encrypted
//!   with it. The other computers find it in the `space.json` (with their keyring or their
//!   slot) and adopt it.
//!
//! The remembered keys live in `<configuration>/persone.json`, per server. This module also
//! implements the ownership hand-over (`cessione`): the owner offers the space to a member,
//! who accepts (and, if the giver leaves, the space key rotates as when removing a person).

use std::collections::BTreeMap;
use std::path::PathBuf;

use axum::extract::{Path as AxPath, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use base64::Engine as _;
use cs_crypto::PublicKey;
use cs_model::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::collegamento::{remote_of, Link, Remote};
use crate::sincro::{self, Skip, SpaceState};
use crate::{ApiError, AppState};

/// The three roles the server accepts: editor, commenter, reader.
const RUOLI: [&str; 3] = ["editor", "commentatore", "lettore"];

/// Wraps an error message into a 500 `ApiError` with the `"internal"` code, for the
/// unexpected errors (file I/O, JSON).
fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

/// The current time as Unix seconds.
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// --- le chiavi ricordate (verifica al primo uso) -------------------------------------------

/// A person as first seen: the username and display name, the public key and when the key was
/// last seen — the record of the trust-on-first-use book.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Known {
    /// The username on the server.
    pub username: String,
    /// The display name (may be empty on older records).
    #[serde(default)]
    pub nome: String,
    /// The public key as remembered from the server.
    pub chiave: PublicKey,
    /// The Unix time when this key was (last) seen.
    pub visto: u64,
}

/// Server → person → the remembered [`Known`] entry.
type Book = BTreeMap<String, BTreeMap<Uuid, Known>>;

/// The path of the remembered-keys file (`persone.json` in the link directory).
fn book_path(st: &AppState) -> PathBuf {
    st.link.dir().join("persone.json")
}

/// Loads the remembered-keys book: empty when the file is missing, the backup copy when it
/// cannot be read ([`crate::libro::leggi`]).
fn load_book(st: &AppState) -> Book {
    crate::libro::leggi(&book_path(st))
}

/// Saves the remembered-keys book and its backup copy, atomically. The parent directory is
/// created when needed. Fails with `internal` on I/O or serialization errors.
fn save_book(st: &AppState, book: &Book) -> Result<(), ApiError> {
    crate::libro::scrivi(&book_path(st), book).map_err(internal)
}

/// How the server's key for a person compares to the remembered one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trust {
    /// Never seen before: it is remembered now.
    New,
    /// The same as the remembered one.
    Same,
    /// Different from the remembered one (which is this one).
    Changed(PublicKey),
}

/// An `ApiError` for a public key that no longer matches the remembered one: conflict with
/// message `web-chiave-non-piu-quella-prima` and the two fingerprints as details.
pub(crate) fn key_changed(username: &str, old: &PublicKey, new: &PublicKey) -> ApiError {
    let mut e = ApiError::new(
        StatusCode::CONFLICT,
        "key_changed",
        cs_i18n::tr!("web-chiave-non-piu-quella-prima", username = username),
    );
    e.details = vec![old.fingerprint(), new.fingerprint()];
    e
}

/// Checks a person's key against the remembered one on `server`, remembering it the first
/// time (writing the book). Returns [`Trust::Same`] when unchanged, [`Trust::New`] when just
/// remembered, [`Trust::Changed`] with the remembered key when different.
pub(crate) fn check_key(st: &AppState, server: &str, user: Uuid, username: &str, nome: &str, key: &PublicKey) -> Result<Trust, ApiError> {
    let mut book = load_book(st);
    let people = book.entry(server.to_owned()).or_default();
    match people.get(&user) {
        Some(k) if &k.chiave == key => Ok(Trust::Same),
        Some(k) => Ok(Trust::Changed(k.chiave.clone())),
        None => {
            people.insert(user, Known { username: username.into(), nome: nome.into(), chiave: key.clone(), visto: now() });
            save_book(st, &book)?;
            Ok(Trust::New)
        }
    }
}

/// The remembered entry for a user on a server, if any.
pub(crate) fn known(st: &AppState, server: &str, user: Uuid) -> Option<Known> {
    load_book(st).get(server)?.get(&user).cloned()
}

// --- il server -----------------------------------------------------------------------------

/// A person on the server: id, username, display name and public key (when there is one).
pub(crate) struct Person {
    /// The person's id on the server.
    pub id: Uuid,
    /// The username (or mail) on the server.
    pub username: String,
    /// The display name.
    pub nome: String,
    /// The public key, when the person has connected an app that gave one.
    pub chiave: Option<PublicKey>,
}

/// Parses an X-Wing public key from a JSON value: `None` when the `alg` is not `"x-wing"`,
/// the `chiave` field is absent or the bytes do not decode to a valid public key.
fn parse_key(v: &Value) -> Option<PublicKey> {
    if v["alg"] != "x-wing" {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(v["chiave"].as_str()?).ok()?;
    PublicKey::from_bytes(&bytes).ok()
}

/// Looks up a person on the server by username (or mail). The lookup path is `nome`
/// percent-encoded; a `404` becomes a `person_not_found` `ApiError` with the server's
/// message, any other failure the remote's `failed`.
pub(crate) async fn find_person(remote: &Remote, nome: &str) -> Result<Person, ApiError> {
    let enc: String = nome.trim().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._@".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let path = format!("/api/sync/persone/{enc}");
    let (s, v) = remote.json(remote.req(reqwest::Method::GET, &path)).await?;
    if s == StatusCode::NOT_FOUND {
        let msg = v["message"].as_str().unwrap_or(&cs_i18n::tr!("web-persona-non-trovata")).to_owned();
        return Err(ApiError::new(StatusCode::NOT_FOUND, "person_not_found", msg));
    }
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    Ok(Person {
        id: v["utente"].as_str().and_then(|x| x.parse().ok()).ok_or_else(|| internal(cs_i18n::tr!("web-risposta-server-senza-id")))?,
        username: v["username"].as_str().unwrap_or_default().to_owned(),
        nome: v["nome"].as_str().unwrap_or_default().to_owned(),
        chiave: parse_key(&v["chiave"]),
    })
}

/// The server's public key for a user, or `None` when the server has none (a `404`).
pub(crate) async fn public_key_of(remote: &Remote, user: Uuid) -> Result<Option<PublicKey>, ApiError> {
    let (s, v) = remote.json(remote.req(reqwest::Method::GET, &format!("/api/sync/chiavi/{user}"))).await?;
    if s == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    Ok(parse_key(&v))
}

/// The members on the server (including the owner): `(user, role, username)`.
pub(crate) async fn members(remote: &Remote, space: Uuid) -> Result<Vec<(Uuid, String, String)>, ApiError> {
    Ok(members_full(remote, space).await?.into_iter().map(|(u, r, n, _)| (u, r, n)).collect())
}

/// Like [`members`], plus each member's export, copy and duplicate permission (`esporta`).
/// Rows missing the id, role or name are skipped.
pub(crate) async fn members_full(remote: &Remote, space: Uuid) -> Result<Vec<(Uuid, String, String, bool)>, ApiError> {
    let (s, v) = remote.json(remote.req(reqwest::Method::GET, &format!("/api/sync/spazi/{space}/membri"))).await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some((
                m["utente"].as_str()?.parse().ok()?,
                m["ruolo"].as_str()?.to_owned(),
                m["nome"].as_str().unwrap_or_default().to_owned(),
                m["esporta"].as_bool().unwrap_or(false),
            ))
        })
        .collect())
}

// --- lo spazio -------------------------------------------------------------------------------

/// The synchronized space, of which we are the owner, together with its link, remote and
/// state. A bad request when the space does not sync, 403 `not_owner` when our role on the
/// server is not `proprietario`.
pub(crate) async fn owned(st: &AppState, space: Uuid) -> Result<(Link, Remote, SpaceState), ApiError> {
    let (link, remote) = remote_of(st).await?;
    let state = sincro::linked_state(&st.core(), space, &link)
        .ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-spazio-non-sincronizza-prima-sincronizza")))?;
    let roles = sincro::server_roles(st, &remote).await?;
    let ruolo = roles.get(&space).and_then(|r| r["ruolo"].as_str()).unwrap_or("");
    if ruolo != "proprietario" {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "not_owner", cs_i18n::tr!("web-solo-chi-ha-creato-spazio")));
    }
    Ok((link, remote, state))
}

/// The space key of the space, with a `locked` error when the space is locked or the keyring
/// is not open: `locked` for an encrypted space that is not open, `keyring_locked` when the
/// keyring itself needs its password.
pub(crate) fn dek(st: &AppState, space: Uuid, state: &SpaceState) -> Result<cs_crypto::SpaceKey, ApiError> {
    sincro::dek_of(st, space, state).map_err(|e| match e {
        Skip::Locked => {
            let mut e = ApiError::new(StatusCode::LOCKED, "locked", cs_i18n::tr!("web-apri-spazio-cifrato-prima-condividerlo"));
            e.details = vec![space.to_string()];
            e
        }
        Skip::NoKey => ApiError::new(StatusCode::LOCKED, "keyring_locked", cs_i18n::tr!("web-apri-portachiavi-serve-sua-password")),
    })
}

// --- API -------------------------------------------------------------------------------------

/// The sharing routes: list and share people on a space, set the role or remove a person,
/// accept a changed key, and the ownership hand-over (offer, cancel, accept).
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sincro/spazi/{id}/persone", get(list).post(share))
        .route("/api/sincro/spazi/{id}/persone/{utente}", put(set_role).delete(remove))
        .route("/api/sincro/persone/{utente}/accetta", post(accept))
        .route("/api/sincro/spazi/{id}/cessione", put(offer).delete(cancel_offer))
        .route("/api/sincro/spazi/{id}/cessione/accetta", post(take_over))
}

/// The GET handler: the people of the space, each with role, username, whether it is us,
/// export permission, and the key verification state (`ok`, `cambiata`, `nuova`,
/// `senza_chiave`) with the remembered and (when changed) new fingerprints. The owner also
/// gets whether the space has a password of its own and the pending ownership offer.
async fn list(State(st): State<AppState>, AxPath(space): AxPath<Uuid>) -> Result<Json<Value>, ApiError> {
    let (link, remote) = remote_of(&st).await?;
    let list = members_full(&remote, space).await?;
    let mine = list.iter().find(|(u, ..)| *u == link.utente.id).map(|(_, r, ..)| r.clone()).unwrap_or_default();
    let mut out = Vec::new();
    for (u, ruolo, username, esporta) in list {
        let me = u == link.utente.id;
        let mut verifica = "";
        let mut impronta = None;
        let mut nuova = None;
        if !me {
            let server_key = public_key_of(&remote, u).await?;
            match (known(&st, &link.server, u), server_key) {
                (Some(k), Some(sk)) if k.chiave == sk => {
                    verifica = "ok";
                    impronta = Some(k.chiave.fingerprint());
                }
                (Some(k), Some(sk)) => {
                    verifica = "cambiata";
                    impronta = Some(k.chiave.fingerprint());
                    nuova = Some(sk.fingerprint());
                }
                (Some(k), None) => {
                    verifica = "ok";
                    impronta = Some(k.chiave.fingerprint());
                }
                (None, Some(sk)) => {
                    verifica = "nuova";
                    impronta = Some(sk.fingerprint());
                }
                (None, None) => verifica = "senza_chiave",
            }
        }
        out.push(json!({
            "utente": u, "username": username, "ruolo": ruolo, "io": me, "esporta": esporta,
            "verifica": verifica, "impronta": impronta, "impronta_nuova": nuova,
        }));
    }
    // Il proprietario sa se lo spazio ha una password sua (togliendo qualcuno la si ridà).
    let password_spazio = mine == "proprietario"
        && sincro::load_state(&st.core(), space).and_then(|s| sincro::server_slots(&st.core(), space, &s)).is_some_and(|s| s.has_password());
    // Una cessione in corso (29 novembre 2026).
    let cessione = if mine == "proprietario" {
        sincro::server_roles(&st, &remote).await.ok().and_then(|r| r.get(&space).map(|x| x["cessione"].clone())).unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    Ok(Json(json!({ "ruolo": mine, "persone": out, "password_spazio": password_spazio, "cessione": cessione })))
}

/// Request body that shares a space with a person.
#[derive(Deserialize)]
struct ShareBody {
    /// The username (or mail) on the server.
    nome: String,
    /// The role to give: `editor`, `commentatore` or `lettore`.
    ruolo: String,
    /// Whether the person may export, copy and duplicate (29 November 2026; off by default).
    #[serde(default)]
    esporta: bool,
}

/// The POST handler: shares the space with a person — the user slot in the server's
/// `space.json` first (bound to the person's id and the space key), then the role on the
/// server, so the person sees the space already open when they sync. Rejects an unknown role,
/// an empty name, a person without a public key (`no_public_key`) and a changed key
/// (`key_changed`).
async fn share(State(st): State<AppState>, AxPath(space): AxPath<Uuid>, Json(b): Json<ShareBody>) -> Result<Json<Value>, ApiError> {
    if !RUOLI.contains(&b.ruolo.as_str()) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-ruolo-sconosciuto", v0 = b.ruolo)));
    }
    if b.nome.trim().is_empty() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-scrivi-nome-utente-persona")));
    }
    let (link, remote, mut state) = owned(&st, space).await?;
    let p = find_person(&remote, &b.nome).await?;
    let key = p.chiave.clone().ok_or_else(|| {
        ApiError::new(
            StatusCode::CONFLICT,
            "no_public_key",
            cs_i18n::tr!("web-non-ha-ancora-collegato-app", v0 = p.username),
        )
    })?;
    let trust = check_key(&st, &link.server, p.id, &p.username, &p.nome, &key)?;
    if let Trust::Changed(old) = &trust {
        return Err(key_changed(&p.username, old, &key));
    }
    // 0. I documenti che aveva già (fase 10.8b) non servono più: vede tutto lo spazio. Se
    // restassero, toglierla poi dallo spazio le lascerebbe i documenti (30 novembre 2026).
    crate::documenti::drop_share(&st, &remote, space, &mut state, p.id).await?;
    // 1. Lo slot, e `space.json` sul server.
    let dek = dek(&st, space, &state)?;
    let core = st.core();
    let mut slots = sincro::server_slots(&core, space, &state).ok_or_else(|| internal(cs_i18n::tr!("web-spazio-senza-slot")))?;
    slots.add_user(space, &dek, p.id, &key).map_err(internal)?;
    sincro::set_server_slots(&core, space, &mut state, slots)?;
    sincro::save_state_pub(&core, space, &state)?;
    sincro::sync_all(&st).await?;
    // 2. Il ruolo.
    let (s, v) = remote
        .json(
            remote
                .req(reqwest::Method::PUT, &format!("/api/sync/spazi/{space}/membri/{}", p.id))
                .json(&json!({ "ruolo": b.ruolo, "esporta": b.esporta })),
        )
        .await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    tracing::info!(%space, persona = %p.username, ruolo = %b.ruolo, "spazio condiviso");
    Ok(Json(json!({
        "utente": p.id, "username": p.username, "nome": p.nome, "ruolo": b.ruolo, "esporta": b.esporta,
        "impronta": key.fingerprint(), "prima_volta": trust == Trust::New,
    })))
}

/// Request body that sets the role of a member of a shared space.
#[derive(Deserialize)]
struct RoleBody {
    /// The new role: `editor`, `commentatore` or `lettore`.
    ruolo: String,
    /// The export, copy and duplicate permission (absent: leave it as it was).
    #[serde(default)]
    esporta: Option<bool>,
}

/// The PUT handler: changes a person's role (and export permission) on the server. Only an
/// owner may call it (see [`owned`]).
async fn set_role(State(st): State<AppState>, AxPath((space, user)): AxPath<(Uuid, Uuid)>, Json(b): Json<RoleBody>) -> Result<StatusCode, ApiError> {
    if !RUOLI.contains(&b.ruolo.as_str()) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-ruolo-sconosciuto", v0 = b.ruolo)));
    }
    let (_, remote, _) = owned(&st, space).await?;
    let (s, v) = remote
        .json(remote.req(reqwest::Method::PUT, &format!("/api/sync/spazi/{space}/membri/{user}")).json(&json!({ "ruolo": b.ruolo, "esporta": b.esporta })))
        .await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Request body that removes a person from the sharing of a space.
#[derive(Deserialize, Default)]
struct RemoveBody {
    /// The space's own password, to keep it with the new key (without: it is removed).
    #[serde(default)]
    password_spazio: Option<String>,
}

/// The DELETE handler: removes a person from the space, or — with one's own id — leaves a
/// shared space (the local copy remains, as `uscito: true`). Removing someone: first the role
/// on the server (they download nothing more and their document shares are dropped), then a
/// new space key with the slots of those who remain (rotating the document-share keys too),
/// and everything is synced again. Keeps the space password only when given (and correct);
/// returns `password_tolta` accordingly.
async fn remove(
    State(st): State<AppState>,
    AxPath((space, user)): AxPath<(Uuid, Uuid)>,
    body: Option<Json<RemoveBody>>,
) -> Result<Json<Value>, ApiError> {
    let password = body.and_then(|Json(b)| b.password_spazio).filter(|p| !p.is_empty());
    let (link, remote) = remote_of(&st).await?;
    if user == link.utente.id {
        let (s, v) = remote.json(remote.req(reqwest::Method::DELETE, &format!("/api/sync/spazi/{space}/membri/{user}"))).await?;
        if !s.is_success() && s != StatusCode::NOT_FOUND {
            return Err(remote.failed(s, &v));
        }
        sincro::sync_all(&st).await?;
        return Ok(json!({ "uscito": true }).into());
    }
    let (link, remote, mut state) = owned(&st, space).await?;
    // Chi resta: le chiavi ricordate (o, su un computer che non le ha ancora viste, quelle del
    // server, ricordate adesso).
    let mut keep = Vec::new();
    for (u, ruolo, username) in members(&remote, space).await? {
        if u == user || ruolo == "proprietario" {
            continue;
        }
        let key = public_key_of(&remote, u).await?;
        let Some(key) = key else { continue };
        match check_key(&st, &link.server, u, &username, "", &key)? {
            Trust::Changed(old) => return Err(key_changed(&username, &old, &key)),
            Trust::New | Trust::Same => keep.push((u, key)),
        }
    }
    // La password dello spazio, se la si vuole tenere, deve essere quella giusta (si controlla
    // prima di toccare il server).
    let current = dek(&st, space, &state)?;
    let had_password = sincro::server_slots(&st.core(), space, &state).is_some_and(|s| s.has_password());
    if let Some(pw) = password.clone() {
        let slots = sincro::server_slots(&st.core(), space, &state).filter(|s| s.has_password()).ok_or_else(|| {
            ApiError::bad_request(cs_i18n::tr!("web-spazio-non-ha-password-sua"))
        })?;
        let ok = cs_i18n::spawn_blocking(move || slots.open_with_password(space, &pw).is_ok_and(|k| sincro::same_key(&k, &current)))
            .await
            .map_err(internal)?;
        if !ok {
            return Err(ApiError::new(StatusCode::BAD_REQUEST, "wrong_password", cs_i18n::tr!("web-password-dello-spazio-non-giusta")));
        }
    }
    // Prima il server (non scarica più niente), poi la chiave nuova. Anche i documenti che
    // avesse (il suo file di condivisione): la chiave nuova delle condivisioni non va a lei.
    let (s, v) = remote.json(remote.req(reqwest::Method::DELETE, &format!("/api/sync/spazi/{space}/membri/{user}"))).await?;
    if !s.is_success() && s != StatusCode::NOT_FOUND {
        return Err(remote.failed(s, &v));
    }
    crate::documenti::drop_share(&st, &remote, space, &mut state, user).await?;
    let st2 = st.clone();
    let kept = password.is_some();
    let mut state = cs_i18n::spawn_blocking(move || sincro::rotate_key(&st2, space, &mut state, &keep, password.as_deref()).map(|()| state))
        .await
        .map_err(internal)??;
    // I documenti condivisi con altre persone (fase 10.8b): le loro chiavi vengono da quella
    // dello spazio, che è cambiata.
    if !state.condivisioni.is_empty() {
        let new = dek(&st, space, &state)?;
        let again = crate::documenti::reseal_shares(&st, &remote, space, &mut state, &new).await?;
        state.riscrivi_condivisioni.extend(again);
        sincro::save_state_pub(&st.core(), space, &state)?;
    }
    sincro::sync_all(&st).await?;
    tracing::info!(%space, persona = %user, "accesso tolto, chiave dello spazio cambiata");
    Ok(Json(json!({ "tolto": true, "password_tolta": had_password && !kept })))
}

// --- cedere lo spazio (29 novembre 2026) -----------------------------------------------------

/// Request body that offers the ownership of a space to another member.
#[derive(Deserialize)]
struct OfferBody {
    /// The member who becomes the new owner.
    utente: Uuid,
    /// What the giver becomes when the offer is accepted: `editor`, `commentatore`,
    /// `lettore`, or `esce`.
    resta: String,
}

/// The PUT handler: the owner offers the space to a member, who accepts from their app. The
/// local state records the pending offer (`ceduto_a`), so that when the giver leaves
/// (`resta == "esce"`) their local copy is dropped once the member accepts.
async fn offer(State(st): State<AppState>, AxPath(space): AxPath<Uuid>, Json(b): Json<OfferBody>) -> Result<StatusCode, ApiError> {
    let (link, remote, _) = owned(&st, space).await?;
    let (s, v) = remote
        .json(remote.req(reqwest::Method::PUT, &format!("/api/sync/spazi/{space}/cessione")).json(&json!({ "a": b.utente, "resta": b.resta })))
        .await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    // Uscendo, la copia qui si elimina quando la persona accetta (`sincro::gone_as`). Lo stato
    // si rilegge con il giro fermo, che altrimenti lo riscriverebbe.
    let _giro = st.sincro.running.lock().await;
    if let Some(mut state) = sincro::linked_state(&st.core(), space, &link) {
        state.ceduto_a = (b.resta == "esce").then_some(b.utente);
        sincro::save_state_pub(&st.core(), space, &state)?;
    }
    tracing::info!(%space, a = %b.utente, resta = %b.resta, "spazio offerto");
    Ok(StatusCode::NO_CONTENT)
}

/// The DELETE handler: the owner withdraws the offer, or the recipient rejects it. The local
/// `ceduto_a` state is cleared again.
async fn cancel_offer(State(st): State<AppState>, AxPath(space): AxPath<Uuid>) -> Result<StatusCode, ApiError> {
    let (link, remote) = remote_of(&st).await?;
    let (s, v) = remote.json(remote.req(reqwest::Method::DELETE, &format!("/api/sync/spazi/{space}/cessione"))).await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    let _giro = st.sincro.running.lock().await;
    if let Some(mut state) = sincro::linked_state(&st.core(), space, &link).filter(|s| s.ceduto_a.is_some()) {
        state.ceduto_a = None;
        sincro::save_state_pub(&st.core(), space, &state)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The POST handler: the recipient of the offer accepts and becomes the owner. If the giver
/// stays, the space's keyring slot is added here; if they leave (`resta == "esce"`), the
/// space gets a new key with the slots of those who remain (and the document-share keys are
/// resealed), as when removing a person. The space must be downloaded and the keyring open;
/// fails with `not_found` when there is no pending offer for us.
async fn take_over(State(st): State<AppState>, AxPath(space): AxPath<Uuid>) -> Result<Json<Value>, ApiError> {
    let (link, remote) = remote_of(&st).await?;
    let core = st.core();
    let me = link.utente.id;
    // Lo spazio dev'essere qui (scaricato), e il portachiavi aperto.
    let Some(before) = sincro::linked_state(&core, space, &link).filter(|s| s.documenti.is_none()) else {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-cessione-scarica-prima")));
    };
    let Some((mk, kid)) = st.crypto.master() else { return Err(sincro::keyring_locked()) };
    // E la chiave dello spazio a portata (uno spazio cifrato su disco, aperto): serve dopo, per
    // la chiave nuova o per lo slot del portachiavi. Si guarda prima di accettare sul server,
    // che altrimenti ci dà lo spazio mentre qui la chiave non cambia (1 dicembre 2026).
    dek(&st, space, &before).map_err(|mut e| {
        if e.error == "locked" {
            e.message = cs_i18n::tr!("web-cessione-apri-prima");
        }
        e
    })?;
    let roles = sincro::server_roles(&st, &remote).await?;
    let offer = roles.get(&space).map(|r| r["cessione"].clone()).filter(|c| c["a"] == json!(me));
    let Some(offer) = offer else { return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-cessione-nessuna"))) };
    let leaves = offer["resta"] == json!("esce");
    let from: Option<Uuid> = offer["da"].as_str().and_then(|x| x.parse().ok());
    // Se chi cede esce, la chiave nuova va a chi resta: le chiavi ricordate (prima di accettare,
    // così una chiave cambiata ferma tutto prima di toccare il server).
    let mut keep = Vec::new();
    if leaves {
        for (u, ruolo, username) in members(&remote, space).await? {
            if u == me || Some(u) == from || ruolo == "proprietario" {
                continue;
            }
            let Some(key) = public_key_of(&remote, u).await? else { continue };
            match check_key(&st, &link.server, u, &username, "", &key)? {
                Trust::Changed(old) => return Err(key_changed(&username, &old, &key)),
                Trust::New | Trust::Same => keep.push((u, key)),
            }
        }
    }
    let guard = st.sincro.running.lock().await;
    let (s, v) = remote.json(remote.req(reqwest::Method::POST, &format!("/api/sync/spazi/{space}/cessione/accetta"))).await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    let mut state = sincro::linked_state(&core, space, &link).ok_or_else(|| internal(cs_i18n::tr!("web-spazio-non-sincronizza")))?;
    state.ruolo = "proprietario".into();
    state.proprietario = Some(me);
    state.esporta = true;
    sincro::apply_role(&core, space, "proprietario");
    sincro::apply_export(&core, space, &state);
    if leaves {
        let st2 = st.clone();
        state = cs_i18n::spawn_blocking(move || sincro::rotate_key(&st2, space, &mut state, &keep, None).map(|()| state))
            .await
            .map_err(internal)??;
        if !state.condivisioni.is_empty() {
            let new = dek(&st, space, &state)?;
            let again = crate::documenti::reseal_shares(&st, &remote, space, &mut state, &new).await?;
            state.riscrivi_condivisioni.extend(again);
        }
    } else if let Some(mut slots) = sincro::server_slots(&core, space, &state) {
        let current = dek(&st, space, &state)?;
        slots.add_keyring(space, &current, &mk, kid);
        sincro::set_server_slots(&core, space, &mut state, slots)?;
    }
    // I file di condivisione si rileggono come li vede il proprietario.
    state.riscrivi_condivisioni.extend(state.condivisioni.keys().copied());
    sincro::save_state_pub(&core, space, &state)?;
    drop(guard);
    sincro::sync_all(&st).await?;
    tracing::info!(%space, uscito = leaves, "spazio ricevuto: ora ne siamo proprietari");
    Ok(Json(json!({ "proprietario": true, "chiave_nuova": leaves })))
}

/// Request body that accepts a person's changed key.
#[derive(Deserialize)]
struct AcceptBody {
    /// The new fingerprint the person has seen (and possibly compared aloud).
    impronta: String,
}

/// The POST handler: accepts a person's new key, after comparing it — the last step of the
/// trust-on-first-use flow. Fails with `fingerprint_mismatch` when the fingerprint on the
/// server is not the one confirmed.
async fn accept(State(st): State<AppState>, AxPath(user): AxPath<Uuid>, Json(b): Json<AcceptBody>) -> Result<StatusCode, ApiError> {
    let (link, remote) = remote_of(&st).await?;
    let key = public_key_of(&remote, user).await?.ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-questa-persona-non-ha-chiave")))?;
    if key.fingerprint() != b.impronta.trim() {
        return Err(ApiError::new(StatusCode::CONFLICT, "fingerprint_mismatch", cs_i18n::tr!("web-chiave-sul-server-cambiata-ancora")));
    }
    let mut book = load_book(&st);
    let people = book.entry(link.server.clone()).or_default();
    let entry = people.entry(user).or_insert_with(|| Known { username: String::new(), nome: String::new(), chiave: key.clone(), visto: now() });
    entry.chiave = key;
    entry.visto = now();
    save_book(&st, &book)?;
    tracing::info!(persona = %user, "chiave nuova accettata");
    Ok(StatusCode::NO_CONTENT)
}
