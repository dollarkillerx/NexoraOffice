//! Ids, colours and secrets.

use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};

/// Twelve colours people and AI callers are told apart by. Fixed, so the
/// same id has the same colour in every room and after every restart.
pub const PALETTE: [&str; 12] = [
    "#e6194b", "#4a7bf0", "#f58231", "#a45ee0", "#2fae4e", "#e040b0", "#c99a00", "#12a4a4",
    "#a0522d", "#5a4fcf", "#7fa800", "#00a0d0",
];

pub fn sha256_hex(data: &[u8]) -> String {
    hex_of(digest(&SHA256, data).as_ref())
}

pub fn hex_of(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 15) as usize] as char);
    }
    out
}

/// `count` random bytes. The system's generator failing is not something a
/// server can go on after, so it is reported to the caller.
pub fn random_bytes(count: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0u8; count];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "the system has no random numbers".to_owned())?;
    Ok(bytes)
}

/// An id such as `wb_3f9a...`: a prefix and 16 random hex digits.
pub fn new_id(prefix: &str) -> Result<String, String> {
    Ok(format!("{prefix}_{}", hex_of(&random_bytes(8)?)))
}

/// A person's id is a hash of the `client_id` the browser keeps, so that the
/// id other people see can not be used to speak as them.
pub fn user_id(client_id: &str) -> String {
    format!("u_{}", &sha256_hex(client_id.as_bytes())[..16])
}

pub fn color_of(id: &str) -> &'static str {
    let hash = digest(&SHA256, id.as_bytes());
    PALETTE[hash.as_ref()[0] as usize % PALETTE.len()]
}

const URL_SAFE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url without padding.
pub fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        let letters = chunk.len() + 1;
        for i in 0..letters {
            out.push(URL_SAFE[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// A new token secret: `ast_` and 43 characters from 32 random bytes.
pub fn new_secret() -> Result<String, String> {
    Ok(format!("ast_{}", base64url(&random_bytes(32)?)))
}

/// What is stored of a secret.
pub fn secret_hash(secret: &str) -> String {
    sha256_hex(secret.as_bytes())
}

/// 16 to 64 characters of `[A-Za-z0-9_-]`.
pub fn is_plain_id(text: &str) -> bool {
    (16..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_ast_and_43_characters_and_never_the_same_twice() {
        let a = new_secret().unwrap();
        let b = new_secret().unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with("ast_"));
        assert_eq!(a.len(), 4 + 43);
        assert!(
            a[4..]
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        );
        assert_eq!(secret_hash(&a).len(), 64);
    }

    #[test]
    fn base64url_matches_the_standard_examples() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn user_ids_hide_the_client_id_and_colours_are_stable() {
        let id = user_id("abcdefghijklmnop");
        assert!(id.starts_with("u_") && !id.contains("abcdefghijklmnop"));
        assert_eq!(id, user_id("abcdefghijklmnop"));
        assert_eq!(color_of(&id), color_of(&id));
        assert!(PALETTE.contains(&color_of(&id)));
        let mut sorted = PALETTE.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), PALETTE.len());
        assert!(
            is_plain_id("abcdefghijklmnop")
                && !is_plain_id("short")
                && !is_plain_id("has space in it.....")
        );
    }
}
