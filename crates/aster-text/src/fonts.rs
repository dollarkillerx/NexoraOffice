//! The font families installed on the machine, for a font list.
//!
//! [`installed_families`] asks the system's font database once (the same
//! one the shaper draws with), reads for each family the names its font
//! file gives it in other languages and whether it has the characters of
//! Han, kana, Hangul and Latin text, and keeps the sorted answer for the
//! rest of the run. The first call reads one font file per family, which
//! takes a moment: call it from a worker thread. Families whose name
//! starts with a dot (the system's hidden ones) are left out.

use std::sync::OnceLock;

use parley::fontique::{Collection, CollectionOptions};

use crate::bold::{be16, directory, tables};

/// One installed font family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FamilyInfo {
    /// The name to store in a file and to ask the shaper for.
    pub name: String,
    /// The family's names in other languages, as `(language tag, name)`:
    /// `zh-CN`, `zh-TW`, `ja`, `ko` and the like, as the font file gives
    /// them, without the one that is [`name`](Self::name).
    pub localized: Vec<(String, String)>,
    /// Has the characters of Chinese (a common Han character).
    pub han: bool,
    /// Has hiragana.
    pub kana: bool,
    /// Has Hangul syllables.
    pub hangul: bool,
    /// Has the Latin letters.
    pub latin: bool,
}

impl FamilyInfo {
    /// The name to show to a reader of `language` (a tag such as `zh-CN`,
    /// `ja` or `en-US`): the name the font gives for that language when it
    /// has one, else the family name.
    pub fn display_name(&self, language: &str) -> &str {
        let wanted = language.to_ascii_lowercase();
        let base = wanted.split(['-', '_']).next().unwrap_or("");
        let exact = self
            .localized
            .iter()
            .find(|(tag, _)| tag.eq_ignore_ascii_case(&wanted));
        // `zh` without a region: Simplified.
        let loose = || {
            self.localized.iter().find(|(tag, _)| {
                let tag = tag.to_ascii_lowercase();
                tag == base || (base == "zh" && wanted == "zh" && tag == "zh-cn")
            })
        };
        exact
            .or_else(loose)
            .map_or(self.name.as_str(), |(_, name)| name.as_str())
    }
}

static FAMILIES: OnceLock<Vec<FamilyInfo>> = OnceLock::new();

/// Every installed font family, sorted by name (case-insensitively), the
/// hidden system ones left out. Computed on the first call and kept; reads
/// font files, so call it from a worker thread the first time.
pub fn installed_families() -> &'static [FamilyInfo] {
    FAMILIES.get_or_init(scan)
}

fn scan() -> Vec<FamilyInfo> {
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    let ids: Vec<_> = collection.family_ids().collect();
    let mut out: Vec<FamilyInfo> = Vec::new();
    for id in ids {
        let Some(family) = collection.family(id) else {
            continue;
        };
        let name = family.name().to_owned();
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let mut info = FamilyInfo {
            name,
            localized: Vec::new(),
            han: false,
            kana: false,
            hangul: false,
            latin: false,
        };
        // One face stands for the family: the default one, or the first.
        if let Some(font) = family.default_font().or_else(|| family.fonts().first())
            && let Some(blob) = font.load(None)
        {
            let data = blob.data();
            let covers = font
                .charmap_index()
                .charmap(data)
                .map(|map| move |c: u32| map.map(c).is_some_and(|g| g != 0));
            if let Some(covers) = covers {
                info.han = covers(0x4E2D);
                info.kana = covers(0x3042);
                info.hangul = covers(0xD55C);
                info.latin = covers(u32::from(b'A'));
            }
            info.localized = localized_names(data, font.index())
                .into_iter()
                .filter(|(_, other)| *other != info.name)
                .collect();
        }
        out.push(info);
    }
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    out.dedup_by(|a, b| a.name == b.name);
    out
}

/// The family names (name ids 16, else 1) a face gives in each language,
/// as `(language tag, name)`; English is left out.
fn localized_names(data: &[u8], index: u32) -> Vec<(String, String)> {
    let mut out: Vec<(String, String, bool)> = Vec::new();
    let Some(base) = directory(data, index) else {
        return Vec::new();
    };
    let Some(all) = tables(data, base) else {
        return Vec::new();
    };
    let Some(&(_, start, length)) = all.iter().find(|t| &t.0 == b"name") else {
        return Vec::new();
    };
    let table = &data[start..start + length];
    let (Some(count), Some(strings)) = (be16(table, 2), be16(table, 4)) else {
        return Vec::new();
    };
    for i in 0..count.min(4_096) {
        let record = 6 + 12 * i;
        let (Some(platform), Some(language), Some(id), Some(len), Some(offset)) = (
            be16(table, record),
            be16(table, record + 4),
            be16(table, record + 6),
            be16(table, record + 8),
            be16(table, record + 10),
        ) else {
            break;
        };
        if !matches!(id, 1 | 16) {
            continue;
        }
        let tag = match (platform, language) {
            (3, 0x0804 | 0x1004) | (1, 33) => "zh-CN",
            (3, 0x0404 | 0x0C04 | 0x1404) | (1, 19) => "zh-TW",
            (3, 0x0411) | (1, 11) => "ja",
            (3, 0x0412) | (1, 23) => "ko",
            (3, 0x0407) => "de",
            (3, 0x040C) => "fr",
            (3, 0x0C0A | 0x040A) => "es",
            (3, 0x0419) => "ru",
            _ => continue,
        };
        let Some(raw) = table.get(strings + offset..strings + offset + len) else {
            continue;
        };
        let text = match platform {
            3 => {
                let (pairs, _) = raw.as_chunks::<2>();
                let units: Vec<u16> = pairs.iter().map(|b| u16::from_be_bytes(*b)).collect();
                String::from_utf16_lossy(&units)
            }
            // Mac Roman names in Asian languages are in their own
            // encodings: only names that are plain ASCII are taken.
            _ if raw.is_ascii() => String::from_utf8_lossy(raw).into_owned(),
            _ => continue,
        };
        let text = text.trim().to_owned();
        if text.is_empty() || text.chars().any(char::is_control) {
            continue;
        }
        // Id 16 (the typographic family) wins over id 1.
        let typographic = id == 16;
        match out.iter_mut().find(|(t, _, _)| t == tag) {
            Some(slot) if typographic && !slot.2 => *slot = (tag.to_owned(), text, true),
            Some(_) => {}
            None => out.push((tag.to_owned(), text, typographic)),
        }
    }
    out.into_iter().map(|(t, n, _)| (t, n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font with only a name table: family names in several languages.
    fn named(records: &[(u16, u16, u16, &[u8])]) -> Vec<u8> {
        let mut strings: Vec<u8> = Vec::new();
        let mut table = vec![0, 0];
        table.extend((records.len() as u16).to_be_bytes());
        let header = 6 + 12 * records.len();
        table.extend((header as u16).to_be_bytes());
        for (platform, language, id, text) in records {
            for v in [
                *platform,
                1,
                *language,
                *id,
                text.len() as u16,
                strings.len() as u16,
            ] {
                table.extend(v.to_be_bytes());
            }
            strings.extend(*text);
        }
        table.extend(strings);
        let mut out = vec![0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        out.extend(b"name");
        out.extend(0u32.to_be_bytes());
        out.extend(28u32.to_be_bytes());
        out.extend((table.len() as u32).to_be_bytes());
        out.extend(table);
        out
    }

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_be_bytes).collect()
    }

    #[test]
    fn a_font_gives_its_name_in_other_languages() {
        let zh = utf16("示例体");
        let ja = utf16("見本");
        let en = utf16("Sample");
        let data = named(&[
            (3, 0x0409, 1, &en),
            (3, 0x0804, 1, &zh),
            (3, 0x0411, 1, &ja),
            (3, 0x0804, 16, &utf16("示例")),
            (1, 11, 1, &[0x82, 0xA0]),
        ]);
        let names = localized_names(&data, 0);
        assert_eq!(
            names,
            vec![
                ("zh-CN".to_owned(), "示例".to_owned()),
                ("ja".to_owned(), "見本".to_owned())
            ]
        );
        assert!(localized_names(&[1, 2, 3], 0).is_empty());
    }

    #[test]
    fn the_display_name_follows_the_language_and_falls_back() {
        let info = FamilyInfo {
            name: "Sample".into(),
            localized: vec![
                ("zh-CN".into(), "示例".into()),
                ("ja".into(), "見本".into()),
            ],
            han: true,
            kana: false,
            hangul: false,
            latin: true,
        };
        assert_eq!(info.display_name("zh-CN"), "示例");
        assert_eq!(info.display_name("zh"), "示例");
        assert_eq!(info.display_name("ja-JP"), "見本");
        assert_eq!(info.display_name("en-US"), "Sample");
        assert_eq!(info.display_name("zh-TW"), "Sample");
    }

    #[test]
    fn the_installed_list_is_sorted_and_has_no_hidden_families() {
        let list = installed_families();
        assert!(list.iter().all(|f| !f.name.starts_with('.')));
        assert!(
            list.windows(2)
                .all(|w| w[0].name.to_lowercase() <= w[1].name.to_lowercase())
        );
        // The second call is the cached one.
        assert!(std::ptr::eq(list, installed_families()));
    }
}
