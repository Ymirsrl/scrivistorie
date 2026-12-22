//! Handing over a document (November 29, 2026): the owner gives it, with what it contains and
//! the comments, to a person with whom they already shared it; that person takes it into one
//! of their own spaces and shares it back with the one who handed it over, as editor,
//! commenter or reader (the giver chooses).
//!
//! 1. The giver (Anna) offers: on the server, `cessioni/<oggetto>` of the space, with who
//!    receives and the role with which Anna stays. First the document is shared with the
//!    receiver as editor. Since December 20, 2026 the export permission is not given with
//!    it: that permission is per person and would cover everything else they received; the
//!    offer itself is what lets them take this document away.
//! 2. The receiver (Bruno) accepts from their app choosing a synced space of theirs: their
//!    app moves the branch from the received space to that one (like "Move to another
//!    space"), sends it, tells the server where they put it and shares it with Anna with the
//!    chosen role. The moved objects, in the received space, are "handed over": they are no
//!    longer received.
//! 3. On Anna's turn: the branch is removed from her space (definitively: Bruno has it) and
//!    from the sharing files, the transfer is closed on the server, and the re-shared
//!    documents are downloaded (as soon as the sharing file is there).
//!
//! Anna removes the branch only after Bruno has sent it to his space: if something stops
//! halfway, at most there are two copies, never none. Whoever had the document from Anna
//! loses it: Bruno can share it again.

use super::*;

/// A document transfer, as the server reports it (`/api/sync/stato`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CessioneDoc {
    /// The handed-over document.
    pub oggetto: Uuid,
    /// Who gives it.
    pub da: Uuid,
    /// Who receives it.
    pub a: Uuid,
    /// The role with which the giver stays: `editor`, `commentatore` or `lettore`.
    pub resta: String,
    /// The receiver's space where it landed (only after acceptance).
    #[serde(default)]
    pub spazio_nuovo: Option<Uuid>,
    /// The giver's name, for the re-share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub da_nome: Option<String>,
    /// The receiver's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a_nome: Option<String>,
}

/// Body of `offer`: who receives the document, and the role the giver keeps.
#[derive(Deserialize)]
pub(crate) struct OfferBody {
    /// Who receives the document.
    utente: Uuid,
    /// The role with which the giver stays: `editor`, `commentatore` or `lettore`.
    resta: String,
}

/// Anna offers the document to someone with whom she has shared it.
///
/// Validates the role, checks the receiver is a known person shared with her, re-shares the
/// document as editor (for this document; the permissions, which are per person and cover
/// everything shared with them in the space, stay as they are), and registers the transfer on
/// the remote server. Returns `bad_request`/`not_found` for validation failures and the
/// remote's error otherwise.
pub(crate) async fn offer(State(st): State<AppState>, AxPath((space, obj)): AxPath<(Uuid, Uuid)>, Json(b): Json<OfferBody>) -> Result<StatusCode, ApiError> {
    if !RUOLI.contains(&b.resta.as_str()) {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-ruolo-sconosciuto", v0 = b.resta)));
    }
    let (link, remote, state) = cond::owned(&st, space).await?;
    let username = cond::known(&st, &link.server, b.utente)
        .map(|k| k.username)
        .filter(|n| !n.is_empty())
        .or_else(|| crate::persone::nome(&st, b.utente))
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-documenti-persona-senza")))?;
    if !state.condivisioni.contains_key(&b.utente) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-documenti-persona-senza")));
    }
    // Da editor (il ruolo dato proprio a questo documento). Il permesso di esportare no: vale
    // per tutto ciò che la persona ha, e resterebbe anche ritirando l'offerta.
    let _ = share_inner(&st, space, obj, ShareBody { nome: username, ruolo: "editor".into(), esporta: None, condivide: None }).await?;
    let (s, v) = remote
        .json(remote.req(reqwest::Method::PUT, &format!("/api/sync/spazi/{space}/cessioni/{obj}")).json(&json!({ "a": b.utente, "resta": b.resta })))
        .await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    tracing::info!(%space, %obj, a = %b.utente, resta = %b.resta, "documento offerto");
    Ok(StatusCode::NO_CONTENT)
}

/// Anna withdraws the offer, or Bruno rejects it.
///
/// Asks the remote server to delete the pending transfer; errors with the remote's reply.
pub(crate) async fn cancel(State(st): State<AppState>, AxPath((space, obj)): AxPath<(Uuid, Uuid)>) -> Result<StatusCode, ApiError> {
    let (_, remote) = remote_of(&st).await?;
    let (s, v) = remote.json(remote.req(reqwest::Method::DELETE, &format!("/api/sync/spazi/{space}/cessioni/{obj}"))).await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Body of `accept`: the space where the accepted document should land.
#[derive(Deserialize)]
pub(crate) struct AcceptBody {
    /// The space (ours, syncable) where to take the document.
    spazio: Uuid,
}

/// Bruno accepts: the branch moves into his space, the server is told, and Anna receives it with her role.
///
/// Downloads the received documents if needed, moves the subtree like "Move to another
/// space" (restoring the sync state if the move fails), tells the server, and re-shares the
/// document with Anna under the role she chose. Returns the destination space, the moved
/// object id and whether the re-share succeeded.
pub(crate) async fn accept(State(st): State<AppState>, AxPath((space, obj)): AxPath<(Uuid, Uuid)>, Json(b): Json<AcceptBody>) -> Result<Json<Value>, ApiError> {
    let (link, remote) = remote_of(&st).await?;
    let me = link.utente.id;
    let core = st.core();
    // Dove va: uno spazio nostro, sincronizzato.
    let (_, _, target) = cond::owned(&st, b.spazio).await?;
    if target.documenti.is_some() || b.spazio == space {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-cessione-doc-spazio")));
    }
    let roles = sincro::server_roles(&st, &remote).await?;
    let info = roles.get(&space).cloned().unwrap_or_default();
    let offer: CessioneDoc = info["cessioni_documenti"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| serde_json::from_value::<CessioneDoc>(c.clone()).ok())
        .find(|c| c.oggetto == obj && c.a == me)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", cs_i18n::tr!("web-cessione-nessuna")))?;
    // I documenti ricevuti qui e aggiornati.
    if sincro::linked_state(&core, space, &link).is_none() {
        let owner = info["proprietario"].as_str().and_then(|o| o.parse().ok()).unwrap_or(offer.da);
        download_docs(&st, space, owner, info["esporta"].as_bool().unwrap_or(false)).await?;
    }
    sincro::sync_all(&st).await?;
    {
        let _guard = st.sincro.running.lock().await;
        let mut state = sincro::load_state(&core, space).filter(|s| s.documenti.is_some()).ok_or_else(|| ApiError::bad_request(cs_i18n::tr!("web-richiesta-non-ancora-ricevuto")))?;
        core.read_object_for_sync(space, obj).map_err(|_| ApiError::new(StatusCode::CONFLICT, "not_ready", cs_i18n::tr!("web-richiesta-non-ancora-ricevuto")))?;
        // Gli oggetti che vanno via: qui non si ricevono più (le voci si tengono, per rimetterle
        // se lo spostamento non riesce).
        let ids = subtree(&core, space, &[obj]).0;
        let saved: Vec<(String, Entry)> = state
            .voci
            .iter()
            .filter(|(k, _)| key_object(k).is_some_and(|id| ids.contains(&id)))
            .map(|(k, e)| (k.clone(), e.clone()))
            .collect();
        for (k, _) in &saved {
            state.voci.remove(k);
        }
        if let Some(d) = state.documenti.as_mut() {
            d.ceduti.extend(ids.iter().copied());
        }
        save_state(&core, space, &state)?;
        // Lo spostamento: come «Sposta in un altro spazio» (con i commenti e la cronologia). Il
        // permesso di esportare non serve: l'offerta, controllata sopra, è per questo documento.
        if let Err(e) = core.move_handed_over(&Actor::local(), space, obj, b.spazio) {
            for (k, e) in saved {
                state.voci.insert(k, e);
            }
            if let Some(d) = state.documenti.as_mut() {
                d.ceduti.retain(|id| !ids.contains(id));
            }
            save_state(&core, space, &state)?;
            return Err(e.into());
        }
    }
    // Nel nostro spazio, sul server; poi il server lo sa (e Anna lo toglie dal suo).
    sincro::sync_all(&st).await?;
    let (s, v) = remote
        .json(remote.req(reqwest::Method::POST, &format!("/api/sync/spazi/{space}/cessioni/{obj}/accetta")).json(&json!({ "spazio_nuovo": b.spazio })))
        .await?;
    if !s.is_success() {
        return Err(remote.failed(s, &v));
    }
    // Anna lo riceve con il ruolo che ha scelto. Può esportarlo, ma solo se non ha già altro di
    // quello spazio (il permesso varrebbe anche per quello).
    let esporta = (!target.condivisioni.contains_key(&offer.da)).then_some(true);
    let username = offer.da_nome.clone().or_else(|| crate::persone::nome(&st, offer.da)).unwrap_or_default();
    let back = share_inner(&st, b.spazio, obj, ShareBody { nome: username, ruolo: offer.resta.clone(), esporta, condivide: None }).await;
    let shared_back = match back {
        Ok(_) => true,
        Err(e) if e.error == "already_member" => true,
        Err(e) => {
            tracing::warn!(%space, %obj, "documento ceduto, ma non ricondiviso con chi lo cedeva: {}", e.message);
            false
        }
    };
    tracing::info!(%space, %obj, spazio = %b.spazio, "documento ricevuto in cessione");
    Ok(Json(json!({ "spazio": b.spazio, "id": obj, "ricondiviso": shared_back })))
}

/// The object of a space file (`objects/<id>.json`, `history/<id>/…`).
fn key_object(key: &str) -> Option<Uuid> {
    sincro::object_id(key).or_else(|| sincro::history_key(key).map(|(o, _)| o))
}

/// Whether a file of a received space belongs to a handed-over object (no longer received).
pub(crate) fn is_handed_over(doc: &DocState, key: &str) -> bool {
    !doc.ceduti.is_empty() && key_object(key).is_some_and(|id| doc.ceduti.contains(&id))
}

/// On Anna's turn (the owner): applied transfers. The branch is removed from the space and from
/// the sharing files, the transfer is closed on the server, and re-shared documents are
/// downloaded. Returns the people whose sharing file must be rewritten.
///
/// For each transfer where her copy is present, purges the handed-over subtree without the
/// trash, closes the transfer remotely, and records the awaited re-share; then downloads the
/// re-shared documents as soon as their sharing file exists.
pub(crate) async fn apply_handovers(st: &AppState, remote: &Remote, space: Uuid, state: &mut SpaceState) -> Result<Vec<Uuid>, ApiError> {
    let core = st.core();
    let me = state.utente;
    let mut force = Vec::new();
    for c in state.cessioni_doc.clone() {
        let Some(to) = c.spazio_nuovo.filter(|_| c.da == me) else { continue };
        if core.read_object_for_sync(space, c.oggetto).is_ok() {
            let ids: Vec<Uuid> = subtree(&core, space, &[c.oggetto]).0.into_iter().collect();
            // Dai file di condivisione: chi aveva il documento da qui non lo ha più.
            let mut gone_people = Vec::new();
            for (u, f) in state.condivisioni.iter_mut() {
                if f.radici.contains(&c.oggetto) {
                    f.remove_root(c.oggetto);
                    if f.radici.is_empty() {
                        gone_people.push(*u);
                    } else {
                        force.push(*u);
                    }
                }
            }
            for u in gone_people {
                let key = share_file_key(u);
                let base = state.voci.get(&key).map_or(0, |e| e.rev);
                let r = send_owned(st, remote, space, vec![(key.clone(), base, None)]).await?;
                if let Some(Ok(rev)) = r.get(&key) {
                    state.da_registrare.insert(key.clone(), registro::Voce { rev: *rev, impronta: String::new(), da: crate::firme::my_key(st).map(|_| me) });
                }
                state.voci.remove(&key);
                state.condivisioni.remove(&u);
            }
            // Via da qui, senza cestino (lo ha chi l'ha ricevuto): il giro manda le eliminazioni.
            let gone = core.purge_received_objects(space, &ids)?;
            tracing::info!(%space, oggetto = %c.oggetto, a = %c.a, oggetti = gone.len(), "documento ceduto: tolto da qui");
        }
        let (s, v) = remote.json(remote.req(reqwest::Method::DELETE, &format!("/api/sync/spazi/{space}/cessioni/{}", c.oggetto))).await?;
        if !s.is_success() {
            tracing::warn!(%space, "la cessione non si chiude sul server: {}", remote.failed(s, &v).message);
        }
        state.cessioni_doc.retain(|x| x.oggetto != c.oggetto);
        state.cessioni_attese.insert(c.oggetto, (to, c.a));
    }
    // I documenti ricondivisi: si scaricano appena ci sono.
    for (obj, (to, owner)) in state.cessioni_attese.clone() {
        if core.space_meta_for_sync(to).is_ok() {
            state.cessioni_attese.remove(&obj);
            continue;
        }
        match download_docs(st, to, owner, true).await {
            Ok(()) => {
                state.cessioni_attese.remove(&obj);
                tracing::info!(spazio = %to, "documento ceduto: ricevuto di nuovo da chi ora lo ha");
            }
            Err(e) => tracing::info!(spazio = %to, "documento ceduto: non ancora ricondiviso ({})", e.message),
        }
    }
    force.sort();
    force.dedup();
    Ok(force)
}
