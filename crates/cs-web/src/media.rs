//! Images: upload, reading, copying between spaces.
//!
//! - `POST /api/spaces/{s}/media`: the body is the file; the optional original name goes in
//!   the `X-File-Name` header (URL-encoded). Responds `{src, width, height, name, type, bytes}`.
//! - `GET /api/spaces/{s}/media/{file}`: the file. The name is the content's fingerprint, so
//!   the response never changes and the browser keeps it cached forever. With `?w=1600` or
//!   `?w=240` a reduced copy (the long side at most those pixels), when the original is
//!   bigger; otherwise the original.
//! - `POST /api/spaces/{s}/media/scarica`: `{url}` downloads an external image (see
//!   [`download`]).
//! - `POST /api/spaces/{s}/media/copy`: `{from, file}` copies an image from another space
//!   into this one (to paste text with images between different spaces).
//! - `POST /api/spaces/{s}/media/{file}/reveal`, `GET …/path`: shows the file in its folder,
//!   or gives its path.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use cs_core::Actor;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::routes::blocking;
use crate::{ApiError, AppState};

/// The response for a stored image: how the client refers to it, its size, the original
/// name, the MIME type and the byte count.
#[derive(Serialize)]
pub(crate) struct Uploaded {
    /// The path to fetch the image later (`GET /api/spaces/{s}/media/{file}`).
    src: String,
    /// The width in pixels, when the format knows it.
    width: Option<u32>,
    /// The height in pixels, when the format knows it.
    height: Option<u32>,
    /// The original file name, from the `X-File-Name` header, when given.
    name: Option<String>,
    /// The MIME type of the stored image.
    #[serde(rename = "type")]
    mime: &'static str,
    /// How many bytes the image occupies.
    bytes: u64,
}

/// The original name from the `X-File-Name` header (percent-encoded), without folders.
/// Returns `None` when the header is absent, unreadable or holds no usable name.
fn file_name(headers: &HeaderMap) -> Option<String> {
    percent_decoded_name(headers.get("x-file-name")?.to_str().ok()?)
}

/// The last segment of a URL-encoded path, decoded.
///
/// Decodes the `%XX` escapes byte by byte, takes the last `/`- or `\`-separated segment,
/// trims whitespace and returns `None` when nothing usable remains (invalid UTF-8, an empty
/// result).
fn percent_decoded_name(raw: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(raw.len());
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = raw.get(i + 1..i + 3).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                bytes.push(v);
                i += 3;
                continue;
            }
        }
        bytes.push(b[i]);
        i += 1;
    }
    let name = String::from_utf8(bytes).ok()?;
    let name = name.rsplit(['/', '\\']).next().unwrap_or("").trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// `POST /api/spaces/{s}/media`: stores the uploaded image and returns its info.
///
/// The whole request body is the file; the optional original name comes from the
/// `X-File-Name` header. The store and image processing run on the blocking pool so the
/// handler does not stall the async runtime. Errors from `put_media` (permissions, space not
/// found, file too big) propagate as `ApiError`s.
pub(crate) async fn upload(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Uploaded>, ApiError> {
    let name = file_name(&headers);
    let core = st.core();
    let info = blocking(move || core.put_media(&actor, space, &body)).await?;
    Ok(Json(Uploaded {
        src: info.src,
        width: info.width,
        height: info.height,
        name,
        mime: info.kind.mime(),
        bytes: info.bytes,
    }))
}

/// Query parameters of `GET …/media/{file}`: `?w=1600` (for the editor) or `?w=240`
/// (thumbnails): a reduced copy, when one is needed.
#[derive(Deserialize)]
pub(crate) struct GetQuery {
    /// The longest side wanted, in pixels; any value outside [`VARIANTS`] is ignored.
    w: Option<u32>,
}

/// The longest sides of the reduced copies: few, because each one stays in cache.
const VARIANTS: [u32; 2] = [240, 1600];

/// Body of `POST …/media/scarica`: the URL of the external image to download.
#[derive(Deserialize)]
pub(crate) struct DownloadReq {
    /// The external image URL.
    url: String,
}

/// How long the app waits for an external image.
const DOWNLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// `POST /api/spaces/{s}/media/scarica` `{url}`: downloads an image from the internet (an
/// external image, left missing after an import or a paste) and saves it like an upload.
///
/// Only `http` and `https` URLs with a public host (no loopback, LAN or reserved ranges —
/// also after redirects and at DNS resolution), at most 50 MB and within
/// [`DOWNLOAD_TIMEOUT`]. Only in the app: the server makes no requests to addresses chosen
/// by its users. Returns the same shape as [`upload`]; failures surface as
/// `BAD_GATEWAY`/`download_failed` or `BAD_REQUEST` errors.
pub(crate) async fn download(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Json(req): Json<DownloadReq>,
) -> Result<Json<Uploaded>, ApiError> {
    use axum::http::StatusCode;
    if !st.core().allows_on(&actor, space, None, cs_core::Permission::ObjectEdit) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", cs_i18n::tr!("web-non-puoi-aggiungere-immagini-questo")));
    }
    let url = reqwest::Url::parse(req.url.trim()).map_err(|_| ApiError::bad_request(cs_i18n::tr!("web-indirizzo-non-valido")))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-scaricano-solo-indirizzi-http-https")));
    }
    let failed = |msg: String| ApiError::new(StatusCode::BAD_GATEWAY, "download_failed", msg);
    // Per le prove (un piccolo sito su 127.0.0.1): `SCRIVISTORIE_PROVA_IMMAGINI_LOCALI=1`.
    let local_ok = std::env::var_os("SCRIVISTORIE_PROVA_IMMAGINI_LOCALI").is_some();
    if host_is_local(&url) && !local_ok {
        return Err(ApiError::bad_request(cs_i18n::tr!("web-immagine-indirizzo-locale")));
    }
    // Solo indirizzi pubblici, anche dopo i redirect e al momento della connessione (un nome
    // che porta a un indirizzo locale): un'immagine in un testo importato non fa raggiungere
    // all'app il router di casa o un servizio sul computer (verifica delle correzioni del 30
    // novembre 2026, 4.2).
    let redirects = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= 5 || (host_is_local(attempt.url()) && !local_ok) {
            attempt.stop()
        } else {
            attempt.follow()
        }
    });
    let mut http = reqwest::Client::builder()
        .timeout(DOWNLOAD_TIMEOUT)
        .connect_timeout(std::time::Duration::from_secs(10))
        .redirect(redirects);
    if !local_ok {
        http = http.dns_resolver(std::sync::Arc::new(PublicOnly));
    }
    let http = http
        .user_agent(concat!("Scrivistorie/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| failed(e.to_string()))?;
    let host = url.host_str().unwrap_or_default().to_owned();
    let mut resp = http.get(url.clone()).send().await.map_err(|e| {
        failed(if e.is_timeout() { cs_i18n::tr!("web-non-ha-risposto-tempo", host = host) } else { cs_i18n::tr!("web-non-risponde", host = host) })
    })?;
    if !resp.status().is_success() {
        return Err(failed(cs_i18n::tr!("web-ha-risposto", host = host, v1 = resp.status())));
    }
    let max = cs_core::MEDIA_MAX_BYTES;
    let too_big = || failed(cs_i18n::tr!("web-immagine-troppo-grande-massimo-mb", v0 = max / (1024 * 1024)));
    if resp.content_length().is_some_and(|n| n > max as u64) {
        return Err(too_big());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| failed(cs_i18n::tr!("web-scaricamento-interrotto", host = host)))? {
        body.extend_from_slice(&chunk);
        if body.len() > max {
            return Err(too_big());
        }
    }
    let name = url.path_segments().and_then(|mut s| s.next_back()).and_then(percent_decoded_name);
    let core = st.core();
    let info = blocking(move || core.put_media(&actor, space, &body)).await?;
    Ok(Json(Uploaded { src: info.src, width: info.width, height: info.height, name, mime: info.kind.mime(), bytes: info.bytes }))
}

/// Whether an IP is a public internet address (not the computer, the LAN, or reserved ranges).
///
/// IPv4 loopback, private, link-local, unspecified, broadcast, documentation, multicast and
/// reserved ranges (including 0/8, the carrier network 100.64/10 and the test network
/// 198.18/15) are not public, nor are IPv6 loopback, unspecified, multicast, unique local and
/// link-local addresses; IPv4-mapped IPv6 addresses are decided as IPv4. Used to keep the
/// app from fetching images from the user's own network.
fn is_public(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
                || o[0] >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let s = v6.segments();
            !(v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Whether the URL's host is a non-public IP or `localhost` (the resolver can't see
/// addresses written as numbers).
///
/// Numeric hosts are decided with [`is_public`]; names are local when the host (ignoring a
/// trailing dot, case-insensitive) is `localhost` or ends with `.localhost`. A missing host
/// counts as local.
fn host_is_local(url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else { return true };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return !is_public(ip);
    }
    let d = host.trim_end_matches('.').to_ascii_lowercase();
    d == "localhost" || d.ends_with(".localhost")
}

/// A DNS resolver for the download client that only ever yields public addresses.
///
/// If nothing survives the filter the lookup fails with a localized "local address" error and
/// the request does not start (defense against a name that resolves to a local host).
struct PublicOnly;

/// Resolves names to public addresses only.
impl reqwest::dns::Resolve for PublicOnly {
    /// Resolves the name with the system resolver and keeps only the public addresses;
    /// fails with a localized error when nothing public is left.
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.filter(|a| is_public(a.ip())).collect();
            if addrs.is_empty() {
                return Err(cs_i18n::tr!("web-immagine-indirizzo-locale").into());
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

#[cfg(test)]
mod tests_indirizzi {
    use super::*;

    /// Non-public and public IPs are told apart, and local vs public hosts.
    #[test]
    fn solo_indirizzi_pubblici() {
        for ip in ["127.0.0.1", "10.0.0.1", "192.168.1.1", "172.16.0.1", "169.254.1.1", "0.0.0.0", "100.64.0.1", "::1", "fd00::1", "fe80::1", "::ffff:192.168.1.1"] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["93.184.216.34", "2606:2800:220:1:248:1893:25c8:1946"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for u in ["http://127.0.0.1:8080/a.png", "http://[::1]/a.png", "http://localhost/a.png", "http://foto.localhost/a.png", "http://192.168.1.1/a.png"] {
            assert!(host_is_local(&reqwest::Url::parse(u).unwrap()), "{u}");
        }
        assert!(!host_is_local(&reqwest::Url::parse("https://esempio.it/a.png").unwrap()));
    }
}

/// `GET /api/spaces/{s}/media/{file}`: the file — a resized variant when `?w=` is one of the
/// cacheable widths and the original is bigger, otherwise the original.
///
/// The response is immutable (`private, max-age=31536000, immutable`) because the file name
/// is the content's fingerprint; the MIME type comes from the stored kind, with
/// `X-Content-Type-Options: nosniff` and a sandboxing CSP so that a stored SVG cannot run
/// scripts or load other resources. Blocking work runs on the blocking pool.
pub(crate) async fn get(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, file)): Path<(Uuid, String)>,
    axum::extract::Query(q): axum::extract::Query<GetQuery>,
) -> Result<Response, ApiError> {
    let core = st.core();
    let variant = q.w.filter(|w| VARIANTS.contains(w));
    let (kind, bytes) = blocking(move || match variant {
        Some(w) => core.read_media_variant(&actor, space, &file, &w.to_string(), |bytes, kind| {
            let (out, ext) = cs_export::screen_copy(bytes, kind.extension(), w)?;
            Some((out, cs_store::MediaKind::from_extension(ext)?))
        }),
        None => core.read_media(&actor, space, &file),
    })
    .await?;
    let mut resp = bytes.into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind.mime()));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=31536000, immutable"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    // Un SVG aperto da solo non esegue script né carica altro.
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
    );
    Ok(resp)
}

/// Body of `POST …/media/copy`: the source space and file name of the image to copy.
#[derive(Deserialize)]
pub(crate) struct CopyReq {
    /// The space the image currently lives in.
    from: Uuid,
    /// The image's file name (its content fingerprint) in that space.
    file: String,
}

/// `POST /api/spaces/{s}/media/copy`: copies an image from another space into this one
/// (to paste text with images between spaces).
///
/// Returns the image's path within this space (`media/{file}`). Errors from `copy_media`
/// (permissions, missing source) propagate as `ApiError`s.
pub(crate) async fn copy(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Json(req): Json<CopyReq>,
) -> Result<impl IntoResponse, ApiError> {
    let core = st.core();
    let src = format!("media/{}", req.file);
    blocking(move || core.copy_media(&actor, req.from, space, &req.file)).await?;
    Ok(Json(serde_json::json!({ "src": src })))
}

/// `GET …/media/{file}/path`: the file's path on disk.
///
/// Looks up the media file through the core (with the caller's permissions) and returns its
/// full display path.
pub(crate) async fn path(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, file)): Path<(Uuid, String)>,
) -> Result<impl IntoResponse, ApiError> {
    let core = st.core();
    let p = blocking(move || core.media_file(&actor, space, &file)).await?;
    Ok(Json(serde_json::json!({ "path": p.display().to_string() })))
}

/// `POST …/media/{file}/reveal`: shows the file in its folder.
///
/// Resolves the file through the core (with the caller's permissions) and asks the
/// environment to reveal it (only meaningful on the user's own computer).
pub(crate) async fn reveal(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, file)): Path<(Uuid, String)>,
) -> Result<impl IntoResponse, ApiError> {
    let core = st.core();
    let p = blocking(move || core.media_file(&actor, space, &file)).await?;
    crate::routes::reveal_path(&st, p).await
}
