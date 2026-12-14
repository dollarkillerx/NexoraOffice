//! Who is in a room: the connections that joined a document, the colours
//! they are shown in, their places, and the way to tell all of them
//! something. Every kind of room has one; it knows nothing of what the
//! document holds except the shape of a person's place in it ([`Where`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::access::{RoleCell, Subject};
use crate::error::{ApiError, ApiResult};
use crate::protocol::{
    AccessChanged, Presence, PresenceChanged, Role, User, UsersChanged, VersionsChanged, Where,
};
use crate::room::{Caller, Hub, Outbox, message};

struct Member {
    out: Outbox,
    presence: Presence,
    subject: Subject,
    /// What the room knows of this connection's role; the connection reads
    /// it without asking the room.
    role: Role,
    cell: RoleCell,
}

/// The colour a user has in a room whose present members use `taken`: the
/// usual one if it is free, else the first free colour of the palette, else
/// (the palette is used up) the usual one.
fn free_color(usual: &str, taken: &[&str]) -> String {
    if !taken.contains(&usual) {
        return usual.to_owned();
    }
    crate::ids::PALETTE
        .iter()
        .find(|c| !taken.contains(c))
        .map_or(usual, |c| c)
        .to_owned()
}

/// A connection that is joining a room.
pub struct Entrant {
    pub conn: u64,
    pub user: User,
    pub subject: Subject,
    /// Where the connection reads its role without asking the room.
    pub cell: RoleCell,
    pub out: Outbox,
}

pub struct Roster {
    doc: String,
    members: BTreeMap<u64, Member>,
}

impl Roster {
    pub fn new(doc: String) -> Self {
        Self {
            doc,
            members: BTreeMap::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// Take a connection in. Its role is looked up here, in the room's own
    /// order, so that a change of sharing cannot slip in between the lookup
    /// and the joining: its `Recheck` comes after this. `nowhere` is the
    /// place of someone who has not reported one.
    pub async fn join(&mut self, hub: &Hub, entrant: Entrant, nowhere: Where) -> ApiResult<Role> {
        let Entrant {
            conn,
            user,
            subject,
            cell,
            out,
        } = entrant;
        let role = hub
            .role_for(&subject, &self.doc)
            .await?
            .ok_or_else(|| ApiError::not_found("no such document"))?;
        cell.set(Some(role));
        let mut user = user;
        user.color = self.color_for(&user, None);
        self.members.insert(
            conn,
            Member {
                out,
                presence: Presence { user, at: nowhere },
                subject,
                role,
                cell,
            },
        );
        self.broadcast_users();
        Ok(role)
    }

    /// Take a connection out; `true` if it was in.
    pub fn leave(&mut self, conn: u64) -> bool {
        let found = self.members.remove(&conn).is_some();
        if found {
            self.broadcast_users();
        }
        found
    }

    /// Record where a connection is and tell the others.
    pub fn place(&mut self, conn: u64, at: Where) {
        let Some(member) = self.members.get_mut(&conn) else {
            return;
        };
        member.presence.at = at;
        let presence = member.presence.clone();
        self.broadcast(
            &message(
                "presence.changed",
                &PresenceChanged {
                    doc: self.doc.clone(),
                    presence,
                },
            ),
            Some(conn),
        );
    }

    /// Where a connection says it is, if it is in.
    pub fn at(&self, conn: u64) -> Option<&Where> {
        self.members.get(&conn).map(|m| &m.presence.at)
    }

    /// A person's name changed: show the new one.
    pub fn rename_user(&mut self, conn: u64, user: User) {
        let color = self.color_for(&user, Some(conn));
        if let Some(member) = self.members.get_mut(&conn) {
            member.presence.user = User { color, ..user };
            self.broadcast_users();
        }
    }

    /// Look up the role of every member again (sharing changed). A member
    /// whose role is different is told; one with none left is first taken
    /// out of the room, and the others hear of it.
    pub async fn recheck(&mut self, hub: &Hub) {
        let mut changes = Vec::new();
        for (conn, member) in &self.members {
            let now = hub
                .role_for(&member.subject, &self.doc)
                .await
                .unwrap_or(None);
            if now != Some(member.role) {
                changes.push((*conn, now));
            }
        }
        for (conn, now) in changes {
            let Some(member) = self.members.get_mut(&conn) else {
                continue;
            };
            member.cell.set(now);
            let out = member.out.clone();
            match now {
                Some(role) => member.role = role,
                None => {
                    self.members.remove(&conn);
                    self.broadcast_users();
                }
            }
            out.push(message(
                "access.changed",
                &AccessChanged {
                    doc: self.doc.clone(),
                    role: now,
                },
            ));
        }
    }

    /// The colour `user` has in this room. A present member keeps theirs
    /// until they leave; anyone else (a token, an HTTP caller, a person about
    /// to join) gets a colour no present member has, while the palette lasts.
    /// `except` is a connection that is not counted (the one being renamed).
    fn color_for(&self, user: &User, except: Option<u64>) -> String {
        let mut taken = Vec::new();
        for (conn, member) in &self.members {
            if Some(*conn) == except {
                continue;
            }
            if member.presence.user.id == user.id {
                return member.presence.user.color.clone();
            }
            taken.push(member.presence.user.color.as_str());
        }
        if let Some(conn) = except
            && let Some(member) = self.members.get(&conn)
            && member.presence.user.id == user.id
        {
            // A renamed member keeps the colour, if still free.
            if !taken.contains(&member.presence.user.color.as_str()) {
                return member.presence.user.color.clone();
            }
        }
        free_color(crate::ids::color_of(&user.id), &taken)
    }

    /// A caller as this room shows them.
    pub fn shown(&self, mut caller: Caller) -> Caller {
        caller.user.color = self.color_for(&caller.user, None);
        caller
    }

    pub fn users(&self) -> Vec<Presence> {
        self.members.values().map(|m| m.presence.clone()).collect()
    }

    pub fn broadcast(&self, message: &Arc<str>, skip: Option<u64>) {
        for (conn, member) in &self.members {
            if Some(*conn) != skip {
                member.out.push(message.clone());
            }
        }
    }

    pub fn broadcast_users(&self) {
        self.broadcast(
            &message(
                "users.changed",
                &UsersChanged {
                    doc: self.doc.clone(),
                    users: self.users(),
                },
            ),
            None,
        );
    }

    pub fn versions_changed(&self) {
        self.broadcast(
            &message(
                "versions.changed",
                &VersionsChanged {
                    doc: self.doc.clone(),
                },
            ),
            None,
        );
    }

    /// The room is closing: every connection is told to join again.
    pub fn kick_all(&self) {
        for member in self.members.values() {
            member.out.kick.notify_one();
        }
    }
}
