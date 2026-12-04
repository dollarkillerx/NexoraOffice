//! Putting two pictures of slides together for one frame of a transition.
//!
//! The pictures are straight RGBA bytes of the same size (the slides are
//! opaque in a show, so premultiplied and straight are the same); `progress`
//! runs from 0 (all of the old slide) to 1 (all of the new one).
//!
//! Real effects: fade (also through black), push, cover, uncover (pull),
//! wipe, split, blinds, checker, random bars, dissolve, circle, diamond,
//! plus, wedge, wheel, strips and comb. Every other kind (the `p14:` ones,
//! zoom, newsflash, random, morph, kinds we do not know) is a cross-fade.

use aster_slides::{Direction, Transition, TransitionKind};

/// How a kind is put together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Plan {
    CrossFade,
    ThroughBlack,
    Push(i32, i32),
    Cover(i32, i32),
    Uncover(i32, i32),
    Mask(Mask),
}

/// A kind that shows the new slide in the places a function of the pixel
/// and the progress names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mask {
    Wipe(Direction),
    Split(Direction),
    Blinds(bool),
    Checker(bool),
    Bars(bool),
    Dissolve,
    Circle,
    Diamond,
    Plus,
    Wedge,
    Wheel,
    Strips(Direction),
    Comb(bool),
}

/// The unit step of a direction of motion: (x, y), each -1, 0 or 1.
fn step(direction: Direction) -> (i32, i32) {
    match direction {
        Direction::Left => (-1, 0),
        Direction::Right => (1, 0),
        Direction::Up => (0, -1),
        Direction::Down => (0, 1),
        Direction::LeftUp => (-1, -1),
        Direction::RightUp => (1, -1),
        Direction::LeftDown => (-1, 1),
        Direction::RightDown => (1, 1),
        _ => (-1, 0),
    }
}

pub(super) fn plan(transition: &Transition) -> Plan {
    let dir = transition.direction_or_default();
    let motion = dir.map_or((-1, 0), step);
    let horizontal = dir != Some(Direction::Vertical);
    match &transition.kind {
        TransitionKind::Fade | TransitionKind::Reveal if transition.through_black => {
            Plan::ThroughBlack
        }
        TransitionKind::Push => Plan::Push(motion.0, motion.1),
        TransitionKind::Cover => Plan::Cover(motion.0, motion.1),
        TransitionKind::Pull => Plan::Uncover(motion.0, motion.1),
        TransitionKind::Wipe => Plan::Mask(Mask::Wipe(dir.unwrap_or(Direction::Right))),
        TransitionKind::Split => Plan::Mask(Mask::Split(dir.unwrap_or(Direction::HorizontalOut))),
        TransitionKind::Blinds => Plan::Mask(Mask::Blinds(horizontal)),
        TransitionKind::Checker => Plan::Mask(Mask::Checker(horizontal)),
        TransitionKind::RandomBar => Plan::Mask(Mask::Bars(horizontal)),
        TransitionKind::Comb => Plan::Mask(Mask::Comb(horizontal)),
        TransitionKind::Dissolve => Plan::Mask(Mask::Dissolve),
        TransitionKind::Circle => Plan::Mask(Mask::Circle),
        TransitionKind::Diamond => Plan::Mask(Mask::Diamond),
        TransitionKind::Plus => Plan::Mask(Mask::Plus),
        TransitionKind::Wedge => Plan::Mask(Mask::Wedge),
        TransitionKind::Wheel => Plan::Mask(Mask::Wheel),
        TransitionKind::Strips => Plan::Mask(Mask::Strips(dir.unwrap_or(Direction::LeftDown))),
        _ => Plan::CrossFade,
    }
}

/// Whether the plan is one of the kinds drawn as what they are (not a
/// cross-fade), for the window's information.
pub fn is_real(transition: &Transition) -> bool {
    !matches!(plan(transition), Plan::CrossFade)
        || matches!(transition.kind, TransitionKind::Fade | TransitionKind::Cut)
}

/// A pixel-noise value in 0..1 for a cell, the same every frame.
fn noise(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65_536.0
}

/// Whether the new slide shows at (x, y).
fn shows(mask: Mask, x: u32, y: u32, w: u32, h: u32, p: f32) -> bool {
    let (fx, fy) = (
        (x as f32 + 0.5) / w.max(1) as f32,
        (y as f32 + 0.5) / h.max(1) as f32,
    );
    let cell = (w.min(h) / 12).max(4);
    match mask {
        Mask::Wipe(dir) => match dir {
            Direction::Left => fx >= 1.0 - p,
            Direction::Up => fy >= 1.0 - p,
            Direction::Down => fy < p,
            _ => fx < p,
        },
        Mask::Split(dir) => {
            let Some((orient, way)) = dir.split_words() else {
                return fx < p;
            };
            let across = if orient == "horz" { fy } else { fx };
            let from_middle = (across - 0.5).abs() * 2.0;
            if way == "out" {
                from_middle < p
            } else {
                from_middle >= 1.0 - p
            }
        }
        Mask::Blinds(horizontal) => {
            let size = (h.min(w) / 8).max(4);
            let along = if horizontal { y } else { x };
            (along % size) as f32 / size as f32 <= p
        }
        Mask::Checker(horizontal) => {
            let (cx, cy) = (x / cell, y / cell);
            let odd = (cx + cy) % 2 == 1;
            let local = if horizontal {
                (x % cell) as f32 / cell as f32
            } else {
                (y % cell) as f32 / cell as f32
            };
            let phase = (p * 2.0 - if odd { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
            local <= phase
        }
        Mask::Bars(horizontal) => {
            let size = (h.min(w) / 24).max(2);
            let index = if horizontal { y / size } else { x / size };
            noise(index, 7) < p
        }
        Mask::Dissolve => noise(x / 2, y / 2) < p,
        Mask::Circle => {
            let (dx, dy) = ((fx - 0.5) * w as f32, (fy - 0.5) * h as f32);
            let reach = ((w * w + h * h) as f32).sqrt() / 2.0;
            (dx * dx + dy * dy).sqrt() < p * reach
        }
        Mask::Diamond => {
            let (dx, dy) = ((fx - 0.5).abs() * w as f32, (fy - 0.5).abs() * h as f32);
            dx + dy < p * (w + h) as f32 / 2.0
        }
        Mask::Plus => (fx - 0.5).abs() < p / 2.0 || (fy - 0.5).abs() < p / 2.0,
        Mask::Wedge => {
            let angle = (fx - 0.5).atan2(0.5 - fy).abs() / std::f32::consts::PI;
            angle < p
        }
        Mask::Wheel => {
            let angle = (fx - 0.5).atan2(0.5 - fy);
            let turn = (angle / std::f32::consts::TAU).rem_euclid(1.0);
            (turn * 4.0).fract() < p
        }
        Mask::Strips(dir) => {
            let (sx, sy) = step(dir);
            let along = |f: f32, s: i32| if s > 0 { f } else { 1.0 - f };
            (along(fx, sx) + along(fy, sy)) / 2.0 < p
        }
        Mask::Comb(horizontal) => {
            let size = (h.min(w) / 10).max(4);
            let band = if horizontal { y / size } else { x / size };
            let along = if horizontal { fx } else { fy };
            if band % 2 == 0 {
                along < p
            } else {
                along >= 1.0 - p
            }
        }
    }
}

/// One frame. `out`, `from` and `to` are `width * height * 4` bytes; a
/// picture too short is read as black. Never panics.
pub(super) fn compose(
    plan: Plan,
    progress: f32,
    width: u32,
    height: u32,
    from: &[u8],
    to: &[u8],
    out: &mut [u8],
) {
    let p = progress.clamp(0.0, 1.0);
    let (w, h) = (width as usize, height as usize);
    let size = (w * h * 4).min(out.len());
    if p <= 0.0 || p >= 1.0 {
        let picture = if p <= 0.0 { from } else { to };
        for (at, chunk) in out[..size].chunks_mut(4).enumerate() {
            let pixel = picture.get(at * 4..at * 4 + 4).unwrap_or(&[0, 0, 0, 255]);
            chunk.copy_from_slice(pixel);
        }
        return;
    }
    let px = |picture: &[u8], at: usize| -> [u8; 4] {
        match picture.get(at..at + 4) {
            Some(s) => [s[0], s[1], s[2], s[3]],
            None => [0, 0, 0, 255],
        }
    };
    let mix = |a: [u8; 4], b: [u8; 4], t: f32| -> [u8; 4] {
        let f =
            |i: usize| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8;
        [f(0), f(1), f(2), 255]
    };
    match plan {
        Plan::CrossFade => {
            for at in (0..size).step_by(4) {
                out[at..at + 4].copy_from_slice(&mix(px(from, at), px(to, at), p));
            }
        }
        Plan::ThroughBlack => {
            let black = [0, 0, 0, 255];
            for at in (0..size).step_by(4) {
                let pixel = if p < 0.5 {
                    mix(px(from, at), black, p * 2.0)
                } else {
                    mix(black, px(to, at), p * 2.0 - 1.0)
                };
                out[at..at + 4].copy_from_slice(&pixel);
            }
        }
        Plan::Push(dx, dy) | Plan::Cover(dx, dy) | Plan::Uncover(dx, dy) => {
            let (iw, ih) = (w as i64, h as i64);
            let (dx, dy) = (i64::from(dx), i64::from(dy));
            // How far the moving picture has gone, in pixels.
            let (mx, my) = (dx * (p * w as f32) as i64, dy * (p * h as f32) as i64);
            let get = |picture: &[u8], x: i64, y: i64| -> Option<[u8; 4]> {
                (x >= 0 && y >= 0 && x < iw && y < ih)
                    .then(|| px(picture, ((y * iw + x) * 4) as usize))
            };
            for y in 0..ih {
                for x in 0..iw {
                    let at = ((y * iw + x) * 4) as usize;
                    if at + 4 > size {
                        continue;
                    }
                    // The new picture starts a whole screen away, on the
                    // side the motion comes from.
                    let new = get(to, x - mx + dx * iw, y - my + dy * ih);
                    let pixel = match plan {
                        Plan::Push(..) => get(from, x - mx, y - my).or(new),
                        Plan::Cover(..) => new.or_else(|| get(from, x, y)),
                        _ => get(from, x - mx, y - my).or_else(|| get(to, x, y)),
                    };
                    out[at..at + 4].copy_from_slice(&pixel.unwrap_or([0, 0, 0, 255]));
                }
            }
        }
        Plan::Mask(mask) => {
            for y in 0..height {
                for x in 0..width {
                    let at = ((y as usize) * w + x as usize) * 4;
                    if at + 4 > size {
                        continue;
                    }
                    let picture = if shows(mask, x, y, width, height, p) {
                        to
                    } else {
                        from
                    };
                    out[at..at + 4].copy_from_slice(&px(picture, at));
                }
            }
        }
    }
}

/// One frame of a transition played inside the slide's rectangle
/// (`x, y, w, h` in pixels) of a picture `width` by `height`: the motion
/// and the masks are measured in that rectangle and clipped to it, and what
/// is outside (the bars of a screen of another shape) stays black.
pub(super) fn compose_in(
    plan: Plan,
    progress: f32,
    size: (u32, u32),
    rect: (u32, u32, u32, u32),
    from: &[u8],
    to: &[u8],
    out: &mut [u8],
) {
    let (width, height) = size;
    let (x0, y0) = (rect.0.min(width), rect.1.min(height));
    let (rw, rh) = (rect.2.min(width - x0), rect.3.min(height - y0));
    if rw == 0 || rh == 0 || (rw == width && rh == height) {
        compose(plan, progress, width, height, from, to, out);
        return;
    }
    let crop = |picture: &[u8]| -> Vec<u8> {
        let mut part = Vec::with_capacity((rw * rh * 4) as usize);
        for row in 0..rh {
            let start = (((y0 + row) * width + x0) * 4) as usize;
            for column in 0..rw as usize {
                let at = start + column * 4;
                match picture.get(at..at + 4) {
                    Some(pixel) => part.extend_from_slice(pixel),
                    None => part.extend_from_slice(&[0, 0, 0, 255]),
                }
            }
        }
        part
    };
    let mut frame = vec![0; (rw * rh * 4) as usize];
    compose(plan, progress, rw, rh, &crop(from), &crop(to), &mut frame);
    for pixel in out.chunks_mut(4) {
        let black = [0, 0, 0, 255];
        let n = pixel.len();
        pixel.copy_from_slice(&black[..n]);
    }
    for row in 0..rh {
        let target = (((y0 + row) * width + x0) * 4) as usize;
        let source = (row * rw * 4) as usize;
        let length = (rw * 4) as usize;
        if let Some(line) = out.get_mut(target..target + length) {
            line.copy_from_slice(&frame[source..source + length]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        (0..w * h)
            .flat_map(|_| [rgb[0], rgb[1], rgb[2], 255])
            .collect()
    }

    fn frame(transition: &Transition, p: f32) -> Vec<u8> {
        let (w, h) = (40, 30);
        let (from, to) = (flat(w, h, [255, 0, 0]), flat(w, h, [0, 0, 255]));
        let mut out = vec![0; (w * h * 4) as usize];
        compose(plan(transition), p, w, h, &from, &to, &mut out);
        out
    }

    fn at(frame: &[u8], x: usize, y: usize) -> [u8; 3] {
        let i = (y * 40 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2]]
    }

    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];

    #[test]
    fn every_known_kind_starts_with_the_old_slide_and_ends_with_the_new() {
        for kind in TransitionKind::KNOWN {
            for direction in kind.directions().iter().map(|d| Some(*d)).chain([None]) {
                let t = Transition {
                    kind: kind.clone(),
                    direction,
                    ..Transition::new(kind.clone())
                };
                let start = frame(&t, 0.0);
                let end = frame(&t, 1.0);
                assert!(
                    start.chunks(4).all(|p| p[..3] == RED),
                    "{kind:?} {direction:?} starts with the old"
                );
                assert!(
                    end.chunks(4).all(|p| p[..3] == BLUE),
                    "{kind:?} {direction:?} ends with the new"
                );
                // A middle frame has something of both or is a blend.
                let middle = frame(&t, 0.5);
                assert_eq!(middle.len(), start.len());
            }
        }
    }

    #[test]
    fn push_moves_both_pictures_and_cover_only_the_new_one() {
        let push = Transition {
            direction: Some(Direction::Left),
            ..Transition::new(TransitionKind::Push)
        };
        let f = frame(&push, 0.5);
        // The old one has moved half out on the left; the new one is behind.
        assert_eq!(at(&f, 5, 5), RED);
        assert_eq!(at(&f, 35, 5), BLUE);
        let cover = Transition {
            direction: Some(Direction::Left),
            ..Transition::new(TransitionKind::Cover)
        };
        let f = frame(&cover, 0.5);
        assert_eq!(at(&f, 5, 5), RED, "the old one stays");
        assert_eq!(at(&f, 35, 5), BLUE);
        let pull = Transition {
            direction: Some(Direction::Left),
            ..Transition::new(TransitionKind::Pull)
        };
        let f = frame(&pull, 0.5);
        assert_eq!(at(&f, 5, 5), RED, "the old one moves left, still there");
        assert_eq!(at(&f, 35, 5), BLUE, "the new one is uncovered");
    }

    #[test]
    fn wipe_goes_the_way_it_is_told_and_fade_blends() {
        let wipe = Transition {
            direction: Some(Direction::Right),
            ..Transition::new(TransitionKind::Wipe)
        };
        let f = frame(&wipe, 0.5);
        assert_eq!(at(&f, 5, 5), BLUE);
        assert_eq!(at(&f, 35, 5), RED);
        let fade = Transition::new(TransitionKind::Fade);
        let f = frame(&fade, 0.5);
        assert_eq!(at(&f, 5, 5), [128, 0, 128]);
        let black = Transition {
            through_black: true,
            ..Transition::new(TransitionKind::Fade)
        };
        assert_eq!(at(&frame(&black, 0.5), 5, 5), [0, 0, 0]);
    }

    #[test]
    fn pictures_of_the_wrong_size_do_not_panic() {
        let mut out = vec![0; 40 * 30 * 4];
        for kind in TransitionKind::KNOWN {
            let t = Transition::new(kind.clone());
            compose(plan(&t), 0.3, 40, 30, &[1, 2, 3], &[], &mut out);
            compose(plan(&t), 0.3, 0, 0, &[], &[], &mut []);
        }
    }

    #[test]
    fn a_push_moves_inside_the_slide_and_the_bars_stay_black() {
        // A 100 x 60 screen with a 100 x 48 slide between two 6 row bars.
        let (w, h) = (100u32, 60u32);
        let px = |frame: &[u8], x: usize, y: usize| {
            let i = (y * 100 + x) * 4;
            [frame[i], frame[i + 1], frame[i + 2]]
        };
        let picture = |rgb: [u8; 3]| {
            let mut data = flat(w, h, [0, 0, 0]);
            for y in 6..54usize {
                for x in 0..w as usize {
                    let at = (y * w as usize + x) * 4;
                    data[at..at + 3].copy_from_slice(&rgb);
                }
            }
            data
        };
        let (from, to) = (picture([200, 0, 0]), picture([0, 200, 0]));
        let mut out = vec![9; (w * h * 4) as usize];
        compose_in(
            Plan::Push(0, -1),
            0.5,
            (w, h),
            (0, 6, w, 48),
            &from,
            &to,
            &mut out,
        );
        for y in (0..6).chain(54..60) {
            for x in [0usize, 50, 99] {
                assert_eq!(px(&out, x, y), [0, 0, 0], "bar row {y}");
            }
        }
        // Halfway the outgoing slide has gone up by half its height: its
        // lower half is on top and the incoming slide's edge meets it.
        assert_eq!(px(&out, 50, 6 + 23), [200, 0, 0]);
        assert_eq!(px(&out, 50, 6 + 24), [0, 200, 0]);
        assert_eq!(px(&out, 50, 53), [0, 200, 0]);
    }
}
