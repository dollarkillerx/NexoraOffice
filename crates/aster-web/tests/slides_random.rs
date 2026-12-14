//! A presentation changed at random by several clients that follow the
//! patches (`api/protocol.md`, "A presentation"): after every change every
//! client's copy equals what the server reads, and what the room holds
//! equals what a replay of the stored changes, a saved file and a loaded
//! room make of it (looks included: a group's number and the face of East
//! Asian text aside, see `regrouped` and `east_faces_of_room`).

mod common;

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use aster_web::error::Kind;
use aster_web::protocol::{DocKind, DocOp};
use aster_web::room::{Caller, Cmd, Hub, Outbox};
use aster_web::slides::wire::*;
use common::*;
use serde_json::{Value, json};
use tokio::sync::mpsc::Receiver;

const BASE: u32 = 1_048_576;

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n.max(1)
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        (!items.is_empty()).then(|| &items[self.below(items.len() as u64) as usize])
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn id(&mut self) -> u32 {
        BASE + self.below(2_147_483_647 - u64::from(BASE)) as u32
    }
}

/// A client's copy of the server's presentation, changed only by patches.
struct Follower {
    rx: Receiver<Arc<str>>,
    seq: u64,
    order: Vec<u32>,
    slides: HashMap<u32, SlideView>,
}

impl Follower {
    async fn join(hub: &Arc<Hub>, doc: &str, conn: u64, who: &Caller) -> Self {
        let (out, rx) = Outbox::new();
        hub.ask(doc, |reply| Cmd::Join {
            subject: aster_web::access::Subject::Granted(aster_web::protocol::Role::Owner),
            role: Default::default(),
            conn,
            user: who.user.clone(),
            out: out.clone(),
            reply,
        })
        .await
        .unwrap();
        let read = hub.slides_read(doc, None, Some(100), None).await.unwrap();
        let mut follower = Follower {
            rx,
            seq: read.seq,
            order: read.slides.iter().map(|s| s.id).collect(),
            slides: read.slides.into_iter().map(|s| (s.id, s)).collect(),
        };
        follower.pump();
        follower
    }

    fn pump(&mut self) {
        while let Ok(text) = self.rx.try_recv() {
            let v: Value = serde_json::from_str(&text).unwrap();
            if v["method"] != "op.applied" {
                continue;
            }
            let params = &v["params"];
            let seq = params["seq"].as_u64().unwrap();
            if seq <= self.seq {
                continue;
            }
            assert_eq!(seq, self.seq + 1, "changes arrive in order");
            let patch: SlidesPatch = serde_json::from_value(params["patch"].clone())
                .unwrap_or_else(|e| panic!("{e}: {params}"));
            self.patch(&patch);
            self.seq = seq;
        }
    }

    fn patch(&mut self, patch: &SlidesPatch) {
        if let Some(order) = &patch.order {
            self.order = order.clone();
        }
        for slide in patch.slides.iter().flatten() {
            self.slides.insert(slide.id, slide.clone());
        }
        for one in patch.shapes.iter().flatten() {
            let slide = self
                .slides
                .get_mut(&one.slide)
                .expect("a slide of the patch");
            match &one.order {
                Some(order) => {
                    let mut have: HashMap<u32, ShapeView> =
                        slide.shapes.drain(..).map(|s| (s.id, s)).collect();
                    for shape in &one.set {
                        have.insert(shape.id, shape.clone());
                    }
                    slide.shapes = order
                        .iter()
                        .map(|id| have.remove(id).expect("a shape of the order"))
                        .collect();
                }
                None => {
                    for shape in &one.set {
                        let at = slide
                            .shapes
                            .iter()
                            .position(|s| s.id == shape.id)
                            .expect("a shape in place");
                        slide.shapes[at] = shape.clone();
                    }
                }
            }
        }
        self.slides.retain(|id, _| self.order.contains(id));
    }

    fn views(&self) -> Vec<SlideView> {
        self.order
            .iter()
            .map(|id| self.slides[id].clone())
            .collect()
    }
}

fn first_difference(a: &Value, b: &Value, at: String) -> Option<String> {
    match (a, b) {
        // serde_json reads a float with a last-digit error, a client
        // reading JSON does not: numbers are equal when they are that near.
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            return ((x - y).abs() > 1e-9 * x.abs().max(1.0))
                .then(|| format!("{at}: {x} against {y}"));
        }
        _ if a == b => return None,
        _ => {}
    }
    match (a, b) {
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(i, (p, q))| first_difference(p, q, format!("{at}/{i}"))),
        (Value::Object(x), Value::Object(y)) => {
            let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            keys.into_iter().find_map(|k| {
                first_difference(
                    x.get(k).unwrap_or(&Value::Null),
                    y.get(k).unwrap_or(&Value::Null),
                    format!("{at}/{k}"),
                )
            })
        }
        _ => Some(format!("{at}: {a} against {b}")),
    }
}

fn same(a: &[SlideView], b: &[SlideView], what: &str) {
    let a = serde_json::to_value(a).unwrap();
    let b = serde_json::to_value(b).unwrap();
    if let Some(at) = first_difference(&a, &b, String::new()) {
        let mut here = &a;
        let mut there = &b;
        for part in at
            .split(':')
            .next()
            .unwrap()
            .split('/')
            .filter(|p| !p.is_empty())
        {
            let up = part == "before" || part == "after";
            if up {
                break;
            }
            let step = |v: &'_ Value| match part.parse::<usize>() {
                Ok(i) => v[i].clone(),
                Err(_) => v[part].clone(),
            };
            let (x, y) = (step(here), step(there));
            here = Box::leak(Box::new(x));
            there = Box::leak(Box::new(y));
        }
        panic!("{what}: differs at {at}\n{here}\n{there}");
    }
}

async fn server_views(hub: &Arc<Hub>, doc: &str) -> (u64, Vec<SlideView>) {
    let read = hub.slides_read(doc, None, Some(100), None).await.unwrap();
    (read.seq, read.slides)
}

fn text_of(shape: &ShapeView) -> Vec<String> {
    shape
        .text
        .as_ref()
        .map(|t| {
            t.paras
                .iter()
                .map(|p| p.spans.iter().map(|s| s.t.as_str()).collect::<String>())
                .collect()
        })
        .unwrap_or_default()
}

const WORDS: &[&str] = &[
    "alpha",
    "beta ",
    "\u{4e2d}\u{6587}",
    "\u{1F600}",
    "line\nbreak",
    " x ",
    "\u{3053}\u{3093}",
    "",
    "caf\u{e9}",
];

fn spans(rng: &mut Rng) -> Vec<Value> {
    let mut out = Vec::new();
    for _ in 0..rng.below(4) {
        let mut span = json!({"t": rng.pick(WORDS).unwrap()});
        let map = span.as_object_mut().unwrap();
        if rng.chance(25) {
            map.insert("b".into(), json!(rng.chance(50)));
        }
        if rng.chance(15) {
            map.insert("i".into(), json!(rng.chance(50)));
        }
        if rng.chance(15) {
            map.insert("size".into(), json!(8 + rng.below(40)));
        }
        if rng.chance(15) {
            map.insert(
                "color".into(),
                json!(format!("#{:06x}", rng.below(0xffffff))),
            );
        }
        if rng.chance(10) {
            map.insert(
                "va".into(),
                if rng.chance(50) {
                    json!("sup")
                } else {
                    Value::Null
                },
            );
        }
        if rng.chance(10) {
            map.insert(
                "link".into(),
                if rng.chance(50) {
                    json!("https://example.com/x")
                } else {
                    Value::Null
                },
            );
        }
        if rng.chance(8) {
            map.insert("bg".into(), json!("#ffff00"));
        }
        out.push(span);
    }
    out
}

fn paras_from(rng: &mut Rng, old: &[String]) -> Value {
    let mut paras: Vec<Value> = Vec::new();
    if !old.is_empty() && rng.chance(60) {
        // The old text with one change: the start and the end stay.
        let mut texts: Vec<String> = old.to_vec();
        let k = rng.below(texts.len() as u64) as usize;
        match rng.below(3) {
            0 => texts[k].push_str(rng.pick(WORDS).unwrap()),
            1 => {
                texts[k].pop();
            }
            _ => texts.insert(k, rng.pick(WORDS).unwrap().to_string()),
        }
        texts.truncate(8);
        for t in texts {
            let t = t.replace('\r', "");
            paras.push(json!({"spans": if t.is_empty() { vec![] } else { vec![json!({"t": t})] }}));
        }
    } else {
        for _ in 0..1 + rng.below(3) {
            let mut p = json!({"spans": spans(rng)});
            let map = p.as_object_mut().unwrap();
            if rng.chance(15) {
                map.insert(
                    "align".into(),
                    json!(["left", "center", "right", "justify"][rng.below(4) as usize]),
                );
            }
            if rng.chance(15) {
                map.insert("level".into(), json!(rng.below(3)));
            }
            if rng.chance(15) {
                map.insert(
                    "list".into(),
                    [json!("bullet"), json!("number"), Value::Null][rng.below(3) as usize].clone(),
                );
            }
            paras.push(p);
        }
    }
    Value::Array(paras)
}

/// One change, naming things from `seen` (an older or newer snapshot).
fn make_op(rng: &mut Rng, seen: &[SlideView], depth: u32) -> Value {
    let slide = if rng.chance(4) { None } else { rng.pick(seen) };
    let slide_id = slide.map_or(rng.id(), |s| s.id);
    let own = slide.map(|s| s.shapes.clone()).unwrap_or_default();
    let shape_id = |rng: &mut Rng| rng.pick(&own).map_or(rng.id(), |s| s.id);
    let pos = |rng: &mut Rng| -50.0 + rng.below(1400) as f64;
    let size = |rng: &mut Rng| 1.0 + rng.below(400) as f64;
    let after = |rng: &mut Rng| {
        if rng.chance(25) {
            Value::Null
        } else {
            json!(rng.pick(seen).map_or(rng.id(), |s| s.id))
        }
    };
    let n = rng.below(116);
    match n {
        0..=7 => {
            let mut op = json!({"type": "add_slide", "id": rng.id(), "after": after(rng)});
            if rng.chance(50) {
                op["layout"] = json!(1 + rng.below(5));
            }
            op
        }
        8..=11 => json!({"type": "duplicate_slide", "slide": slide_id, "id": rng.id()}),
        12..=15 => {
            let slides: Vec<u32> = (0..1 + rng.below(2))
                .map(|_| rng.pick(seen).map_or(rng.id(), |s| s.id))
                .collect();
            json!({"type": "delete_slides", "slides": slides})
        }
        16..=20 => {
            let slides: Vec<u32> = (0..1 + rng.below(3))
                .map(|_| rng.pick(seen).map_or(rng.id(), |s| s.id))
                .collect();
            json!({"type": "move_slides", "slides": slides, "after": after(rng)})
        }
        21..=28 => {
            let mut op = json!({"type": "set_slide", "slide": slide_id});
            if rng.chance(40) {
                op["hidden"] = json!(rng.chance(50));
            }
            if rng.chance(40) {
                op["notes"] = json!(["", "note \u{1F600}", "a\nb"][rng.below(3) as usize]);
            }
            if rng.chance(25) {
                op["layout"] = json!(rng.below(5));
            }
            if rng.chance(30) {
                op["background"] = if rng.chance(50) {
                    json!({"type": "solid", "color": format!("#{:06x}", rng.below(0xffffff))})
                } else {
                    Value::Null
                };
            }
            op
        }
        29..=40 => {
            let kind = [
                "text",
                "rect",
                "round_rect",
                "ellipse",
                "triangle",
                "right_arrow",
                "line",
            ][rng.below(7) as usize];
            let mut shape = json!({"kind": kind, "x": pos(rng), "y": pos(rng), "w": if kind == "line" && rng.chance(50) { 0.0 } else { size(rng) }, "h": if kind == "line" && rng.chance(50) { 0.0 } else { size(rng) }});
            if kind != "line" && rng.chance(40) {
                shape["text"] = json!(
                    format!("{}\n{}", rng.pick(WORDS).unwrap(), rng.pick(WORDS).unwrap())
                        .replace('\r', "")
                );
            }
            json!({"type": "add_shape", "slide": slide_id, "id": rng.id(), "shape": shape})
        }
        41..=46 => {
            let shapes: Vec<u32> = (0..1 + rng.below(3)).map(|_| shape_id(rng)).collect();
            let ids: Vec<u32> = shapes.iter().map(|_| rng.id()).collect();
            let mut op = json!({"type": "duplicate_shapes", "slide": slide_id, "shapes": shapes, "ids": ids, "dx": rng.below(60) as f64, "dy": rng.below(60) as f64});
            if rng.chance(50) {
                op["to"] = json!(rng.pick(seen).map_or(rng.id(), |s| s.id));
            }
            op
        }
        47..=58 => {
            let sets: Vec<Value> = (0..1 + rng.below(3))
                .map(|_| {
                    let mut set = json!({"id": shape_id(rng)});
                    if rng.chance(50) {
                        set["x"] = json!(pos(rng));
                        set["y"] = json!(pos(rng));
                    }
                    if rng.chance(30) {
                        set["w"] = json!(size(rng));
                        set["h"] = json!(size(rng));
                    }
                    if rng.chance(20) {
                        set["rot"] = json!(rng.below(360) as f64);
                        set["flip_h"] = json!(rng.chance(50));
                    }
                    if rng.chance(20) {
                        set["fill"] = if rng.chance(70) {
                            json!({"type": "solid", "color": format!("#{:06x}", rng.below(0xffffff))})
                        } else {
                            Value::Null
                        };
                    }
                    if rng.chance(20) {
                        set["line"] = if rng.chance(70) {
                            json!({"color": "#102030", "width": rng.below(8) as f64})
                        } else {
                            Value::Null
                        };
                    }
                    set
                })
                .collect();
            json!({"type": "set_shapes", "slide": slide_id, "shapes": sets})
        }
        59..=64 => {
            let shapes: Vec<u32> = (0..1 + rng.below(2)).map(|_| shape_id(rng)).collect();
            json!({"type": "delete_shapes", "slide": slide_id, "shapes": shapes})
        }
        65..=70 => {
            let shapes: Vec<u32> = (0..1 + rng.below(3)).map(|_| shape_id(rng)).collect();
            let to = ["front", "back", "forward", "backward"][rng.below(4) as usize];
            json!({"type": "order", "slide": slide_id, "shapes": shapes, "to": to})
        }
        71..=92 => {
            let target = rng.pick(&own).cloned();
            let (shape, cell, old) = match &target {
                Some(s) => match &s.table {
                    Some(table) if rng.chance(85) => {
                        let (r, c) = (
                            rng.below(table.rows.len() as u64) as usize,
                            rng.below(table.cols.len() as u64) as usize,
                        );
                        let old: Vec<String> = table.rows[r].cells[c]
                            .text
                            .paras
                            .iter()
                            .map(|p| p.spans.iter().map(|x| x.t.as_str()).collect())
                            .collect();
                        (s.id, Some(json!({"row": r, "col": c})), old)
                    }
                    _ => (s.id, None, text_of(s)),
                },
                None => (rng.id(), None, Vec::new()),
            };
            let mut op = json!({"type": "set_text", "slide": slide_id, "shape": shape, "paras": paras_from(rng, &old)});
            if let Some(cell) = cell {
                op["cell"] = cell;
            }
            op
        }
        _ if depth == 0 => {
            let ops: Vec<Value> = (0..1 + rng.below(4))
                .map(|_| make_op(rng, seen, 1))
                .collect();
            json!({"type": "batch", "ops": ops})
        }
        _ => json!({"type": "delete_slides", "slides": [rng.id()]}),
    }
}

fn kinds(op: &Value, into: &mut HashMap<String, u64>) {
    *into
        .entry(op["type"].as_str().unwrap().to_owned())
        .or_default() += 1;
    for member in op["ops"].as_array().into_iter().flatten() {
        kinds(member, into);
    }
}

/// The face of East Asian text in `saved` is taken from `room` where they
/// differ. The face comes from the theme by the language the saver marks
/// the run with (Japanese, Chinese or Korean by the characters), and the
/// room, which holds no theme, does not know it until the file is read
/// again: text typed there has the face of the level it was made in. Every
/// other field of such a span, and the face of any other text, is compared.
fn east_faces_of_room(saved: &mut [SlideView], room: &[SlideView]) {
    fn body(saved: &mut TextBodyView, room: &TextBodyView) {
        for (a, b) in saved.paras.iter_mut().zip(&room.paras) {
            for (x, y) in a.spans.iter_mut().zip(&b.spans) {
                if x.t == y.t && x.t.chars().any(|c| c >= '\u{2E80}') {
                    x.font = y.font.clone();
                }
            }
        }
    }
    for (a, b) in saved.iter_mut().zip(room) {
        for (x, y) in a.shapes.iter_mut().zip(&b.shapes) {
            if let (Some(x), Some(y)) = (x.text.as_mut(), y.text.as_ref()) {
                body(x, y);
            }
            if let (Some(x), Some(y)) = (x.table.as_mut(), y.table.as_ref()) {
                for (r, s) in x.rows.iter_mut().zip(&y.rows) {
                    for (c, d) in r.cells.iter_mut().zip(&s.cells) {
                        body(&mut c.text, &d.text);
                    }
                }
            }
        }
    }
}

/// The views with each slide's group numbers counted from 0 in the order
/// they first appear: a group's number may change after a save and a
/// reload (the file does not hold it), everything else must not.
fn regrouped(slides: &[SlideView]) -> Vec<SlideView> {
    slides
        .iter()
        .map(|slide| {
            let mut slide = slide.clone();
            let mut seen: Vec<u32> = Vec::new();
            for shape in &mut slide.shapes {
                shape.group = shape.group.map(|g| {
                    seen.iter().position(|s| *s == g).unwrap_or_else(|| {
                        seen.push(g);
                        seen.len() - 1
                    }) as u32
                });
            }
            slide
        })
        .collect()
}

async fn drop_the_room(hub: &Arc<Hub>) {
    for _ in 0..100 {
        if hub.open_rooms() == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the room was not dropped");
}

async fn replayed(hub: &Arc<Hub>, doc: &str) -> Vec<SlideView> {
    use aster_web::doc_room::Content;
    use aster_web::store::{Record, StoredKind};
    let versions = hub.store.all_versions(doc).await.unwrap();
    let origin = versions
        .iter()
        .find(|v| v.kind == StoredKind::Origin)
        .unwrap();
    let bytes = hub
        .store
        .version_bytes(doc, &origin.id)
        .await
        .unwrap()
        .unwrap();
    let mut content = aster_web::slides::content::SlidesContent::open(bytes, origin).unwrap();
    loop {
        let rows = hub.store.ops_after(doc, content.seq(), 500).await.unwrap();
        if rows.is_empty() {
            return content.views();
        }
        for row in rows {
            if let Record::Restore { version } = &row.record {
                let bytes = hub
                    .store
                    .version_bytes(doc, version)
                    .await
                    .unwrap()
                    .unwrap();
                let target = hub.store.get_version(doc, version).await.unwrap().unwrap();
                content.restore(bytes, &target, row.seq).await.unwrap();
            } else {
                content.replay(&row).unwrap();
            }
        }
    }
}

struct Tally {
    applied: HashMap<String, u64>,
    refused: HashMap<String, u64>,
}

async fn one_seed(hub: Arc<Hub>, seed: u64, tally: &mut Tally, deep: bool) {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (seed + 1).wrapping_mul(0xD1B5_4A32_D192_ED03));
    let owner = account(&hub, &format!("random-{seed}")).await;
    let bytes = seed.is_multiple_of(2).then(model_pptx);
    let doc = hub
        .create_doc(Some(&owner), DocKind::Slides, Some("R".into()), bytes)
        .await
        .unwrap()
        .id;
    let people: Vec<Caller> = (1..=3).map(caller).collect();
    let mut followers = Vec::new();
    for (i, who) in people.iter().enumerate() {
        followers.push(Follower::join(&hub, &doc, i as u64 + 1, who).await);
    }
    let mut ring: VecDeque<Vec<SlideView>> = VecDeque::new();
    ring.push_back(server_views(&hub, &doc).await.1);
    let steps = 30 + rng.below(20);
    for step in 0..steps {
        let who = rng.below(3) as usize;
        let seq = server_views(&hub, &doc).await.0;
        let base = if rng.chance(50) {
            seq
        } else {
            rng.below(seq + 1)
        };
        let id = op_id(seed * 1000 + step);
        let mut said = String::new();
        let result = match rng.below(100) {
            0..=7 => {
                *tally.applied.entry("undo_tried".into()).or_default() += 1;
                hub.undo(&doc, &people[who], &id, true).await
            }
            8..=11 => {
                *tally.applied.entry("redo_tried".into()).or_default() += 1;
                hub.undo(&doc, &people[who], &id, false).await
            }
            _ => {
                let snapshot = rng.pick(ring.make_contiguous()).unwrap().clone();
                let op = make_op(&mut rng, &snapshot, 0);
                said = op.to_string();
                let parsed: SlidesOp = serde_json::from_value(op.clone()).unwrap();
                let result = hub
                    .apply(&doc, &people[who], &id, base, DocOp::Slides(parsed))
                    .await;
                if std::env::var("SLIDES_TRACE").is_ok_and(|v| v == seed.to_string()) {
                    eprintln!(
                        "step {step} {} {:?}",
                        op,
                        result.as_ref().map_err(|e| e.reason)
                    );
                }
                if result.is_ok() {
                    kinds(&op, &mut tally.applied);
                }
                result
            }
        };
        match &result {
            Ok(_) => {}
            Err(e) => {
                let ok = matches!(
                    e.kind,
                    Kind::Conflict | Kind::InvalidOp | Kind::TooLarge | Kind::InvalidParams
                );
                assert!(ok, "seed {seed} step {step}: {e:?}");
                let key = format!("{:?}/{}", e.kind, e.reason.unwrap_or(""));
                *tally.refused.entry(key).or_default() += 1;
            }
        }
        let (server_seq, server) = server_views(&hub, &doc).await;
        for (i, follower) in followers.iter_mut().enumerate() {
            follower.pump();
            assert_eq!(
                follower.seq, server_seq,
                "seed {seed} step {step} client {i}"
            );
            let a = serde_json::to_value(follower.views()).unwrap();
            let b = serde_json::to_value(&server).unwrap();
            if first_difference(&a, &b, String::new()).is_some() {
                panic!(
                    "seed {seed} step {step} client {i}: a copy that follows the patches differs at {} after {said}",
                    first_difference(&a, &b, String::new()).unwrap_or_default(),
                );
            }
        }
        ring.push_back(server);
        if ring.len() > 6 {
            ring.pop_front();
        }
    }
    let (_, want) = server_views(&hub, &doc).await;
    for conn in 1..=3 {
        hub.tell_open(&doc, Cmd::Leave { conn }).await;
    }
    // Every stored change replayed from the file the document began as.
    same(
        &replayed(&hub, &doc).await,
        &want,
        &format!("seed {seed}: replay"),
    );
    if deep {
        // Saved and read back with its ids.
        hub.create_version(&doc, &people[0], "kept").await.unwrap();
        let rows = hub.store.all_versions(&doc).await.unwrap();
        let row = rows.iter().find(|r| r.name == "kept").unwrap();
        let bytes = hub
            .store
            .version_bytes(&doc, &row.id)
            .await
            .unwrap()
            .unwrap();
        let read = aster_web::slides::file::read(bytes, Some(row)).unwrap();
        let work = aster_web::slides::work::Work::new(read);
        let views: Vec<SlideView> = work
            .slides
            .iter()
            .map(|s| aster_web::slides::view::slide_view(0, s))
            .collect();
        let mut views = views;
        east_faces_of_room(&mut views, &want);
        same(
            &regrouped(&views),
            &regrouped(&want),
            &format!("seed {seed}: the saved file"),
        );
        // And a room loaded from the store.
        drop_the_room(&hub).await;
        let mut reloaded = server_views(&hub, &doc).await.1;
        east_faces_of_room(&mut reloaded, &want);
        same(
            &regrouped(&reloaded),
            &regrouped(&want),
            &format!("seed {seed}: reloaded"),
        );
    }
}

async fn run(hub: Arc<Hub>, seeds: std::ops::Range<u64>, deep_every: u64) -> Tally {
    let mut tally = Tally {
        applied: HashMap::new(),
        refused: HashMap::new(),
    };
    for seed in seeds {
        one_seed(hub.clone(), seed, &mut tally, seed % deep_every == 0).await;
    }
    tally
}

fn check_tally(tally: &Tally) {
    for kind in [
        "add_slide",
        "duplicate_slide",
        "delete_slides",
        "move_slides",
        "set_slide",
        "add_shape",
        "duplicate_shapes",
        "set_shapes",
        "delete_shapes",
        "order",
        "set_text",
        "batch",
    ] {
        let n = tally.applied.get(kind).copied().unwrap_or(0);
        assert!(
            n >= 50,
            "{kind} was applied only {n} times: {:?}",
            tally.applied
        );
    }
    for kind in ["undo_tried", "redo_tried"] {
        assert!(tally.applied.get(kind).copied().unwrap_or(0) >= 50);
    }
}

#[tokio::test]
async fn followers_of_the_patches_equal_the_server_over_many_seeds() {
    let tally = run(hub(), 0..220, 4).await;
    check_tally(&tally);
    println!("{:?}\n{:?}", tally.applied, tally.refused);
}

#[tokio::test]
async fn the_same_on_postgresql() {
    let Some(test) = pg("slides_random").await else {
        return;
    };
    let tally = run(test.hub(), 0..12, 4).await;
    assert!(tally.applied.values().sum::<u64>() > 100);
    test.finish().await;
}
