//! The HTTP side: `/ws`, `/rpc`, `/mcp`, the file routes and the built client.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as UrlPath, Request, State};
use axum::http::header::{
    ALLOW, AUTHORIZATION, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, HOST,
    ORIGIN,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};

use crate::error::{ApiError, Kind};
use crate::protocol::{User, UserKind};
use crate::room::{Cmd, Hub, Outbox, person};
use crate::rpc::{self, MAX_MESSAGE, Session};

/// An upload is at most this many bytes.
pub const MAX_UPLOAD: usize = 32 * 1024 * 1024;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

#[derive(Clone, Debug, Default)]
pub struct Config {
    /// Origins besides the server's own that may call it (the Vite dev
    /// server, for one), as `scheme://host:port`.
    pub allow_origins: Vec<String>,
    /// Serve the client from here instead of from the binary.
    pub static_dir: Option<PathBuf>,
}

#[derive(Clone)]
pub struct AppState {
    pub hub: Arc<Hub>,
    pub config: Arc<Config>,
}

pub fn router(hub: Arc<Hub>, config: Config) -> Router {
    let state = AppState {
        hub,
        config: Arc::new(config),
    };
    Router::new()
        .route("/ws", get(ws_upgrade))
        .route("/rpc", post(rpc_call))
        .route(
            "/mcp",
            post(crate::mcp::post).fallback(crate::mcp::not_allowed),
        )
        .route("/api/workbooks", post(upload))
        .route("/api/workbooks/{id}/download", get(download))
        .route(
            "/api/workbooks/{id}/versions/{version}/download",
            get(download_version),
        )
        .fallback(any(static_file))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

// --- Errors as HTTP answers ---

fn status_of(kind: Kind) -> StatusCode {
    match kind {
        Kind::ParseError | Kind::InvalidRequest | Kind::InvalidParams | Kind::BadFile => {
            StatusCode::BAD_REQUEST
        }
        Kind::MethodNotFound | Kind::NotFound => StatusCode::NOT_FOUND,
        Kind::Unauthorized => StatusCode::UNAUTHORIZED,
        Kind::Forbidden => StatusCode::FORBIDDEN,
        Kind::Conflict => StatusCode::CONFLICT,
        Kind::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        Kind::NotJoined | Kind::InvalidOp => StatusCode::UNPROCESSABLE_ENTITY,
        Kind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut response = (status, body.to_string()).into_response();
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

/// An error as the body of an HTTP answer: `{"error": {...}}`.
pub fn error_response(error: &ApiError) -> Response {
    let mut response = json_response(status_of(error.kind), &json!({ "error": error.to_json() }));
    if error.kind == Kind::Unauthorized {
        response
            .headers_mut()
            .insert("www-authenticate", HeaderValue::from_static("Bearer"));
    }
    response
}

// --- Who may call ---

fn is_guarded(path: &str) -> bool {
    path == "/ws" || path == "/rpc" || path == "/mcp" || path.starts_with("/api/")
}

/// Is a request from this `Origin` one the server answers? The server's own
/// origin (the same authority as the `Host` header) and those given with
/// `--allow-origin`.
fn origin_allowed(config: &Config, origin: &str, host: Option<&str>) -> bool {
    let origin = origin.trim_end_matches('/');
    if config
        .allow_origins
        .iter()
        .any(|allowed| allowed.trim_end_matches('/').eq_ignore_ascii_case(origin))
    {
        return true;
    }
    let authority = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"));
    match (authority, host) {
        (Some(authority), Some(host)) => authority.eq_ignore_ascii_case(host),
        _ => false,
    }
}

async fn guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if is_guarded(request.uri().path())
        && let Some(origin) = request.headers().get(ORIGIN)
    {
        let host = request.headers().get(HOST).and_then(|h| h.to_str().ok());
        let allowed = origin
            .to_str()
            .is_ok_and(|origin| origin_allowed(&state.config, origin, host));
        if !allowed {
            return error_response(&ApiError::forbidden(
                "requests from other sites are not answered",
            ));
        }
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    response
}

pub fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            let essence = v.split(';').next().unwrap_or("").trim();
            essence.eq_ignore_ascii_case("application/json")
        })
}

/// The bearer token of a request: `Ok(None)` without the header.
pub fn bearer(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    let Some(value) = headers.get(AUTHORIZATION) else {
        return Ok(None);
    };
    let value = value
        .to_str()
        .map_err(|_| ApiError::new(Kind::Unauthorized, "unreadable Authorization header"))?;
    match value.split_once(' ') {
        Some((scheme, token)) if scheme.eq_ignore_ascii_case("bearer") => {
            Ok(Some(token.trim().to_owned()))
        }
        _ => Err(ApiError::new(Kind::Unauthorized, "expected a Bearer token")),
    }
}

/// The body of a request, at most `limit` bytes. A body that says it is
/// larger is refused before any of it is read.
pub async fn body_bytes(request: Request, limit: usize) -> Result<Bytes, ApiError> {
    let too_large = || ApiError::new(Kind::TooLarge, format!("a body is at most {limit} bytes"));
    if let Some(length) = request
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
        && length > limit
    {
        return Err(too_large());
    }
    to_bytes(request.into_body(), limit)
        .await
        .map_err(|_| too_large())
}

// --- /rpc ---

async fn rpc_call(State(state): State<AppState>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    if !is_json(&parts.headers) {
        return error_response(&ApiError::new(
            Kind::InvalidRequest,
            "Content-Type must be application/json",
        ));
    }
    let mut session = match http_session(&state.hub, &parts.headers).await {
        Ok(session) => session,
        Err(error) => return error_response(&error),
    };
    let request = Request::from_parts(parts, body);
    let bytes = match body_bytes(request, MAX_MESSAGE).await {
        Ok(bytes) => bytes,
        Err(error) => return error_response(&error),
    };
    match rpc::handle_message(&state.hub, &mut session, &bytes).await {
        Some(answer) => json_response(StatusCode::OK, &answer),
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(rpc::percent_decode)
}

async fn http_session(hub: &Arc<Hub>, headers: &HeaderMap) -> Result<Session, ApiError> {
    if let Some(secret) = bearer(headers)? {
        let token = hub.authenticate(&secret).await?;
        return Ok(Session::http(rpc::token_user(&token), Some(token)));
    }
    let client = header_text(headers, "x-aster-client");
    let name = header_text(headers, "x-aster-name");
    let user = match (client, name) {
        (None, None) => User {
            id: crate::ids::user_id("http"),
            name: "HTTP".to_owned(),
            color: crate::ids::color_of(&crate::ids::user_id("http")).to_owned(),
            kind: UserKind::Person,
        },
        (client, name) => {
            let client = client.unwrap_or_else(|| "http".to_owned());
            if client != "http" && !crate::ids::is_plain_id(&client) {
                return Err(ApiError::params(
                    "X-Aster-Client is 16 to 64 characters of letters, digits, _ and -",
                ));
            }
            let name = match name {
                Some(name) => rpc::clean_name(&name)
                    .ok_or_else(|| ApiError::params("X-Aster-Name is 1 to 40 characters"))?,
                None => "HTTP".to_owned(),
            };
            person(&client, &name)
        }
    };
    Ok(Session::http(user, None))
}

// --- /ws ---

async fn ws_upgrade(State(state): State<AppState>, upgrade: WebSocketUpgrade) -> Response {
    // A message over 4 MiB is answered with an error; the transport's own
    // limit is above it, and closes the connection.
    upgrade
        .max_message_size(MAX_MESSAGE * 2)
        .max_frame_size(MAX_MESSAGE * 2)
        .on_upgrade(move |socket| connection(state.hub, socket))
}

/// More than this many messages in a second, for this many seconds in a
/// row, is a flood.
const FLOOD_PER_SECOND: u32 = 200;
const FLOOD_SECONDS: u32 = 3;

async fn connection(hub: Arc<Hub>, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let (out, mut queue) = Outbox::new();
    let kick = out.kick.clone();
    let mut session = Session::websocket(hub.next_conn(), out.clone());
    let writer = tokio::spawn(async move {
        while let Some(text) = queue.recv().await {
            if sink
                .send(Message::Text(text.as_ref().to_owned().into()))
                .await
                .is_err()
            {
                return;
            }
        }
        let _ = sink
            .send(Message::Close(Some(CloseFrame {
                code: 1001,
                reason: "going away".into(),
            })))
            .await;
    });
    let (mut window, mut count, mut hot) = (Instant::now(), 0u32, 0u32);
    loop {
        let frame = tokio::select! {
            frame = stream.next() => frame,
            _ = kick.notified() => break,
        };
        let text: Vec<u8> = match frame {
            Some(Ok(Message::Text(text))) => text.as_bytes().to_vec(),
            Some(Ok(Message::Binary(_))) => {
                let answer = rpc::error_message(
                    Value::Null,
                    &ApiError::new(Kind::InvalidRequest, "messages are text frames"),
                );
                if !out.push(answer.to_string().into()) {
                    break;
                }
                continue;
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
        };
        if window.elapsed() >= Duration::from_secs(1) {
            hot = if count > FLOOD_PER_SECOND { hot + 1 } else { 0 };
            window = Instant::now();
            count = 0;
        }
        count += 1;
        if hot >= FLOOD_SECONDS || (hot > 0 && count > FLOOD_PER_SECOND * 4) {
            break;
        }
        if let Some(answer) = rpc::handle_message(&hub, &mut session, &text).await
            && !out.push(answer.to_string().into())
        {
            break;
        }
    }
    if let Some(workbook) = session.joined.take() {
        hub.tell_open(&workbook, Cmd::Leave { conn: session.conn })
            .await;
    }
    drop(out);
    drop(session);
    // Let what is queued go out, but not for long.
    let _ = tokio::time::timeout(Duration::from_millis(500), writer).await;
}

// --- Files ---

fn bad_name_char(c: char) -> bool {
    c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

fn xlsx_response(title: &str, bytes: Vec<u8>) -> Response {
    let stem: String = title.chars().filter(|c| !bad_name_char(*c)).collect();
    let stem = stem.trim();
    let stem = if stem.is_empty() { "workbook" } else { stem };
    let ascii: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let disposition = format!(
        "attachment; filename=\"{ascii}.xlsx\"; filename*=UTF-8''{}.xlsx",
        rpc::percent_encode(stem)
    );
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static(
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
    );
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(CONTENT_DISPOSITION, value);
    }
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// A call to a file route may bring a token; it then reaches only its own
/// workbook.
async fn file_caller(
    hub: &Arc<Hub>,
    headers: &HeaderMap,
    workbook: Option<&str>,
) -> Result<(), ApiError> {
    let Some(secret) = bearer(headers)? else {
        return Ok(());
    };
    let token = hub.authenticate(&secret).await?;
    if workbook != Some(token.workbook.as_str()) {
        return Err(ApiError::forbidden(
            "this token belongs to another workbook",
        ));
    }
    Ok(())
}

async fn upload(State(state): State<AppState>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = file_caller(&state.hub, &parts.headers, None).await {
        return error_response(&error);
    }
    let title = header_text(&parts.headers, "x-aster-title");
    let bytes = match body_bytes(Request::from_parts(parts, body), MAX_UPLOAD).await {
        Ok(bytes) => bytes,
        Err(error) => return error_response(&error),
    };
    if bytes.is_empty() {
        return error_response(&ApiError::new(Kind::BadFile, "the body is empty"));
    }
    match state.hub.create_workbook(title, Some(bytes.to_vec())).await {
        Ok(row) => json_response(
            StatusCode::OK,
            &json!({ "workbook": crate::room::Hub::summary(&row) }),
        ),
        Err(error) => error_response(&error),
    }
}

async fn download(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(error) = file_caller(&state.hub, &headers, Some(&id)).await {
        return error_response(&error);
    }
    match state.hub.download(&id).await {
        Ok((title, bytes)) => xlsx_response(&title, bytes),
        Err(error) => error_response(&error),
    }
}

async fn download_version(
    State(state): State<AppState>,
    UrlPath((id, version)): UrlPath<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if let Err(error) = file_caller(&state.hub, &headers, Some(&id)).await {
        return error_response(&error);
    }
    match state.hub.download_version(&id, &version).await {
        Ok((title, bytes)) => xlsx_response(&title, bytes),
        Err(error) => error_response(&error),
    }
}

// --- The client ---

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

fn file_response(path: &str, bytes: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type(path)));
    // Built assets carry a hash in their name and never change; the page
    // that names them must always be fetched again.
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else if path == "index.html" {
        "no-cache"
    } else {
        "public, max-age=3600"
    };
    headers.insert(CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}

/// A path under the static folder, if the request names a file there and
/// nothing leads outside it.
fn safe_path(root: &Path, request_path: &str) -> Option<PathBuf> {
    let relative = request_path.trim_start_matches('/');
    let mut path = root.to_path_buf();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    let real = path.canonicalize().ok()?;
    real.starts_with(root.canonicalize().ok()?).then_some(real)
}

async fn static_file(State(state): State<AppState>, request: Request) -> Response {
    let path = request.uri().path().to_owned();
    if request.method() != Method::GET && request.method() != Method::HEAD {
        let mut response = StatusCode::METHOD_NOT_ALLOWED.into_response();
        response
            .headers_mut()
            .insert(ALLOW, HeaderValue::from_static("GET, HEAD"));
        return response;
    }
    if path.starts_with("/api/") || path == "/ws" || path == "/rpc" || path == "/mcp" {
        return error_response(&ApiError::not_found("no such route"));
    }
    let name = path.trim_start_matches('/').to_owned();
    if let Some(root) = state.config.static_dir.clone() {
        let found = tokio::task::spawn_blocking(move || {
            let candidate = if name.is_empty() {
                None
            } else {
                safe_path(&root, &name)
            };
            let file = candidate
                .filter(|p| p.is_file())
                .map(|p| (name.clone(), p))
                .or_else(|| {
                    // Unknown paths are the client's own routes.
                    let index = root.join("index.html");
                    index.is_file().then(|| ("index.html".to_owned(), index))
                });
            file.and_then(|(name, path)| std::fs::read(path).ok().map(|bytes| (name, bytes)))
        })
        .await
        .ok()
        .flatten();
        return match found {
            Some((name, bytes)) => file_response(&name, bytes),
            None => error_response(&ApiError::not_found("no such file")),
        };
    }
    let lookup = |wanted: &str| {
        embedded::FILES
            .iter()
            .find(|(n, _)| *n == wanted)
            .map(|(_, b)| *b)
    };
    match lookup(&name) {
        Some(bytes) if !name.is_empty() => file_response(&name, bytes.to_vec()),
        _ => match lookup("index.html") {
            Some(bytes) => file_response("index.html", bytes.to_vec()),
            None => error_response(&ApiError::not_found("no client")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(allow: &[&str]) -> Config {
        Config {
            allow_origins: allow.iter().map(|s| (*s).to_owned()).collect(),
            static_dir: None,
        }
    }

    #[test]
    fn only_the_servers_own_origin_and_those_allowed_pass() {
        let c = config(&["http://localhost:5173"]);
        assert!(origin_allowed(
            &c,
            "http://127.0.0.1:8787",
            Some("127.0.0.1:8787")
        ));
        assert!(origin_allowed(
            &c,
            "https://Office.Example",
            Some("office.example")
        ));
        assert!(origin_allowed(
            &c,
            "http://localhost:5173",
            Some("127.0.0.1:8787")
        ));
        assert!(origin_allowed(
            &c,
            "http://localhost:5173/",
            Some("127.0.0.1:8787")
        ));
        assert!(!origin_allowed(
            &c,
            "http://evil.example",
            Some("127.0.0.1:8787")
        ));
        assert!(!origin_allowed(
            &c,
            "http://127.0.0.1:9999",
            Some("127.0.0.1:8787")
        ));
        assert!(!origin_allowed(&c, "null", Some("127.0.0.1:8787")));
        assert!(!origin_allowed(&c, "http://127.0.0.1:8787", None));
        assert!(!origin_allowed(
            &c,
            "ftp://127.0.0.1:8787",
            Some("127.0.0.1:8787")
        ));
    }

    #[test]
    fn paths_that_lead_out_of_the_folder_are_not_served() {
        let root = std::env::temp_dir();
        assert!(safe_path(&root, "../etc/passwd").is_none());
        assert!(safe_path(&root, "a/../../b").is_none());
        assert!(safe_path(&root, "/definitely-missing-file.txt").is_none());
    }
}
