//! Masking likely secrets before text goes to a model provider: the user's
//! messages and every tool result. It catches the usual shapes: PEM private
//! key blocks, `password=` / `secret:`-style assignments, `Authorization`
//! headers, passwords in URLs (`scheme://user:pass@host`) and well-known
//! token formats (`sk-…`, `ghp_…`, `AKIA…`, `xoxb-…` and a few more).
//!
//! It is a safety net, not a guarantee: a secret in an unusual shape goes
//! through, and ordinary text that looks like an assignment (`Password: see
//! below`) is masked too. The scanning is written by hand, without regular
//! expressions. Every pattern is ASCII, so the scanning works on bytes and
//! only ever cuts the text next to an ASCII character, which keeps any
//! other text (CJK included) intact.

use std::ops::Range;

/// What a secret is replaced with.
pub const MASK: &str = "[REDACTED]";
const KEY_MASK: &str = "[REDACTED PRIVATE KEY]";

/// The text with its secrets masked, and how many were.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Redacted {
    pub text: String,
    pub count: usize,
}

/// Mask each of `secrets` wherever it appears in `text`, besides the
/// likely secrets [`redact`] finds: for values the program knows are
/// secret (an API key, the values of extra request headers) and that a
/// server's error message may repeat. Secrets shorter than 4 bytes are
/// left alone (they would mask ordinary words).
pub fn redact_secrets(text: &str, secrets: &[&str]) -> Redacted {
    let mut found = redact(text);
    for secret in secrets.iter().filter(|secret| secret.len() >= 4) {
        let hits = found.text.matches(secret).count();
        if hits > 0 {
            found.text = found.text.replace(secret, MASK);
            found.count += hits;
        }
    }
    found
}

/// Mask the likely secrets in `text`. Running it again on its own output
/// changes nothing.
pub fn redact(text: &str) -> Redacted {
    let mut count = 0;
    let text = private_keys(text, &mut count);
    let text = url_credentials(&text, &mut count);
    let text = assignments(&text, &mut count);
    let text = tokens(&text, &mut count);
    Redacted { text, count }
}

/// Where the likely secrets are in `text`: byte ranges, in order, none
/// overlapping, on character boundaries. What [`redact`] would mask, found
/// on the text as it is, for text that goes out in pieces: a secret that
/// is cut by the edge of a piece (a key half in the text before a selection
/// and half in the selection) is found on the whole and then masked in each
/// piece it touches (see [`redact_parts`]).
pub fn secret_ranges(text: &str) -> Vec<Range<usize>> {
    found(text).into_iter().map(|hit| hit.range).collect()
}

/// Mask the likely secrets in text that is sent in `parts` which follow
/// one another in the document (the text before a selection, the selection,
/// the text after it). The secrets are looked for in the parts joined, and
/// every part a secret touches has its share of it masked, so a key
/// split by the edge of the selection is masked on both sides. Returns the
/// masked parts, in the same order, and how many secrets were masked.
pub fn redact_parts(parts: &[&str]) -> (Vec<String>, usize) {
    let joined: String = parts.concat();
    let hits = found(&joined);
    let mut masked = Vec::with_capacity(parts.len());
    let mut offset = 0;
    for part in parts {
        let (start, end) = (offset, offset + part.len());
        let mut out = String::with_capacity(part.len());
        let mut at = start;
        for hit in hits
            .iter()
            .filter(|hit| hit.range.start < end && hit.range.end > start)
        {
            let from = hit.range.start.max(start);
            out.push_str(&joined[at..from]);
            out.push_str(hit.mask);
            at = hit.range.end.min(end);
        }
        out.push_str(&joined[at..end]);
        masked.push(out);
        offset = end;
    }
    (masked, hits.len())
}

/// A secret found in a text and what it is masked with.
struct Hit {
    range: Range<usize>,
    mask: &'static str,
}

/// Every kind of secret, each looked for in `text` as it is, put in order
/// with the overlapping ones made one.
fn found(text: &str) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    let kinds: [(Vec<Range<usize>>, &'static str); 4] = [
        (private_key_ranges(text), KEY_MASK),
        (url_credential_ranges(text), MASK),
        (assignment_ranges(text), MASK),
        (token_ranges(text), MASK),
    ];
    for (ranges, mask) in kinds {
        hits.extend(ranges.into_iter().map(|range| Hit { range, mask }));
    }
    hits.sort_by_key(|hit| (hit.range.start, std::cmp::Reverse(hit.range.end)));
    let mut merged: Vec<Hit> = Vec::with_capacity(hits.len());
    for hit in hits {
        match merged.last_mut() {
            Some(last) if hit.range.start < last.range.end => {
                last.range.end = last.range.end.max(hit.range.end);
                if hit.mask == KEY_MASK {
                    last.mask = KEY_MASK;
                }
            }
            _ => merged.push(hit),
        }
    }
    merged
}

/// `text` with each of `ranges` (in order, not overlapping) replaced by
/// `mask`.
fn mask_ranges(text: &str, ranges: &[Range<usize>], mask: &str, count: &mut usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for range in ranges {
        out.push_str(&text[copied..range.start]);
        out.push_str(mask);
        copied = range.end;
    }
    out.push_str(&text[copied..]);
    *count += ranges.len();
    out
}

/// `-----BEGIN … PRIVATE KEY-----` up to its `-----END …-----` line, or to
/// the end of the text when the end line is missing.
fn private_keys(text: &str, count: &mut usize) -> String {
    mask_ranges(text, &private_key_ranges(text), KEY_MASK, count)
}

fn private_key_ranges(text: &str) -> Vec<Range<usize>> {
    const BEGIN: &str = "-----BEGIN ";
    const END: &str = "-----END ";
    let mut ranges = Vec::new();
    let mut pos = 0;
    while let Some(found) = text[pos..].find(BEGIN) {
        let start = pos + found;
        let block = &text[start..];
        let header_end = block[BEGIN.len()..]
            .find("-----")
            .map(|at| BEGIN.len() + at + 5);
        let is_private = header_end.is_some_and(|end| {
            !block[..end].contains('\n') && block[..end].contains("PRIVATE KEY")
        });
        let Some(header_end) = header_end.filter(|_| is_private) else {
            pos = start + BEGIN.len();
            continue;
        };
        let end = block[header_end..]
            .find(END)
            .map(|at| header_end + at + END.len())
            .map(|after| {
                block[after..]
                    .find("-----")
                    .map_or(block.len(), |at| after + at + 5)
            })
            .unwrap_or(block.len());
        ranges.push(start..start + end);
        pos = start + end;
    }
    ranges
}

/// The password in `scheme://user:password@host`.
fn url_credentials(text: &str, count: &mut usize) -> String {
    mask_ranges(text, &url_credential_ranges(text), MASK, count)
}

fn url_credential_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut pos = 0;
    while let Some(found) = text[pos..].find("://") {
        let separator = pos + found;
        let authority_start = separator + 3;
        let authority_len = text[authority_start..]
            .find(|c: char| {
                matches!(c, '/' | '?' | '#' | '"' | '\'' | '<' | '>' | '`' | ')')
                    || c.is_whitespace()
            })
            .unwrap_or(text.len() - authority_start);
        let authority_end = authority_start + authority_len;
        let authority = &text[authority_start..authority_end];
        let has_scheme = text[..separator]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric());
        let password = authority.rfind('@').and_then(|at| {
            let colon = authority[..at].find(':')?;
            let password = &authority[colon + 1..at];
            (!password.is_empty() && password != MASK).then_some((colon, at))
        });
        if let Some((colon, at)) = password
            && has_scheme
        {
            ranges.push(authority_start + colon + 1..authority_start + at);
        }
        pos = authority_end;
    }
    ranges
}

/// Names whose value is a secret, matched at the end of an identifier so
/// `DB_PASSWORD`, `client_secret` and `x-api-key` count but `secretary`
/// does not. `pwd` is left out: `PWD` is the working directory.
const SECRET_NAMES: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "secret",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "private_key",
    "token",
    "authorization",
];

fn is_identifier(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')
}

/// `name = value`, `name: value`, `"name": "value"` for the names above.
/// An `Authorization` value runs to the end of its line (`Bearer …`, `Basic
/// …`).
fn assignments(text: &str, count: &mut usize) -> String {
    mask_ranges(text, &assignment_ranges(text), MASK, count)
}

fn assignment_ranges(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let lower = text.to_ascii_lowercase();
    let len = bytes.len();
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < len {
        if !is_identifier(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < len && is_identifier(bytes[i]) {
            i += 1;
        }
        let name = &lower[start..i];
        let Some(&key) = SECRET_NAMES.iter().find(|key| name.ends_with(*key)) else {
            continue;
        };
        let mut j = i;
        if j < len && matches!(bytes[j], b'"' | b'\'') {
            j += 1;
        }
        while j < len && matches!(bytes[j], b' ' | b'\t') {
            j += 1;
        }
        if j >= len || !matches!(bytes[j], b'=' | b':') {
            continue;
        }
        j += 1;
        if j < len && bytes[j] == b'=' {
            j += 1;
        }
        while j < len && matches!(bytes[j], b' ' | b'\t') {
            j += 1;
        }
        let (value_start, value_end) = if j < len && matches!(bytes[j], b'"' | b'\'') {
            let quote = bytes[j] as char;
            let start = j + 1;
            let end = text[start..]
                .find([quote, '\n'])
                .map_or(len, |at| start + at);
            (start, end)
        } else if key == "authorization" {
            // To the end of the line, or of the quoted string the header
            // is in (`curl -H "Authorization: …"`).
            let end = text[j..]
                .find(['\n', '\r', '"', '\'', '`'])
                .map_or(len, |at| j + at);
            (j, text[j..end].trim_end().len() + j)
        } else {
            let end = text[j..]
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(
                            c,
                            ',' | ';' | '&' | '"' | '\'' | '<' | '>' | ')' | ']' | '}'
                        )
                })
                .map_or(len, |at| j + at);
            (j, end)
        };
        let value = &text[value_start..value_end];
        if value.is_empty() || value.starts_with("[REDACTED") || value.starts_with(['{', '[']) {
            i = i.max(value_end);
            continue;
        }
        ranges.push(value_start..value_end);
        i = value_end;
    }
    ranges
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

/// Well-known token formats, as whole words.
fn tokens(text: &str, count: &mut usize) -> String {
    mask_ranges(text, &token_ranges(text), MASK, count)
}

fn token_ranges(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !is_word(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && is_word(bytes[i]) {
            i += 1;
        }
        if is_token(&text[start..i]) {
            ranges.push(start..i);
        }
    }
    ranges
}

fn is_token(word: &str) -> bool {
    // A random part: long enough, with letters and digits in it, so words
    // like `sk-learn-related-packages` are not taken for keys.
    let random = |prefix: &str, min: usize| {
        word.starts_with(prefix) && {
            let rest = &word[prefix.len()..];
            rest.len() >= min
                && rest.bytes().any(|b| b.is_ascii_digit())
                && rest.bytes().any(|b| b.is_ascii_alphabetic())
        }
    };
    random("sk-", 20)
        || ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"]
            .iter()
            .any(|prefix| random(prefix, 30))
        || random("github_pat_", 30)
        || random("glpat-", 20)
        || ["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-"]
            .iter()
            .any(|prefix| random(prefix, 10))
        || ((word.starts_with("AKIA") || word.starts_with("ASIA"))
            && word.len() == 20
            && word[4..]
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
        || (word.starts_with("AIza") && word.len() == 39)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn masked(text: &str) -> (String, usize) {
        let redacted = redact(text);
        // Masking is stable: a second pass finds nothing new.
        assert_eq!(redact(&redacted.text).text, redacted.text);
        assert_eq!(redact(&redacted.text).count, 0);
        (redacted.text, redacted.count)
    }

    #[test]
    fn private_key_blocks_are_masked_whole() {
        let text = "key:\n-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAA\nAAAA\n-----END OPENSSH PRIVATE KEY-----\nafter";
        assert_eq!(
            masked(text),
            ("key:\n[REDACTED PRIVATE KEY]\nafter".into(), 1)
        );
        let cut = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow";
        assert_eq!(masked(cut), ("[REDACTED PRIVATE KEY]".into(), 1));
        let certificate = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----";
        assert_eq!(masked(certificate), (certificate.into(), 0));
    }

    #[test]
    fn assignments_lose_their_values() {
        assert_eq!(
            masked("password=hunter2 user=bob"),
            ("password=[REDACTED] user=bob".into(), 1)
        );
        assert_eq!(masked("passwd: abc123"), ("passwd: [REDACTED]".into(), 1));
        assert_eq!(
            masked("export AWS_SECRET=xyz; DB_PASSWORD = 's3 cret'"),
            (
                "export AWS_SECRET=[REDACTED]; DB_PASSWORD = '[REDACTED]'".into(),
                2
            )
        );
        assert_eq!(
            masked(r#"{"api_key": "abc", "name": "x"}"#),
            (r#"{"api_key": "[REDACTED]", "name": "x"}"#.into(), 1)
        );
        assert_eq!(
            masked("https://x.test/cb?access_token=abc&state=1"),
            (
                "https://x.test/cb?access_token=[REDACTED]&state=1".into(),
                1
            )
        );
        // Not assignments, or not secret names.
        for text in [
            "The secretary said: hello",
            "max_tokens=64000",
            "password reset link",
            "PWD=/home/me",
            "secret = {",
        ] {
            assert_eq!(masked(text), (text.into(), 0), "{text}");
        }
    }

    #[test]
    fn authorization_headers_are_masked_to_the_end_of_the_line() {
        assert_eq!(
            masked("GET / HTTP/1.1\r\nAuthorization: Bearer abc.def\r\nHost: x"),
            (
                "GET / HTTP/1.1\r\nAuthorization: [REDACTED]\r\nHost: x".into(),
                1
            )
        );
        assert_eq!(
            masked(r#"curl -H "Authorization: Basic dXNlcjpwYXNz" https://x.test"#),
            (
                r#"curl -H "Authorization: [REDACTED]" https://x.test"#.into(),
                1
            )
        );
    }

    #[test]
    fn credentials_in_urls_are_masked() {
        assert_eq!(
            masked("postgres://admin:pa55w0rd@db.local:5432/app and https://example.com/a:b@c"),
            (
                "postgres://admin:[REDACTED]@db.local:5432/app and https://example.com/a:b@c"
                    .into(),
                1
            )
        );
        assert_eq!(
            masked("git clone https://user@github.com/x"),
            ("git clone https://user@github.com/x".into(), 0)
        );
    }

    #[test]
    fn token_shapes_are_masked() {
        let cases = [
            "sk-ant-api03-AbCdEf0123456789abcdefXYZ",
            "sk-proj-1234567890abcdefghijKLMN",
            "ghp_0123456789abcdefghijABCDEFGHIJ012345",
            "github_pat_11ABCDEFG0123456789_abcdefghijklmnop",
            "AKIAIOSFODNN7EXAMPLE",
            "xoxb-123456789012-abcdefABCDEF",
            "glpat-abcdefghij0123456789",
        ];
        for token in cases {
            let (text, count) = masked(&format!("key {token}, done"));
            assert_eq!(
                (text.as_str(), count),
                ("key [REDACTED], done", 1),
                "{token}"
            );
        }
        for word in [
            "sk-learn-related-packages",
            "AKIA",
            "risk-assessment-2024-draft-v2",
        ] {
            assert_eq!(masked(word), (word.into(), 0), "{word}");
        }
    }

    #[test]
    fn other_text_is_untouched() {
        let text = "日本語の文章です。パスワードの話をしますが、値はありません。\n한국어 텍스트\n中文：密钥管理\n\
                    Ordinary English with key: value pairs and a URL https://example.com/path?q=1";
        assert_eq!(masked(text), (text.into(), 0));
        // Secrets next to CJK text are still found, and the CJK text kept.
        assert_eq!(
            masked("鍵は sk-abcdefghij0123456789XYZ です。password=秘密の値 終わり"),
            ("鍵は [REDACTED] です。password=[REDACTED] 終わり".into(), 2)
        );
    }

    #[test]
    fn known_secrets_are_masked_wherever_a_message_repeats_them() {
        let out = redact_secrets(
            "denied: value hunter-2222 for hunter-2222!",
            &["hunter-2222"],
        );
        assert_eq!(out.text, "denied: value [REDACTED] for [REDACTED]!");
        assert_eq!(out.count, 2);
        // A very short secret would mask ordinary words, so it is left.
        assert_eq!(redact_secrets("a b c", &["b"]).text, "a b c");
    }

    const SPLIT_KEY: &str = "API_KEY=sk-test-0123456789abcdef0123456789";

    #[test]
    fn ranges_are_found_on_the_text_as_it_is() {
        let text = format!("中文 {SPLIT_KEY} 日本語 password=hunter2");
        let ranges = secret_ranges(&text);
        let found: Vec<&str> = ranges.iter().map(|range| &text[range.clone()]).collect();
        assert_eq!(found, vec!["sk-test-0123456789abcdef0123456789", "hunter2"]);
        // In order, none overlapping, on character boundaries.
        for pair in ranges.windows(2) {
            assert!(pair[0].end <= pair[1].start);
        }
        assert!(secret_ranges("nothing here, 全部普通").is_empty());
        assert!(secret_ranges("").is_empty());
    }

    #[test]
    fn a_key_split_by_the_edge_of_a_part_is_masked_in_every_part() {
        // Only the hex part is selected: the key starts in the text before.
        let (before, rest) = SPLIT_KEY.split_at("API_KEY=sk-test-".len());
        let parts = [&format!("note\n{before}") as &str, rest, "\nmore text"];
        let (masked, count) = redact_parts(&parts);
        assert_eq!(count, 1);
        assert_eq!(masked[0], "note\nAPI_KEY=[REDACTED]");
        assert_eq!(masked[1], "[REDACTED]");
        assert_eq!(masked[2], "\nmore text");
        for part in &masked {
            assert!(!part.contains("0123456789abcdef"), "{part}");
        }
        // A cut in the middle of the hex part too, and in the middle of
        // a token with no assignment.
        for cut in 1..SPLIT_KEY.len() {
            let (a, b) = SPLIT_KEY.split_at(cut);
            let (masked, _) = redact_parts(&[a, b]);
            let all = masked.concat();
            assert!(!all.contains("0123456789abcdef"), "cut {cut}: {all}");
        }
        let token = "sk-proj-1234567890abcdefghijKLMN";
        for cut in 1..token.len() {
            let (a, b) = token.split_at(cut);
            let (masked, count) = redact_parts(&["use ", a, b, " now"]);
            assert_eq!(count, 1, "cut {cut}");
            assert!(!masked.concat().contains("1234567890"), "cut {cut}");
        }
    }

    #[test]
    fn parts_without_secrets_and_whole_secrets_come_out_as_redact_would() {
        let parts = ["日本語の前 ", "password=hunter2", " 中文 https://x.test/a"];
        let (masked, count) = redact_parts(&parts);
        assert_eq!(count, 1);
        assert_eq!(masked.concat(), redact(&parts.concat()).text);
        let (plain, none) = redact_parts(&["a", "", "b"]);
        assert_eq!((plain, none), (vec!["a".into(), "".into(), "b".into()], 0));
        assert_eq!(redact_parts(&[]), (Vec::<String>::new(), 0));
    }

    #[test]
    fn a_private_key_block_is_masked_across_parts() {
        let block =
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----";
        let (a, b) = block.split_at(40);
        let (masked, count) = redact_parts(&["x\n", a, b, "\ny"]);
        assert_eq!(count, 1);
        assert!(!masked.concat().contains("MIIEow"));
        assert_eq!(masked[0], "x\n");
        assert_eq!(masked[3], "\ny");
    }
}
