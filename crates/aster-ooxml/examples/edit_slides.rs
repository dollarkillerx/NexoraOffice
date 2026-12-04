//! Open a presentation, make edits as the Slides tab would, save a copy, read
//! it back and list which parts changed: to check what saving changes.
//!
//! `cargo run -p aster-ooxml --example edit_slides -- in.pptx out.pptx [edit ...]`
//!
//! Slides and shapes count from 1; shapes are the slide's own, in drawing
//! order. Edits:
//!
//! - `type S N TEXT`: add TEXT at the end of shape N's text (a new line
//!   with `\n`);
//! - `bold S N`: make all of shape N's text bold;
//! - `move S N DX DY`: move shape N by DX, DY EMU;
//! - `rect S`: add a rectangle in the middle of slide S;
//! - `add L`: add a slide on layout L at the end;
//! - `copy S`: copy slide S to the end;
//! - `delete S`: delete slide S;
//! - `notes S TEXT`: give slide S these notes;
//! - `fill S N RRGGBB|none`: fill shape N with a colour, or with nothing;
//! - `line S N RRGGBB|none [WIDTH_PT] [DASH]`: give shape N an outline (width
//!   in points, default 1; DASH as `a:prstDash` names: `dash`, `sysDot` ...),
//!   or none;
//! - `ends S N HEAD TAIL`: arrowheads of line N (`none`, `triangle`, `arrow`,
//!   `stealth`, `oval`, `diamond`);
//! - `rotate S N DEGREES`: turn shape N to this rotation, clockwise;
//! - `flip S N h|v`: mirror shape N left to right or top to bottom;
//! - `shape S KIND`: add a shape of KIND (`rect`, `roundRect`, `ellipse`,
//!   `triangle`, `rightArrow`, `line`, `arrow`) in the middle of slide S;
//! - `spacing S N LINE [BEFORE AFTER]`: line spacing LINE (1.5 is one and a
//!   half lines; a number with `pt` after it is exact points) and the space
//!   before and after in points, for all paragraphs of shape N;
//! - `font S N NAME`: set the typeface of all of shape N's text;
//! - `super S N`: raise all of shape N's text (superscript);
//! - `anchor S N top|middle|bottom`: the vertical anchor of shape N's text;
//! - `replace OLD NEW`: replace every OLD with NEW in the text of every
//!   shape and in the notes (case sensitive).
//! - for the table edits below, `S N` may be `t t` (the first table of the
//!   first slide that has one) or `S t` (the first table of slide S), to run
//!   an edit over many files;
//! - `cell S N ROW COL TEXT`: add TEXT at the end of a cell of table N (rows
//!   and columns count from 1);
//! - `row S N AT` and `col S N AT`: insert a row or column before row or
//!   column AT (one past the last adds at the end), looking like its
//!   neighbour;
//! - `delrow S N AT` and `delcol S N AT`: delete a row or column;
//! - `merge S N R1 C1 R2 C2`: merge the cells of a range;
//! - `cellfill S N ROW COL RRGGBB|none`: fill a cell (`none`: no fill);
//! - `table S ROWS COLS`: add a table in PowerPoint's default style in the
//!   middle of slide S;
//! - `border S N R1 C1 R2 C2 EDGES RRGGBB|none [WIDTH_PT] [DASH]`: a line on
//!   the edges of a range of cells (`none`: no line, which hides the style's).
//!   EDGES: `top`, `bottom`, `left`, `right`, `insideh`, `insidev`, `diagdown`,
//!   `diagup` joined with `+`, or `all`, `outside`, `inside`, `every`; DASH as
//!   for `line`;
//! - `cellmargin S N ROW COL L R T B`: the margins of a cell in EMU (`-` for
//!   a side that stays);
//! - `tableopt S N OPTION on|off`: switch a table option (`header`, `total`,
//!   `bandrows`, `firstcol`, `lastcol`, `bandcols`);
//! - `tablestyle S N ID`: give the table a style of the file's
//!   `tableStyles.xml` (`list` prints them);
//! - `pastecells S N ROW COL TEXT`: paste text with tabs and line breaks (`\t`
//!   and `\n` in TEXT) into the cells from ROW COL on, growing the table;
//! - `copycells S N R1 C1 R2 C2 ROW COL`: copy a range of cells and paste it
//!   at ROW COL of the same table (rows and columns count from 1).
//!
//! - `transition S KIND [DURATION_MS] [after MS] [noclick] [dir WORD]`: give
//!   slide S (a number, or `all`) the transition KIND (the element's name:
//!   `fade`, `push`, `vortex` ...; `none` takes it away), with its duration,
//!   its automatic advance and its direction word (`l`, `u`, `horz`, `in` ...);
//! - `noanim S`: take every animation off slide S (a number or `all`);
//! - `delanim`: delete the first shape that has an animation, on the first
//!   slide that has one (it prints if there is none);
//! - `anim S add N PRESET [SUBTYPE] [click|with|after] [MS]`: add an effect
//!   of the catalogue (`fade`, `fly-in` ...) for shape N of slide S at the
//!   end of its effects; SUBTYPE is a direction key of the preset
//!   (`from-bottom`), MS the duration;
//! - `anim S del N`, `anim S move N M`: take effect N away, or move it to
//!   place M (effects count from 1, as `timing` lists them);
//! - `anim S set N start|dur|delay|dir VALUE`: change effect N (`click`,
//!   `with`, `after`; milliseconds; a direction key);
//! - `timing`: print for each slide of the saved file its transition and
//!   the steps and effects of its animation (and, with `delanim` or
//!   `noanim`, whether a shape id in its timing names nothing).
//! - `bullet S N none|char:X|num:SCHEME[:START]`: bullets or numbering for
//!   all paragraphs of shape N;
//! - `indent S N LEFT FIRST`: left margin and first-line indent, EMU;
//! - `strike S N`: strike all of shape N's text through;
//! - `spacing-ch S N POINTS`: character spacing;
//! - `highlight S N RRGGBB|none`: highlight colour;
//! - `case S N upper|lower|title|sentence|toggle`: change case;
//! - `clearfmt S N`: clear the formatting of all of shape N's text;
//! - `autofit S N none|shrink|grow`: how the box fits its text;
//! - `insets S N L T R B`: the text insets, EMU;
//! - `copylook S N M`: give shape M the text look of shape N;
//! - `fonts`: count the installed font families and time it.
//!
//! - `bg S RRGGBB|none`: give slide S a background colour, or (`none`) its
//!   layout's again; `bggrad S RRGGBB RRGGBB [DEGREES]`: a gradient;
//!   `bgpic S FILE`: a picture (PNG, JPEG or GIF file); `bgall RRGGBB`: every
//!   slide gets this colour;
//! - `hidegfx S 1|0`: hide (1) or show the layout's graphics on slide S;
//! - `hide S`: hide slide S from the show; `delmany S S ...`: delete these
//!   slides in one step;
//! - `size W H fit|keep`: the slide size in EMU, the content scaled to fit
//!   the new page or kept as it is (`fit` and `keep` as in
//!   `aster_slides::deck::SizeScale`);
//! - `footer SCOPE ITEMS`: SCOPE is `all` or a slide number; ITEMS are
//!   comma-separated: `number`, `date` or `dateN` (a field, format N 1 to
//!   13), `datetext:TEXT`, `text:TEXT` (the footer), `skiptitle`;
//! - `pasteinto OTHER.pptx S`: copy slide S of the input and paste it at the
//!   end of OTHER; what follows edits OTHER, and OTHER's result is the
//!   output.
//!
//! - `link S N URL|slide:K|next|prev|first|last|end|none`: link all of shape
//!   N's text (a web or e-mail address, slide K, a jump of the show, or no
//!   link);
//! - `shapelink S N URL|slide:K|next|prev|first|last|end|none`: the same for
//!   the shape itself (what a click on it does in the show);
//! - `links`: print how many links of each kind the deck has, and on which
//!   slides (never the addresses); after a save the saved file is counted too.
//!
//! - for the group edits below, an object is a shape number `N`, or `gK`
//!   for the Kth group of the slide in file order (`g` is the first), and `S`
//!   may be `g`, the first slide that has a group;
//! - `group S N M ...`: make a group of the objects (`group s` takes the
//!   first two shapes of the first slide that can have them grouped);
//! - `ungroup S N`: take the group N apart (one level);
//! - `order S N front|back|forward|backward`: move an object in the drawing
//!   order among the objects in its place;
//! - `scale S FACTOR N M ...`: scale the objects about the top left of the
//!   box around them (a group by its own box), FACTOR times as large;
//! - `gradient S N RRGGBB RRGGBB ANGLE`: fill shape N with a linear gradient
//!   from the first colour to the second, ANGLE degrees clockwise from left
//!   to right;
//! - `gradient S N linear|circle|rect|shape STOP STOP ... [angle=DEG]
//!   [focus=center|tl|tr|bl|br|L,T,R,B] [scaled] [fixed]`: a gradient of the
//!   kind (`circle` is radial, `rect` rectangular, `shape` follows the
//!   outline) with 2 to 10 stops, each `RRGGBB[:POSITION_PERCENT[:OPAQUE_PERCENT]]`
//!   (positions spread evenly where not given), `scaled` for `a:lin
//!   scaled="1"`, `fixed` for a gradient that does not turn with the shape;
//!   the focus (shares in percent for `L,T,R,B`) is for the kinds but linear;
//! - `picfill S N FILE [tile] [alpha=PERCENT_OPAQUE]`: fill shape N with a
//!   picture (a PNG or JPEG file), stretched, or tiled; `picfillall S FILE
//!   [tile]` is the same for every autoshape of slide S;
//! - `shadow S N none|RRGGBB BLUR_PT DIST_PT ANGLE [OPAQUE_PERCENT]`: an outer
//!   shadow for shape N (blur and distance in points, the angle clockwise
//!   from the right, opaque 40 by default), or none; `shadowpreset S N
//!   br|b|bl|r|c|l|tr|t|tl` gives one of PowerPoint's presets;
//! - `arrowsize S N HEAD_W HEAD_LEN TAIL_W TAIL_LEN`: the sizes (`sm`, `med`,
//!   `lg`, or `-` to leave one as it is) of the arrowheads of line N, where
//!   it has them;
//!
//! - `adjust S N NAME VALUE`: set the adjust value NAME (`adj`, `adj1` ...;
//!   100000 is a whole; held to its range, the default takes the entry out)
//!   of preset shape N;
//! - `connect S C start|end N SITE`: glue that end of connector C to site
//!   SITE (from 0) of shape N, and place the connector on it (`none` for N cuts
//!   the end loose); `sites S|all` prints each shape's connection sites and each
//!   connector's glue (numbers only, never text);
//! - `reshape S N KIND`: change shape N into preset KIND (only its geometry;
//!   connectors glued to it follow);
//! - in `move S N DX DY` and `reshape S N KIND`, `S N` may be `c c` (the
//!   first shape on the first slide that has one that a connector is glued
//!   to) or `S c` (the first on slide S); every edit is followed by what
//!   a session of the window does after one: connectors follow their shapes
//!   and groups their members;
//! - `presets S [GROUP]`: put every preset shape the shapes crate draws (or
//!   those of one group: `basic`, `arrows`, `stars`, `callouts`,
//!   `flowchart`, `brackets`, `math`, `connectors`) in a grid on slide S.
//!   `shape S KIND` takes any of these names too.
//! - `behaviours`: print one line for every effect of the saved file:
//!   `effect CLASS preset ID playable BOOL endless BOOL kinds K1,K2 ...`
//!   (`K` is `set`, `anim:ATTR`, `filter:NAME`, `scale`, `rotate`,
//!   `motion`, `colour:ATTR` or `other`; an unplayable one has `!`), to
//!   count what the show can play.
//!
//! - `vert S N KIND`: which way the lines of shape N's text run (`vert` of
//!   `a:bodyPr`: `horz`, `vert`, `vert270`, `eaVert`, `wordArtVert`,
//!   `wordArtVertRtl`, `mongolianVert`);
//! - `columns S N COUNT [GAP] [rtl]`: the columns of shape N's text (GAP in
//!   EMU, `rtl` for columns that run from the right);
//! - `cellvert S N ROW COL KIND`: which way the text of a table cell runs
//!   (KIND as for `vert`; `S N` may be `t t` as for the table edits above).
//!
//! - for the picture edits below, `S N` may be `p p` (the first picture of
//!   the first slide that has one) or `S p` (the first picture of slide S),
//!   to run an edit over many files; where there is no picture the edit is
//!   skipped with a message;
//! - `crop S N L T R B`: crop the picture to these shares of the whole
//!   picture cut off (left, top, right, bottom; negative: a margin); the
//!   frame follows so that the pixels stay where they are;
//! - `cropratio S N W H`: crop to the ratio W : H, the largest centred part;
//! - `replacepic S N FILE`: put the image in FILE (PNG or JPEG) in the place
//!   of the picture's; the height follows a PNG's ratio, the crop is reset;
//! - `pictrans S N PERCENT`, `picbright S N PERCENT`, `piccontrast S N
//!   PERCENT`: transparency (0 to 100), brightness and contrast (-100 to
//!   100) of the picture;
//! - `recolour S N none|gray|bw:THRESHOLD|duo:RRGGBB:RRGGBB`: recolour the
//!   picture (threshold 0 to 1; duotone dark and light colour);
//! - `picinfo`: print each picture's crop and colour adjustments (counts
//!   only, no content).
//!
//! - `shapes S`: print what the reader made of slide S of the saved file:
//!   for each shape its role, geometry, frame, group, and how many characters
//!   of text, picture, table or chart it has (never the text itself);
//! - `guides`: print the drawing guides of the saved file (orientation,
//!   position in EMU, where the file keeps it, never a colour or a name);
//! - `guide add h|v POS`: add a guide (`h` a horizontal line, `v` a vertical
//!   one) at POS EMU from the top or left (`c` for the centre of the slide);
//! - `guide move N POS`: move guide N (from 1) to POS EMU;
//! - `guide del N`: delete guide N (from 1);
//! - `pasteshapes S T`: paste the shapes of slide S onto slide T as the
//!   window pastes a clip onto another slide: where they were, stepping down
//!   and right by half a centimetre while a shape of T has its top-left
//!   corner at one of theirs (everything the saver can write as new is
//!   pasted; it prints how many shapes).
//!
//! With no edits the file is saved as read, which must change no part.
//! `blank` as the input starts from a new presentation.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::Arc;

use aster_ooxml::pptx_save::save;
use aster_slides::edit::TextPos;
use aster_slides::{
    Anchor, Arrow, ArrowKind, ArrowSize, Dash, Fill, Frame, Geometry, LineSpacing, LinkKind,
    Object, Order, Outline, ParaSpace, Pose, Recolour, Role, Shape,
};

fn color(text: &str) -> Option<[u8; 4]> {
    let value = u32::from_str_radix(text, 16)
        .ok()
        .filter(|_| text.len() == 6)?;
    Some([(value >> 16) as u8, (value >> 8) as u8, value as u8, 255])
}

fn arrow(name: &str) -> Option<Arrow> {
    let kind = match name {
        "triangle" => ArrowKind::Triangle,
        "arrow" => ArrowKind::Arrow,
        "stealth" => ArrowKind::Stealth,
        "oval" => ArrowKind::Oval,
        "diamond" => ArrowKind::Diamond,
        _ => return None,
    };
    Some(Arrow {
        kind,
        width: ArrowSize::Medium,
        length: ArrowSize::Medium,
    })
}

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("a zip file");
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).expect("an entry");
            let mut data = Vec::new();
            entry.read_to_end(&mut data).expect("its bytes");
            (entry.name().to_owned(), data)
        })
        .collect()
}

/// How many `spid` values in the timings of the slides name no shape of
/// their slide.
fn dangling_ids(bytes: &[u8]) -> usize {
    let mut count = 0;
    for (name, data) in parts(bytes) {
        if !(name.starts_with("ppt/slides/slide") && name.ends_with(".xml")) {
            continue;
        }
        let text = String::from_utf8_lossy(&data);
        let Some(at) = text.find("<p:timing").or_else(|| text.find("<timing")) else {
            continue;
        };
        let value = |from: &str, key: &str| -> Vec<String> {
            from.match_indices(key)
                .filter_map(|(i, _)| {
                    let rest = &from[i + key.len()..];
                    Some(rest[..rest.find('"')?].to_owned())
                })
                .collect()
        };
        let ids = value(&text[..at], "cNvPr id=\"");
        let tree = &text[at..];
        count += value(tree, "spid=\"")
            .iter()
            .filter(|id| !ids.contains(id))
            .count();
    }
    count
}

/// Whether a shape is the target of a connector's end on its slide.
fn is_glued_to(slide: &aster_slides::Slide, i: usize) -> bool {
    let uid = slide.shapes[i].uid;
    uid != 0
        && slide
            .shapes
            .iter()
            .any(|s| s.connections.iter().flatten().any(|c| c.shape == uid))
}

/// The slide and shape (index of the slide's shapes) of `S N`, where `c`
/// stands for the first shape a connector is glued to (on the first slide
/// that has one, or on slide S).
fn locate_connected(
    presentation: &aster_slides::Presentation,
    rest: &mut std::slice::Iter<String>,
) -> (usize, usize) {
    let (s, n) = (rest.next(), rest.next());
    let find = |s: usize| {
        let slide = &presentation.slides[s];
        (0..slide.shapes.len()).find(|&i| is_glued_to(slide, i))
    };
    let slide = match s.map(String::as_str) {
        Some("c") => (0..presentation.slides.len())
            .find(|s| find(*s).is_some())
            .expect("no connected shape in the file"),
        _ => number(s),
    };
    exists(presentation, slide);
    let shape = match n.map(String::as_str) {
        Some("c") => find(slide).expect("no connected shape on the slide"),
        _ => presentation.slides[slide]
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, shape)| !shape.inherited)
            .nth(number(n))
            .map(|(i, _)| i)
            .expect("no such shape"),
    };
    (slide, shape)
}

/// The number a shape has among the slide's own shapes (from 1).
fn own_number(slide: &aster_slides::Slide, i: usize) -> usize {
    slide.shapes[..i].iter().filter(|s| !s.inherited).count() + 1
}

/// Connection sites and glue of a slide, as numbers.
fn print_sites(slide: &aster_slides::Slide, s: usize) {
    for (i, shape) in slide
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited)
    {
        let n = own_number(slide, i);
        if shape.can_connect() {
            let end = |e: usize| match shape.connections[e] {
                Some(c) => match slide.shape_with_uid(c.shape) {
                    Some(t) => format!("shape {} site {}", own_number(slide, t), c.site),
                    None => "dangling".to_owned(),
                },
                None => "free".to_owned(),
            };
            println!(
                "slide {} shape {n}: connector {:?}, start {}, end {}",
                s + 1,
                shape.geometry.preset_name().unwrap_or("custom"),
                end(0),
                end(1)
            );
        } else if shape.takes_connections() {
            let sites = shape.connection_sites();
            println!(
                "slide {} shape {n}: {:?} with {} sites{}",
                s + 1,
                shape.geometry.preset_name().unwrap_or("custom"),
                sites.len(),
                if shape.sites_are_known() {
                    ""
                } else {
                    " (frame midpoints)"
                }
            );
        }
    }
}

fn number(text: Option<&String>) -> usize {
    text.and_then(|t| t.parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or_else(|| usage())
        - 1
}

/// The slide and shape a table edit names: `S N` as numbers, or `t t` for the
/// first table of the first slide that has one (to run an edit over many
/// files), or `S t` for the first table of slide S.
fn locate(
    presentation: &aster_slides::Presentation,
    rest: &mut std::slice::Iter<String>,
) -> (usize, usize) {
    let (s, n) = (rest.next(), rest.next());
    let tables = |s: usize| {
        presentation.slides[s]
            .shapes
            .iter()
            .position(|shape| !shape.inherited && shape.table.is_some())
    };
    let slide = match s.map(String::as_str) {
        Some("t") => (0..presentation.slides.len())
            .find(|s| tables(*s).is_some())
            .expect("no table in the file"),
        _ => number(s),
    };
    let shape = match n.map(String::as_str) {
        Some("t") => tables(slide).expect("no table on the slide"),
        _ => presentation.slides[slide]
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, shape)| !shape.inherited)
            .nth(number(n))
            .map(|(i, _)| i)
            .expect("no such shape"),
    };
    (slide, shape)
}

/// The slide an edit names must be there, else the usage line.
fn exists(presentation: &aster_slides::Presentation, s: usize) {
    if s >= presentation.slides.len() {
        eprintln!("no slide {}", s + 1);
        usage();
    }
}

fn set_bg(
    presentation: &mut aster_slides::Presentation,
    s: usize,
    fill: &aster_slides::deck::BackgroundFill,
) {
    exists(presentation, s);
    let layout = presentation.slides[s]
        .layout
        .and_then(|l| presentation.layouts.get(l))
        .cloned();
    aster_slides::deck::set_background(&mut presentation.slides[s], layout.as_ref(), fill);
}

/// `footer SCOPE ITEMS`: the date, footer and slide number as the dialog
/// sets them.
fn footer(presentation: &mut aster_slides::Presentation, scope: &str, items: &str) {
    use aster_slides::footers::{DateOption, FooterOptions};
    let mut options = FooterOptions::default();
    for item in items.split(',') {
        match item {
            "number" => options.number = true,
            "skiptitle" => options.skip_title_slide = true,
            "date" => options.date = DateOption::Auto(1),
            other => {
                if let Some(text) = other.strip_prefix("datetext:") {
                    options.date = DateOption::Fixed(text.to_owned());
                } else if let Some(text) = other.strip_prefix("text:") {
                    options.footer = Some(text.to_owned());
                } else if let Some(n) = other.strip_prefix("date").and_then(|n| n.parse().ok()) {
                    options.date = DateOption::Auto(n);
                } else {
                    usage();
                }
            }
        }
    }
    let targets: Vec<usize> = match scope {
        "all" => (0..presentation.slides.len()).collect(),
        n => vec![
            n.parse::<usize>()
                .ok()
                .filter(|n| *n >= 1)
                .unwrap_or_else(|| usage())
                - 1,
        ],
    };
    let layouts = presentation.layouts.clone();
    let first = presentation.first_slide_number;
    let mut seed = 1;
    let (mut changed, mut missing) = (0, 0);
    for i in targets {
        let slide = &mut presentation.slides[i];
        let layout = slide.layout.and_then(|l| layouts.get(l));
        let done = aster_slides::footers::apply(
            slide,
            layout,
            &options,
            i as u32 + first,
            aster_slides::fields::Date::today(),
            &mut seed,
        );
        changed += usize::from(done.changed);
        missing += done.missing;
    }
    presentation.show_special_on_title = !options.skip_title_slide;
    println!("footers: {changed} slides changed, {missing} placeholders missing on their layout");
}
/// A link target as the words of `link` give it.
fn link_kind(presentation: &mut aster_slides::Presentation, word: &str) -> Option<LinkKind> {
    presentation.assign_slide_ids();
    Some(match word {
        "none" => return None,
        "next" => LinkKind::Next,
        "prev" => LinkKind::Previous,
        "first" => LinkKind::First,
        "last" => LinkKind::Last,
        "end" => LinkKind::EndShow,
        w if w.starts_with("slide:") => {
            let k: usize = w[6..].parse().unwrap_or_else(|_| usage());
            LinkKind::Slide(presentation.slides[k - 1].id)
        }
        url => LinkKind::address(url).unwrap_or_else(|e| panic!("not an address: {e:?}")),
    })
}

/// How many links of each kind the deck has: address, slide, jump (next,
/// previous, first, last, end of show), other; on text and on shapes.
fn count_links(presentation: &aster_slides::Presentation, label: &str) {
    let mut total = [0usize; 4];
    let (mut on_shapes, mut on_text) = (0usize, 0usize);
    for (i, slide) in presentation.slides.iter().enumerate() {
        let mut here = [0usize; 4];
        let mut tally = |link: &aster_slides::Link| {
            let k = match link.kind {
                LinkKind::Address(_) => 0,
                LinkKind::Slide(_) => 1,
                LinkKind::Other(_) => 3,
                _ => 2,
            };
            here[k] += 1;
        };
        for shape in slide.shapes.iter().filter(|s| !s.inherited) {
            if let Some(link) = &shape.link {
                tally(link);
                on_shapes += 1;
            }
        }
        let all = aster_slides::link::links_of(slide);
        let own = slide
            .shapes
            .iter()
            .filter(|s| !s.inherited && s.link.is_some())
            .count();
        for link in all.iter().skip(own) {
            tally(link);
            on_text += 1;
        }
        if here.iter().sum::<usize>() > 0 {
            println!(
                "{label} slide {}: address {} slide {} jump {} other {}",
                i + 1,
                here[0],
                here[1],
                here[2],
                here[3]
            );
        }
        for (t, h) in total.iter_mut().zip(here) {
            *t += h;
        }
    }
    println!(
        "{label} links: address {} slide {} jump {} other {} (on text {on_text}, on shapes {on_shapes})",
        total[0], total[1], total[2], total[3]
    );
}
/// The slide a group edit names: a number, or `g` for the first slide that
/// has a group.
fn group_slide(presentation: &aster_slides::Presentation, text: Option<&String>) -> usize {
    match text.map(String::as_str) {
        Some("g") => presentation
            .slides
            .iter()
            .position(|slide| !slide.groups.is_empty())
            .expect("no group in the file"),
        _ => number(text),
    }
}

/// The object a group edit names on a slide: `N` for the Nth own shape, `gK`
/// for the Kth group.
fn group_object(slide: &aster_slides::Slide, text: Option<&String>) -> Object {
    let text = text.unwrap_or_else(|| usage());
    if let Some(k) = text.strip_prefix('g') {
        let k = if k.is_empty() {
            1
        } else {
            k.parse::<usize>().unwrap_or_else(|_| usage())
        };
        return Object::Group(slide.groups.get(k - 1).expect("no such group").id);
    }
    let n = number(Some(text));
    let i = slide
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, shape)| !shape.inherited)
        .nth(n)
        .map(|(i, _)| i)
        .expect("no such shape");
    Object::Shape(i)
}

/// The slide and shape (index into the slide's shapes) a picture edit names:
/// `S N` as numbers, `p p` for the first picture of the first slide that has
/// one, `S p` for the first of slide S; `None` when there is none.
fn picture_target(
    presentation: &aster_slides::Presentation,
    rest: &mut std::slice::Iter<String>,
) -> Option<(usize, usize)> {
    let (s, n) = (rest.next(), rest.next());
    let first = |s: usize| {
        presentation.slides[s]
            .shapes
            .iter()
            .position(|shape| !shape.inherited && shape.picture.is_some())
    };
    let slide = match s.map(String::as_str) {
        Some("p") => (0..presentation.slides.len()).find(|s| first(*s).is_some())?,
        _ => number(s),
    };
    let shape = match n.map(String::as_str) {
        Some("p") => first(slide)?,
        _ => presentation.slides[slide]
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, shape)| !shape.inherited)
            .nth(number(n))
            .map(|(i, _)| i)?,
    };
    presentation.slides[slide].shapes[shape]
        .picture
        .is_some()
        .then_some((slide, shape))
}

fn usage() -> ! {
    eprintln!(
        "usage: edit_slides <in.pptx> <out.pptx> [type S N TEXT | bold S N | move S N DX DY | rect S | add L | copy S | delete S | notes S TEXT | spacing S N LINE [BEFORE AFTER] | font S N NAME | super S N | anchor S N top|middle|bottom | replace OLD NEW | fill S N RRGGBB|none | line S N RRGGBB|none [PT] [DASH] | ends S N HEAD TAIL | rotate S N DEG | flip S N h|v | shape S KIND | cell S N R C TEXT | row|col|delrow|delcol S N AT | merge S N R1 C1 R2 C2 | cellfill S N R C RRGGBB|none | table S ROWS COLS | border S N R1 C1 R2 C2 EDGES RRGGBB|none [PT] [DASH] | cellmargin S N R C L R T B | tableopt S N OPTION on|off | tablestyle S N ID | pastecells S N R C TEXT | copycells S N R1 C1 R2 C2 R C | transition S|all KIND|none [MS] [after MS] [noclick] [dir WORD] | noanim S|all | anim S add N PRESET [SUB] [click|with|after] [MS] | anim S del N | anim S move N M | anim S set N start|dur|delay|dir V | delanim | timing | bullet S N none|char:X|num:SCHEME[:START] | indent S N L F | strike S N | spacing-ch S N PT | highlight S N RRGGBB|none | case S N upper|lower|title|sentence|toggle | clearfmt S N | autofit S N none|shrink|grow | insets S N L T R B | copylook S N M | fonts | bg S RRGGBB|none | bggrad S RRGGBB RRGGBB [DEG] | bgpic S FILE | bgall RRGGBB | hidegfx S 1|0 | hide S | delmany S S ... | size W H fit|keep | footer all|S ITEMS | pasteinto OTHER.pptx S | link|shapelink S N URL|slide:K|next|prev|first|last|end|none | links | group S N M ... | ungroup S N | order S N front|back|forward|backward | scale S FACTOR N M ... | gradient S N RRGGBB RRGGBB ANGLE | arrowsize S N HW HL TW TL | adjust S N NAME VALUE | presets S [GROUP] | gradient S N linear|circle|rect|shape STOP.. [angle=D] [focus=F] [scaled] [fixed] | picfill S N FILE [tile] [alpha=P] | picfillall S FILE [tile] | shadow S N none|RRGGBB BLUR DIST ANGLE [OPAQUE] | shadowpreset S N br|b|bl|r|c|l|tr|t|tl | vert S N KIND | columns S N COUNT [GAP] [rtl] | cellvert S N R C KIND | crop S N L T R B | cropratio S N W H | replacepic S N FILE | pictrans|picbright|piccontrast S N PERCENT | recolour S N none|gray|bw:T|duo:RRGGBB:RRGGBB | picinfo | connect S C start|end N SITE | sites S|all | reshape S N KIND | guides | shapes S | guide add h|v POS|c | guide move N POS | guide del N | pasteshapes S T] ..."
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(input), Some(output)) = (args.first(), args.get(1)) else {
        usage();
    };
    let mut source = if input == "blank" {
        aster_ooxml::pptx_save::blank::presentation(&[
            "Title Slide",
            "Title and Content",
            "Section Header",
            "Title Only",
            "Blank",
        ])
    } else {
        std::fs::read(input).expect("read")
    };
    let mut presentation = aster_ooxml::pptx::read(source.clone()).expect("decode");
    let mut rest = args[2..].iter();
    let mut timing = false;
    let mut behaviours = false;
    let mut print_guides = false;
    let mut print_shapes: Vec<usize> = Vec::new();
    while let Some(command) = rest.next() {
        // What the window does after an edit: connectors follow their shapes
        // and groups their members.
        let slides_before = presentation.slides.clone();
        let own = |presentation: &mut aster_slides::Presentation, s: usize, n: usize| -> usize {
            presentation.slides[s]
                .shapes
                .iter()
                .enumerate()
                .filter(|(_, shape)| !shape.inherited)
                .nth(n)
                .map(|(i, _)| i)
                .expect("no such shape")
        };
        match command.as_str() {
            "type" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let text = rest.next().unwrap_or_else(|| usage()).replace("\\n", "\n");
                let i = own(&mut presentation, s, n);
                let shape = &mut presentation.slides[s].shapes[i];
                let body = shape.text.get_or_insert_with(Default::default);
                let end = body.end();
                body.insert(end, &text);
            }
            "bold" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    let end = body.end();
                    body.format(TextPos::default(), end, |run| run.bold = true);
                }
            }
            "move" => {
                let (s, i) = locate_connected(&presentation, &mut rest);
                let dx: i64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let dy: i64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let frame = &mut presentation.slides[s].shapes[i].frame;
                frame.x += dx;
                frame.y += dy;
            }
            "rect" => {
                let s = number(rest.next());
                let (w, h) = presentation.size;
                let slide = &mut presentation.slides[s];
                let mut shape = Shape::new(
                    Frame::new(w / 2 - 1_000_000, h / 2 - 500_000, 2_000_000, 1_000_000),
                    Geometry::Rect,
                    Role::Shape,
                );
                shape.fill = Some(Fill::Solid(slide.look.accent));
                shape.line = Some(Outline::new(slide.look.accent_line, 12_700));
                slide.shapes.push(shape);
            }
            "fill" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let value = rest.next().unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                presentation.slides[s].shapes[i].fill = match value.as_str() {
                    "none" => None,
                    hex => Some(Fill::Solid(color(hex).unwrap_or_else(|| usage()))),
                };
            }
            "line" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let value = rest.next().unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                let shape = &mut presentation.slides[s].shapes[i];
                if value == "none" {
                    shape.line = None;
                } else {
                    let mut line = shape.line.unwrap_or_default();
                    line.color = color(value).unwrap_or_else(|| usage());
                    // The optional width and dash follow, if the next word is
                    // not another edit.
                    let mut peek = rest.clone();
                    if let Some(width) = peek.next().and_then(|w| w.parse::<f64>().ok()) {
                        line.width = (width * 12_700.0).round() as i64;
                        rest.next();
                        let mut after = rest.clone();
                        if let Some(name) = after.next()
                            && (name.starts_with("sys")
                                || matches!(
                                    name.as_str(),
                                    "solid"
                                        | "dot"
                                        | "dash"
                                        | "dashDot"
                                        | "lgDash"
                                        | "lgDashDot"
                                        | "lgDashDotDot"
                                ))
                        {
                            line.dash = Dash::from_name(name);
                            rest.next();
                        }
                    }
                    shape.line = Some(line);
                }
            }
            "ends" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let head = rest.next().unwrap_or_else(|| usage());
                let tail = rest.next().unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                let line = presentation.slides[s].shapes[i]
                    .line
                    .as_mut()
                    .expect("the shape has an outline");
                line.head = arrow(head);
                line.tail = arrow(tail);
            }
            "rotate" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let degrees: f64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                presentation.slides[s].shapes[i].rotation = degrees;
            }
            "flip" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let which = rest.next().unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                let shape = &mut presentation.slides[s].shapes[i];
                match which.as_str() {
                    "h" => shape.flip_h = !shape.flip_h,
                    "v" => shape.flip_v = !shape.flip_v,
                    _ => usage(),
                }
                shape.rotation = (360.0 - shape.rotation).rem_euclid(360.0);
            }
            "shape" => {
                let s = number(rest.next());
                let kind = rest.next().unwrap_or_else(|| usage());
                let (w, h) = presentation.size;
                let slide = &mut presentation.slides[s];
                let geometry = match kind.as_str() {
                    "rect" => Geometry::Rect,
                    "roundRect" => Geometry::RoundRect,
                    "ellipse" => Geometry::Ellipse,
                    "line" | "arrow" => Geometry::Line,
                    name => Geometry::Other(name.to_owned()),
                };
                let flat = geometry.is_line();
                let height = if matches!(geometry, Geometry::Line) {
                    0
                } else {
                    1_000_000
                };
                let mut shape = Shape::new(
                    Frame::new(w / 2 - 1_000_000, h / 2 - height / 2, 2_000_000, height),
                    geometry,
                    Role::Shape,
                );
                if flat {
                    let mut line = Outline::new(slide.look.accent, 12_700);
                    if kind == "arrow" {
                        line.tail = arrow("triangle");
                    }
                    shape.line = Some(line);
                } else {
                    shape.fill = Some(Fill::Solid(slide.look.accent));
                    shape.line = Some(Outline::new(slide.look.accent_line, 12_700));
                }
                slide.shapes.push(shape);
            }
            "add" => {
                let l = number(rest.next());
                let slide = presentation
                    .layouts
                    .get(l)
                    .expect("no such layout")
                    .slide
                    .clone();
                presentation.slides.push(slide);
            }
            "link" | "shapelink" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let word = rest.next().unwrap_or_else(|| usage()).clone();
                let kind = link_kind(&mut presentation, &word);
                let link = kind.map(aster_slides::Link::new);
                let i = own(&mut presentation, s, n);
                let shape = &mut presentation.slides[s].shapes[i];
                if command == "shapelink" {
                    shape.link = link;
                } else if let Some(body) = shape.text.as_mut() {
                    let end = body.end();
                    body.set_link(TextPos::default(), end, link);
                }
            }
            "links" => count_links(&presentation, "now"),
            "copy" => {
                let s = number(rest.next());
                presentation.assign_slide_ids();
                let mut copy = presentation.slides[s].clone();
                copy.id = 0;
                if let Some(source) = &copy.source {
                    let mut source = (**source).clone();
                    source.copy = true;
                    copy.source = Some(Arc::new(source));
                }
                presentation.slides.push(copy);
                presentation.assign_slide_ids();
            }
            "delete" => {
                let s = number(rest.next());
                let gone = presentation.slides.remove(s);
                if gone.id != 0 {
                    aster_slides::link::drop_links_to(
                        &mut presentation.slides,
                        &std::collections::HashSet::from([gone.id]),
                    );
                }
            }
            "notes" => {
                let s = number(rest.next());
                let text = rest.next().unwrap_or_else(|| usage()).replace("\\n", "\n");
                presentation.slides[s].notes = Some(text);
            }
            "spacing" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let line = rest.next().unwrap_or_else(|| usage());
                let spacing = match line.strip_suffix("pt") {
                    Some(points) => LineSpacing::Points(points.parse().unwrap_or_else(|_| usage())),
                    None => LineSpacing::Percent(line.parse().unwrap_or_else(|_| usage())),
                };
                // Optional space before and after: the next words if numbers.
                let mut space = [None, None];
                for slot in &mut space {
                    if let Some(value) = rest.as_slice().first().and_then(|v| v.parse::<f32>().ok())
                    {
                        *slot = Some(value);
                        rest.next();
                    }
                }
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    for paragraph in &mut body.paragraphs {
                        paragraph.line_spacing = spacing;
                        if let Some(before) = space[0] {
                            paragraph.space_before = ParaSpace::Points(before);
                        }
                        if let Some(after) = space[1] {
                            paragraph.space_after = ParaSpace::Points(after);
                        }
                    }
                }
            }
            "font" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let name = rest.next().unwrap_or_else(|| usage()).clone();
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    let end = body.end();
                    body.format(TextPos::default(), end, |run| {
                        run.font = Some(name.clone());
                        run.east_asian_font = Some(name.clone());
                    });
                }
            }
            "super" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    let end = body.end();
                    body.format(TextPos::default(), end, |run| run.baseline = 30.0);
                }
            }
            "anchor" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let anchor = match rest.next().map(String::as_str) {
                    Some("top") => Anchor::Top,
                    Some("middle") => Anchor::Middle,
                    Some("bottom") => Anchor::Bottom,
                    _ => usage(),
                };
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    body.anchor = anchor;
                }
            }
            "replace" => {
                let old = rest.next().unwrap_or_else(|| usage()).clone();
                let new = rest.next().unwrap_or_else(|| usage()).clone();
                let mut count = 0;
                for slide in &mut presentation.slides {
                    for shape in slide.shapes.iter_mut().filter(|s| !s.inherited) {
                        let Some(body) = shape.text.as_mut() else {
                            continue;
                        };
                        for para in 0..body.paragraphs.len() {
                            // From the end so that offsets stay right.
                            let text = body.paragraphs[para].text();
                            let found: Vec<usize> =
                                text.match_indices(old.as_str()).map(|(at, _)| at).collect();
                            for at in found.into_iter().rev() {
                                let (from, to) =
                                    (TextPos::new(para, at), TextPos::new(para, at + old.len()));
                                if body.replace_text(from, to, &new).is_some() {
                                    count += 1;
                                }
                            }
                        }
                    }
                    if let Some(notes) = slide.notes.as_mut() {
                        count += notes.matches(old.as_str()).count();
                        *notes = notes.replace(old.as_str(), &new);
                    }
                }
                println!("replaced {count}");
            }
            "cell" => {
                let (s, i) = locate(&presentation, &mut rest);
                let (r, c) = (number(rest.next()), number(rest.next()));
                let text = rest.next().unwrap_or_else(|| usage()).replace("\\n", "\n");
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                let cell = &mut table.rows[r].cells[c];
                let body = cell.text.get_or_insert_with(Default::default);
                body.ensure_paragraph();
                let end = body.end();
                body.insert(end, &text);
            }
            "row" | "col" | "delrow" | "delcol" => {
                let (s, i) = locate(&presentation, &mut rest);
                let at = number(rest.next());
                let shape = &mut presentation.slides[s].shapes[i];
                let table = shape.table.as_mut().expect("not a table");
                let ok = match command.as_str() {
                    "row" => table.insert_row(at, at.min(table.rows.len() - 1)),
                    "col" => table.insert_column(at, at.min(table.columns.len() - 1)),
                    "delrow" => table.delete_rows(at, at),
                    _ => table.delete_columns(at, at),
                };
                assert!(ok, "the table refused");
                aster_slides::table::fit_frame(shape);
            }
            "merge" => {
                let (s, i) = locate(&presentation, &mut rest);
                let first = (number(rest.next()), number(rest.next()));
                let last = (number(rest.next()), number(rest.next()));
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                assert!(table.merge(aster_slides::CellRange::new(first, last)));
            }
            "cellfill" => {
                let (s, i) = locate(&presentation, &mut rest);
                let at = (number(rest.next()), number(rest.next()));
                let color = rest.next().unwrap_or_else(|| usage());
                let fill = if color == "none" {
                    Some(None)
                } else {
                    let v = u32::from_str_radix(color, 16).unwrap_or_else(|_| usage());
                    Some(Some(Fill::Solid([
                        (v >> 16) as u8,
                        (v >> 8) as u8,
                        v as u8,
                        0xFF,
                    ])))
                };
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                table.set_fill(aster_slides::CellRange::new(at, at), fill);
            }
            "table" => {
                let s = number(rest.next());
                let rows = number(rest.next()) + 1;
                let columns = number(rest.next()) + 1;
                let size = presentation.size;
                let slide = &mut presentation.slides[s];
                let look = &slide.look;
                let style = aster_slides::TableStyle::medium_style_2(
                    look.accent,
                    [0xFF; 4],
                    [0, 0, 0, 0xFF],
                );
                let width = size.0 * 4 / 5;
                let table = aster_slides::Table::new_table(
                    rows,
                    columns,
                    (width, rows as i64 * aster_slides::table::NEW_ROW_HEIGHT),
                    style,
                    look,
                )
                .expect("a table of that size");
                slide
                    .shapes
                    .push(aster_slides::table::new_table_shape(table, size));
            }
            "border" => {
                let (s, i) = locate(&presentation, &mut rest);
                let first = (number(rest.next()), number(rest.next()));
                let last = (number(rest.next()), number(rest.next()));
                let mut edges = aster_slides::Edges::NONE;
                for name in rest.next().unwrap_or_else(|| usage()).split('+') {
                    edges = edges
                        | match name {
                            "top" => aster_slides::Edges::TOP,
                            "bottom" => aster_slides::Edges::BOTTOM,
                            "left" => aster_slides::Edges::LEFT,
                            "right" => aster_slides::Edges::RIGHT,
                            "insideh" => aster_slides::Edges::INSIDE_H,
                            "insidev" => aster_slides::Edges::INSIDE_V,
                            "diagdown" => aster_slides::Edges::DIAGONAL_DOWN,
                            "diagup" => aster_slides::Edges::DIAGONAL_UP,
                            "all" => aster_slides::Edges::ALL,
                            "outside" => aster_slides::Edges::OUTSIDE,
                            "inside" => aster_slides::Edges::INSIDE,
                            "every" => aster_slides::Edges::EVERY,
                            _ => usage(),
                        };
                }
                let color_text = rest.next().unwrap_or_else(|| usage());
                let line = if color_text == "none" {
                    None
                } else {
                    Some(color(color_text).unwrap_or_else(|| usage()))
                };
                let mut outline = line.map(|c| Outline::new(c, 12_700));
                let mut look = rest.as_slice().iter().take(2).cloned().collect::<Vec<_>>();
                if let (Some(outline), Some(width)) = (outline.as_mut(), look.first())
                    && let Ok(points) = width.parse::<f64>()
                {
                    outline.width = (points * 12_700.0).round() as i64;
                    rest.next();
                    look.remove(0);
                }
                if let (Some(outline), Some(name)) = (outline.as_mut(), look.first())
                    && [
                        "solid", "dot", "dash", "lgDash", "dashDot", "sysDot", "sysDash",
                    ]
                    .contains(&name.as_str())
                {
                    outline.dash = Dash::from_name(name);
                    rest.next();
                }
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                table.set_borders(aster_slides::CellRange::new(first, last), edges, outline);
            }
            "cellmargin" => {
                let (s, i) = locate(&presentation, &mut rest);
                let at = (number(rest.next()), number(rest.next()));
                let mut side = || {
                    let text = rest.next().unwrap_or_else(|| usage());
                    (text != "-").then(|| text.parse::<i64>().unwrap_or_else(|_| usage()))
                };
                let (l, r, t, b) = (side(), side(), side(), side());
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                table.set_margins(aster_slides::CellRange::new(at, at), [l, t, r, b]);
            }
            "tableopt" => {
                let (s, i) = locate(&presentation, &mut rest);
                let option = match rest.next().map(String::as_str) {
                    Some("header") => aster_slides::TableOption::HeaderRow,
                    Some("total") => aster_slides::TableOption::TotalRow,
                    Some("bandrows") => aster_slides::TableOption::BandedRows,
                    Some("firstcol") => aster_slides::TableOption::FirstColumn,
                    Some("lastcol") => aster_slides::TableOption::LastColumn,
                    Some("bandcols") => aster_slides::TableOption::BandedColumns,
                    _ => usage(),
                };
                let on = match rest.next().map(String::as_str) {
                    Some("on") => true,
                    Some("off") => false,
                    _ => usage(),
                };
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                table.set_option(option, on);
            }
            "tablestyle" => {
                let (s, i) = locate(&presentation, &mut rest);
                let id = rest.next().unwrap_or_else(|| usage());
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                if id == "list" {
                    for choice in table.style_choices() {
                        println!("{} {}", choice.id, choice.name);
                    }
                } else {
                    table.set_style(id);
                }
            }
            "pastecells" => {
                let (s, i) = locate(&presentation, &mut rest);
                let at = (number(rest.next()), number(rest.next()));
                let text = rest
                    .next()
                    .unwrap_or_else(|| usage())
                    .replace("\\t", "\t")
                    .replace("\\n", "\n");
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                if table.paste_text(at, &text).is_ok() {
                    aster_slides::table::fit_frame(&mut presentation.slides[s].shapes[i]);
                }
            }
            "copycells" => {
                let (s, i) = locate(&presentation, &mut rest);
                let first = (number(rest.next()), number(rest.next()));
                let last = (number(rest.next()), number(rest.next()));
                let at = (number(rest.next()), number(rest.next()));
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                let clip = table.extract(aster_slides::CellRange::new(first, last));
                if table.paste_cells(at, &clip, None).is_ok() {
                    aster_slides::table::fit_frame(&mut presentation.slides[s].shapes[i]);
                }
            }
            "transition" => {
                let which = rest.next().unwrap_or_else(|| usage()).clone();
                let kind = rest.next().unwrap_or_else(|| usage()).clone();
                let mut transition = (kind != "none").then(|| {
                    aster_slides::Transition::new(aster_slides::TransitionKind::from_name(&kind))
                });
                // Words that belong to this edit follow it.
                loop {
                    let mut peek = rest.clone();
                    match peek.next().map(String::as_str) {
                        Some(ms) if ms.parse::<u32>().is_ok() => {
                            if let Some(t) = transition.as_mut() {
                                t.duration_ms = ms.parse().unwrap_or(750);
                            }
                        }
                        Some("after") => {
                            peek.next();
                            if let Some(t) = transition.as_mut() {
                                t.after_ms = peek.next().and_then(|v| v.parse().ok());
                            }
                            rest.next();
                            rest.next();
                            continue;
                        }
                        Some("noclick") => {
                            if let Some(t) = transition.as_mut() {
                                t.on_click = false;
                            }
                        }
                        Some("dir") => {
                            peek.next();
                            let word = peek.next().cloned().unwrap_or_default();
                            if let Some(t) = transition.as_mut() {
                                t.direction = aster_slides::Direction::from_word(&word);
                            }
                            rest.next();
                            rest.next();
                            continue;
                        }
                        _ => break,
                    }
                    rest.next();
                }
                let targets: Vec<usize> = if which == "all" {
                    (0..presentation.slides.len()).collect()
                } else {
                    vec![number(Some(&which))]
                };
                for s in targets {
                    presentation.slides[s].transition = transition.clone();
                }
            }
            "noanim" => {
                let which = rest.next().unwrap_or_else(|| usage()).clone();
                let targets: Vec<usize> = if which == "all" {
                    (0..presentation.slides.len()).collect()
                } else {
                    vec![number(Some(&which))]
                };
                for s in targets {
                    presentation.slides[s].remove_animations(None);
                }
            }
            "delanim" => {
                let found = presentation
                    .slides
                    .iter()
                    .enumerate()
                    .find_map(|(s, slide)| {
                        let id = slide
                            .animation
                            .iter()
                            .flat_map(|st| &st.effects)
                            .find_map(|e| slide.shape_with_id(e.shape).map(|i| (i, e.shape)))?;
                        Some((s, id.0))
                    });
                match found {
                    Some((s, i)) => {
                        presentation.slides[s].shapes.remove(i);
                    }
                    None => println!("no slide has an animation"),
                }
            }
            "anim" => {
                use aster_slides::Start;
                use aster_slides::animate::{NewEffect, by_key};
                let s = number(rest.next());
                let word = rest.next().unwrap_or_else(|| usage()).clone();
                match word.as_str() {
                    "add" => {
                        let n = number(rest.next());
                        let key = rest.next().unwrap_or_else(|| usage()).clone();
                        let preset = by_key(&key).expect("no such preset");
                        let mut new = {
                            let i = own(&mut presentation, s, n);
                            let id = presentation.slides[s]
                                .ensure_effect_id(i)
                                .expect("shape cannot have effects");
                            NewEffect::new(preset, id)
                        };
                        while let Some(next) = rest.clone().next() {
                            if let Some(sub) = preset.subtypes.iter().find(|x| x.key == next) {
                                new.subtype = sub.value;
                            } else if let Some(start) = match next.as_str() {
                                "click" => Some(Start::OnClick),
                                "with" => Some(Start::WithPrevious),
                                "after" => Some(Start::AfterPrevious),
                                _ => None,
                            } {
                                new.start = start;
                            } else if let Ok(ms) = next.parse::<u32>() {
                                new.duration_ms = Some(ms);
                            } else {
                                break;
                            }
                            rest.next();
                        }
                        let effect = aster_ooxml::animate::make_effect(&new).expect("effect");
                        presentation.slides[s].push_effect(effect);
                    }
                    "del" => {
                        let n = number(rest.next());
                        assert!(presentation.slides[s].remove_effect(n), "no such effect");
                    }
                    "move" => {
                        let (n, m) = (number(rest.next()), number(rest.next()));
                        presentation.slides[s].move_effect_to(n, m);
                    }
                    "set" => {
                        let n = number(rest.next());
                        let what = rest.next().unwrap_or_else(|| usage()).clone();
                        let value = rest.next().unwrap_or_else(|| usage()).clone();
                        let slide = &mut presentation.slides[s];
                        let effect = slide.effect_mut(n).expect("no such effect");
                        match what.as_str() {
                            "start" => {
                                let start = match value.as_str() {
                                    "click" => Start::OnClick,
                                    "with" => Start::WithPrevious,
                                    _ => Start::AfterPrevious,
                                };
                                aster_ooxml::animate::set_start(effect, start);
                                slide.restep();
                            }
                            "dur" => {
                                aster_ooxml::animate::set_duration(
                                    effect,
                                    value.parse().unwrap_or_else(|_| usage()),
                                );
                            }
                            "delay" => {
                                aster_ooxml::animate::set_own_delay(
                                    effect,
                                    value.parse().unwrap_or_else(|_| usage()),
                                );
                            }
                            "dir" => {
                                let old = effect.clone();
                                let preset = aster_slides::animate::preset_of(&old)
                                    .expect("not in the catalogue");
                                let sub = preset
                                    .subtypes
                                    .iter()
                                    .find(|x| x.key == value)
                                    .expect("no such direction");
                                *effect = aster_ooxml::animate::change_preset(
                                    &old,
                                    preset,
                                    Some(sub.value),
                                )
                                .expect("effect");
                            }
                            _ => usage(),
                        }
                        slide.retime();
                    }
                    _ => usage(),
                }
            }
            "timing" => timing = true,
            "bullet" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let spec = rest.next().unwrap_or_else(|| usage()).clone();
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    for paragraph in &mut body.paragraphs {
                        paragraph.list = match spec.split_once(':') {
                            None if spec == "none" => None,
                            Some(("char", c)) => Some(aster_slides::List::Char(c.to_owned())),
                            Some(("num", tail)) => {
                                let (scheme, start) = tail.split_once(':').unwrap_or((tail, "1"));
                                Some(aster_slides::List::Number(
                                    scheme.to_owned(),
                                    start.parse().unwrap_or_else(|_| usage()),
                                ))
                            }
                            _ => usage(),
                        };
                    }
                    body.renumber();
                }
            }
            "indent" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let left: i64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let first: i64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    for paragraph in &mut body.paragraphs {
                        paragraph.margin = left;
                        paragraph.indent = first;
                    }
                }
            }
            "strike" | "spacing-ch" | "highlight" | "case" | "clearfmt" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let arg = if command == "clearfmt" || command == "strike" {
                    String::new()
                } else {
                    rest.next().unwrap_or_else(|| usage()).clone()
                };
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    let end = body.end();
                    match command.as_str() {
                        "strike" => body.format(TextPos::default(), end, |r| r.strike = true),
                        "spacing-ch" => {
                            let v: f32 = arg.parse().unwrap_or_else(|_| usage());
                            body.format(TextPos::default(), end, |r| r.spacing = v);
                        }
                        "highlight" => {
                            let c = if arg == "none" {
                                None
                            } else {
                                Some(color(&arg).unwrap_or_else(|| usage()))
                            };
                            body.format(TextPos::default(), end, |r| r.highlight = c);
                        }
                        "case" => {
                            let change = match arg.as_str() {
                                "upper" => aster_slides::CaseChange::Upper,
                                "lower" => aster_slides::CaseChange::Lower,
                                "title" => aster_slides::CaseChange::Title,
                                "sentence" => aster_slides::CaseChange::Sentence,
                                "toggle" => aster_slides::CaseChange::Toggle,
                                _ => usage(),
                            };
                            body.change_case(TextPos::default(), end, change);
                        }
                        _ => {
                            let levels = body.level_looks();
                            for p in 0..body.paragraphs.len() {
                                let level = body.paragraphs[p].level;
                                let len = body.paragraphs[p].len();
                                body.format(TextPos::new(p, 0), TextPos::new(p, len), |r| {
                                    r.clear_format(level, &levels)
                                });
                            }
                        }
                    }
                }
            }
            "autofit" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let fit = match rest.next().map(String::as_str) {
                    Some("none") => aster_slides::AutoFit::None,
                    Some("shrink") => aster_slides::AutoFit::Shrink,
                    Some("grow") => aster_slides::AutoFit::Grow,
                    _ => usage(),
                };
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    body.set_fit(fit);
                }
            }
            "insets" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let mut v = [0i64; 4];
                for slot in &mut v {
                    *slot = rest
                        .next()
                        .and_then(|t| t.parse().ok())
                        .unwrap_or_else(|| usage());
                }
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    body.insets = v;
                }
            }
            "copylook" => {
                use aster_slides::format::{BodyFormat, CharFormat, ParaFormat};
                let (s, n, m) = (
                    number(rest.next()),
                    number(rest.next()),
                    number(rest.next()),
                );
                let (a, b) = (own(&mut presentation, s, n), own(&mut presentation, s, m));
                let from = presentation.slides[s].shapes[a].text.clone();
                if let (Some(from), Some(to)) =
                    (from, presentation.slides[s].shapes[b].text.as_mut())
                {
                    if let Some(p) = from.paragraphs.first() {
                        let run = p.runs.first().unwrap_or(&p.end);
                        let (c, pf) = (CharFormat::of(run), ParaFormat::of(p));
                        let end = to.end();
                        to.format(TextPos::default(), end, |r| c.apply(r));
                        for p in &mut to.paragraphs {
                            pf.apply(p);
                        }
                        to.renumber();
                    }
                    BodyFormat::of(&from).apply(to);
                }
            }
            "fonts" => {
                let start = std::time::Instant::now();
                let families = aster_text::installed_families();
                println!(
                    "{} families in {:?} ({} han, {} kana, {} hangul)",
                    families.len(),
                    start.elapsed(),
                    families.iter().filter(|f| f.han).count(),
                    families.iter().filter(|f| f.kana).count(),
                    families.iter().filter(|f| f.hangul).count()
                );
            }
            "bg" => {
                let s = number(rest.next());
                let value = rest.next().unwrap_or_else(|| usage());
                let fill = match value.as_str() {
                    "none" => aster_slides::deck::BackgroundFill::Layout,
                    hex => aster_slides::deck::BackgroundFill::Solid(
                        color(hex).unwrap_or_else(|| usage()),
                    ),
                };
                set_bg(&mut presentation, s, &fill);
            }
            "bggrad" => {
                let s = number(rest.next());
                let one = color(rest.next().unwrap_or_else(|| usage())).unwrap_or_else(|| usage());
                let two = color(rest.next().unwrap_or_else(|| usage())).unwrap_or_else(|| usage());
                let angle = rest
                    .as_slice()
                    .first()
                    .and_then(|v| v.parse::<f64>().ok())
                    .inspect(|_| {
                        rest.next();
                    })
                    .unwrap_or(90.0);
                let fill = aster_slides::deck::BackgroundFill::Gradient {
                    stops: vec![(0.0, one), (1.0, two)],
                    angle,
                };
                set_bg(&mut presentation, s, &fill);
            }
            "bgpic" => {
                let s = number(rest.next());
                let file = rest.next().unwrap_or_else(|| usage());
                let bytes: Arc<[u8]> = std::fs::read(file).expect("the picture").into();
                set_bg(
                    &mut presentation,
                    s,
                    &aster_slides::deck::BackgroundFill::Picture(bytes),
                );
            }
            "bgall" => {
                let fill = aster_slides::deck::BackgroundFill::Solid(
                    color(rest.next().unwrap_or_else(|| usage())).unwrap_or_else(|| usage()),
                );
                for s in 0..presentation.slides.len() {
                    set_bg(&mut presentation, s, &fill);
                }
            }
            "hidegfx" => {
                let s = number(rest.next());
                let hide = rest.next().map(String::as_str) == Some("1");
                exists(&presentation, s);
                let layout = presentation.slides[s]
                    .layout
                    .and_then(|l| presentation.layouts.get(l))
                    .cloned();
                aster_slides::deck::set_hide_background_graphics(
                    &mut presentation.slides[s],
                    layout.as_ref(),
                    hide,
                );
            }
            "hide" => {
                let s = number(rest.next());
                exists(&presentation, s);
                presentation.slides[s].hidden = true;
            }
            "delmany" => {
                let mut gone: Vec<usize> = Vec::new();
                while let Some(n) = rest
                    .as_slice()
                    .first()
                    .and_then(|v| v.parse::<usize>().ok())
                {
                    rest.next();
                    gone.push(n.checked_sub(1).unwrap_or_else(|| usage()));
                }
                gone.sort_unstable();
                gone.dedup();
                for &i in gone.iter().rev() {
                    exists(&presentation, i);
                    presentation.slides.remove(i);
                }
            }
            "size" => {
                let w: i64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let h: i64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let mode = match rest.next().map(String::as_str) {
                    Some("fit") => aster_slides::deck::SizeScale::Fit,
                    Some("keep") => aster_slides::deck::SizeScale::Keep,
                    _ => usage(),
                };
                if !presentation.set_slide_size((w, h), mode) {
                    eprintln!("the size is out of range or the one it is");
                }
            }
            "footer" => {
                let scope = rest.next().unwrap_or_else(|| usage()).clone();
                let items = rest.next().unwrap_or_else(|| usage()).clone();
                footer(&mut presentation, &scope, &items);
            }
            "pasteinto" => {
                let other = rest.next().unwrap_or_else(|| usage());
                let s = number(rest.next());
                let bytes = std::fs::read(other).expect("read the other file");
                let mut target = aster_ooxml::pptx::read(bytes.clone()).expect("decode the other");
                exists(&presentation, s);
                let slide = presentation.slides[s].clone();
                let layout = slide
                    .layout
                    .and_then(|l| presentation.layouts.get(l))
                    .map(aster_slides::clip::ClipLayout::of);
                let mut seed = 1;
                let number = target.slides.len() as u32 + target.first_slide_number;
                let done = aster_slides::import::import_slide(
                    &slide,
                    layout.as_ref(),
                    presentation.size,
                    &target,
                    number,
                    aster_slides::fields::Date::today(),
                    &mut seed,
                )
                .expect("the other file has a layout");
                println!("pasted; {} shapes left out", done.left_out);
                target.slides.push(done.slide);
                source = bytes;
                presentation = target;
            }
            "group" => {
                let first = rest.next();
                if first.map(String::as_str) == Some("s") {
                    // The first slide with two shapes that can be grouped.
                    let (s, objects) = (0..presentation.slides.len())
                        .find_map(|s| {
                            let slide = &presentation.slides[s];
                            let two: Vec<Object> = slide
                                .objects_in(None)
                                .into_iter()
                                .filter(|o| match *o {
                                    Object::Shape(i) => {
                                        let shape = &slide.shapes[i];
                                        shape.placeholder.is_none()
                                            && !matches!(
                                                shape.role,
                                                Role::Title | Role::Body | Role::Footer
                                            )
                                    }
                                    Object::Group(_) => true,
                                })
                                .take(2)
                                .collect();
                            (two.len() == 2 && slide.can_group(&two)).then_some((s, two))
                        })
                        .expect("no slide with two shapes to group");
                    presentation.slides[s]
                        .group_objects(&objects)
                        .expect("the group was refused");
                    continue;
                }
                let s = group_slide(&presentation, first);
                let slide = &presentation.slides[s];
                let mut objects = Vec::new();
                while let Some(next) = rest.clone().next() {
                    if next.parse::<usize>().is_err() && !next.starts_with('g') {
                        break;
                    }
                    objects.push(group_object(slide, rest.next()));
                }
                presentation.slides[s]
                    .group_objects(&objects)
                    .expect("the group was refused");
            }
            "ungroup" => {
                let s = group_slide(&presentation, rest.next());
                let Object::Group(id) = group_object(&presentation.slides[s], rest.next()) else {
                    usage()
                };
                assert!(!presentation.slides[s].ungroup(id).is_empty());
            }
            "order" => {
                let s = group_slide(&presentation, rest.next());
                let object = group_object(&presentation.slides[s], rest.next());
                let order = match rest.next().map(String::as_str) {
                    Some("front") => Order::Front,
                    Some("back") => Order::Back,
                    Some("forward") => Order::Forward,
                    Some("backward") => Order::Backward,
                    _ => usage(),
                };
                // Nothing to move is not a failure.
                let _ = presentation.slides[s].order_objects(&[object], order);
            }
            "scale" => {
                let s = group_slide(&presentation, rest.next());
                let factor: f64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|f: &f64| f.is_finite() && *f > 0.0)
                    .unwrap_or_else(|| usage());
                let slide = &presentation.slides[s];
                let mut objects = Vec::new();
                while let Some(next) = rest.clone().next() {
                    if next.parse::<usize>().is_err() && !next.starts_with('g') {
                        break;
                    }
                    objects.push(group_object(slide, rest.next()));
                }
                let slide = &mut presentation.slides[s];
                match objects.as_slice() {
                    [Object::Group(id)] => {
                        let mut pose = slide.group_at(*id).expect("the group").pose;
                        pose.frame.width = (pose.frame.width as f64 * factor).round() as i64;
                        pose.frame.height = (pose.frame.height as f64 * factor).round() as i64;
                        slide.transform_group(*id, pose);
                    }
                    _ => {
                        let (l, t, r, b) = slide.bounds_of(&objects).expect("objects");
                        let from = Pose::new(Frame::new(
                            l as i64,
                            t as i64,
                            ((r - l) as i64).max(1),
                            ((b - t) as i64).max(1),
                        ));
                        let mut to = from;
                        to.frame.width = (from.frame.width as f64 * factor).round() as i64;
                        to.frame.height = (from.frame.height as f64 * factor).round() as i64;
                        slide.remap_objects(&objects, &from, &to, true);
                    }
                }
            }
            "gradient"
                if rest.as_slice().get(2).is_some_and(|w| {
                    matches!(w.as_str(), "linear" | "circle" | "rect" | "shape")
                }) =>
            {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let mut words: Vec<String> = vec![rest.next().unwrap_or_else(|| usage()).clone()];
                while rest.as_slice().first().is_some_and(|w| is_gradient_word(w)) {
                    words.push(rest.next().unwrap_or_else(|| usage()).clone());
                }
                let i = own(&mut presentation, s, n);
                presentation.slides[s].shapes[i].fill =
                    Some(Fill::Gradient(gradient_words(&words)));
            }
            "picfill" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let file = rest.next().unwrap_or_else(|| usage());
                let words: Vec<String> = rest
                    .as_slice()
                    .iter()
                    .take_while(|w| *w == "tile" || w.starts_with("alpha="))
                    .cloned()
                    .collect();
                for _ in &words {
                    rest.next();
                }
                let i = own(&mut presentation, s, n);
                presentation.slides[s].shapes[i].fill =
                    Some(Fill::Picture(picture_words(file, &words)));
            }
            "picfillall" => {
                let s = number(rest.next());
                let file = rest.next().unwrap_or_else(|| usage());
                let words: Vec<String> = rest
                    .as_slice()
                    .iter()
                    .take_while(|w| *w == "tile")
                    .cloned()
                    .collect();
                for _ in &words {
                    rest.next();
                }
                let fill = Fill::Picture(picture_words(file, &words));
                for shape in presentation.slides[s]
                    .shapes
                    .iter_mut()
                    .filter(|shape| !shape.inherited && shape.role == Role::Shape)
                {
                    shape.fill = Some(fill.clone());
                }
            }
            "shadow" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let i = own(&mut presentation, s, n);
                let first = rest.next().unwrap_or_else(|| usage());
                presentation.slides[s].shapes[i].shadow = if first == "none" {
                    None
                } else {
                    let mut number = |name: &str| -> f64 {
                        rest.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| {
                            eprintln!("shadow: {name} is a number");
                            usage()
                        })
                    };
                    let (blur, distance, angle) =
                        (number("blur"), number("distance"), number("angle"));
                    let opaque = rest
                        .as_slice()
                        .first()
                        .and_then(|v| v.parse::<f64>().ok())
                        .inspect(|_| {
                            rest.next();
                        })
                        .unwrap_or(40.0);
                    let mut color = color(first).unwrap_or_else(|| usage());
                    color[3] = (opaque.clamp(0.0, 100.0) * 2.55).round() as u8;
                    Some(aster_slides::Shadow {
                        color,
                        blur: (blur * aster_slides::EMU_PER_POINT).round() as i64,
                        distance: (distance * aster_slides::EMU_PER_POINT).round() as i64,
                        direction: angle,
                        rotate_with_shape: false,
                    })
                };
            }
            "shadowpreset" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let preset = match rest.next().map(String::as_str) {
                    Some("br") => aster_slides::ShadowPreset::BottomRight,
                    Some("b") => aster_slides::ShadowPreset::Bottom,
                    Some("bl") => aster_slides::ShadowPreset::BottomLeft,
                    Some("r") => aster_slides::ShadowPreset::Right,
                    Some("c") => aster_slides::ShadowPreset::Center,
                    Some("l") => aster_slides::ShadowPreset::Left,
                    Some("tr") => aster_slides::ShadowPreset::TopRight,
                    Some("t") => aster_slides::ShadowPreset::Top,
                    Some("tl") => aster_slides::ShadowPreset::TopLeft,
                    _ => usage(),
                };
                let i = own(&mut presentation, s, n);
                presentation.slides[s].shapes[i].shadow = Some(preset.shadow());
            }
            "gradient" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let first = rest
                    .next()
                    .and_then(|c| color(c))
                    .unwrap_or_else(|| usage());
                let last = rest
                    .next()
                    .and_then(|c| color(c))
                    .unwrap_or_else(|| usage());
                let angle: f64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                presentation.slides[s].shapes[i].fill =
                    Some(Fill::linear(vec![(0.0, first), (1.0, last)], angle));
            }
            "arrowsize" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let mut sizes = [None; 4];
                for size in &mut sizes {
                    *size = match rest.next().map(String::as_str) {
                        Some("sm") => Some(ArrowSize::Small),
                        Some("med") => Some(ArrowSize::Medium),
                        Some("lg") => Some(ArrowSize::Large),
                        Some("-") => None,
                        _ => usage(),
                    };
                }
                let i = own(&mut presentation, s, n);
                let Some(line) = presentation.slides[s].shapes[i].line.as_mut() else {
                    eprintln!("arrowsize: shape {n} of slide {s} has no outline, skipped");
                    continue;
                };
                if let Some(head) = line.head.as_mut() {
                    head.width = sizes[0].unwrap_or(head.width);
                    head.length = sizes[1].unwrap_or(head.length);
                }
                if let Some(tail) = line.tail.as_mut() {
                    tail.width = sizes[2].unwrap_or(tail.width);
                    tail.length = sizes[3].unwrap_or(tail.length);
                }
            }
            "adjust" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let name = rest.next().unwrap_or_else(|| usage()).clone();
                let value: f64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                let shape = &mut presentation.slides[s].shapes[i];
                let specs = shape.geometry.preset_name().map(|n| {
                    aster_shapes::adjust_specs(
                        n,
                        shape.frame.width as f64,
                        shape.frame.height as f64,
                    )
                });
                let spec = specs
                    .as_ref()
                    .and_then(|l| l.iter().find(|spec| spec.name == name));
                let value = spec.map_or(value, |sp| value.clamp(sp.min, sp.max));
                shape.adjust.retain(|(k, _)| *k != name);
                if spec.is_none_or(|sp| sp.default != value) {
                    shape.adjust.push((name, value));
                }
            }
            "behaviours" => behaviours = true,
            "crop" | "cropratio" | "replacepic" | "pictrans" | "picbright" | "piccontrast"
            | "recolour" => {
                let Some((s, i)) = picture_target(&presentation, &mut rest) else {
                    eprintln!("{command}: no picture there, skipped");
                    // The words that follow belong to this edit.
                    let more = match command.as_str() {
                        "crop" => 4,
                        "cropratio" => 2,
                        _ => 1,
                    };
                    for _ in 0..more {
                        rest.next();
                    }
                    continue;
                };
                let mut value = |_: ()| -> f64 {
                    rest.next()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or_else(|| usage())
                };
                let shape = &mut presentation.slides[s].shapes[i];
                match command.as_str() {
                    "crop" => {
                        let c = [value(()), value(()), value(()), value(())];
                        aster_slides::picture::set_crop(shape, c);
                    }
                    "cropratio" => {
                        let (w, h) = (value(()), value(()));
                        let current = shape.picture.as_ref().map_or([0.0; 4], |p| p.crop);
                        if let Some(c) =
                            aster_slides::picture::crop_for_ratio(shape.frame, current, w, h)
                        {
                            aster_slides::picture::set_crop(shape, c);
                        }
                    }
                    "replacepic" => {
                        let file = rest.next().unwrap_or_else(|| usage());
                        let bytes: std::sync::Arc<[u8]> =
                            std::fs::read(file).expect("read the picture").into();
                        if bytes.starts_with(b"\x89PNG") && bytes.len() >= 24 {
                            let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
                            let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
                            if w > 0 {
                                shape.frame.height =
                                    (shape.frame.width as f64 * f64::from(h) / f64::from(w))
                                        .round()
                                        .max(1.0) as i64;
                            }
                        }
                        if let Some(p) = shape.picture.as_mut() {
                            p.image = bytes;
                            p.crop = [0.0; 4];
                        }
                    }
                    "pictrans" | "picbright" | "piccontrast" => {
                        let v = (value(()) / 100.0) as f32;
                        if let Some(p) = shape.picture.as_mut() {
                            match command.as_str() {
                                "pictrans" => p.look.transparency = v,
                                "picbright" => p.look.brightness = v,
                                _ => p.look.contrast = v,
                            }
                            p.look = p.look.clamped();
                        }
                    }
                    _ => {
                        let word = rest.next().unwrap_or_else(|| usage()).clone();
                        let parts: Vec<&str> = word.split(':').collect();
                        let recolour = match parts.as_slice() {
                            ["none"] => Recolour::None,
                            ["gray"] => Recolour::Grayscale,
                            ["bw", t] => {
                                Recolour::BlackAndWhite(t.parse().unwrap_or_else(|_| usage()))
                            }
                            ["duo", a, b] => Recolour::Duotone(
                                color(a).unwrap_or_else(|| usage()),
                                color(b).unwrap_or_else(|| usage()),
                            ),
                            _ => usage(),
                        };
                        if let Some(p) = shape.picture.as_mut() {
                            p.look.recolour = recolour;
                            p.look = p.look.clamped();
                        }
                    }
                }
            }
            "picinfo" => {
                for (s, slide) in presentation.slides.iter().enumerate() {
                    for shape in slide.shapes.iter().filter(|x| !x.inherited) {
                        if let Some(p) = &shape.picture {
                            println!(
                                "picinfo: slide {} crop {:?} plain {} lock {} bytes {}",
                                s + 1,
                                p.crop,
                                p.look.is_plain(),
                                p.lock_aspect,
                                p.image.len()
                            );
                        }
                    }
                }
            }
            "presets" => {
                // Every preset the shapes crate draws (or those of one
                // group), in a grid on slide S: to look at them.
                let s = number(rest.next());
                let group = rest
                    .clone()
                    .next()
                    .filter(|g| aster_shapes::FAMILY_NAMES.iter().any(|(n, _)| n == g))
                    .cloned();
                if group.is_some() {
                    rest.next();
                }
                let names: Vec<&str> = match &group {
                    Some(g) => aster_shapes::FAMILY_NAMES
                        .iter()
                        .filter(|(n, _)| n == g)
                        .flat_map(|(_, names)| names.iter().copied())
                        .collect(),
                    None => aster_shapes::preset_names(),
                };
                let (w, h) = presentation.size;
                let columns = 12_i64;
                let rows = (names.len() as i64 + columns - 1) / columns;
                let (cw, ch) = (w / columns, h / rows.max(1));
                let slide = &mut presentation.slides[s];
                for (i, name) in names.iter().enumerate() {
                    let (col, row) = (i as i64 % columns, i as i64 / columns);
                    let geometry = match *name {
                        "straightConnector1" | "line" => Geometry::Line,
                        other => Geometry::Other(other.to_owned()),
                    };
                    let frame = Frame::new(
                        col * cw + cw / 10,
                        row * ch + ch / 10,
                        cw * 4 / 5,
                        ch * 4 / 5,
                    );
                    let mut shape = Shape::new(frame, geometry.clone(), Role::Shape);
                    if geometry.is_line() {
                        shape.line = Some(Outline::new(slide.look.accent, 19_050));
                    } else {
                        shape.fill = Some(Fill::Solid(slide.look.accent));
                        shape.line = Some(Outline::new(slide.look.accent_line, 12_700));
                    }
                    slide.shapes.push(shape);
                }
            }
            "vert" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let kind = rest.next().unwrap_or_else(|| usage());
                let direction = aster_slides::TextDirection::from_name(kind);
                if direction.name() != kind.as_str() {
                    usage();
                }
                let i = own(&mut presentation, s, n);
                let shape = &mut presentation.slides[s].shapes[i];
                shape.text.get_or_insert_with(Default::default).direction = direction;
            }
            "columns" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let count: u32 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let mut gap = 0i64;
                let mut rtl = false;
                while let Some(word) = rest.clone().next() {
                    if word == "rtl" {
                        rtl = true;
                    } else if let Ok(value) = word.parse() {
                        gap = value;
                    } else {
                        break;
                    }
                    rest.next();
                }
                let i = own(&mut presentation, s, n);
                let shape = &mut presentation.slides[s].shapes[i];
                let body = shape.text.get_or_insert_with(Default::default);
                body.columns = count.clamp(1, 16);
                body.column_spacing = gap.max(0);
                body.column_rtl = rtl;
            }
            "cellvert" => {
                let (s, i) = locate(&presentation, &mut rest);
                let at = (number(rest.next()), number(rest.next()));
                let kind = rest.next().unwrap_or_else(|| usage());
                let direction = aster_slides::CellDirection::from_attribute(kind);
                if direction.attribute() != Some(kind.as_str()) {
                    usage();
                }
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                table.set_direction(aster_slides::CellRange::new(at, at), direction);
            }
            "connect" => {
                let s = number(rest.next());
                exists(&presentation, s);
                let c = own(&mut presentation, s, number(rest.next()));
                let end = match rest.next().map(String::as_str) {
                    Some("start") => 0,
                    Some("end") => 1,
                    _ => usage(),
                };
                let target = match rest.next().map(String::as_str) {
                    Some("none") => None,
                    word => {
                        let t = own(
                            &mut presentation,
                            s,
                            number(word.map(str::to_owned).as_ref()),
                        );
                        let site: u32 = rest
                            .next()
                            .and_then(|v| v.parse().ok())
                            .unwrap_or_else(|| usage());
                        Some((t, site))
                    }
                };
                let slide = &mut presentation.slides[s];
                slide.assign_uids();
                let done = slide.connect(c, end, target);
                slide.reroute(c);
                println!("connect: {}", if done { "glued" } else { "refused" });
            }
            "sites" => {
                // `all` for every slide; the totals follow the lists.
                let word = rest.next().unwrap_or_else(|| usage());
                let which: Vec<usize> = if word == "all" {
                    (0..presentation.slides.len()).collect()
                } else {
                    let s = number(Some(word));
                    exists(&presentation, s);
                    vec![s]
                };
                let (mut connectors, mut glued) = (0, 0);
                for s in which {
                    let slide = &presentation.slides[s];
                    print_sites(slide, s);
                    for shape in slide.shapes.iter().filter(|x| x.can_connect()) {
                        connectors += 1;
                        glued += shape.connections.iter().flatten().count();
                    }
                }
                println!("sites: {connectors} connectors, {glued} glued ends");
            }
            "reshape" => {
                let (s, i) = locate_connected(&presentation, &mut rest);
                let kind = rest.next().unwrap_or_else(|| usage()).clone();
                let slide = &mut presentation.slides[s];
                slide.assign_uids();
                let changed = slide.change_shape(&[i], &kind);
                if slide.shapes[i].can_connect() {
                    slide.reroute(i);
                }
                println!("reshape: {changed} changed");
            }
            "guides" => print_guides = true,
            "shapes" => print_shapes.push(number(rest.next())),
            "guide" => {
                let what = rest.next().unwrap_or_else(|| usage()).clone();
                let (w, h) = presentation.size;
                match what.as_str() {
                    "add" => {
                        let orientation = match rest.next().map(String::as_str) {
                            Some("h") => aster_slides::GuideOrientation::Horizontal,
                            Some("v") => aster_slides::GuideOrientation::Vertical,
                            _ => usage(),
                        };
                        let at = match rest.next().map(String::as_str) {
                            Some("c") => match orientation {
                                aster_slides::GuideOrientation::Horizontal => h / 2,
                                aster_slides::GuideOrientation::Vertical => w / 2,
                            },
                            Some(v) => v.parse().unwrap_or_else(|_| usage()),
                            None => usage(),
                        };
                        presentation.add_guide(orientation, at);
                    }
                    "move" => {
                        let n = number(rest.next());
                        let at: i64 = rest
                            .next()
                            .and_then(|v| v.parse().ok())
                            .unwrap_or_else(|| usage());
                        presentation
                            .guides
                            .get_mut(n)
                            .expect("no such guide")
                            .position = at;
                    }
                    "del" => {
                        let n = number(rest.next());
                        assert!(presentation.remove_guide(n), "no such guide");
                    }
                    _ => usage(),
                }
            }
            "pasteshapes" => {
                let (s, t) = (number(rest.next()), number(rest.next()));
                exists(&presentation, s);
                exists(&presentation, t);
                let size = presentation.size;
                let from: Vec<Shape> = presentation.slides[s]
                    .shapes
                    .iter()
                    .filter(|shape| !shape.inherited && shape.group.is_none())
                    .filter(|shape| aster_slides::clip::can_write_as_new(shape))
                    .map(aster_slides::clip::as_new_shape)
                    .collect();
                let frames: Vec<Frame> = from.iter().map(|shape| shape.frame).collect();
                let (dx, dy) =
                    aster_slides::place::step_aside(&presentation.slides[t], &frames, size);
                println!("pasted {} shapes, stepped by {dx} {dy}", from.len());
                for mut shape in from {
                    shape.frame.x += dx;
                    shape.frame.y += dy;
                    presentation.slides[t].shapes.push(shape);
                }
            }
            _ => usage(),
        }
        if slides_before.len() == presentation.slides.len() {
            for (slide, before) in presentation.slides.iter_mut().zip(&slides_before) {
                slide.settle_after_edit(before, None);
            }
        }
    }
    let bytes = save(source.clone(), &presentation).expect("save");
    std::fs::write(output, &bytes).expect("write");
    let again = aster_ooxml::pptx::read(bytes.clone()).expect("the saved file reads");
    let (before, after) = (parts(&source), parts(&bytes));
    let mut same = 0;
    for name in before
        .keys()
        .chain(after.keys().filter(|k| !before.contains_key(*k)))
    {
        match (before.get(name), after.get(name)) {
            (Some(a), Some(b)) if a == b => same += 1,
            (Some(_), Some(_)) => println!("changed  {name}"),
            (Some(_), None) => println!("removed  {name}"),
            (None, Some(_)) => println!("added    {name}"),
            (None, None) => {}
        }
    }
    println!("{same} of {} parts byte for byte the same", before.len());
    let dangling = dangling_ids(&bytes);
    if dangling > 0 {
        println!("{dangling} shape ids in timings name no shape");
    }
    if behaviours {
        for slide in &again.slides {
            for effect in slide.animation.iter().flat_map(|step| &step.effects) {
                println!("{}", describe_effect(effect));
            }
        }
    }
    for s in &print_shapes {
        let Some(slide) = again.slides.get(*s) else {
            println!("no slide {}", s + 1);
            continue;
        };
        for (i, shape) in slide.shapes.iter().enumerate() {
            let chars: usize = shape.text.as_ref().map_or(0, |t| {
                t.paragraphs
                    .iter()
                    .flat_map(|p| p.runs.iter())
                    .map(|r| r.text.chars().count())
                    .sum()
            });
            println!(
                "slide {} shape {}: {:?} {:?} frame {:?} group {:?} inherited {} text {} chars, picture {}, table {}, chart {}",
                s + 1,
                i + 1,
                shape.role,
                shape.geometry,
                shape.frame,
                shape.group,
                shape.inherited,
                chars,
                shape.picture.is_some(),
                shape.table.is_some(),
                shape.chart.is_some()
            );
        }
    }
    if print_guides {
        for (i, g) in again.guides().iter().enumerate() {
            println!(
                "guide {}: {} at {} ({})",
                i + 1,
                match g.orientation {
                    aster_slides::GuideOrientation::Horizontal => "horizontal",
                    aster_slides::GuideOrientation::Vertical => "vertical",
                },
                g.position,
                match g.origin {
                    aster_slides::GuideOrigin::Presentation => "presentation",
                    aster_slides::GuideOrigin::ViewProps => "view properties",
                }
            );
        }
        println!("{} guides", again.guides().len());
    }
    if timing {
        // What was read back is what the model had (an effect's shape is
        // named by another id when its shape was made here).
        let shape_of = |e: &aster_slides::Effect| {
            (
                e.class,
                e.preset,
                e.subtype,
                e.start,
                e.paragraphs,
                e.duration_ms,
                e.delay_ms,
            )
        };
        for (i, (was, now)) in presentation.slides.iter().zip(&again.slides).enumerate() {
            let before: Vec<_> = was
                .effects()
                .filter(|e| was.effect_applies(e))
                .map(shape_of)
                .collect();
            let after: Vec<_> = now.effects().map(shape_of).collect();
            if was.animation_lock.is_none() && before != after {
                println!(
                    "animation mismatch on slide {}: {before:?} / {after:?}",
                    i + 1
                );
            }
        }
        for (i, slide) in again.slides.iter().enumerate() {
            let t = slide.transition.as_ref().map_or("none".to_owned(), |t| {
                format!(
                    "{} {}ms click={} after={:?}",
                    t.kind.name(),
                    t.duration_ms,
                    t.on_click,
                    t.after_ms
                )
            });
            let c = slide.animation_count();
            println!(
                "slide {}: transition {t}; {} steps, entrance {} exit {} emphasis {} path {} other {}",
                i + 1,
                c.steps,
                c.entrance,
                c.exit,
                c.emphasis,
                c.path,
                c.other
            );
            for e in slide.effect_infos() {
                println!(
                    "  {}: click {} {} {} {:?} dur {} delay {} shape {} paragraphs {:?}{}",
                    e.index + 1,
                    e.click,
                    e.preset_key.unwrap_or("?"),
                    e.subtype_key.unwrap_or("-"),
                    e.start,
                    e.duration_ms,
                    e.delay_ms,
                    e.shape,
                    e.paragraphs,
                    if e.plays { "" } else { " (dead)" }
                );
            }
            if let Some(lock) = slide.animation_lock {
                println!("  locked: {lock:?}");
            }
        }
    }
    if args[2..]
        .iter()
        .any(|w| matches!(w.as_str(), "link" | "shapelink" | "links"))
    {
        count_links(&again, "saved");
    }
    for (i, slide) in again.slides.iter().enumerate() {
        let notes = slide.notes.as_deref().map_or(String::new(), |n| {
            format!(" — notes: {}", n.replace('\n', " / "))
        });
        println!(
            "slide {}: {}{notes}",
            i + 1,
            slide.title().unwrap_or_default()
        );
    }
}

/// One line for `behaviours`: what an effect is made of.
fn describe_effect(effect: &aster_slides::Effect) -> String {
    use aster_slides::behave::{Attr, BehaviourKind};
    let attr = |a: &Attr| match a {
        Attr::Other(name) => format!("?{name}"),
        other => format!("{other:?}"),
    };
    let kinds: Vec<String> = effect
        .behaviours
        .iter()
        .map(|b| {
            let name = match &b.kind {
                BehaviourKind::Set { attr: a, .. } => format!("set:{}", attr(a)),
                BehaviourKind::Anim { attr: a, .. } => format!("anim:{}", attr(a)),
                BehaviourKind::Filter { filter, .. } => {
                    let text = format!("{filter:?}");
                    format!("filter:{}", text.split('(').next().unwrap_or(""))
                }
                BehaviourKind::Scale { .. } => "scale".to_owned(),
                BehaviourKind::Rotate { .. } => "rotate".to_owned(),
                BehaviourKind::Motion { .. } => "motion".to_owned(),
                BehaviourKind::Colour { attr: a, .. } => format!("colour:{}", attr(a)),
                BehaviourKind::Other => "other".to_owned(),
            };
            if b.is_playable() {
                name
            } else {
                format!("!{name}")
            }
        })
        .collect();
    format!(
        "effect {:?} preset {} playable {} endless {} kinds {}",
        effect.class,
        effect.preset,
        effect.is_playable(),
        effect.is_endless(),
        kinds.join(",")
    )
}

/// Whether a word after `gradient S N KIND` belongs to the gradient: a
/// colour stop or an option.
fn is_gradient_word(word: &str) -> bool {
    word.starts_with("angle=")
        || word.starts_with("focus=")
        || word == "scaled"
        || word == "fixed"
        || color(word.split(':').next().unwrap_or("")).is_some()
}

/// A gradient from the words of the `gradient` edit after the shape: the kind,
/// the stops, and options.
fn gradient_words(words: &[String]) -> aster_slides::Gradient {
    let mut gradient = aster_slides::Gradient {
        path: match words[0].as_str() {
            "circle" => Some(aster_slides::GradientPath::Circle),
            "rect" => Some(aster_slides::GradientPath::Rect),
            "shape" => Some(aster_slides::GradientPath::Shape),
            _ => None,
        },
        angle: 90.0,
        ..Default::default()
    };
    let mut stops: Vec<(Option<f32>, [u8; 4])> = Vec::new();
    for word in &words[1..] {
        if let Some(angle) = word.strip_prefix("angle=") {
            gradient.angle = angle.parse().unwrap_or_else(|_| usage());
        } else if let Some(focus) = word.strip_prefix("focus=") {
            gradient.focus = match focus {
                "center" => aster_slides::FocusPlace::Center.focus(),
                "tl" => aster_slides::FocusPlace::TopLeft.focus(),
                "tr" => aster_slides::FocusPlace::TopRight.focus(),
                "bl" => aster_slides::FocusPlace::BottomLeft.focus(),
                "br" => aster_slides::FocusPlace::BottomRight.focus(),
                shares => {
                    let numbers: Vec<f32> = shares
                        .split(',')
                        .filter_map(|v| v.parse::<f32>().ok())
                        .map(|v| v / 100.0)
                        .collect();
                    numbers.try_into().unwrap_or_else(|_| usage())
                }
            };
        } else if word == "scaled" {
            gradient.scaled = true;
        } else if word == "fixed" {
            gradient.rotate_with_shape = false;
        } else {
            let mut parts = word.split(':');
            let mut colour = color(parts.next().unwrap_or("")).unwrap_or_else(|| usage());
            let position = parts
                .next()
                .and_then(|v| v.parse::<f32>().ok())
                .map(|v| v / 100.0);
            if let Some(opaque) = parts.next().and_then(|v| v.parse::<f32>().ok()) {
                colour[3] = (opaque.clamp(0.0, 100.0) * 2.55).round() as u8;
            }
            stops.push((position, colour));
        }
    }
    if stops.len() < 2 || stops.len() > 10 {
        usage();
    }
    let last = (stops.len() - 1) as f32;
    gradient.stops = stops
        .iter()
        .enumerate()
        .map(|(i, (position, colour))| (position.unwrap_or(i as f32 / last), *colour))
        .collect();
    gradient
}

/// A picture fill from a file and the options of the `picfill` edit.
fn picture_words(file: &str, words: &[String]) -> aster_slides::PictureFill {
    let bytes: Arc<[u8]> = std::fs::read(file).expect("the picture").into();
    let mut fill = aster_slides::PictureFill::new(bytes);
    for word in words {
        if word == "tile" {
            fill.mode = aster_slides::PictureMode::Tile(aster_slides::Tile::default());
        } else if let Some(alpha) = word.strip_prefix("alpha=") {
            fill.alpha = alpha
                .parse::<f32>()
                .unwrap_or_else(|_| usage())
                .clamp(0.0, 100.0)
                / 100.0;
        }
    }
    fill
}
