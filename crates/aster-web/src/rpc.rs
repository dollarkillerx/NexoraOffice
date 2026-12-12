//! JSON-RPC: the envelope, and the one function that every carrier (the
//! WebSocket, `POST /rpc`) calls to run a method.

use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::error::{ApiError, ApiResult, Kind};
use crate::ids::{color_of, is_plain_id};
use crate::protocol::{
    ApplyParams, CellsParams, CreateParams, CreateResult, Empty, HelloParams, HelloResult,
    HistoryParams, InfoParams, InfoResult, ListResult, PresenceParams, RenameParams, Scope,
    SeqResult, ServerInfo, TokenCreateParams, TokenCreateResult, TokenListResult,
    TokenRevokeParams, UndoParams, User, UserKind, VersionCreateParams, VersionCreateResult,
    VersionListResult, VersionRestoreParams, WorkbookParam,
};
use crate::room::{Caller, Cmd, Hub, Outbox, clean_title, person};
use crate::store::TokenRow;

/// The most a message may be, in bytes.
pub const MAX_MESSAGE: usize = 4 * 1024 * 1024;

/// Who is calling and over what.
pub struct Session {
    pub conn: u64,
    /// The way to send this connection notifications: only a WebSocket has
    /// one.
    pub out: Option<Outbox>,
    pub user: Option<User>,
    pub token: Option<TokenRow>,
    pub joined: Option<String>,
}

impl Session {
    pub fn websocket(conn: u64, out: Outbox) -> Self {
        Self {
            conn,
            out: Some(out),
            user: None,
            token: None,
            joined: None,
        }
    }

    pub fn http(user: User, token: Option<TokenRow>) -> Self {
        Self {
            conn: 0,
            out: None,
            user: Some(user),
            token,
            joined: None,
        }
    }

    fn caller(&self) -> ApiResult<Caller> {
        let user = self
            .user
            .clone()
            .ok_or_else(|| ApiError::new(Kind::Unauthorized, "call session.hello first"))?;
        Ok(Caller {
            ai: self.token.is_some(),
            user,
        })
    }

    /// May this caller touch `workbook`, and change it if `edit`?
    fn allow(&self, workbook: &str, edit: bool) -> ApiResult<()> {
        if let Some(token) = &self.token {
            if token.workbook != workbook {
                return Err(ApiError::forbidden(
                    "this token belongs to another workbook",
                ));
            }
            if edit && token.scope != Scope::Edit {
                return Err(ApiError::forbidden("this token is read-only"));
            }
        }
        Ok(())
    }

    fn people_only(&self) -> ApiResult<()> {
        if self.token.is_some() {
            return Err(ApiError::forbidden("a token cannot do this"));
        }
        Ok(())
    }
}

fn params<T: DeserializeOwned>(value: Value) -> ApiResult<T> {
    let value = if value.is_null() { json!({}) } else { value };
    serde_json::from_value(value).map_err(|e| ApiError::params(e.to_string()))
}

fn result<T: Serialize>(value: T) -> ApiResult<Value> {
    serde_json::to_value(value).map_err(ApiError::internal)
}

fn op_id(text: &str) -> ApiResult<()> {
    if is_plain_id(text) {
        Ok(())
    } else {
        Err(ApiError::params(
            "op_id is 16 to 64 characters of letters, digits, _ and -",
        ))
    }
}

/// A display name: control characters out, trimmed, 1 to 40 characters.
pub fn clean_name(text: &str) -> Option<String> {
    clean_title(text).filter(|n| n.chars().count() <= 40)
}

/// Run one method.
pub async fn dispatch(
    hub: &Arc<Hub>,
    session: &mut Session,
    method: &str,
    value: Value,
) -> ApiResult<Value> {
    let websocket = session.out.is_some();
    if method.starts_with("session.") {
        if !websocket {
            return Err(ApiError::new(
                Kind::NotJoined,
                "session methods need a WebSocket",
            ));
        }
        return session_method(hub, session, method, value).await;
    }
    if session.user.is_none() {
        return Err(ApiError::new(
            Kind::Unauthorized,
            "call session.hello first",
        ));
    }
    match method {
        "workbook.list" => {
            session.people_only()?;
            params::<Empty>(value)?;
            result(ListResult {
                workbooks: hub.workbooks().await?,
            })
        }
        "workbook.create" => {
            session.people_only()?;
            let p: CreateParams = params(value)?;
            let row = hub.create_workbook(p.title, None).await?;
            result(CreateResult {
                workbook: Hub::summary(&row),
            })
        }
        "workbook.rename" => {
            session.people_only()?;
            let p: RenameParams = params(value)?;
            hub.rename(&p.workbook, &p.title).await?;
            result(Empty {})
        }
        "workbook.info" => {
            let p: InfoParams = params(value)?;
            session.allow(&p.workbook, false)?;
            result(InfoResult {
                info: hub.info(&p.workbook, p.version).await?,
            })
        }
        "sheet.cells" => {
            let p: CellsParams = params(value)?;
            session.allow(&p.workbook, false)?;
            result(hub.cells(&p.workbook, p.sheet, p.range, p.version).await?)
        }
        "op.apply" => {
            let p: ApplyParams = params(value)?;
            session.allow(&p.workbook, true)?;
            op_id(&p.op_id)?;
            let seq = hub
                .apply(&p.workbook, &session.caller()?, &p.op_id, p.base_seq, p.op)
                .await?;
            result(SeqResult { seq })
        }
        "op.undo" | "op.redo" => {
            let p: UndoParams = params(value)?;
            session.allow(&p.workbook, true)?;
            op_id(&p.op_id)?;
            let seq = hub
                .undo(
                    &p.workbook,
                    &session.caller()?,
                    &p.op_id,
                    method == "op.undo",
                )
                .await?;
            result(SeqResult { seq })
        }
        "version.list" => {
            let p: WorkbookParam = params(value)?;
            session.allow(&p.workbook, false)?;
            result(VersionListResult {
                versions: hub.versions(&p.workbook).await?,
            })
        }
        "version.create" => {
            let p: VersionCreateParams = params(value)?;
            session.allow(&p.workbook, true)?;
            let version = hub
                .create_version(&p.workbook, &session.caller()?, &p.name)
                .await?;
            result(VersionCreateResult { version })
        }
        "version.restore" => {
            session.people_only()?;
            let p: VersionRestoreParams = params(value)?;
            let seq = hub
                .restore(&p.workbook, &session.caller()?, &p.version)
                .await?;
            result(SeqResult { seq })
        }
        "history.list" => {
            let p: HistoryParams = params(value)?;
            session.allow(&p.workbook, false)?;
            result(hub.history(&p.workbook, p.before_seq, p.limit).await?)
        }
        "token.list" => {
            session.people_only()?;
            let p: WorkbookParam = params(value)?;
            result(TokenListResult {
                tokens: hub.tokens(&p.workbook).await?,
            })
        }
        "token.create" => {
            session.people_only()?;
            let p: TokenCreateParams = params(value)?;
            let (token, secret) = hub.create_token(&p.workbook, &p.name, p.scope).await?;
            result(TokenCreateResult { token, secret })
        }
        "token.revoke" => {
            session.people_only()?;
            let p: TokenRevokeParams = params(value)?;
            hub.revoke_token(&p.workbook, &p.token).await?;
            result(Empty {})
        }
        _ => Err(ApiError::new(
            Kind::MethodNotFound,
            format!("no method {method}"),
        )),
    }
}

async fn session_method(
    hub: &Arc<Hub>,
    session: &mut Session,
    method: &str,
    value: Value,
) -> ApiResult<Value> {
    if method == "session.hello" {
        let p: HelloParams = params(value)?;
        if !is_plain_id(&p.client_id) {
            return Err(ApiError::params(
                "client_id is 16 to 64 characters of letters, digits, _ and -",
            ));
        }
        let name =
            clean_name(&p.name).ok_or_else(|| ApiError::params("name is 1 to 40 characters"))?;
        let user = person(&p.client_id, &name);
        session.user = Some(user.clone());
        if let Some(workbook) = &session.joined {
            hub.tell_open(
                workbook,
                Cmd::RenameUser {
                    conn: session.conn,
                    user: user.clone(),
                },
            )
            .await;
        }
        return result(HelloResult {
            user,
            server: ServerInfo {
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
        });
    }
    let user = session
        .user
        .clone()
        .ok_or_else(|| ApiError::new(Kind::Unauthorized, "call session.hello first"))?;
    match method {
        "session.join" => {
            let p: WorkbookParam = params(value)?;
            let out = session
                .out
                .clone()
                .ok_or_else(|| ApiError::new(Kind::NotJoined, "no WebSocket"))?;
            if let Some(old) = session.joined.take() {
                hub.tell_open(&old, Cmd::Leave { conn: session.conn }).await;
            }
            let conn = session.conn;
            let joined = hub
                .ask(&p.workbook, |reply| Cmd::Join {
                    conn,
                    user: user.clone(),
                    out: out.clone(),
                    reply,
                })
                .await?;
            session.joined = Some(p.workbook);
            result(joined)
        }
        "session.leave" => {
            params::<Empty>(value)?;
            if let Some(old) = session.joined.take() {
                hub.tell_open(&old, Cmd::Leave { conn: session.conn }).await;
            }
            result(Empty {})
        }
        "session.presence" => {
            let p: PresenceParams = params(value)?;
            let workbook = session
                .joined
                .clone()
                .ok_or_else(|| ApiError::new(Kind::NotJoined, "join a workbook first"))?;
            hub.tell_open(
                &workbook,
                Cmd::Presence {
                    conn: session.conn,
                    params: p,
                },
            )
            .await;
            result(Empty {})
        }
        _ => Err(ApiError::new(
            Kind::MethodNotFound,
            format!("no method {method}"),
        )),
    }
}

/// The user a bearer token stands for.
pub fn token_user(token: &TokenRow) -> User {
    User {
        id: token.id.clone(),
        name: token.name.clone(),
        color: color_of(&token.id).to_owned(),
        kind: UserKind::Ai,
    }
}

// --- The envelope ---

pub fn error_message(id: Value, error: &ApiError) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": error.to_json() })
}

pub fn result_message(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// Handle one message: the text of a request in, the text of the answer
/// out (none for a notification). Garbage is answered, never dropped.
pub async fn handle_message(hub: &Arc<Hub>, session: &mut Session, text: &[u8]) -> Option<Value> {
    if text.len() > MAX_MESSAGE {
        return Some(error_message(
            Value::Null,
            &ApiError::new(Kind::TooLarge, "a message is at most 4 MiB"),
        ));
    }
    let message: Value = match serde_json::from_slice(text) {
        Ok(message) => message,
        Err(error) => {
            return Some(error_message(
                Value::Null,
                &ApiError::new(Kind::ParseError, format!("parse error: {error}")),
            ));
        }
    };
    let invalid =
        |id: Value, why: &str| Some(error_message(id, &ApiError::new(Kind::InvalidRequest, why)));
    let Some(object) = message.as_object() else {
        return invalid(
            Value::Null,
            "a request is a JSON object (batches are not supported)",
        );
    };
    let id = match object.get("id") {
        None => None,
        Some(id @ (Value::String(_) | Value::Number(_))) => Some(id.clone()),
        Some(_) => return invalid(Value::Null, "id is a string or a number"),
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return invalid(id.unwrap_or(Value::Null), "jsonrpc must be \"2.0\"");
    }
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        // A response from the client, or a request without a method.
        if object.contains_key("result") || object.contains_key("error") {
            return None;
        }
        return invalid(id.unwrap_or(Value::Null), "method is missing");
    };
    // No method of ours is a notification.
    let id = id?;
    let params = object.get("params").cloned().unwrap_or(Value::Null);
    if !(params.is_null() || params.is_object()) {
        return Some(error_message(
            id,
            &ApiError::params("params must be an object"),
        ));
    }
    Some(match dispatch(hub, session, method, params).await {
        Ok(result) => result_message(id, result),
        Err(error) => error_message(id, &error),
    })
}

// --- Percent encoding of header values ---

pub fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_coding_round_trips_text_of_any_script() {
        for text in ["Budget 2026", "予算 / 計画 #1", "Ünï \"x\"", ""] {
            assert_eq!(percent_decode(&percent_encode(text)).as_deref(), Some(text));
        }
        assert_eq!(percent_decode("%E4%BA%88").as_deref(), Some("予"));
        assert_eq!(percent_decode("%zz"), None);
        assert_eq!(percent_decode("%4"), None);
        assert_eq!(percent_decode("%FF"), None);
    }

    #[test]
    fn names_are_trimmed_and_limited() {
        assert_eq!(clean_name("  Ann \n").as_deref(), Some("Ann"));
        assert_eq!(clean_name("   "), None);
        assert_eq!(clean_name(&"x".repeat(41)), None);
        assert!(clean_name(&"x".repeat(40)).is_some());
    }
}
