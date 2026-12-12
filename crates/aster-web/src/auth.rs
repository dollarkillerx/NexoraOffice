//! Passwords, the sign-in limit, the setup code and the sockets of live
//! sessions: what the server keeps in memory about signing in.
//!
//! Nothing here ever logs, prints or returns a password, a setup code or a
//! session value.

use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ring::digest::{SHA256, digest};
use ring::pbkdf2::{PBKDF2_HMAC_SHA256, derive, verify};
use tokio::sync::Semaphore;

use crate::error::{ApiError, ApiResult, reason};
use crate::ids::{base64url, base64url_decode, random_bytes};
use crate::room::Outbox;

/// The rounds of PBKDF2 for a new hash unless the app is told otherwise.
pub const DEFAULT_ROUNDS: u32 = 600_000;
/// Passwords are 8 to 128 characters.
pub const MIN_PASSWORD: usize = 8;
pub const MAX_PASSWORD: usize = 128;
/// At most this many passwords are being hashed or checked at once, so
/// that a crowd of sign-ins cannot take every thread of the server.
const PASSWORD_JOBS: usize = 4;

pub fn check_password_length(password: &str) -> ApiResult<()> {
    let length = password.chars().count();
    if (MIN_PASSWORD..=MAX_PASSWORD).contains(&length) {
        Ok(())
    } else {
        Err(ApiError::invalid_op(
            reason::BAD_PASSWORD,
            "a password is 8 to 128 characters",
        ))
    }
}

// --- Passwords ---

/// Makes and checks password hashes, stored as
/// `pbkdf2-sha256$<rounds>$<salt>$<hash>` (salt and hash in base64url).
pub struct Passwords {
    rounds: u32,
    jobs: Arc<Semaphore>,
    /// What an unknown username is checked against, so that "no such
    /// account" costs as much work as "wrong password".
    dummy: String,
}

fn hash_with(rounds: u32, salt: &[u8], password: &[u8]) -> String {
    let mut out = [0u8; 32];
    derive(
        PBKDF2_HMAC_SHA256,
        NonZeroU32::new(rounds.max(1)).unwrap_or(NonZeroU32::MIN),
        salt,
        password,
        &mut out,
    );
    format!(
        "pbkdf2-sha256${}${}${}",
        rounds.max(1),
        base64url(salt),
        base64url(&out)
    )
}

/// Does `password` make the stored hash? Anything that is not a hash of the
/// documented shape is a no. The comparison is `ring`'s.
fn matches(stored: &str, password: &[u8]) -> bool {
    let mut parts = stored.split('$');
    let (Some("pbkdf2-sha256"), Some(rounds), Some(salt), Some(hash), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return false;
    };
    let (Some(rounds), Some(salt), Some(hash)) = (
        rounds.parse::<u32>().ok().and_then(NonZeroU32::new),
        base64url_decode(salt),
        base64url_decode(hash),
    ) else {
        return false;
    };
    verify(PBKDF2_HMAC_SHA256, rounds, &salt, password, &hash).is_ok()
}

impl Passwords {
    pub fn new(rounds: u32) -> Self {
        Self {
            rounds,
            jobs: Arc::new(Semaphore::new(PASSWORD_JOBS)),
            dummy: hash_with(rounds, b"aster-dummy-salt", b"aster dummy password"),
        }
    }

    /// A hash of the password with a new salt.
    pub async fn hash(&self, password: &str) -> ApiResult<String> {
        let salt = random_bytes(16).map_err(ApiError::internal)?;
        let (rounds, password) = (self.rounds, password.as_bytes().to_vec());
        self.job(move || hash_with(rounds, &salt, &password)).await
    }

    /// Is this the password of the stored hash? With no stored hash (an
    /// unknown username) the same work is done against a dummy and the
    /// answer is no.
    pub async fn check(&self, stored: Option<&str>, password: &str) -> ApiResult<bool> {
        let known = stored.is_some();
        let stored = stored.unwrap_or(&self.dummy).to_owned();
        let password = password.as_bytes().to_vec();
        let ok = self.job(move || matches(&stored, &password)).await?;
        Ok(ok && known)
    }

    async fn job<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> ApiResult<T> {
        let permit = self
            .jobs
            .clone()
            .acquire_owned()
            .await
            .map_err(ApiError::internal)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work()
        })
        .await
        .map_err(ApiError::internal)
    }
}

// --- The sign-in limit ---

/// Six failures inside ten minutes for one name close it until the oldest
/// of them is ten minutes old.
const FAILURES: usize = 6;
const WINDOW: Duration = Duration::from_secs(600);
/// How many names are remembered at once.
const REMEMBERED: usize = 10_000;

/// Failed sign-ins by name, in memory (a restart forgets them).
#[derive(Default)]
pub struct SignInLimit {
    failures: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl SignInLimit {
    /// Seconds to wait before this name may try again, if it may not now.
    pub fn blocked(&self, name: &str) -> Option<u64> {
        self.blocked_at(name, Instant::now())
    }

    pub fn failed(&self, name: &str) {
        self.failed_at(name, Instant::now());
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, VecDeque<Instant>>> {
        self.failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn blocked_at(&self, name: &str, now: Instant) -> Option<u64> {
        let mut all = self.lock();
        let list = all.get_mut(name)?;
        while list
            .front()
            .is_some_and(|t| now.duration_since(*t) >= WINDOW)
        {
            list.pop_front();
        }
        if list.is_empty() {
            all.remove(name);
            return None;
        }
        if list.len() < FAILURES {
            return None;
        }
        let oldest = *list.front()?;
        let left = WINDOW.saturating_sub(now.duration_since(oldest));
        Some(left.as_secs() + u64::from(left.subsec_nanos() > 0))
    }

    fn failed_at(&self, name: &str, now: Instant) {
        let mut all = self.lock();
        if !all.contains_key(name) && all.len() >= REMEMBERED {
            // Out of room: forget what is over, and if that is not enough
            // the name that has been quiet the longest. The table can
            // never grow past its bound.
            all.retain(|_, list| list.back().is_some_and(|t| now.duration_since(*t) < WINDOW));
            if all.len() >= REMEMBERED
                && let Some(quiet) = all
                    .iter()
                    .min_by_key(|(_, list)| list.back().copied())
                    .map(|(name, _)| name.clone())
            {
                all.remove(&quiet);
            }
        }
        let list = all.entry(name.to_owned()).or_default();
        list.push_back(now);
        while list.len() > FAILURES {
            list.pop_front();
        }
    }

    #[cfg(test)]
    fn names(&self) -> usize {
        self.lock().len()
    }
}

// --- The setup code ---

const CODE_LETTERS: &[u8; 31] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// The code that lets the first account be made on a server that others
/// can reach. Made when the server starts without accounts, kept only in
/// memory.
#[derive(Default)]
pub struct SetupCode {
    code: Mutex<Option<String>>,
}

/// Upper case, without spaces and dashes: what is compared.
fn normalized(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_uppercase)
        .collect()
}

impl SetupCode {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.code
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A new code, as `XXXX-XXXX`; the one before it stops working.
    pub fn renew(&self) -> ApiResult<String> {
        let mut letters = String::new();
        while letters.len() < 8 {
            for byte in random_bytes(16).map_err(ApiError::internal)? {
                // 248 is the largest multiple of 31 in a byte: the rest is
                // thrown away so that no letter is likelier than another.
                if byte < 248 && letters.len() < 8 {
                    letters.push(CODE_LETTERS[usize::from(byte) % 31] as char);
                }
            }
        }
        *self.lock() = Some(letters.clone());
        Ok(format!("{}-{}", &letters[..4], &letters[4..]))
    }

    pub fn clear(&self) {
        *self.lock() = None;
    }

    /// Is this the code? Case, spaces and the dash do not matter. What is
    /// compared are the SHA-256 digests of the two, so how long the
    /// comparison takes says nothing about the code itself.
    pub fn accepts(&self, given: &str) -> bool {
        let Some(code) = self.lock().clone() else {
            return false;
        };
        let given = digest(&SHA256, normalized(given).as_bytes());
        let code = digest(&SHA256, code.as_bytes());
        given.as_ref() == code.as_ref()
    }
}

// --- Live sockets ---

/// The WebSockets that are open, by the session they came in with, so that
/// ending a session can close them.
#[derive(Default)]
pub struct LiveSockets {
    by_session: Mutex<HashMap<String, Vec<(u64, Outbox)>>>,
}

impl LiveSockets {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<(u64, Outbox)>>> {
        self.by_session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn add(&self, session: &str, conn: u64, out: Outbox) {
        self.lock()
            .entry(session.to_owned())
            .or_default()
            .push((conn, out));
    }

    pub fn remove(&self, session: &str, conn: u64) {
        let mut all = self.lock();
        if let Some(list) = all.get_mut(session) {
            list.retain(|(c, _)| *c != conn);
            if list.is_empty() {
                all.remove(session);
            }
        }
    }

    /// Tell every socket of these sessions to go.
    pub fn close(&self, sessions: &[String]) {
        let mut all = self.lock();
        for session in sessions {
            for (_, out) in all.remove(session).unwrap_or_default() {
                out.kick.notify_one();
            }
        }
    }
}

/// What the server remembers about signing in.
pub struct Auth {
    pub passwords: Passwords,
    pub limit: SignInLimit,
    pub setup_code: SetupCode,
    pub sockets: LiveSockets,
}

impl Auth {
    pub fn new(rounds: u32) -> Self {
        Self {
            passwords: Passwords::new(rounds),
            limit: SignInLimit::default(),
            setup_code: SetupCode::default(),
            sockets: LiveSockets::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_password_hash_has_the_documented_shape_and_checks_only_its_password() {
        let passwords = Passwords::new(1_000);
        let hash = passwords.hash("correct horse battery").await.unwrap();
        let parts: Vec<&str> = hash.split('$').collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "pbkdf2-sha256");
        assert_eq!(parts[1], "1000");
        assert_eq!(base64url_decode(parts[2]).unwrap().len(), 16);
        assert_eq!(base64url_decode(parts[3]).unwrap().len(), 32);
        assert!(!hash.contains("correct horse"));
        assert!(
            passwords
                .check(Some(&hash), "correct horse battery")
                .await
                .unwrap()
        );
        assert!(
            !passwords
                .check(Some(&hash), "correct horse batterY")
                .await
                .unwrap()
        );
        // Another salt every time.
        assert_ne!(hash, passwords.hash("correct horse battery").await.unwrap());
        // The rounds written in the hash are the ones used, whatever the
        // app makes new hashes with now.
        let other = Passwords::new(3);
        assert!(
            other
                .check(Some(&hash), "correct horse battery")
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn a_broken_hash_and_an_unknown_user_are_a_no() {
        let passwords = Passwords::new(10);
        for stored in [
            "",
            "plain",
            "pbkdf2-sha256$0$AAAA$AAAA",
            "pbkdf2-sha256$10$AAAA",
            "pbkdf2-sha256$10$AAAA$AAAA$extra",
            "pbkdf2-sha256$x$AAAA$AAAA",
            "pbkdf2-sha256$10$!!$!!",
            "md5$10$AAAA$AAAA",
        ] {
            assert!(
                !passwords
                    .check(Some(stored), "anything at all")
                    .await
                    .unwrap()
            );
        }
        assert!(!passwords.check(None, "aster dummy password").await.unwrap());
    }

    #[test]
    fn six_failures_close_a_name_until_the_oldest_is_ten_minutes_old() {
        let limit = SignInLimit::default();
        let start = Instant::now();
        for i in 0..5 {
            limit.failed_at("lin", start + Duration::from_secs(i * 10));
        }
        assert_eq!(
            limit.blocked_at("lin", start + Duration::from_secs(50)),
            None
        );
        limit.failed_at("lin", start + Duration::from_secs(50));
        let wait = limit
            .blocked_at("lin", start + Duration::from_secs(100))
            .unwrap();
        assert_eq!(wait, 500);
        assert_eq!(limit.blocked_at("mika", start), None);
        // The oldest is ten minutes old: one place is free again.
        assert_eq!(
            limit.blocked_at("lin", start + Duration::from_secs(600)),
            None
        );
        // And the rest of the list is forgotten in its turn.
        assert_eq!(
            limit.blocked_at("lin", start + Duration::from_secs(700)),
            None
        );
        assert_eq!(limit.names(), 0);
    }

    #[test]
    fn the_table_of_names_never_grows_past_its_bound() {
        let limit = SignInLimit::default();
        let start = Instant::now();
        for i in 0..(REMEMBERED + 500) {
            limit.failed_at(&format!("user{i}"), start + Duration::from_millis(i as u64));
        }
        assert!(limit.names() <= REMEMBERED);
        // What has been quiet the longest went first.
        assert_eq!(limit.blocked_at("user0", start), None);
    }

    #[test]
    fn the_setup_code_ignores_case_spaces_and_the_dash_and_a_new_one_replaces_it() {
        let setup = SetupCode::default();
        assert!(!setup.accepts("anything"));
        let code = setup.renew().unwrap();
        assert_eq!(code.len(), 9);
        assert_eq!(code.as_bytes()[4], b'-');
        assert!(
            code.bytes()
                .filter(|b| *b != b'-')
                .all(|b| CODE_LETTERS.contains(&b))
        );
        assert!(setup.accepts(&code));
        assert!(setup.accepts(&code.to_lowercase()));
        assert!(setup.accepts(&format!(" {} {} ", &code[..4], &code[5..])));
        assert!(setup.accepts(&code.replace('-', "")));
        assert!(!setup.accepts(&code[..8]));
        assert!(!setup.accepts(""));
        let second = setup.renew().unwrap();
        if second != code {
            assert!(!setup.accepts(&code));
        }
        setup.clear();
        assert!(!setup.accepts(&second));
    }
}
