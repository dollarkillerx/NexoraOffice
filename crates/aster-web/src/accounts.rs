//! `auth.*` (signing in, the first account, guests) and `account.*` (what
//! administrators do with accounts).
//!
//! Passwords are never trimmed, logged, stored in clear or answered. An
//! unknown username and a wrong password get the same answer after the same
//! work.

use std::sync::Arc;

use serde_json::Value;

use crate::access::Identity;
use crate::auth::{MAX_PASSWORD, check_password_length};
use crate::error::{ApiError, ApiResult, Kind, auth, forbidden, reason};
use crate::ids::new_id;
use crate::now_ms;
use crate::protocol::{
    Account, AccountCreateParams, AccountListResult, AccountResult, AccountUpdateParams,
    ChangePasswordParams, Empty, Guest, GuestParams, GuestResult, LoginParams, MeResult,
    ServerInfo, SetPasswordParams, SetupInfo, SetupParams, UpdateProfileParams,
};
use crate::room::{Hub, store_error};
use crate::rpc::{CookieOut, Session, clean_name, parse_params, result};
use crate::store::{AccountPatch, AccountRow};

pub fn account_wire(row: &AccountRow) -> Account {
    Account {
        id: row.id.clone(),
        username: row.username.clone(),
        display_name: row.display_name.clone(),
        admin: row.admin,
        disabled: row.disabled,
        must_change_password: row.must_change_password,
        created_at: row.created_at,
    }
}

/// A username: 3 to 32 characters of `[a-z0-9_.-]`; capitals are accepted
/// and lowered.
pub fn clean_username(text: &str) -> ApiResult<String> {
    let name = text.to_lowercase();
    let length = name.chars().count();
    if (3..=32).contains(&length)
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
        })
    {
        Ok(name)
    } else {
        Err(ApiError::invalid_op(
            reason::BAD_USERNAME,
            "a username is 3 to 32 characters of letters, digits, _ . and -",
        ))
    }
}

pub fn clean_display_name(text: &str) -> ApiResult<String> {
    clean_name(text)
        .ok_or_else(|| ApiError::invalid_op(reason::BAD_NAME, "a name is 1 to 40 characters"))
}

/// What the sign-in limit counts failures under: the username, in a table
/// of its own kind so that no username can stand for the setup code.
fn login_key(username: &str) -> String {
    let short: String = username.to_lowercase().chars().take(64).collect();
    format!("user:{short}")
}

const SETUP_KEY: &str = "setup code";

fn too_many(wait: u64) -> ApiError {
    let mut error =
        ApiError::auth_failed(auth::TOO_MANY_ATTEMPTS, "too many attempts, wait a while");
    error.retry_after = Some(wait);
    error
}

fn bad_credentials() -> ApiError {
    ApiError::auth_failed(auth::BAD_CREDENTIALS, "wrong username or password")
}

fn account_only() -> ApiError {
    ApiError::forbidden_because(
        forbidden::ACCOUNT_ONLY,
        "only accounts may do this, not guests or AI tokens",
    )
}

/// Give the caller a new session as `account`, ending the one they had.
async fn sign_in(hub: &Arc<Hub>, session: &mut Session, account: &str) -> ApiResult<()> {
    if let Some(old) = session.identity.as_ref().and_then(Identity::session_id) {
        hub.end_sessions(&[old.to_owned()]).await?;
    }
    let (_, value) = hub.start_session(Some(account), None).await?;
    session.cookie = CookieOut::Set(value);
    Ok(())
}

pub async fn auth_method(
    hub: &Arc<Hub>,
    session: &mut Session,
    method: &str,
    value: Value,
) -> ApiResult<Value> {
    match method {
        "auth.me" => {
            parse_params::<Empty>(value)?;
            let (account, guest) = match &session.identity {
                Some(Identity::Account { account, .. }) => (Some(account_wire(account)), None),
                Some(Identity::Guest { name, .. }) => (None, Some(Guest { name: name.clone() })),
                _ => (None, None),
            };
            let setup =
                (hub.store.count_accounts().await.map_err(store_error)? == 0).then(|| SetupInfo {
                    code_needed: session.config.setup_code_needed(),
                });
            result(MeResult {
                account,
                guest,
                setup,
                server: ServerInfo {
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                },
            })
        }
        "auth.setup" => setup(hub, session, parse_params(value)?).await,
        "auth.login" => login(hub, session, parse_params(value)?).await,
        "auth.logout" => {
            parse_params::<Empty>(value)?;
            if let Some(id) = session.who()?.session_id() {
                hub.end_sessions(&[id.to_owned()]).await?;
            }
            session.cookie = CookieOut::Clear;
            result(Empty {})
        }
        "auth.guest" => guest(hub, session, parse_params(value)?).await,
        "auth.change_password" => change_password(hub, session, parse_params(value)?).await,
        "auth.update_profile" => {
            let p: UpdateProfileParams = parse_params(value)?;
            let name = clean_display_name(&p.display_name)?;
            let account = session
                .who()?
                .account()
                .ok_or_else(account_only)?
                .id
                .clone();
            let row = hub
                .store
                .update_account(
                    &account,
                    &AccountPatch {
                        display_name: Some(name),
                        ..AccountPatch::default()
                    },
                )
                .await
                .map_err(store_error)?
                .ok_or_else(|| ApiError::unauthorized("the account is gone"))?;
            result(AccountResult {
                account: account_wire(&row),
            })
        }
        _ => Err(ApiError::new(
            Kind::MethodNotFound,
            format!("no method {method}"),
        )),
    }
}

async fn setup(hub: &Arc<Hub>, session: &mut Session, p: SetupParams) -> ApiResult<Value> {
    let done = || ApiError::auth_failed(auth::SETUP_DONE, "there is an account already");
    if hub.store.count_accounts().await.map_err(store_error)? > 0 {
        return Err(done());
    }
    if session.config.setup_code_needed() {
        if let Some(wait) = hub.auth.limit.blocked(SETUP_KEY) {
            return Err(too_many(wait));
        }
        if !hub.auth.setup_code.accepts(p.code.as_deref().unwrap_or("")) {
            hub.auth.limit.failed(SETUP_KEY);
            return Err(ApiError::auth_failed(
                auth::BAD_SETUP_CODE,
                "the setup code is wrong",
            ));
        }
    }
    let username = clean_username(&p.username)?;
    let display_name = clean_display_name(&p.display_name)?;
    check_password_length(&p.password)?;
    let hash = hub.auth.passwords.hash(&p.password).await?;
    let row = AccountRow {
        id: new_id("a").map_err(ApiError::internal)?,
        username,
        display_name,
        admin: true,
        disabled: false,
        must_change_password: false,
        created_at: now_ms(),
    };
    // One step decides who is first, and hands over the workbooks that had
    // no owner.
    if !hub
        .store
        .create_first_account(&row, &hash)
        .await
        .map_err(store_error)?
    {
        return Err(done());
    }
    hub.auth.setup_code.clear();
    sign_in(hub, session, &row.id).await?;
    result(AccountResult {
        account: account_wire(&row),
    })
}

async fn login(hub: &Arc<Hub>, session: &mut Session, p: LoginParams) -> ApiResult<Value> {
    let key = login_key(&p.username);
    if let Some(wait) = hub.auth.limit.blocked(&key) {
        return Err(too_many(wait));
    }
    let username = p.username.to_lowercase();
    // A password that no account could have is refused without the work of
    // hashing it.
    if p.password.chars().count() > MAX_PASSWORD {
        hub.auth.limit.failed(&key);
        return Err(bad_credentials());
    }
    let record = hub
        .store
        .login_record(&username)
        .await
        .map_err(store_error)?;
    let right = hub
        .auth
        .passwords
        .check(record.as_ref().map(|(_, hash)| hash.as_str()), &p.password)
        .await?;
    let Some((account, _)) = record.filter(|_| right) else {
        hub.auth.limit.failed(&key);
        return Err(bad_credentials());
    };
    if account.disabled {
        return Err(ApiError::auth_failed(
            auth::DISABLED,
            "the account is disabled",
        ));
    }
    sign_in(hub, session, &account.id).await?;
    result(AccountResult {
        account: account_wire(&account),
    })
}

/// Let the caller's session (a guest's) open the workbook of a link.
pub async fn attach_guest(hub: &Arc<Hub>, session_id: &str, secret: &str) -> ApiResult<()> {
    let link = hub
        .store
        .link_by_secret(secret)
        .await
        .map_err(store_error)?
        .ok_or_else(|| ApiError::not_found("no such link"))?;
    if !link.guests {
        return Err(ApiError::forbidden_because(
            forbidden::SIGN_IN_REQUIRED,
            "this link is for people with an account",
        ));
    }
    // `opens` counts arrivals: a guest who has the link already adds none.
    if hub
        .store
        .add_guest_link(session_id, &link.id)
        .await
        .map_err(store_error)?
    {
        hub.store.bump_link(&link.id).await.map_err(store_error)?;
    }
    Ok(())
}

async fn guest(hub: &Arc<Hub>, session: &mut Session, p: GuestParams) -> ApiResult<Value> {
    let name = clean_display_name(&p.name)?;
    match session.identity.clone() {
        Some(Identity::Account { .. } | Identity::Token(_)) => Err(ApiError::forbidden(
            "an account opens links with share.open",
        )),
        Some(Identity::Guest { session: id, .. }) => {
            // Already a guest: the name may change, and a link adds its
            // workbook.
            if let Some(secret) = &p.secret {
                attach_guest(hub, &id, secret).await?;
            }
            hub.store
                .set_guest_name(&id, &name)
                .await
                .map_err(store_error)?;
            result(GuestResult {
                guest: Guest { name },
            })
        }
        None => {
            let secret = p
                .secret
                .as_deref()
                .ok_or_else(|| ApiError::params("secret is needed to become a guest"))?;
            // Look the link up before making a session for nothing.
            let link = hub
                .store
                .link_by_secret(secret)
                .await
                .map_err(store_error)?
                .ok_or_else(|| ApiError::not_found("no such link"))?;
            if !link.guests {
                return Err(ApiError::forbidden_because(
                    forbidden::SIGN_IN_REQUIRED,
                    "this link is for people with an account",
                ));
            }
            let (row, value) = hub.start_session(None, Some(&name)).await?;
            attach_guest(hub, &row.id, secret).await?;
            session.cookie = CookieOut::Set(value);
            result(GuestResult {
                guest: Guest { name },
            })
        }
    }
}

async fn change_password(
    hub: &Arc<Hub>,
    session: &mut Session,
    p: ChangePasswordParams,
) -> ApiResult<Value> {
    let who = session.who()?.clone();
    let (account, current) = match &who {
        Identity::Account { account, session } => (account, session),
        _ => return Err(account_only()),
    };
    let key = login_key(&account.username);
    if let Some(wait) = hub.auth.limit.blocked(&key) {
        return Err(too_many(wait));
    }
    check_password_length(&p.new_password)?;
    let stored = hub
        .store
        .password_hash(&account.id)
        .await
        .map_err(store_error)?;
    let right = p.old_password.chars().count() <= MAX_PASSWORD
        && hub
            .auth
            .passwords
            .check(stored.as_deref(), &p.old_password)
            .await?;
    if !right {
        hub.auth.limit.failed(&key);
        return Err(bad_credentials());
    }
    let hash = hub.auth.passwords.hash(&p.new_password).await?;
    hub.store
        .update_account(
            &account.id,
            &AccountPatch {
                password_hash: Some(hash),
                must_change_password: Some(false),
                ..AccountPatch::default()
            },
        )
        .await
        .map_err(store_error)?;
    // Whoever else had the old password is signed out.
    hub.end_sessions_of(&account.id, Some(current)).await?;
    result(Empty {})
}

pub async fn account_method(
    hub: &Arc<Hub>,
    session: &mut Session,
    method: &str,
    value: Value,
) -> ApiResult<Value> {
    // The gate has made sure this is an administrator.
    let me = session
        .who()?
        .account()
        .ok_or_else(|| ApiError::internal("not an account"))?
        .id
        .clone();
    match method {
        "account.list" => {
            parse_params::<Empty>(value)?;
            let rows = hub.store.list_accounts().await.map_err(store_error)?;
            result(AccountListResult {
                accounts: rows.iter().map(account_wire).collect(),
            })
        }
        "account.create" => {
            let p: AccountCreateParams = parse_params(value)?;
            let username = clean_username(&p.username)?;
            let display_name = clean_display_name(&p.display_name)?;
            check_password_length(&p.password)?;
            let hash = hub.auth.passwords.hash(&p.password).await?;
            // The person replaces the password they are handed.
            let row = AccountRow {
                id: new_id("a").map_err(ApiError::internal)?,
                username,
                display_name,
                admin: p.admin.unwrap_or(false),
                disabled: false,
                must_change_password: true,
                created_at: now_ms(),
            };
            if !hub
                .store
                .create_account(&row, &hash)
                .await
                .map_err(store_error)?
            {
                return Err(ApiError::invalid_op(
                    reason::USERNAME_TAKEN,
                    "that username is taken",
                ));
            }
            result(AccountResult {
                account: account_wire(&row),
            })
        }
        "account.update" => {
            let p: AccountUpdateParams = parse_params(value)?;
            let target = hub
                .store
                .get_account(&p.account)
                .await
                .map_err(store_error)?
                .ok_or_else(|| ApiError::not_found("no such account"))?;
            // One working administrator always remains: nobody takes their
            // own rights or access away.
            if target.id == me && (p.admin.is_some() || p.disabled.is_some()) {
                return Err(ApiError::invalid_op(
                    reason::OWN_ACCOUNT,
                    "an administrator cannot change their own rights or disable themselves",
                ));
            }
            let display_name = p
                .display_name
                .as_deref()
                .map(clean_display_name)
                .transpose()?;
            let row = hub
                .store
                .update_account(
                    &target.id,
                    &AccountPatch {
                        display_name,
                        admin: p.admin,
                        disabled: p.disabled,
                        ..AccountPatch::default()
                    },
                )
                .await
                .map_err(store_error)?
                .ok_or_else(|| ApiError::not_found("no such account"))?;
            if p.disabled == Some(true) {
                hub.end_sessions_of(&target.id, None).await?;
            }
            result(AccountResult {
                account: account_wire(&row),
            })
        }
        "account.set_password" => {
            let p: SetPasswordParams = parse_params(value)?;
            let target = hub
                .store
                .get_account(&p.account)
                .await
                .map_err(store_error)?
                .ok_or_else(|| ApiError::not_found("no such account"))?;
            if target.id == me {
                return Err(ApiError::invalid_op(
                    reason::OWN_ACCOUNT,
                    "use auth.change_password for your own account",
                ));
            }
            check_password_length(&p.password)?;
            let hash = hub.auth.passwords.hash(&p.password).await?;
            hub.store
                .update_account(
                    &target.id,
                    &AccountPatch {
                        password_hash: Some(hash),
                        must_change_password: Some(true),
                        ..AccountPatch::default()
                    },
                )
                .await
                .map_err(store_error)?;
            hub.end_sessions_of(&target.id, None).await?;
            result(Empty {})
        }
        _ => Err(ApiError::new(
            Kind::MethodNotFound,
            format!("no method {method}"),
        )),
    }
}
