//! WebSocket degli eventi: `GET /api/ws?spaces=<id>,<id>`.
//!
//! Ogni messaggio è un [`cs_core::Event`] in JSON. Senza `spaces` arrivano gli
//! eventi di tutti gli spazi leggibili. Se il client resta indietro e perde
//! eventi riceve `{"event":"resync"}` e deve rileggere ciò che mostra.
//!
//! Con l'AI attiva arrivano anche gli eventi dei dialoghi (`{"event":"ai", …}`), solo
//! all'utente del dialogo; hanno un numero (`seq`) per dialogo e il client che vede un buco
//! rilegge il dialogo.

use std::collections::HashSet;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::Response;
use axum::Extension;
use cs_core::{Actor, Event};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;
use uuid::Uuid;

use crate::AppState;

/// Query parameters of the events WebSocket: an optional, comma-separated list of space ids.
#[derive(Deserialize)]
pub(crate) struct WsQuery {
    /// The `spaces` query parameter: `"<id>,<id>"`; `None` means every readable space.
    spaces: Option<String>,
}

/// Upgrades the connection and runs the event loop for this socket with the parsed space filter.
///
/// Parses the `spaces` query parameter into a set of uuids (invalid ids are silently dropped).
/// Without the parameter there is no filter; an empty value is a filter that no space passes.
/// It then upgrades the WebSocket handshake and moves
/// the parsed filter into [`run`]. The returned [`Response`] completes the HTTP upgrade; the
/// event loop runs in the background for as long as the socket stays open.
pub(crate) async fn handler(
    ws: WebSocketUpgrade,
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Query(q): Query<WsQuery>,
) -> Response {
    let filter: Option<HashSet<Uuid>> =
        q.spaces.map(|s| s.split(',').filter_map(|p| Uuid::parse_str(p.trim()).ok()).collect());
    ws.on_upgrade(move |socket| run(socket, st, actor, filter))
}

/// Forwards core and AI events to the socket, and closes it when the client disconnects or the
/// sender drops.
///
/// Subscribes to the core event broadcast and, with the `ai` feature, to the AI events; the
/// socket is split so that reads and writes are independent. Each received core event is
/// serialized and sent only if [`wanted`] accepts it for this actor and filter; a lagging
/// client receives `{"event":"resync"}` (and must re-read what it shows), a closed broadcast
/// ends the loop. Incoming text messages are ignored (the client sends no commands on this
/// channel); a close frame, a read error or an end of stream closes the socket. The loop ends
/// when a send fails, typically because the client went away.
async fn run(socket: WebSocket, st: AppState, actor: Actor, filter: Option<HashSet<Uuid>>) {
    let mut events = st.core().subscribe();
    #[cfg(feature = "ai")]
    let mut ai: AiRx = st.ai.as_ref().map(|rt| rt.subscribe());
    #[cfg(not(feature = "ai"))]
    let mut ai: AiRx = ();
    let (mut tx, mut rx) = socket.split();
    tracing::debug!(user = %actor.user, "WebSocket aperto");
    loop {
        tokio::select! {
            ev = events.recv() => {
                let text = match ev {
                    Ok(ev) if wanted(&st, &actor, &filter, &ev) => serde_json::to_string(&ev).expect("evento serializzabile"),
                    Ok(_) => continue,
                    Err(RecvError::Lagged(n)) => {
                        tracing::warn!(persi = n, "client WebSocket in ritardo");
                        r#"{"event":"resync"}"#.to_owned()
                    }
                    Err(RecvError::Closed) => break,
                };
                if tx.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            text = ai_next(&mut ai, &actor, &filter) => {
                if tx.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            msg = rx.next() => match msg {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {} // il client non invia comandi su questo canale
            },
        }
    }
    tracing::debug!(user = %actor.user, "WebSocket chiuso");
}

/// Receiver of the AI dialog events, when the `ai` feature is enabled; nothing otherwise.
#[cfg(feature = "ai")]
type AiRx = Option<tokio::sync::broadcast::Receiver<cs_ai::EventoAi>>;
#[cfg(not(feature = "ai"))]
type AiRx = ();

/// The next AI event for this user, already as JSON; without the AI feature it never arrives.
///
/// With the feature enabled, reads from the broadcast receiver until an event whose user is
/// the actor and whose space passes the filter is found; the event is serialized and returned
/// with a rewritten `event` field of `"ai"`. A lagged read returns a `resync` message, a
/// closed broadcast keeps the future pending forever (the caller handles the other channels).
/// `None` receiver or no feature: a future that never resolves.
#[cfg(feature = "ai")]
async fn ai_next(rx: &mut AiRx, actor: &Actor, filter: &Option<HashSet<Uuid>>) -> String {
    let Some(r) = rx else { return std::future::pending().await };
    loop {
        match r.recv().await {
            Ok(ev) if ev.utente == actor.user && filter.as_ref().is_none_or(|f| f.contains(&ev.spazio)) => {
                let mut v = serde_json::to_value(&ev).expect("evento serializzabile");
                v["event"] = "ai".into();
                return v.to_string();
            }
            Ok(_) => {}
            Err(RecvError::Lagged(_)) => return r#"{"event":"resync"}"#.to_owned(),
            Err(RecvError::Closed) => return std::future::pending().await,
        }
    }
}

/// Without the AI feature: always pending, so no AI event is ever forwarded.
#[cfg(not(feature = "ai"))]
async fn ai_next(_: &mut AiRx, _: &Actor, _: &Option<HashSet<Uuid>>) -> String {
    std::future::pending().await
}

/// Whether the event concerns a space this client filters on, and is visible to the actor.
///
/// An event with a space passes only if either the client filters on that space (or has no
/// filter) or the actor has just been removed from that space's members (so the removal itself
/// is delivered). Events without a space are always passed on to [`cs_core::Core::event_visible`] for
/// the permission check; the final word is always that visibility check.
fn wanted(st: &AppState, actor: &Actor, filter: &Option<HashSet<Uuid>>, ev: &Event) -> bool {
    if let Some(space) = ev.space() {
        let removed = matches!(ev, Event::SpaceMembersChanged { users, .. } if users.contains(&actor.user));
        if !removed && filter.as_ref().is_some_and(|f| !f.contains(&space)) {
            return false;
        }
    }
    // Gli eventi rispettano i permessi: lo spazio, e i documenti per chi ne vede solo alcuni.
    // Basta il permesso: gli eventi di uno spazio appena eliminato arrivano quando lo spazio
    // non c'è già più.
    st.core().event_visible(actor, ev)
}
