//! Reading the behaviours of an animation effect (`p:set`, `p:anim`,
//! `p:animEffect`, `p:animScale`, `p:animRot`, `p:animMotion`, `p:animClr`).

use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::behave::{
    Attr, BehaviourKind, Calc, Colour, Filter, PathCmd, Repeat, SetValue, Side, Vars,
};
use aster_slides::{Effect, EffectClass, Presentation};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn with_part(bytes: &[u8], name: &str, new: &str) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut out);
    let options = zip::write::SimpleFileOptions::default();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        writer.start_file(entry.name(), options).unwrap();
        if entry.name() == name {
            writer.write_all(new.as_bytes()).unwrap();
        } else {
            writer.write_all(&data).unwrap();
        }
    }
    writer.finish().unwrap();
    out.into_inner()
}

/// A deck whose slide has one shape (id 2) and one effect on it with the
/// given class, `cTn` attributes and child behaviours.
fn deck(class: &str, attrs: &str, children: &str) -> Vec<u8> {
    let base = blank::presentation(&NAMES);
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"A\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"500000\" y=\"500000\"/><a:ext cx=\"3000000\" cy=\"800000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr><p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst><p:par><p:cTn id=\"3\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"4\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"5\" presetID=\"1\" presetClass=\"{class}\" presetSubtype=\"0\" fill=\"hold\" nodeType=\"clickEffect\" {attrs}><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>{children}</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing></p:sld>"
    );
    with_part(&base, "ppt/slides/slide1.xml", &xml)
}

fn effect_of(bytes: &[u8]) -> Effect {
    let presentation: Presentation = Pptx.read(bytes.to_vec()).unwrap();
    let steps = &presentation.slides[0].animation;
    assert_eq!(steps.len(), 1);
    steps[0].effects[0].clone()
}

const TGT: &str = "<p:tgtEl><p:spTgt spid=\"2\"/></p:tgtEl>";

fn cbhvr(delay: u32, dur: u32, extra: &str, attr: &str) -> String {
    let attr = if attr.is_empty() {
        String::new()
    } else {
        format!("<p:attrNameLst><p:attrName>{attr}</p:attrName></p:attrNameLst>")
    };
    format!(
        "<p:cBhvr><p:cTn id=\"9\" dur=\"{dur}\" {extra}><p:stCondLst><p:cond delay=\"{delay}\"/></p:stCondLst></p:cTn>{TGT}{attr}</p:cBhvr>"
    )
}

#[test]
fn a_set_of_visibility_and_of_opacity() {
    let xml = deck(
        "entr",
        "",
        &format!(
            "<p:set>{}<p:to><p:strVal val=\"visible\"/></p:to></p:set><p:set>{}<p:to><p:fltVal val=\"0.5\"/></p:to></p:set><p:set>{}<p:to><p:strVal val=\"solid\"/></p:to></p:set>",
            cbhvr(0, 1, "fill=\"hold\"", "style.visibility"),
            cbhvr(100, 1, "", "style.opacity"),
            cbhvr(0, 1, "", "fill.type"),
        ),
    );
    let e = effect_of(&xml);
    assert_eq!(e.class, EffectClass::Entrance);
    assert_eq!(e.behaviours.len(), 3);
    assert_eq!(
        e.behaviours[0].kind,
        BehaviourKind::Set {
            attr: Attr::Visibility,
            value: SetValue::Visible(true)
        }
    );
    assert!(e.behaviours[0].timing.hold);
    assert_eq!(e.behaviours[1].timing.delay_ms, 100);
    let BehaviourKind::Set {
        attr: Attr::Opacity,
        value: SetValue::Number(n),
    } = &e.behaviours[1].kind
    else {
        panic!("{:?}", e.behaviours[1])
    };
    assert_eq!(n.eval(&Vars::default()), Some(0.5));
    // An attribute the player does not know is read and does nothing.
    assert!(!e.behaviours[2].is_playable());
    assert!(e.is_playable());
}

#[test]
fn an_anim_with_keys_formulas_from_to_and_by() {
    let xml = deck(
        "entr",
        "",
        &format!(
            "<p:anim calcmode=\"lin\" valueType=\"num\">{}<p:tavLst><p:tav tm=\"0\" fmla=\"#ppt_w*sin(2.5*pi*$)\"><p:val><p:fltVal val=\"0\"/></p:val></p:tav><p:tav tm=\"100000\"><p:val><p:strVal val=\"#ppt_w\"/></p:val></p:tav></p:tavLst></p:anim>\
             <p:anim from=\"(0.5)\" to=\"(#ppt_x)\" calcmode=\"lin\" valueType=\"num\">{}</p:anim>\
             <p:anim by=\"(#ppt_h/3)\" calcmode=\"lin\" valueType=\"num\">{}</p:anim>\
             <p:anim from=\"1/\" to=\"2\" calcmode=\"discrete\" valueType=\"num\">{}</p:anim>",
            cbhvr(0, 2000, "decel=\"50000\"", "ppt_w"),
            cbhvr(
                0,
                500,
                "accel=\"100000\" autoRev=\"1\" repeatCount=\"3000\"",
                "ppt_x"
            ),
            {
                let mut b = cbhvr(0, 200, "", "ppt_x");
                b = b.replace("<p:cBhvr>", "<p:cBhvr additive=\"sum\">");
                b
            },
            cbhvr(0, 200, "", "ppt_y"),
        ),
    );
    let e = effect_of(&xml);
    assert_eq!(e.behaviours.len(), 4);
    let BehaviourKind::Anim {
        attr, calc, keys, ..
    } = &e.behaviours[0].kind
    else {
        panic!()
    };
    assert_eq!(*attr, Attr::W);
    assert_eq!(*calc, Calc::Linear);
    assert_eq!(keys.len(), 2);
    assert!(keys[0].formula.is_some() && keys[1].formula.is_none());
    assert_eq!(keys[1].at, 1.0);
    assert!((e.behaviours[0].timing.decel - 0.5).abs() < 1e-6);
    let BehaviourKind::Anim { from, to, .. } = &e.behaviours[1].kind else {
        panic!()
    };
    assert!(from.is_some() && to.is_some());
    let t = e.behaviours[1].timing;
    assert!(t.auto_rev);
    assert_eq!(t.repeat, Repeat::Times(3.0));
    assert!((t.accel - 1.0).abs() < 1e-6);
    let BehaviourKind::Anim { by, sum, .. } = &e.behaviours[2].kind else {
        panic!()
    };
    assert!(by.is_some() && *sum);
    // A formula that cannot be read is kept as nothing, not an error.
    let BehaviourKind::Anim { from, to, calc, .. } = &e.behaviours[3].kind else {
        panic!()
    };
    assert!(from.is_none() && to.is_some());
    assert_eq!(*calc, Calc::Discrete);
}

#[test]
fn anim_effect_filters_in_and_out() {
    let xml = deck(
        "exit",
        "",
        &format!(
            "<p:animEffect transition=\"out\" filter=\"wipe(left)\">{}</p:animEffect><p:animEffect transition=\"in\" filter=\"barn(inVertical)\">{}</p:animEffect><p:animEffect filter=\"mystery\">{}</p:animEffect>",
            cbhvr(0, 500, "", ""),
            cbhvr(0, 500, "", ""),
            cbhvr(0, 500, "", ""),
        ),
    );
    let e = effect_of(&xml);
    assert_eq!(
        e.behaviours[0].kind,
        BehaviourKind::Filter {
            filter: Filter::Wipe(Side::Left),
            enter: false
        }
    );
    assert!(matches!(
        e.behaviours[1].kind,
        BehaviourKind::Filter {
            filter: Filter::Barn(_, true),
            enter: true
        }
    ));
    assert!(matches!(
        e.behaviours[2].kind,
        BehaviourKind::Filter {
            filter: Filter::Other,
            ..
        }
    ));
}

#[test]
fn scale_rotation_motion_and_colour() {
    let xml = deck(
        "emph",
        "",
        &format!(
            "<p:animScale>{}<p:by x=\"150000\" y=\"120000\"/></p:animScale>\
             <p:animScale>{}<p:from x=\"10000\" y=\"20000\"/><p:to x=\"100000\" y=\"100000\"/></p:animScale>\
             <p:animRot by=\"5400000\">{}</p:animRot>\
             <p:animMotion origin=\"layout\" path=\"M 0 0 L 0.25 0.5 C 0 0 0.1 0.1 0.2 0.2 E\" pathEditMode=\"relative\">{}</p:animMotion>\
             <p:animClr clrSpc=\"rgb\" dir=\"cw\">{}<p:to><a:srgbClr val=\"FF8000\"/></p:to></p:animClr>\
             <p:animClr clrSpc=\"rgb\">{}<p:to><a:schemeClr val=\"accent2\"/></p:to></p:animClr>\
             <p:cmd type=\"call\" cmd=\"playFrom(0.0)\">{}</p:cmd>",
            cbhvr(0, 1000, "", ""),
            cbhvr(0, 1000, "", ""),
            cbhvr(0, 1000, "", ""),
            cbhvr(0, 1000, "", "ppt_x"),
            cbhvr(0, 1000, "", "fillcolor"),
            cbhvr(0, 1000, "", "style.color"),
            cbhvr(0, 1, "", ""),
        ),
    );
    let e = effect_of(&xml);
    assert_eq!(e.class, EffectClass::Emphasis);
    assert_eq!(e.behaviours.len(), 7);
    assert_eq!(
        e.behaviours[0].kind,
        BehaviourKind::Scale {
            from: None,
            to: None,
            by: Some((1.5, 1.2))
        }
    );
    assert_eq!(
        e.behaviours[1].kind,
        BehaviourKind::Scale {
            from: Some((0.1, 0.2)),
            to: Some((1.0, 1.0)),
            by: None
        }
    );
    assert_eq!(
        e.behaviours[2].kind,
        BehaviourKind::Rotate {
            from: None,
            to: None,
            by: Some(90.0)
        }
    );
    let BehaviourKind::Motion { path } = &e.behaviours[3].kind else {
        panic!()
    };
    assert_eq!(path.len(), 3);
    assert_eq!(path[1], PathCmd::Line((0.25, 0.5)));
    let BehaviourKind::Colour { attr, to, .. } = &e.behaviours[4].kind else {
        panic!()
    };
    assert_eq!(*attr, Attr::FillColour);
    assert_eq!(*to, Some(Colour::Rgb([0xFF, 0x80, 0])));
    // A theme colour gets its RGB from the theme of the deck.
    let BehaviourKind::Colour { attr, to, .. } = &e.behaviours[5].kind else {
        panic!()
    };
    assert_eq!(*attr, Attr::TextColour);
    assert!(matches!(to, Some(Colour::Rgb(_))), "{to:?}");
    assert_eq!(e.behaviours[6].kind, BehaviourKind::Other);
}

#[test]
fn an_effect_lasts_until_its_last_behaviour_and_endless_ones_are_marked() {
    let xml = deck(
        "emph",
        "",
        &format!(
            "<p:animRot by=\"21600000\">{}</p:animRot><p:animScale>{}<p:by x=\"110000\" y=\"110000\"/></p:animScale>",
            cbhvr(0, 500, "repeatCount=\"indefinite\"", ""),
            cbhvr(700, 300, "", ""),
        ),
    );
    let e = effect_of(&xml);
    assert!(e.is_endless());
    // After the delay of the scale and its run; the endless one counts one
    // run.
    assert_eq!(e.duration_ms, 1000);
    let xml = deck(
        "emph",
        "",
        &format!(
            "<p:animRot by=\"60000\">{}</p:animRot>",
            cbhvr(0, 500, "repeatCount=\"3000\" fill=\"remove\"", ""),
        ),
    );
    let e = effect_of(&xml);
    assert!(!e.is_endless());
    assert_eq!(e.duration_ms, 1500);
    assert!(!e.behaviours[0].timing.hold);
}

#[test]
fn strange_and_oversized_trees_read_without_panic() {
    // Far too many behaviours, hostile numbers, odd names.
    let many = "<p:animRot by=\"1\"><p:cBhvr><p:cTn dur=\"99999999999\" repeatCount=\"999999999999\" accel=\"-5\"><p:stCondLst><p:cond delay=\"-4\"/></p:stCondLst></p:cTn><p:tgtEl><p:spTgt spid=\"2\"/></p:tgtEl></p:cBhvr></p:animRot>".repeat(500);
    let e = effect_of(&deck("entr", "", &many));
    assert!(e.behaviours.len() <= aster_slides::behave::MAX_BEHAVIOURS);
    assert!(e.duration_ms <= aster_slides::show::MAX_DURATION_MS);
    let long = "1+".repeat(400) + "1";
    let xml = deck(
        "entr",
        "",
        &format!(
            "<p:anim from=\"{long}\" to=\"#nothing\" calcmode=\"fmla\">{}</p:anim><p:animMotion path=\"M nan inf L 1e999 2\">{}</p:animMotion><p:set><p:cBhvr/></p:set><p:animScale/><p:animClr/>",
            cbhvr(0, 10, "", "ppt_x"),
            cbhvr(0, 10, "", "ppt_x"),
        ),
    );
    let e = effect_of(&xml);
    assert!(e.behaviours.iter().all(|b| !b.is_playable()
        || matches!(
            b.kind,
            BehaviourKind::Anim { .. } | BehaviourKind::Scale { .. }
        )));
}

#[test]
fn saving_a_deck_with_behaviours_keeps_every_part() {
    let xml = deck(
        "entr",
        "",
        &format!(
            "<p:set>{}<p:to><p:strVal val=\"visible\"/></p:to></p:set>",
            cbhvr(0, 1, "", "style.visibility")
        ),
    );
    let presentation: Presentation = Pptx.read(xml.clone()).unwrap();
    let saved = save(xml.clone(), &presentation).unwrap();
    let part = |bytes: &[u8]| {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).unwrap();
        let mut data = Vec::new();
        archive
            .by_name("ppt/slides/slide1.xml")
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        data
    };
    assert_eq!(part(&saved), part(&xml));
}
