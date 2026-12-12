//! Who is calling, and what they may do with a workbook.
//!
//! A caller is an account, a guest or an AI token ([`Identity`]), found once
//! per HTTP request or WebSocket. [`Hub::role_on`] is the one place that
//! says what role a caller has on a workbook; every method, both file routes
//! and `/mcp` go through it. No role is answered like a workbook that does
//! not exist.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use axum::http::HeaderMap;
use axum::http::header::{AUTHORIZATION, COOKIE};

use crate::error::{ApiError, ApiResult, Kind};
use crate::ids::{account_user_id, color_of, guest_user_id, new_id, secret_hash};
use crate::now_ms;
use crate::protocol::{Role, Scope, User, UserKind};
use crate::room::{Caller, Hub, store_error};
use crate::store::{AccountRow, SessionRow, TokenRow};

/// A session lasts this long after its last use.
pub const SESSION_LIFETIME_MS: i64 = 30 * 24 * 3600 * 1000;
/// `last_seen` is written at most this often per session.
const TOUCH_EVERY_MS: i64 = 3600 * 1000;

/// Who is calling.
#[derive(Clone, Debug)]
pub enum Identity {
    Account {
        account: AccountRow,
        /// The id of the session (not the cookie's value).
        session: String,
    },
    Guest {
        name: String,
        session: String,
    },
    Token(TokenRow),
}

impl Identity {
    /// The user other people see: a hash of the id, a name and a colour.
    pub fn user(&self) -> User {
        match self {
            Identity::Account { account, .. } => {
                let id = account_user_id(&account.id);
                User {
                    color: color_of(&id).to_owned(),
                    id,
                    name: account.display_name.clone(),
                    kind: UserKind::Person,
                    guest: false,
                }
            }
            Identity::Guest { name, session } => {
                let id = guest_user_id(session);
                User {
                    color: color_of(&id).to_owned(),
                    id,
                    name: name.clone(),
                    kind: UserKind::Person,
                    guest: true,
                }
            }
            Identity::Token(token) => token_user(token),
        }
    }

    /// The caller as a room records them.
    pub fn caller(&self) -> Caller {
        Caller {
            user: self.user(),
            ai: matches!(self, Identity::Token(_)),
        }
    }

    pub fn session_id(&self) -> Option<&str> {
        match self {
            Identity::Account { session, .. } | Identity::Guest { session, .. } => Some(session),
            Identity::Token(_) => None,
        }
    }

    pub fn account(&self) -> Option<&AccountRow> {
        match self {
            Identity::Account { account, .. } => Some(account),
            _ => None,
        }
    }

    pub fn is_token(&self) -> bool {
        matches!(self, Identity::Token(_))
    }

    /// What a room asks about to find this caller's role again.
    pub fn subject(&self) -> Option<Subject> {
        match self {
            Identity::Account { account, .. } => Some(Subject::Account(account.id.clone())),
            Identity::Guest { session, .. } => Some(Subject::Guest(session.clone())),
            Identity::Token(_) => None,
        }
    }
}

/// The user a bearer token stands for.
pub fn token_user(token: &TokenRow) -> User {
    User {
        id: token.id.clone(),
        name: token.name.clone(),
        color: color_of(&token.id).to_owned(),
        kind: UserKind::Ai,
        guest: false,
    }
}

/// Whose role a room looks up when someone joins or sharing changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// An account, by id.
    Account(String),
    /// A guest, by the id of the session.
    Guest(String),
    /// A role that the caller of the room has already decided on, without
    /// looking anything up. For code inside the server and for tests; no
    /// carrier ever makes one.
    Granted(Role),
}

/// A role that can be read and changed from several tasks: the connection's
/// own copy of what its room knows.
#[derive(Clone, Debug, Default)]
pub struct RoleCell(Arc<AtomicU8>);

impl RoleCell {
    pub fn get(&self) -> Option<Role> {
        match self.0.load(Ordering::Acquire) {
            1 => Some(Role::View),
            2 => Some(Role::Edit),
            3 => Some(Role::Owner),
            _ => None,
        }
    }

    pub fn set(&self, role: Option<Role>) {
        let code = match role {
            None => 0,
            Some(Role::View) => 1,
            Some(Role::Edit) => 2,
            Some(Role::Owner) => 3,
        };
        self.0.store(code, Ordering::Release);
    }
}

// --- The session cookie ---

/// The value of the cookie `name` among the `Cookie` headers, if it is
/// there and has the shape of what the server hands out (43 characters of
/// base64url).
pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    for header in headers.get_all(COOKIE) {
        let Ok(text) = header.to_str() else { continue };
        for pair in text.split(';') {
            if let Some((key, value)) = pair.trim().split_once('=')
                && key == name
                && value.len() == 43
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Some(value.to_owned());
            }
        }
    }
    None
}

/// The `Set-Cookie` header that gives the browser a session.
pub fn set_cookie(name: &str, value: &str, secure: bool) -> String {
    format!(
        "{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}",
        SESSION_LIFETIME_MS / 1000,
        if secure { "; Secure" } else { "" }
    )
}

/// The `Set-Cookie` header that takes it away.
pub fn clear_cookie(name: &str, secure: bool) -> String {
    format!(
        "{name}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

/// What a request's caller turned out to be.
pub struct Found {
    pub identity: Identity,
    /// The value of the cookie the caller sent, when it was one.
    pub cookie: Option<String>,
    /// The cookie was just used again after a while: send it again so that
    /// the browser's copy lasts as long as the server's.
    pub renew: bool,
}

impl Hub {
    /// The role an account or a guest has on a workbook right now.
    pub async fn role_for(&self, subject: &Subject, workbook: &str) -> ApiResult<Option<Role>> {
        Ok(match subject {
            Subject::Granted(role) => Some(*role),
            Subject::Account(id) => self
                .store
                .account_role(workbook, id)
                .await
                .map_err(store_error)?,
            Subject::Guest(session) => self
                .store
                .guest_role(workbook, session)
                .await
                .map_err(store_error)?
                .map(crate::protocol::Grant::role),
        })
    }

    /// What `who` may do with a workbook: the one answer every method and
    /// file route is held to. `None` means no role at all.
    pub async fn role_on(&self, who: &Identity, workbook: &str) -> ApiResult<Option<Role>> {
        match who {
            Identity::Token(token) => {
                Ok((token.workbook == workbook).then_some(match token.scope {
                    Scope::Read => Role::View,
                    Scope::Edit => Role::Edit,
                }))
            }
            other => match other.subject() {
                Some(subject) => self.role_for(&subject, workbook).await,
                None => Ok(None),
            },
        }
    }

    /// The caller of a request that has a bearer token or a session cookie
    /// called `cookie_name`; the token wins. `Ok(None)`: neither, or a
    /// cookie nobody issued or that ran out.
    pub async fn identify(
        &self,
        headers: &HeaderMap,
        cookie_name: &str,
    ) -> ApiResult<Option<Found>> {
        if let Some(secret) = bearer(headers)? {
            let token = self.authenticate(&secret).await?;
            return Ok(Some(Found {
                identity: Identity::Token(token),
                cookie: None,
                renew: false,
            }));
        }
        let Some(value) = cookie_value(headers, cookie_name) else {
            return Ok(None);
        };
        Ok(self
            .session_for(&value)
            .await?
            .map(|(identity, renew)| Found {
                identity,
                cookie: Some(value),
                renew,
            }))
    }

    /// The caller of a WebSocket: its cookie only, never a token.
    pub async fn identify_cookie(
        &self,
        headers: &HeaderMap,
        cookie_name: &str,
    ) -> ApiResult<Option<Found>> {
        let Some(value) = cookie_value(headers, cookie_name) else {
            return Ok(None);
        };
        Ok(self
            .session_for(&value)
            .await?
            .map(|(identity, renew)| Found {
                identity,
                cookie: Some(value),
                renew,
            }))
    }

    /// The session a cookie value belongs to, and whether it was renewed.
    async fn session_for(&self, value: &str) -> ApiResult<Option<(Identity, bool)>> {
        let now = now_ms();
        let Some(row) = self
            .store
            .session_by_hash(&secret_hash(value))
            .await
            .map_err(store_error)?
        else {
            return Ok(None);
        };
        if now - row.last_seen >= SESSION_LIFETIME_MS {
            self.end_sessions(std::slice::from_ref(&row.id)).await?;
            return Ok(None);
        }
        let identity = match (&row.account, &row.guest_name) {
            (Some(id), _) => match self.store.get_account(id).await.map_err(store_error)? {
                Some(account) if !account.disabled => Identity::Account {
                    account,
                    session: row.id.clone(),
                },
                _ => return Ok(None),
            },
            (None, Some(name)) => Identity::Guest {
                name: name.clone(),
                session: row.id.clone(),
            },
            (None, None) => return Ok(None),
        };
        let renew = now - row.last_seen >= TOUCH_EVERY_MS;
        if renew {
            self.store
                .touch_session(&row.id, now)
                .await
                .map_err(store_error)?;
        }
        Ok(Some((identity, renew)))
    }

    /// A new session, for an account or a guest: the row, and the value for
    /// the cookie (only its hash is kept).
    pub async fn start_session(
        &self,
        account: Option<&str>,
        guest_name: Option<&str>,
    ) -> ApiResult<(SessionRow, String)> {
        let value =
            crate::ids::base64url(&crate::ids::random_bytes(32).map_err(ApiError::internal)?);
        let now = now_ms();
        let row = SessionRow {
            id: new_id("s").map_err(ApiError::internal)?,
            hash: secret_hash(&value),
            account: account.map(str::to_owned),
            guest_name: guest_name.map(str::to_owned),
            created_at: now,
            last_seen: now,
        };
        self.store.create_session(&row).await.map_err(store_error)?;
        Ok((row, value))
    }

    /// End sessions that are already gone from the store (or are to go
    /// now): their sockets are closed.
    pub async fn end_sessions(&self, ids: &[String]) -> ApiResult<()> {
        for id in ids {
            self.store.delete_session(id).await.map_err(store_error)?;
        }
        self.auth.sockets.close(ids);
        Ok(())
    }

    /// Delete the sessions of an account but `keep`, and close their
    /// sockets.
    pub async fn end_sessions_of(&self, account: &str, keep: Option<&str>) -> ApiResult<()> {
        let gone = self
            .store
            .delete_sessions_of(account, keep)
            .await
            .map_err(store_error)?;
        self.auth.sockets.close(&gone);
        Ok(())
    }

    /// Delete the sessions that ran out; how many went.
    pub async fn sweep_sessions(&self) -> ApiResult<usize> {
        let gone = self
            .store
            .delete_sessions_before(now_ms() - SESSION_LIFETIME_MS)
            .await
            .map_err(store_error)?;
        self.auth.sockets.close(&gone);
        Ok(gone.len())
    }

    /// The token a secret belongs to, if it is known, not revoked and its
    /// maker could still do what it does. Every successful call is counted
    /// on the token.
    pub async fn authenticate(&self, secret: &str) -> ApiResult<TokenRow> {
        let unauthorized = || ApiError::new(Kind::Unauthorized, "unknown or revoked token");
        if !secret.starts_with("ast_") || secret.len() > 128 {
            return Err(unauthorized());
        }
        let row = self
            .store
            .token_by_hash(&secret_hash(secret))
            .await
            .map_err(store_error)?
            .filter(|t| !t.revoked)
            .ok_or_else(unauthorized)?;
        // A token is only as strong as the account that made it. One from
        // before there were accounts counts as the owner's.
        let maker = match &row.maker {
            Some(maker) => Some(maker.clone()),
            None => self
                .store
                .get_workbook(&row.workbook)
                .await
                .map_err(store_error)?
                .and_then(|w| w.owner),
        };
        let needs = match row.scope {
            Scope::Read => Role::View,
            Scope::Edit => Role::Edit,
        };
        let has = match maker {
            Some(maker) => self
                .store
                .account_role(&row.workbook, &maker)
                .await
                .map_err(store_error)?,
            None => None,
        };
        if !has.is_some_and(|role| role >= needs) {
            return Err(unauthorized());
        }
        self.store
            .touch_token(&row.id, now_ms())
            .await
            .map_err(store_error)?;
        Ok(row)
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(cookie: &str) -> HeaderMap {
        let mut map = HeaderMap::new();
        map.append(COOKIE, HeaderValue::from_str(cookie).unwrap());
        map
    }

    #[test]
    fn the_cookie_is_found_by_its_name_and_only_in_the_shape_we_issue() {
        let value = "A".repeat(43);
        let found = |cookie: &str| cookie_value(&headers(cookie), "aster_session_8787");
        assert_eq!(
            found(&format!("aster_session_8787={value}")),
            Some(value.clone())
        );
        assert_eq!(
            found(&format!("theme=dark; aster_session_8787={value}; x=y")),
            Some(value.clone())
        );
        // Another server's cookie on the same host is not ours.
        assert_eq!(found(&format!("aster_session_9999={value}")), None);
        assert_eq!(found(&format!("xaster_session_8787={value}")), None);
        // Too short, too long, other characters.
        assert_eq!(
            found(&format!("aster_session_8787={}", "A".repeat(42))),
            None
        );
        assert_eq!(
            found(&format!("aster_session_8787={}", "A".repeat(44))),
            None
        );
        assert_eq!(
            found(&format!("aster_session_8787={}+", "A".repeat(42))),
            None
        );
        assert_eq!(found(""), None);
        // A second header counts too.
        let mut map = headers("a=b");
        map.append(
            COOKIE,
            HeaderValue::from_str(&format!("aster_session_8787={value}")).unwrap(),
        );
        assert_eq!(cookie_value(&map, "aster_session_8787"), Some(value));
    }

    #[test]
    fn the_set_cookie_header_has_the_attributes_of_the_protocol() {
        assert_eq!(
            set_cookie("aster_session_8787", "v", false),
            "aster_session_8787=v; Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000"
        );
        assert!(set_cookie("aster_session_443", "v", true).ends_with("; Secure"));
        assert!(clear_cookie("aster_session_8787", false).contains("Max-Age=0"));
    }

    #[test]
    fn a_role_cell_holds_a_role_or_none() {
        let cell = RoleCell::default();
        assert_eq!(cell.get(), None);
        for role in [Role::View, Role::Edit, Role::Owner] {
            cell.set(Some(role));
            assert_eq!(cell.clone().get(), Some(role));
        }
        cell.set(None);
        assert_eq!(cell.get(), None);
    }
}
