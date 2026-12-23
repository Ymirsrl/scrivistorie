//! Errori dell'API: un codice HTTP e un corpo JSON `{"error", "message", ...}`.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use cs_core::{Conflict, CoreError, LinkConflict};
use serde::Serialize;

/// An API error: an HTTP status code and a JSON body `{"error", "message", ...}`.
///
/// Serialized with `status` skipped (it is carried by the HTTP response itself), `error` as a
/// short machine-readable code, and optional `conflicts`, `link` and `details` members.
#[derive(Debug, Serialize)]
pub struct ApiError {
    /// The HTTP status code of the response.
    #[serde(skip)]
    pub status: StatusCode,
    /// A short, stable error code ("invalid", "conflict", "forbidden", …).
    pub error: &'static str,
    /// A human-readable description of the error, already localized.
    pub message: String,
    /// The field conflicts that prevented the write, when relevant.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<Conflict>,
    /// Link that asks for confirmation (cardinality).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<Box<LinkConflict>>,
    /// The reasons, one per item (rejected standard package).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
}

impl ApiError {
    /// Creates an API error with the given status, error code and message.
    ///
    /// The `conflicts`, `link` and `details` members start empty. The message is converted
    /// with `Into<String>`, so both `&str` and `String` are accepted.
    pub fn new(status: StatusCode, error: &'static str, message: impl Into<String>) -> Self {
        ApiError { status, error, message: message.into(), conflicts: Vec::new(), link: None, details: Vec::new() }
    }

    /// Creates a 400 error with the code `invalid`.
    ///
    /// Convenience for malformed requests: HTTP 400 Bad Request, `error: "invalid"`.
    pub fn bad_request(message: impl Into<String>) -> Self {
        ApiError::new(StatusCode::BAD_REQUEST, "invalid", message)
    }
}

impl From<CoreError> for ApiError {
    /// Converts a `CoreError` into the corresponding HTTP error.
    ///
    /// Maps every variant of [`CoreError`] to a status code and a stable `error` code:
    /// forbidden/not_exportable → 403, not_found → 404, invalid → 400, changed and conflict →
    /// 409 (the conflicts are kept in the `conflicts` member), cardinality → 409 (with the
    /// link kept), contract → 422 (with the details kept), locked → 423 (with the space id),
    /// store and index errors → 500 (logged as internal errors). The message is the
    /// localized text of the error (a shorter one for contract, whose reasons are the details).
    fn from(e: CoreError) -> Self {
        let message = e.to_string();
        match e {
            CoreError::Forbidden => ApiError::new(StatusCode::FORBIDDEN, "forbidden", message),
            CoreError::NotExportable(_) => ApiError::new(StatusCode::FORBIDDEN, "not_exportable", message),
            CoreError::NotFound(_) => ApiError::new(StatusCode::NOT_FOUND, "not_found", message),
            CoreError::Invalid(_) => ApiError::new(StatusCode::BAD_REQUEST, "invalid", message),
            CoreError::Changed(_) => ApiError::new(StatusCode::CONFLICT, "changed", message),
            CoreError::Conflict(conflicts) => {
                ApiError { status: StatusCode::CONFLICT, error: "conflict", message, conflicts, link: None, details: Vec::new() }
            }
            CoreError::Cardinality(link) => ApiError {
                status: StatusCode::CONFLICT,
                error: "cardinality",
                message,
                conflicts: Vec::new(),
                link: Some(link),
                details: Vec::new(),
            },
            CoreError::Contract(details) => ApiError {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                error: "contract",
                message: cs_i18n::tr!("err-contract-short"),
                conflicts: Vec::new(),
                link: None,
                details,
            },
            CoreError::Locked(space) => ApiError {
                status: StatusCode::LOCKED,
                error: "locked",
                message,
                conflicts: Vec::new(),
                link: None,
                details: vec![space.to_string()],
            },
            CoreError::Store(_) | CoreError::Index(_) => {
                tracing::error!(%message, "errore interno");
                ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", message)
            }
        }
    }
}

impl IntoResponse for ApiError {
    /// Renders the error as a JSON body with its status code.
    ///
    /// Builds an HTTP response with `self.status` and the serialized `self` as the JSON body
    /// (see the [`Serialize`] impl: the status itself is not in the body). Never fails: the
    /// serialization of the fixed set of fields is infallible. A 500 also carries an
    /// [`Interno`] extension with its code and message, so [`nascondi_interni`] can replace
    /// the body on the server.
    fn into_response(self) -> Response {
        let mut resp = (self.status, Json(&self)).into_response();
        if self.status == StatusCode::INTERNAL_SERVER_ERROR {
            resp.extensions_mut().insert(Interno { error: self.error, message: self.message });
        }
        resp
    }
}

/// The code and the detailed message of an internal error (HTTP 500), carried in the
/// response extensions (never sent to the client by itself).
#[derive(Debug, Clone)]
struct Interno {
    /// The error code of the [`ApiError`] (`internal`, …).
    error: &'static str,
    /// The detailed message: paths, database messages and the like.
    message: String,
}

/// Middleware of the multi-user server (revisione EN 1.6): an internal error (HTTP 500 from an
/// [`ApiError`]) reaches the client only as the generic, translated «internal error»; the
/// detail (file paths, database messages) goes to the server log.
///
/// The local app doesn't use it: there whoever reads the error is the person using the app,
/// and the detail helps.
pub(crate) async fn nascondi_interni(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let path = req.uri().path().to_owned();
    let resp = next.run(req).await;
    let Some(interno) = resp.extensions().get::<Interno>().cloned() else {
        return resp;
    };
    tracing::error!(%path, codice = interno.error, dettaglio = %interno.message, "errore interno");
    let generico = ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, interno.error, cs_i18n::tr!("web-errore-interno"));
    // Senza l'estensione: la risposta nuova non va riscritta di nuovo.
    (generico.status, Json(&generico)).into_response()
}

#[cfg(all(test, feature = "app"))]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use axum::routing::get;
    use axum::Router;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    /// Un errore dello store con il percorso di un file, come lo dà `cs-store`.
    async fn guasto() -> ApiError {
        let io = std::io::Error::other("disco rotto");
        CoreError::Store(cs_store::StoreError::Io { path: "/data/segreto/oggetto.json".into(), source: io }).into()
    }

    /// Lo stato e il corpo JSON della risposta di `GET /` sul router dato.
    async fn chiama(app: Router) -> (StatusCode, serde_json::Value) {
        let resp = app.oneshot(Request::get("/").body(Body::empty()).unwrap()).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    /// Revisione EN 1.6: con lo strato del server un errore interno arriva con il messaggio
    /// generico; il percorso resta nel registro.
    #[tokio::test]
    async fn errore_interno_generico_sul_server() {
        let app = Router::new().route("/", get(guasto)).layer(axum::middleware::from_fn(nascondi_interni));
        let (s, v) = chiama(app).await;
        assert_eq!((s, v["error"].as_str()), (StatusCode::INTERNAL_SERVER_ERROR, Some("internal")));
        assert_eq!(v["message"].as_str(), Some(cs_i18n::tr!("web-errore-interno").as_str()), "{v}");
        assert!(!v.to_string().contains("/data"), "{v}");
    }

    /// In locale (senza lo strato del server) chi legge l'errore è chi usa l'app: il messaggio
    /// resta quello di prima, con il percorso.
    #[tokio::test]
    async fn errore_interno_dettagliato_in_locale() {
        let (s, v) = chiama(Router::new().route("/", get(guasto))).await;
        assert_eq!((s, v["error"].as_str()), (StatusCode::INTERNAL_SERVER_ERROR, Some("internal")));
        assert!(v["message"].as_str().unwrap().contains("/data/segreto/oggetto.json"), "{v}");
    }
}
