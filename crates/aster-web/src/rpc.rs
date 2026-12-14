//! JSON-RPC: the envelope, and the one function that every carrier (the
//! WebSocket, `POST /rpc`) calls to run a method.
//!
//! [`METHODS`] says what each method needs of its caller; [`dispatch`]
//! holds every call to it before the method itself runs.

use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::access::{Identity, RoleCell};
use crate::error::{ApiError, ApiResult, Kind, forbidden};
use crate::http::Config;
use crate::ids::is_plain_id;
use crate::protocol::{
    ApplyParams, CellsParams, CreateParams, DocKind, DocParam, DocResult, Empty, HelloParams,
    HelloResult, HistoryParams, InfoParams, InfoResult, ListResult, RenameParams, Role, SeqResult,
    SheetPresence, TextChangesParams, TextPresence, TextReadParams, TokenCreateParams,
    TokenCreateResult, TokenListResult, TokenRevokeParams, UndoParams, VersionCreateParams,
    VersionCreateResult, VersionListResult, VersionRestoreParams, Where,
};
use crate::room::{Cmd, Hub, Outbox, clean_title};

/// The most a message may be, in bytes.
pub const MAX_MESSAGE: usize = 4 * 1024 * 1024;

/// What a method needs of its caller (`protocol.md`, section 4, "Sharing").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// Nothing: it works without a session.
    Open,
    /// A person: an account or a guest, not a token.
    Person,
    /// An account.
    Account,
    /// An administrator.
    Admin,
    /// A role on the document named by the `doc` parameter.
    Doc(Access),
}

/// How much of a doc a method needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Any role.
    Read,
    /// `edit` or `owner`.
    Write,
    /// `edit` or `owner`, and not an AI token.
    WriteByPerson,
    /// `edit` or `owner`, and an account.
    WriteByAccount,
    /// `owner`.
    Owner,
}

/// Every method and what it needs. A method that is not here does not
/// exist.
pub const METHODS: &[(&str, Needs)] = &[
    ("session.hello", Needs::Person),
    ("session.join", Needs::Doc(Access::Read)),
    ("session.leave", Needs::Person),
    ("session.presence", Needs::Person),
    ("auth.me", Needs::Open),
    ("auth.setup", Needs::Open),
    ("auth.login", Needs::Open),
    ("auth.logout", Needs::Person),
    ("auth.guest", Needs::Open),
    ("auth.change_password", Needs::Account),
    ("auth.update_profile", Needs::Account),
    ("account.list", Needs::Admin),
    ("account.create", Needs::Admin),
    ("account.update", Needs::Admin),
    ("account.set_password", Needs::Admin),
    ("share.list", Needs::Doc(Access::Owner)),
    ("share.add", Needs::Doc(Access::Owner)),
    ("share.remove", Needs::Doc(Access::Owner)),
    ("share.link_create", Needs::Doc(Access::Owner)),
    ("share.link_update", Needs::Doc(Access::Owner)),
    ("share.link_revoke", Needs::Doc(Access::Owner)),
    ("share.peek", Needs::Open),
    ("share.open", Needs::Person),
    ("doc.list", Needs::Person),
    ("doc.create", Needs::Account),
    ("doc.get", Needs::Doc(Access::Read)),
    ("doc.rename", Needs::Doc(Access::WriteByPerson)),
    ("workbook.info", Needs::Doc(Access::Read)),
    ("sheet.cells", Needs::Doc(Access::Read)),
    ("text.read", Needs::Doc(Access::Read)),
    ("text.changes", Needs::Doc(Access::Read)),
    ("writer.info", Needs::Doc(Access::Read)),
    ("writer.blocks", Needs::Doc(Access::Read)),
    ("slides.info", Needs::Doc(Access::Read)),
    ("slides.read", Needs::Doc(Access::Read)),
    ("op.apply", Needs::Doc(Access::Write)),
    ("op.undo", Needs::Doc(Access::Write)),
    ("op.redo", Needs::Doc(Access::Write)),
    ("version.list", Needs::Doc(Access::Read)),
    ("version.create", Needs::Doc(Access::Write)),
    ("version.restore", Needs::Doc(Access::WriteByPerson)),
    ("history.list", Needs::Doc(Access::Read)),
    ("token.list", Needs::Doc(Access::WriteByAccount)),
    ("token.create", Needs::Doc(Access::WriteByAccount)),
    ("token.revoke", Needs::Doc(Access::WriteByAccount)),
];

pub fn needs(method: &str) -> Option<Needs> {
    METHODS
        .iter()
        .find(|(name, _)| *name == method)
        .map(|(_, needs)| *needs)
}

/// The doc a connection has joined, and the connection's copy of its
/// role there. The room keeps the copy up to date, so the calls that come
/// often need no lookup.
pub struct Joined {
    pub doc: String,
    pub kind: DocKind,
    pub role: RoleCell,
}

/// What a call asks the carrier to do with the session cookie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CookieOut {
    Nothing,
    /// Give the browser this session value.
    Set(String),
    Clear,
}

/// Who is calling and over what.
pub struct Session {
    pub conn: u64,
    /// The way to send this connection notifications: only a WebSocket has
    /// one.
    pub out: Option<Outbox>,
    pub identity: Option<Identity>,
    /// A WebSocket must say `session.hello` before anything else.
    pub said_hello: bool,
    pub joined: Option<Joined>,
    pub config: Arc<Config>,
    pub cookie: CookieOut,
}

impl Session {
    pub fn websocket(
        conn: u64,
        out: Outbox,
        identity: Option<Identity>,
        config: Arc<Config>,
    ) -> Self {
        Self {
            conn,
            out: Some(out),
            identity,
            said_hello: false,
            joined: None,
            config,
            cookie: CookieOut::Nothing,
        }
    }

    pub fn http(identity: Option<Identity>, config: Arc<Config>) -> Self {
        Self {
            conn: 0,
            out: None,
            identity,
            said_hello: true,
            joined: None,
            config,
            cookie: CookieOut::Nothing,
        }
    }

    /// The caller, who must be known.
    pub fn who(&self) -> ApiResult<&Identity> {
        self.identity
            .as_ref()
            .ok_or_else(|| ApiError::unauthorized("sign in first"))
    }

    /// The caller's role on a doc. On a connection that has joined it,
    /// that is what the room last told the connection; otherwise it is
    /// looked up.
    pub async fn role_on(&self, hub: &Hub, doc: &str) -> ApiResult<Option<Role>> {
        if let Some(joined) = &self.joined
            && joined.doc == doc
        {
            return Ok(joined.role.get());
        }
        hub.role_on(self.who()?, doc).await
    }
}

fn params<T: DeserializeOwned>(value: Value) -> ApiResult<T> {
    let value = if value.is_null() { json!({}) } else { value };
    serde_json::from_value(value).map_err(|e| ApiError::params(e.to_string()))
}

pub fn result<T: Serialize>(value: T) -> ApiResult<Value> {
    serde_json::to_value(value).map_err(ApiError::internal)
}

pub fn parse_params<T: DeserializeOwned>(value: Value) -> ApiResult<T> {
    params(value)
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

/// The doc a call names, before its other parameters are read.
fn doc_of(value: &Value) -> ApiResult<&str> {
    value
        .get("doc")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::params("doc is needed and is a doc id"))
}

/// Hold a call to what its method needs of a doc. No role at all is
/// `not_found`, whatever the method.
async fn allow(hub: &Hub, session: &Session, doc: &str, access: Access) -> ApiResult<Role> {
    let who = session.who()?;
    let Some(role) = session.role_on(hub, doc).await? else {
        return Err(ApiError::not_found(format!("no doc {doc}")));
    };
    let account_only = || {
        ApiError::forbidden_because(
            forbidden::ACCOUNT_ONLY,
            "only accounts may do this, not guests or AI tokens",
        )
    };
    let read_only = || {
        ApiError::forbidden_because(
            forbidden::READ_ONLY,
            if who.is_token() {
                "this token is read-only"
            } else {
                "you may only read this doc"
            },
        )
    };
    match access {
        Access::Read => {}
        Access::Write => {
            if role < Role::Edit {
                return Err(read_only());
            }
        }
        Access::WriteByPerson => {
            if who.is_token() {
                return Err(account_only());
            }
            if role < Role::Edit {
                return Err(read_only());
            }
        }
        Access::WriteByAccount => {
            if who.account().is_none() {
                return Err(account_only());
            }
            if role < Role::Edit {
                return Err(read_only());
            }
        }
        Access::Owner => {
            if role != Role::Owner {
                return Err(ApiError::forbidden_because(
                    forbidden::OWNER_ONLY,
                    "only the owner may do this",
                ));
            }
        }
    }
    Ok(role)
}

/// Run one method.
pub async fn dispatch(
    hub: &Arc<Hub>,
    session: &mut Session,
    method: &str,
    value: Value,
) -> ApiResult<Value> {
    let websocket = session.out.is_some();
    let no_method = || ApiError::new(Kind::MethodNotFound, format!("no method {method}"));
    if method.starts_with("session.") && !websocket {
        return Err(ApiError::new(
            Kind::NotJoined,
            "session methods need a WebSocket",
        ));
    }
    // A socket speaks only after `session.hello`, and `session.hello`
    // needs a session.
    if websocket && method != "session.hello" && !session.said_hello {
        return Err(ApiError::unauthorized("call session.hello first"));
    }
    let Some(needs) = needs(method) else {
        // Not even the list of methods is for those who have not signed in.
        session.who()?;
        return Err(no_method());
    };
    // Signing in and accounts are for plain HTTP: they set the cookie and
    // carry passwords.
    if websocket && (method.starts_with("auth.") || method.starts_with("account.")) {
        return Err(no_method());
    }
    if needs != Needs::Open {
        session.who()?;
    }
    if let Some(Identity::Account { account, .. }) = &session.identity
        && account.must_change_password
        && !matches!(method, "auth.me" | "auth.change_password" | "auth.logout")
    {
        return Err(ApiError::forbidden_because(
            forbidden::PASSWORD_CHANGE_REQUIRED,
            "the password must be changed first",
        ));
    }
    match needs {
        Needs::Open => {}
        Needs::Person => {
            if session.who()?.is_token() {
                return Err(ApiError::forbidden_because(
                    forbidden::ACCOUNT_ONLY,
                    "an AI token cannot do this",
                ));
            }
        }
        Needs::Account => {
            if session.who()?.account().is_none() {
                return Err(ApiError::forbidden_because(
                    forbidden::ACCOUNT_ONLY,
                    "only accounts may do this, not guests or AI tokens",
                ));
            }
        }
        Needs::Admin => {
            if !session.who()?.account().is_some_and(|a| a.admin) {
                return Err(ApiError::forbidden_because(
                    forbidden::ADMIN_ONLY,
                    "only administrators may do this",
                ));
            }
        }
        Needs::Doc(access) => {
            // Joining looks the role up in the room, in its own order.
            if method != "session.join" {
                let doc = doc_of(&value)?.to_owned();
                allow(hub, session, &doc, access).await?;
            }
        }
    }
    if method.starts_with("session.") {
        return session_method(hub, session, method, value).await;
    }
    if method.starts_with("auth.") {
        return crate::accounts::auth_method(hub, session, method, value).await;
    }
    if method.starts_with("account.") {
        return crate::accounts::account_method(hub, session, method, value).await;
    }
    if method.starts_with("share.") {
        return crate::sharing::share_method(hub, session, method, value).await;
    }
    doc_method(hub, session, method, value).await
}

async fn doc_method(
    hub: &Arc<Hub>,
    session: &mut Session,
    method: &str,
    value: Value,
) -> ApiResult<Value> {
    let who = session.who()?.clone();
    match method {
        "doc.list" => {
            params::<Empty>(value)?;
            result(ListResult {
                docs: hub.docs_for(&who).await?,
            })
        }
        "doc.create" => {
            let p: CreateParams = params(value)?;
            let account = who
                .account()
                .ok_or_else(|| ApiError::internal("not an account"))?;
            let row = hub
                .create_doc(
                    Some(&account.id),
                    p.kind.unwrap_or(DocKind::Sheet),
                    p.title,
                    None,
                )
                .await?;
            result(DocResult {
                doc: Hub::summary(&row, Role::Owner, &account.display_name),
            })
        }
        "doc.get" => {
            let p: DocParam = params(value)?;
            // The gate has made sure the caller has a role.
            let role = session
                .role_on(hub, &p.doc)
                .await?
                .ok_or_else(|| ApiError::not_found("no such document"))?;
            result(DocResult {
                doc: hub.summary_of(&p.doc, role).await?,
            })
        }
        "doc.rename" => {
            let p: RenameParams = params(value)?;
            hub.rename(&p.doc, &p.title).await?;
            result(Empty {})
        }
        "workbook.info" => {
            let p: InfoParams = params(value)?;
            result(InfoResult {
                info: hub.info(&p.doc, p.version).await?,
            })
        }
        "sheet.cells" => {
            let p: CellsParams = params(value)?;
            result(hub.cells(&p.doc, p.sheet, p.range, p.version).await?)
        }
        "op.apply" => {
            let p: ApplyParams = params(value)?;
            op_id(&p.op_id)?;
            let seq = hub
                .apply(&p.doc, &who.caller(), &p.op_id, p.base_seq, p.op)
                .await?;
            result(SeqResult { seq })
        }
        "text.read" => {
            let p: TextReadParams = params(value)?;
            result(hub.text_read(&p.doc, p.version).await?)
        }
        "writer.info" => {
            let p: crate::word::wire::WriterInfoParams = params(value)?;
            result(crate::word::wire::WriterInfoResult {
                info: hub.writer_info(&p.doc, p.version).await?,
            })
        }
        "writer.blocks" => {
            let p: crate::word::wire::WriterBlocksParams = params(value)?;
            result(
                hub.writer_blocks(&p.doc, p.from, p.limit, p.version)
                    .await?,
            )
        }
        "slides.info" => {
            let p: crate::slides::wire::SlidesInfoParams = params(value)?;
            result(crate::slides::wire::SlidesInfoResult {
                info: hub.slides_info(&p.doc, p.version).await?,
            })
        }
        "slides.read" => {
            let p: crate::slides::wire::SlidesReadParams = params(value)?;
            result(
                hub.slides_read(&p.doc, p.from, p.limit, p.version)
                    .await?,
            )
        }
        "text.changes" => {
            let p: TextChangesParams = params(value)?;
            result(hub.text_changes(&p.doc, p.after_seq, p.limit).await?)
        }
        "op.undo" | "op.redo" => {
            let p: UndoParams = params(value)?;
            op_id(&p.op_id)?;
            let seq = hub
                .undo(&p.doc, &who.caller(), &p.op_id, method == "op.undo")
                .await?;
            result(SeqResult { seq })
        }
        "version.list" => {
            let p: DocParam = params(value)?;
            result(VersionListResult {
                versions: hub.versions(&p.doc).await?,
            })
        }
        "version.create" => {
            let p: VersionCreateParams = params(value)?;
            let version = hub.create_version(&p.doc, &who.caller(), &p.name).await?;
            result(VersionCreateResult { version })
        }
        "version.restore" => {
            let p: VersionRestoreParams = params(value)?;
            let seq = hub.restore(&p.doc, &who.caller(), &p.version).await?;
            result(SeqResult { seq })
        }
        "history.list" => {
            let p: HistoryParams = params(value)?;
            result(hub.history(&p.doc, p.before_seq, p.limit).await?)
        }
        "token.list" | "token.create" | "token.revoke" => {
            // The gate has made sure this is an account with `edit` or
            // `owner`.
            let account = who
                .account()
                .ok_or_else(|| ApiError::internal("not an account"))?;
            let p: DocParam = params(value.clone())?;
            let owner = session.role_on(hub, &p.doc).await? == Some(Role::Owner);
            // The owner sees and revokes every token; anyone else only
            // their own.
            let only_by = (!owner).then_some(account.id.as_str());
            match method {
                "token.list" => result(TokenListResult {
                    tokens: hub.tokens(&p.doc, only_by).await?,
                }),
                "token.create" => {
                    let p: TokenCreateParams = params(value)?;
                    let (token, secret) = hub
                        .create_token(&p.doc, Some(&account.id), &p.name, p.scope)
                        .await?;
                    result(TokenCreateResult { token, secret })
                }
                _ => {
                    let p: TokenRevokeParams = params(value)?;
                    hub.revoke_token(&p.doc, &p.token, only_by).await?;
                    result(Empty {})
                }
            }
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
        params::<HelloParams>(value)?;
        // Read the account again: its name may have changed since the
        // socket was opened.
        if let Some(Identity::Account {
            account,
            session: id,
        }) = &session.identity
        {
            let fresh = hub
                .store
                .get_account(&account.id)
                .await
                .map_err(crate::room::store_error)?
                .filter(|a| !a.disabled)
                .ok_or_else(|| ApiError::unauthorized("the account is gone or disabled"))?;
            session.identity = Some(Identity::Account {
                account: fresh,
                session: id.clone(),
            });
        }
        if let Some(Identity::Guest { session: id, .. }) = &session.identity {
            let row = hub
                .store
                .get_session(id)
                .await
                .map_err(crate::room::store_error)?
                .ok_or_else(|| ApiError::unauthorized("the session has ended"))?;
            if let Some(name) = row.guest_name {
                session.identity = Some(Identity::Guest {
                    name,
                    session: id.clone(),
                });
            }
        }
        session.said_hello = true;
        let user = session.who()?.user();
        if let Some(joined) = &session.joined {
            hub.tell_open(
                &joined.doc,
                Cmd::RenameUser {
                    conn: session.conn,
                    user: user.clone(),
                },
            )
            .await;
        }
        return result(HelloResult {
            user,
            server: session.config.server_info(),
        });
    }
    let who = session.who()?.clone();
    match method {
        "session.join" => {
            let p: DocParam = params(value)?;
            let out = session
                .out
                .clone()
                .ok_or_else(|| ApiError::new(Kind::NotJoined, "no WebSocket"))?;
            let subject = who
                .subject()
                .ok_or_else(|| ApiError::unauthorized("sign in first"))?;
            if let Some(old) = session.joined.take() {
                hub.tell_open(&old.doc, Cmd::Leave { conn: session.conn })
                    .await;
            }
            let conn = session.conn;
            let role = RoleCell::default();
            let user = who.user();
            let joined = hub
                .ask(&p.doc, |reply| Cmd::Join {
                    conn,
                    user: user.clone(),
                    subject: subject.clone(),
                    role: role.clone(),
                    out: out.clone(),
                    reply,
                })
                .await?;
            session.joined = Some(Joined {
                doc: p.doc,
                kind: joined.doc.kind,
                role,
            });
            result(joined)
        }
        "session.leave" => {
            params::<Empty>(value)?;
            if let Some(old) = session.joined.take() {
                hub.tell_open(&old.doc, Cmd::Leave { conn: session.conn })
                    .await;
            }
            result(Empty {})
        }
        "session.presence" => {
            let (doc, kind) = session
                .joined
                .as_ref()
                .map(|j| (j.doc.clone(), j.kind))
                .ok_or_else(|| ApiError::new(Kind::NotJoined, "join a document first"))?;
            let at = match kind {
                DocKind::Sheet => Where::Sheet(params::<SheetPresence>(value)?),
                DocKind::Markdown => {
                    let text: TextPresence = params(value)?;
                    let far = |at: u64| at > crate::text::MAX_UNITS as u64;
                    if text.cursor.is_some_and(|c| far(c.anchor) || far(c.head)) {
                        return Err(ApiError::params("a cursor lies inside the text"));
                    }
                    Where::Text(text)
                }
                DocKind::Writer => {
                    let at: crate::word::wire::WriterPresence = params(value)?;
                    Where::Writer(at)
                }
                DocKind::Slides => {
                    let at: crate::slides::wire::SlidesPresence = params(value)?;
                    Where::Slides(at)
                }
            };
            hub.tell_open(
                &doc,
                Cmd::Presence {
                    conn: session.conn,
                    at,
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
