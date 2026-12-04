//! Reading links (`a:hlinkClick`) on text and on shapes.
//!
//! The element sits in a run's properties and in a shape's `p:cNvPr`. It
//! names its target by a relationship of the slide part (`r:id`) and/or an
//! action (`ppaction://hlinksldjump`, `ppaction://hlinkshowjump?jump=...`).
//! The reader turns it into an [`aster_slides::Link`] after the slide is
//! read ([`attach`]): addresses are data from the file, so only web and
//! e-mail addresses become [`LinkKind::Address`]; a file path or another
//! scheme becomes [`LinkKind::Other`], which is shown and never followed.
//! `a:hlinkMouseOver` is not read (its bytes stay in the file).

use std::collections::HashMap;

use aster_slides::link::clean_tooltip;
use aster_slides::{Link, LinkKind};

use super::{RawBody, Template};
use crate::error::Result;
use crate::package::{Package, resolve};
use crate::xml::{Ev, Tag, XmlReader, each_child};

/// What the file says about a link, before the relationship is looked up.
#[derive(Clone, Debug, Default)]
pub(super) struct RawLink {
    pub rel: Option<String>,
    pub action: Option<String>,
    pub tooltip: Option<String>,
    /// `hlinkClr val="tx"` in the link's extension list.
    pub own_color: bool,
}

/// After the open of `a:hlinkClick`.
pub(super) fn read_click(reader: &mut XmlReader<'_>, tag: &Tag<'_>) -> Result<RawLink> {
    let mut link = RawLink {
        rel: tag.attr("id").filter(|id| !id.is_empty()),
        action: tag.attr("action").filter(|a| !a.is_empty()),
        tooltip: tag.attr("tooltip"),
        own_color: false,
    };
    each_child(reader, |reader, child| {
        if child.is("extLst") {
            each_child(reader, |reader, ext| {
                if ext.is("ext") {
                    each_child(reader, |reader, inner| {
                        if inner.is("hlinkClr") {
                            link.own_color = inner.attr("val").as_deref() == Some("tx");
                        }
                        reader.skip()
                    })
                } else {
                    reader.skip()
                }
            })
        } else {
            reader.skip()
        }
    })?;
    Ok(link)
}

/// Where a relationship of a slide part goes.
enum Target {
    External(String),
    Part(String),
}

fn slide_rels(package: &mut Package, part: &str) -> HashMap<String, Target> {
    let mut out = HashMap::new();
    let name = crate::package::rels_name(part);
    if !package.has(&name) {
        return out;
    }
    let Ok(bytes) = package.read(&name) else {
        return out;
    };
    let mut reader = XmlReader::new(&bytes, &name);
    while let Ok(event) = reader.next() {
        match event {
            Ev::Open(tag) if tag.is("Relationship") => {
                let (Some(id), Some(target)) = (tag.attr("Id"), tag.attr("Target")) else {
                    continue;
                };
                let external = tag
                    .attr("TargetMode")
                    .is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
                out.insert(
                    id,
                    if external {
                        Target::External(target)
                    } else {
                        Target::Part(resolve(part, &target))
                    },
                );
            }
            Ev::Eof => break,
            _ => {}
        }
    }
    out
}

/// Whether anything in the template has a link to resolve.
fn has_links(template: &Template) -> bool {
    let in_body = |body: &RawBody| {
        body.paragraphs
            .iter()
            .any(|p| p.runs.iter().any(|r| r.raw_link.is_some()))
    };
    !template.group_links.is_empty()
        || template.shapes.iter().any(|shape| {
            shape.raw_link.is_some()
                || shape.body.as_ref().is_some_and(in_body)
                || shape.table.as_ref().is_some_and(|t| {
                    t.rows
                        .iter()
                        .flat_map(|(_, cells)| cells)
                        .any(|c| c.body.as_ref().is_some_and(in_body))
                })
        })
}

/// Resolve the links of a slide's shapes through the relationships of its
/// part; `slide_ids` gives each slide part its id.
pub(super) fn attach(
    package: &mut Package,
    part: &str,
    template: &mut Template,
    slide_ids: &HashMap<String, u64>,
) {
    if !has_links(template) {
        return;
    }
    let rels = slide_rels(package, part);
    let resolve_link = |raw: &RawLink| -> Option<Link> {
        let target = raw.rel.as_ref().and_then(|id| rels.get(id));
        let kind = match raw.action.as_deref() {
            Some(action) if action.starts_with("ppaction://hlinkshowjump") => {
                LinkKind::from_jump_action(action)
                    .unwrap_or_else(|| LinkKind::Other(action.to_owned()))
            }
            Some("ppaction://hlinksldjump") => match target {
                Some(Target::Part(part)) => match slide_ids.get(part) {
                    Some(&id) => LinkKind::Slide(id),
                    None => LinkKind::Other(part.clone()),
                },
                _ => return None,
            },
            Some("ppaction://noaction") => return None,
            Some(action) => match target {
                Some(Target::External(text)) => LinkKind::Other(text.clone()),
                Some(Target::Part(part)) => LinkKind::Other(part.clone()),
                None => LinkKind::Other(action.to_owned()),
            },
            None => match target? {
                Target::External(text) => LinkKind::from_file_address(text),
                Target::Part(part) => match slide_ids.get(part) {
                    Some(&id) => LinkKind::Slide(id),
                    None => LinkKind::Other(part.clone()),
                },
            },
        };
        Some(Link {
            kind,
            tooltip: raw.tooltip.as_deref().and_then(clean_tooltip),
            own_color: raw.own_color,
        })
    };
    let in_body = |body: &mut RawBody| {
        for paragraph in &mut body.paragraphs {
            for run in &mut paragraph.runs {
                run.link = run.raw_link.as_ref().and_then(&resolve_link);
            }
        }
    };
    for (id, raw) in &template.group_links {
        if let Some(source) = template
            .groups
            .iter_mut()
            .find(|g| g.id == *id)
            .and_then(|g| g.source.as_mut())
        {
            source.link = resolve_link(raw);
        }
    }
    for shape in &mut template.shapes {
        shape.link = shape.raw_link.as_ref().and_then(&resolve_link);
        if let Some(body) = shape.body.as_mut() {
            in_body(body);
        }
        if let Some(table) = shape.table.as_mut() {
            for cell in table.rows.iter_mut().flat_map(|(_, cells)| cells) {
                if let Some(body) = cell.body.as_mut() {
                    in_body(body);
                }
            }
        }
    }
}
