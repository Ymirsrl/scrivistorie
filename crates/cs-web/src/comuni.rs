//! Le route comuni all'app e al server (chi è entrato, la versione, lo spegnimento) e quelle che
//! `scrivistorie-server` ha oltre agli account.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use cs_core::Actor;
use serde::Serialize;

use crate::AppState;

/// What `scrivistorie-server` serves beyond the account endpoints: the initial page (which
/// points to the app), who is logged in (`/api/me`), the version, the static files and the
/// administrator-only shutdown. Returns the [`Router`] with those routes.
pub(crate) fn server_router() -> Router<AppState> {
    Router::new()
        .route("/", get(crate::accounts::server_home))
        .route("/api/me", get(me))
        .route("/api/version", get(version))
        .route("/api/shutdown", post(shutdown))
        .route("/static/{file}", get(crate::assets::serve_account))
        .merge(crate::lingue::router())
}

/// The identity of the caller and the server mode, as returned by `/api/me`.
#[derive(Serialize)]
pub(crate) struct Me {
    /// Who is asking (flattened into the answer).
    #[serde(flatten)]
    actor: Actor,
    /// `standalone` (local app) or `server` (shared service).
    mode: &'static str,
}

/// Who the user is and in which mode the server runs (`standalone` or `server`).
///
/// The mode is `server` when a [`cs_users::Users`] service is configured, `standalone`
/// otherwise. Serializes the `actor` extension set by authentication into a [`Me`] response.
pub(crate) async fn me(State(st): State<AppState>, Extension(actor): Extension<Actor>) -> Json<Me> {
    let mode = if st.users.is_some() { "server" } else { "standalone" };
    Json(Me { actor, mode })
}

/// Which executable is answering (see `AppState::build`).
///
/// Answers `{"app": "scrivistorie", "build": …, "modo": "server"|"app"}`. The mode tells the
/// UI which program it is talking to; the server and the app can share the default port, so
/// the app must not mistake the server for itself (see the comment in the body).
pub(crate) async fn version(State(st): State<AppState>) -> impl IntoResponse {
    // `modo`: l'app (un utente) o `scrivistorie-server` (più persone), che possono stare sulla
    // stessa porta predefinita: l'app non deve scambiare il server per sé stessa.
    let modo = if st.users.is_some() { "server" } else { "app" };
    Json(serde_json::json!({ "app": "scrivistorie", "build": &*st.build, "modo": modo }))
}

/// Shuts the server down (Scrivistorie menu → Shut down). The response is sent before the
/// shutdown. Every save is already on disk when its request answered, so there is nothing to
/// complete: the browser saves what is pending before calling this.
///
/// Answers `202 Accepted` immediately; a spawned task notifies the shutdown signal after a
/// short delay so the reply can leave first. On the server only an administrator gets here:
/// the authentication middleware (`crate::auth`) refuses the others.
pub(crate) async fn shutdown(State(st): State<AppState>) -> impl IntoResponse {
    tracing::info!("spegnimento richiesto dall'app");
    let signal = std::sync::Arc::clone(&st.shutdown);
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        signal.notify_one();
    });
    StatusCode::ACCEPTED
}
