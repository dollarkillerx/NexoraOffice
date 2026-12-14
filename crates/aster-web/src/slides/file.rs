//! The file of a presentation: reading an upload, the ids of its slides and
//! shapes, and writing the presentation out.
//!
//! A .pptx cannot hold the ids a client picks (a slide is numbered by its
//! place, a shape added here gets the next free number when it is saved), so
//! each stored version keeps them beside the file: for every slide in order
//! its id, then the ids of its own shapes in drawing order. A file without
//! stored ids (a first upload) is numbered by counting.

use std::collections::{HashMap, HashSet};

use aster_ooxml::{pptx, pptx_save};
use aster_slides::link::{LinkKind, each_link_mut};
use aster_slides::{Presentation, Slide};

use crate::error::{ApiError, ApiResult, Kind};
use crate::store::VersionRow;

/// The largest id of a slide or shape.
pub const MAX_ID: u32 = 2_147_483_647;
/// The smallest id a client picks.
pub const MIN_CLIENT_ID: u32 = 1_048_576;

/// The names of the layouts of a new presentation.
const LAYOUT_NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

/// A new presentation: 16:9, one title slide.
pub fn blank() -> Vec<u8> {
    pptx_save::blank::presentation(&LAYOUT_NAMES)
}

/// The smallest id that is not in `used`, from 1 on.
pub fn smallest_unused(used: &HashSet<u32>) -> u32 {
    (1..).find(|n| !used.contains(n)).unwrap_or(MAX_ID)
}

fn usable(id: u32) -> bool {
    id > 0 && id <= MAX_ID
}

/// Give every own shape of the slide an id that is above 0, in range and
/// unique, keeping the ones that are; the others get the smallest id that is
/// free. Connections follow nothing: they name the first shape with their id.
pub fn count_shapes(slide: &mut Slide) {
    let mut used: HashSet<u32> = HashSet::new();
    let mut needs: Vec<usize> = Vec::new();
    for (i, shape) in slide.shapes.iter_mut().enumerate() {
        if shape.inherited {
            shape.uid = 0;
            continue;
        }
        if usable(shape.uid) && used.insert(shape.uid) {
            continue;
        }
        needs.push(i);
    }
    for i in needs {
        let id = smallest_unused(&used);
        used.insert(id);
        slide.shapes[i].uid = id;
        slide.shapes[i].connections = [None, None];
    }
}

/// The ids of a presentation as a version stores them.
pub fn ids_of(presentation: &Presentation) -> Vec<Vec<u32>> {
    presentation.slides.iter().map(slide_ids).collect()
}

pub fn slide_ids(slide: &Slide) -> Vec<u32> {
    std::iter::once(slide.id as u32)
        .chain(slide.shapes.iter().filter(|s| !s.inherited).map(|s| s.uid))
        .collect()
}

/// Number a freshly read presentation by counting: slides keep the place
/// the reader gave them, shapes the ids of the file where those are fit.
fn count(presentation: &mut Presentation) {
    presentation.assign_slide_ids();
    for slide in &mut presentation.slides {
        count_shapes(slide);
    }
}

/// Put the stored ids on a counted presentation. `false` when they do not
/// fit it (then it stays as counted).
fn put_ids(presentation: &mut Presentation, stored: &[Vec<u32>]) -> bool {
    if stored.len() != presentation.slides.len() {
        return false;
    }
    let mut slide_ids: HashSet<u32> = HashSet::new();
    for (slide, ids) in presentation.slides.iter().zip(stored) {
        let own = slide.shapes.iter().filter(|s| !s.inherited).count();
        let Some((first, shapes)) = ids.split_first() else {
            return false;
        };
        if !usable(*first) || !slide_ids.insert(*first) || shapes.len() != own {
            return false;
        }
        let mut seen = HashSet::new();
        if shapes.iter().any(|id| !usable(*id) || !seen.insert(*id)) {
            return false;
        }
    }
    let slide_map: HashMap<u64, u64> = presentation
        .slides
        .iter()
        .zip(stored)
        .map(|(slide, ids)| (slide.id, u64::from(ids[0])))
        .collect();
    for (slide, ids) in presentation.slides.iter_mut().zip(stored) {
        slide.id = u64::from(ids[0]);
        let map: HashMap<u32, u32> = slide
            .shapes
            .iter()
            .filter(|s| !s.inherited)
            .zip(&ids[1..])
            .map(|(shape, new)| (shape.uid, *new))
            .collect();
        let mut next = ids[1..].iter();
        for shape in slide.shapes.iter_mut().filter(|s| !s.inherited) {
            shape.uid = *next.next().unwrap_or(&0);
            for slot in &mut shape.connections {
                *slot = slot.and_then(|mut c| {
                    c.shape = *map.get(&c.shape)?;
                    Some(c)
                });
            }
        }
        each_link_mut(slide, |link| {
            if let Some(link) = link
                && let LinkKind::Slide(old) = link.kind
            {
                link.kind = LinkKind::Slide(slide_map.get(&old).copied().unwrap_or(old));
            }
        });
    }
    true
}

/// The presentation of the file `bytes`, with the ids that go with it: the
/// stored ones when a version row says them, else counted.
pub fn read(bytes: Vec<u8>, version: Option<&VersionRow>) -> Result<Presentation, String> {
    let mut presentation = pptx::read(bytes).map_err(|e| e.to_string())?;
    count(&mut presentation);
    if let Some(row) = version
        && !row.slide_ids.is_empty()
        && !put_ids(&mut presentation, &row.slide_ids)
    {
        return Err("the stored ids do not fit the file".to_owned());
    }
    Ok(presentation)
}

/// The file of `presentation`, made over the file it was read from.
pub fn save(source: &[u8], presentation: &Presentation) -> Result<Vec<u8>, String> {
    pptx_save::save(source.to_vec(), presentation).map_err(|e| e.to_string())
}

/// What a new presentation starts from: an uploaded .pptx (`bad_file` when
/// it does not read) or a blank one with a title slide. The bytes and the
/// ids of the slides and shapes by counting.
pub async fn first_file(bytes: Option<Vec<u8>>) -> ApiResult<(Vec<u8>, Vec<Vec<u32>>)> {
    let upload = bytes.is_some();
    tokio::task::spawn_blocking(move || {
        let bytes = bytes.unwrap_or_else(blank);
        match read(bytes.clone(), None) {
            Ok(presentation) => Ok((bytes, ids_of(&presentation))),
            Err(why) if upload => Err(ApiError::new(
                Kind::BadFile,
                format!("not a .pptx this server can read: {why}"),
            )),
            Err(why) => Err(ApiError::internal(why)),
        }
    })
    .await
    .map_err(ApiError::internal)?
}
