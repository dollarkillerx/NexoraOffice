//! Tests of the animation words (`i18n_anim.rs`): every text in every
//! language, a name for every preset and direction of the catalogue, and
//! names that tell effects of one class apart.

use crate::i18n::Language;
use crate::i18n_anim::{preset_keys, preset_name, subtype_keys, subtype_name, text};
use aster_slides::EffectClass;
use aster_slides::animate::CATALOGUE;

#[test]
fn every_text_of_every_language_is_there() {
    for language in Language::ALL {
        for (name, value) in text(language).fields() {
            assert!(!value.trim().is_empty(), "{language:?} {name} is empty");
        }
    }
}

#[test]
fn templates_keep_their_placeholders_in_every_language() {
    let needs: &[(&str, &[&str])] = &[
        ("field_error", &["{min}", "{max}"]),
        ("effects_many", &["{count}"]),
        ("clicks_many", &["{count}"]),
        ("custom_effect", &["{class}"]),
        ("shape_paragraph", &["{shape}", "{paragraph}"]),
        ("paragraph_one", &["{n}"]),
        ("paragraph_range", &["{from}", "{to}"]),
        ("row_label", &["{n}"]),
    ];
    for language in Language::ALL {
        let fields = text(language).fields();
        for (name, holes) in needs {
            let value = fields.iter().find(|(n, _)| n == name).unwrap().1;
            for hole in *holes {
                assert!(value.contains(hole), "{language:?} {name} lacks {hole}");
            }
        }
    }
}

#[test]
fn the_catalogue_has_a_name_in_every_language() {
    let keys = preset_keys();
    for preset in CATALOGUE {
        assert!(keys.contains(&preset.key), "{} has no names", preset.key);
        for sub in preset.subtypes {
            if !sub.key.is_empty() {
                assert!(
                    subtype_keys().contains(&sub.key),
                    "{} has no names",
                    sub.key
                );
            }
        }
    }
    for language in Language::ALL {
        for preset in CATALOGUE {
            let name = preset_name(language, preset.key).expect("a name");
            assert!(!name.is_empty());
            for sub in preset.subtypes.iter().filter(|s| !s.key.is_empty()) {
                assert!(!subtype_name(language, sub.key).unwrap().is_empty());
            }
        }
    }
}

#[test]
fn names_within_one_class_differ() {
    for language in Language::ALL {
        for class in [
            EffectClass::Entrance,
            EffectClass::Emphasis,
            EffectClass::Exit,
            EffectClass::Path,
        ] {
            let mut seen: Vec<&str> = Vec::new();
            for preset in CATALOGUE.iter().filter(|p| p.class == class) {
                let name = preset_name(language, preset.key).unwrap();
                assert!(
                    !seen.contains(&name),
                    "{language:?}: {name} twice in {class:?}"
                );
                seen.push(name);
            }
        }
        // The directions of one preset differ too.
        for preset in CATALOGUE {
            let names: Vec<&str> = preset
                .subtypes
                .iter()
                .filter(|s| !s.key.is_empty())
                .map(|s| subtype_name(language, s.key).unwrap())
                .collect();
            for (i, a) in names.iter().enumerate() {
                assert!(
                    !names[i + 1..].contains(a),
                    "{language:?} {}: {a}",
                    preset.key
                );
            }
        }
    }
}
