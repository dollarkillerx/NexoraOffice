//! `share.*`: members, share links, and opening a link.
//!
//! A change of sharing is stored first; then the workbook's open room looks
//! everyone's role up again (see [`Hub::recheck`]) and answers only when it
//! has told them, so that the next call of someone whose role went is
//! already held to the new one.

use std::sync::Arc;

use serde_json::Value;

use crate::access::Identity;
use crate::accounts::attach_guest;
use crate::error::{ApiError, ApiResult, Kind, NO_SUCH_ACCOUNT, forbidden, reason};
use crate::ids::{base64url, new_id, random_bytes};
use crate::now_ms;
use crate::protocol::{
    Empty, LinkCreateParams, LinkResult, LinkRevokeParams, LinkUpdateParams, Member, MemberResult,
    OpenResult, OwnerInfo, PeekResult, SecretParams, ShareAddParams, ShareLink, ShareListResult,
    ShareRemoveParams, WorkbookParam,
};
use crate::room::{Hub, store_error};
use crate::rpc::{Session, parse_params, result};
use crate::store::{LinkRow, MemberRow};

fn member_wire(member: &MemberRow, account: &crate::store::AccountRow) -> Member {
    Member {
        account: account.id.clone(),
        username: account.username.clone(),
        display_name: account.display_name.clone(),
        role: member.role,
        via_link: member.via_link.clone(),
        added_at: member.added_at,
    }
}

fn link_wire(link: &LinkRow) -> ShareLink {
    ShareLink {
        id: link.id.clone(),
        secret: link.secret.clone(),
        role: link.role,
        guests: link.guests,
        created_at: link.created_at,
        opens: link.opens,
    }
}

fn no_link() -> ApiError {
    ApiError::not_found("no such link")
}

pub async fn share_method(
    hub: &Arc<Hub>,
    session: &mut Session,
    method: &str,
    value: Value,
) -> ApiResult<Value> {
    match method {
        "share.peek" => {
            let p: SecretParams = parse_params(value)?;
            let link = hub
                .store
                .link_by_secret(&p.secret)
                .await
                .map_err(store_error)?
                .ok_or_else(no_link)?;
            // The title is only for those the link takes in without an
            // account: nobody else has been let in yet.
            let title = if link.guests {
                hub.store
                    .get_workbook(&link.workbook)
                    .await
                    .map_err(store_error)?
                    .map(|w| w.title)
            } else {
                None
            };
            result(PeekResult {
                role: link.role,
                guests: link.guests,
                title,
            })
        }
        "share.open" => {
            let p: SecretParams = parse_params(value)?;
            open(hub, session.who()?, &p.secret).await
        }
        // The rest are the owner's; the gate has checked that.
        "share.list" => {
            let p: WorkbookParam = parse_params(value)?;
            list(hub, &p.workbook).await
        }
        "share.add" => {
            let p: ShareAddParams = parse_params(value)?;
            add(hub, p).await
        }
        "share.remove" => {
            let p: ShareRemoveParams = parse_params(value)?;
            let removed = hub
                .store
                .remove_member(&p.workbook, &p.account)
                .await
                .map_err(store_error)?;
            if !removed {
                return Err(ApiError::not_found("no such member"));
            }
            hub.recheck(&p.workbook).await;
            result(Empty {})
        }
        "share.link_create" => {
            let p: LinkCreateParams = parse_params(value)?;
            let link = LinkRow {
                id: new_id("l").map_err(ApiError::internal)?,
                workbook: p.workbook,
                secret: base64url(&random_bytes(16).map_err(ApiError::internal)?),
                role: p.role,
                guests: p.guests,
                created_at: now_ms(),
                opens: 0,
            };
            hub.store.create_link(&link).await.map_err(store_error)?;
            result(LinkResult {
                link: link_wire(&link),
            })
        }
        "share.link_update" => {
            let p: LinkUpdateParams = parse_params(value)?;
            let link = hub
                .store
                .update_link(&p.workbook, &p.link, p.role, p.guests)
                .await
                .map_err(store_error)?
                .ok_or_else(no_link)?;
            hub.recheck(&p.workbook).await;
            result(LinkResult {
                link: link_wire(&link),
            })
        }
        "share.link_revoke" => {
            let p: LinkRevokeParams = parse_params(value)?;
            if !hub
                .store
                .delete_link(&p.workbook, &p.link)
                .await
                .map_err(store_error)?
            {
                return Err(no_link());
            }
            hub.recheck(&p.workbook).await;
            result(Empty {})
        }
        _ => Err(ApiError::new(
            Kind::MethodNotFound,
            format!("no method {method}"),
        )),
    }
}

async fn list(hub: &Arc<Hub>, workbook: &str) -> ApiResult<Value> {
    let row = hub
        .store
        .get_workbook(workbook)
        .await
        .map_err(store_error)?
        .ok_or_else(|| ApiError::not_found("no such workbook"))?;
    let owner = match &row.owner {
        Some(id) => hub.store.get_account(id).await.map_err(store_error)?,
        None => None,
    }
    .ok_or_else(|| ApiError::internal("a workbook with an owner role has no owner"))?;
    let members = hub
        .store
        .list_members(workbook)
        .await
        .map_err(store_error)?;
    let links = hub.store.list_links(workbook).await.map_err(store_error)?;
    result(ShareListResult {
        owner: OwnerInfo {
            username: owner.username,
            display_name: owner.display_name,
        },
        members: members.iter().map(|(m, a)| member_wire(m, a)).collect(),
        links: links.iter().map(link_wire).collect(),
    })
}

async fn add(hub: &Arc<Hub>, p: ShareAddParams) -> ApiResult<Value> {
    let row = hub
        .store
        .get_workbook(&p.workbook)
        .await
        .map_err(store_error)?
        .ok_or_else(|| ApiError::not_found("no such workbook"))?;
    let account = hub
        .store
        .account_by_username(&p.username.to_lowercase())
        .await
        .map_err(store_error)?
        .filter(|a| !a.disabled)
        .ok_or_else(|| {
            ApiError::because(
                Kind::NotFound,
                NO_SUCH_ACCOUNT,
                "no account has that username",
            )
        })?;
    if row.owner.as_deref() == Some(account.id.as_str()) {
        return Err(ApiError::invalid_op(
            reason::IS_OWNER,
            "the owner has the workbook already",
        ));
    }
    // Naming someone who is a member already sets their role and makes
    // them a member by name.
    hub.store
        .upsert_member(&MemberRow {
            workbook: p.workbook.clone(),
            account: account.id.clone(),
            role: p.role,
            via_link: None,
            added_at: now_ms(),
        })
        .await
        .map_err(store_error)?;
    hub.recheck(&p.workbook).await;
    let members = hub
        .store
        .list_members(&p.workbook)
        .await
        .map_err(store_error)?;
    let (member, account) = members
        .iter()
        .find(|(m, _)| m.account == account.id)
        .ok_or_else(|| ApiError::internal("a member that was just added is missing"))?;
    result(MemberResult {
        member: member_wire(member, account),
    })
}

/// `share.open`: the caller, an account or a guest, gets the link's
/// workbook, never with a lower role than they have.
async fn open(hub: &Arc<Hub>, who: &Identity, secret: &str) -> ApiResult<Value> {
    let link = hub
        .store
        .link_by_secret(secret)
        .await
        .map_err(store_error)?
        .ok_or_else(no_link)?;
    let workbook = hub
        .store
        .get_workbook(&link.workbook)
        .await
        .map_err(store_error)?
        .ok_or_else(no_link)?;
    match who {
        Identity::Account { account, .. } => {
            let have = hub.role_on(who, &workbook.id).await?;
            // The owner and people added by name are not changed by any
            // link; only someone with no role, or who came through a link
            // that gives less, takes this one.
            let by_name = workbook.owner.as_deref() == Some(account.id.as_str())
                || hub
                    .store
                    .list_members(&workbook.id)
                    .await
                    .map_err(store_error)?
                    .iter()
                    .any(|(m, a)| a.id == account.id && m.via_link.is_none());
            if !by_name && have.is_none_or(|have| have < link.role.role()) {
                hub.store
                    .upsert_member(&MemberRow {
                        workbook: workbook.id.clone(),
                        account: account.id.clone(),
                        role: link.role,
                        via_link: Some(link.id.clone()),
                        added_at: now_ms(),
                    })
                    .await
                    .map_err(store_error)?;
                // `opens` counts arrivals: only a link that gave something.
                hub.store.bump_link(&link.id).await.map_err(store_error)?;
                hub.recheck(&workbook.id).await;
            }
        }
        Identity::Guest { session, .. } => attach_guest(hub, session, secret).await?,
        Identity::Token(_) => {
            return Err(ApiError::forbidden_because(
                forbidden::ACCOUNT_ONLY,
                "an AI token cannot open links",
            ));
        }
    }
    let role = hub
        .role_on(who, &workbook.id)
        .await?
        .ok_or_else(|| ApiError::internal("a link was opened and gave no role"))?;
    let owner = hub.owner_name(&workbook).await?;
    result(OpenResult {
        workbook: Hub::summary(&workbook, role, &owner),
    })
}
