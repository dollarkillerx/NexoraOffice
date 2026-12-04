//! Tests of the shape names of the gallery (`i18n_shapes.rs`).

use std::collections::HashSet;

use crate::i18n::Language;
use crate::i18n_shapes::{GALLERY, name};

#[test]
fn the_gallery_lists_every_preset_once() {
    let mut listed: Vec<&str> = GALLERY
        .iter()
        .flat_map(|family| family.iter().copied())
        .collect();
    let mut wanted = aster_shapes::preset_names();
    listed.sort_unstable();
    wanted.sort_unstable();
    assert_eq!(listed, wanted);
    let distinct: HashSet<&str> = listed.iter().copied().collect();
    assert_eq!(distinct.len(), listed.len(), "a preset is listed twice");
}

#[test]
fn every_preset_has_a_name_in_every_language_and_no_two_share_one() {
    for language in Language::ALL {
        let mut seen = HashSet::new();
        for preset in aster_shapes::preset_names() {
            let text = name(language, preset)
                .unwrap_or_else(|| panic!("{language:?} has no name for {preset}"));
            assert!(!text.trim().is_empty(), "{language:?} {preset}");
            assert!(!text.contains('{'), "{language:?} {preset}: {text}");
            assert!(
                seen.insert(text),
                "{language:?}: two shapes are called {text}"
            );
        }
    }
    assert_eq!(name(Language::En, "noSuchShape"), None);
}

#[test]
fn the_two_chinese_scripts_are_kept_apart() {
    let simplified_only = [
        '边', '线', '图', '头', '标', '号', '圆', '点', '连', '显', '决', '过', '动', '储',
    ];
    for preset in aster_shapes::preset_names() {
        let traditional = name(Language::ZhHant, preset).unwrap();
        assert!(
            !traditional.contains(simplified_only),
            "zh-Hant {preset}: {traditional}"
        );
    }
    let traditional_only = [
        '邊', '線', '圖', '頭', '標', '號', '點', '連', '顯', '決', '過', '儲',
    ];
    for preset in aster_shapes::preset_names() {
        let simplified = name(Language::ZhHans, preset).unwrap();
        assert!(
            !simplified.contains(traditional_only),
            "zh-Hans {preset}: {simplified}"
        );
    }
}
