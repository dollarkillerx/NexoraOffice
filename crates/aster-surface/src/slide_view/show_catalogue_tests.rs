//! Seam of animation (N) and the show's player (M): every effect the
//! catalogue can make is read back with behaviours the player plays, and a
//! frame in the middle of it differs from the first and from the last.

use aster_slides::animate::{CATALOGUE, NewEffect, Options};
use aster_slides::{Effect, EffectClass};

use super::{Statics, play};

const ST: Statics = Statics {
    x: 0.4,
    y: 0.4,
    w: 0.2,
    h: 0.2,
    fill: Some([0, 0, 255]),
    line: None,
};

fn made(key: &str, subtype: u32, options: Options, duration: Option<u32>) -> Effect {
    let preset = aster_slides::animate::by_key(key).unwrap();
    let mut new = NewEffect::new(preset, 2);
    new.subtype = subtype;
    new.options = options;
    new.duration_ms = duration;
    aster_ooxml::animate::make_effect(&new).unwrap_or_else(|| panic!("{key} can be made"))
}

#[test]
fn every_effect_of_the_catalogue_plays_and_changes_between_its_start_and_end() {
    let mut count = 0;
    for preset in CATALOGUE {
        let options = match preset.key {
            "path" => Options::line_to(0.3, 0.1),
            _ => Options::default(),
        };
        for subtype in preset.subtypes {
            let effect = made(preset.key, subtype.value, options.clone(), None);
            count += 1;
            let what = format!("{} {}", preset.key, subtype.value);
            assert_eq!(effect.class, preset.class, "{what}");
            assert_eq!(effect.preset, preset.preset, "{what}");
            assert!(effect.is_playable(), "{what} is played from its behaviours");
            if preset.instant() {
                continue;
            }
            let duration = f64::from(effect.duration_ms);
            assert!(duration > 0.0, "{what} takes time");
            let start = play(&effect, &ST, 0.0);
            let middle = play(&effect, &ST, duration / 2.0);
            let end = play(&effect, &ST, f64::INFINITY);
            assert_ne!(start, middle, "{what}: the middle differs from the start");
            assert_ne!(middle, end, "{what}: the middle differs from the end");
            assert_ne!(start, end, "{what}: the end differs from the start");
        }
    }
    assert_eq!(count, 27, "the catalogue's effects and subtypes");
}

#[test]
fn a_path_effect_moves_to_where_its_path_goes() {
    let effect = made("path", 0, Options::line_to(0.3, 0.1), None);
    assert_eq!(effect.class, EffectClass::Path);
    let end = play(&effect, &ST, f64::from(effect.duration_ms));
    assert!(
        (end.pose.dx - 0.3).abs() < 0.01 && (end.pose.dy - 0.1).abs() < 0.01,
        "{:?}",
        end.pose
    );
}

#[test]
fn an_effect_of_two_minutes_is_written_read_and_played_for_two_minutes() {
    let effect = made("fade", 0, Options::default(), Some(120_000));
    assert_eq!(effect.duration_ms, 120_000);
    assert!(
        effect
            .behaviours
            .iter()
            .any(|b| b.timing.end_ms() as u32 == 120_000),
        "the behaviour plays as long as the effect"
    );
    let half = play(&effect, &ST, 60_000.0);
    let end = play(&effect, &ST, 119_999.0);
    assert_ne!(half, end, "still fading a second before the end");
    let longest = made("fade", 0, Options::default(), Some(u32::MAX));
    assert_eq!(longest.duration_ms, aster_slides::animate::MAX_EFFECT_MS);
    assert_eq!(
        aster_slides::animate::MAX_EFFECT_MS,
        aster_slides::show::MAX_DURATION_MS
    );
}
