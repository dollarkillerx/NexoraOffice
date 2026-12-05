//! Pictures and charts on a sheet saved after they were moved, resized,
//! deleted, copied in or made: only what changed is written, every other
//! part and anchor stays byte for byte, and the file reads again.

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;

use aster_ooxml::xlsx_save::{Changes, drawing_changes, save};
use aster_ooxml::{FormatCodec, Package, Xlsx};
use aster_sheets::chart_make::{
    AxisRole, ChartKind, TitleSet, set_axis_title, set_data_labels, set_kind, set_legend, set_title,
};
use aster_sheets::{Anchor, CellRange, CellRef, Picture, Placement, Value, Workbook};
use common::{CONTENT_TYPES_HEAD, package, rels, root_rels};

const WORKBOOK: &str = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="数据" sheetId="1" r:id="rId1"/><sheet name="Other" sheetId="2" r:id="rId2"/></sheets></workbook>"#;

const SHEET1: &str = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData>
<row r="1"><c r="B1" t="inlineStr"><is><t>金额</t></is></c></row>
<row r="2"><c r="A2" t="inlineStr"><is><t>北</t></is></c><c r="B2"><v>10</v></c></row>
<row r="3"><c r="A3" t="inlineStr"><is><t>南</t></is></c><c r="B3"><v>30</v></c></row>
<row r="4"><c r="A4" t="inlineStr"><is><t>东</t></is></c><c r="B4"><v>20</v></c></row>
</sheetData><drawing r:id="rId1"/></worksheet>"#;

const SHEET2: &str = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>5</v></c><c r="B1" t="inlineStr"><is><t>名</t></is></c></row><row r="2"><c r="A2"><v>7</v></c></row></sheetData><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/></worksheet>"#;

const XDR: &str = r#"xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart""#;

fn drawing() -> String {
    format!(
        r#"<xdr:wsDr {XDR}>
<xdr:twoCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>20</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>2</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>22</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="9" name="Rect"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp><xdr:clientData/></xdr:twoCellAnchor>
<xdr:oneCellAnchor><xdr:from><xdr:col>3</xdr:col><xdr:colOff>9525</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="952500" cy="571500"/><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="图片 1"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="571500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic><xdr:clientData/></xdr:oneCellAnchor>
<xdr:twoCellAnchor editAs="oneCell"><xdr:from><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>10</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>16</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="3" name="图表 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="rId2"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>
<xdr:absoluteAnchor><xdr:pos x="1905000" y="3810000"/><xdr:ext cx="1905000" cy="952500"/><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="4" name="图片 2"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic><xdr:clientData/></xdr:absoluteAnchor>
</xdr:wsDr>"#
    )
}

const CHART1: &str = r##"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:plotArea><c:layout/>
<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:strRef><c:f>数据!$B$1</c:f></c:strRef></c:tx>
<c:cat><c:strRef><c:f>数据!$A$2:$A$4</c:f></c:strRef></c:cat>
<c:val><c:numRef><c:f>数据!$B$2:$B$4</c:f></c:numRef></c:val></c:ser>
<c:axId val="111"/><c:axId val="222"/></c:barChart>
<c:catAx><c:axId val="111"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:crossAx val="222"/></c:catAx>
<c:valAx><c:axId val="222"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:majorGridlines/><c:crossAx val="111"/></c:valAx>
</c:plotArea><c:legend><c:legendPos val="r"/></c:legend><c:plotVisOnly val="1"/></c:chart></c:chartSpace>"##;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDATx\x9cc\xf8\xcf\xc0\xf0\x1f\0\x05\0\x01\xff\x89\x99=\x1d\0\0\0\0IEND\xaeB`\x82";
const JPEG: &[u8] = b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\xff\xd9";

fn source() -> Vec<u8> {
    let content_types = format!(
        r#"{CONTENT_TYPES_HEAD}<Default Extension="png" ContentType="image/png"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/drawings/drawing1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/><Override PartName="/xl/charts/chart1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/></Types>"#
    );
    let workbook_rels = rels(&[
        ("rId1", "worksheet", "worksheets/sheet1.xml"),
        ("rId2", "worksheet", "worksheets/sheet2.xml"),
    ]);
    let sheet_rels = rels(&[("rId1", "drawing", "../drawings/drawing1.xml")]);
    let drawing_rels = rels(&[
        ("rId1", "image", "../media/image1.png"),
        ("rId2", "chart", "../charts/chart1.xml"),
    ]);
    let drawing = drawing();
    package(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels("xl/workbook.xml").as_bytes()),
        ("xl/workbook.xml", WORKBOOK.as_bytes()),
        ("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", SHEET1.as_bytes()),
        ("xl/worksheets/sheet2.xml", SHEET2.as_bytes()),
        ("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels.as_bytes()),
        ("xl/drawings/drawing1.xml", drawing.as_bytes()),
        (
            "xl/drawings/_rels/drawing1.xml.rels",
            drawing_rels.as_bytes(),
        ),
        ("xl/charts/chart1.xml", CHART1.as_bytes()),
        ("xl/media/image1.png", PNG),
    ])
}

fn part(bytes: &[u8], name: &str) -> String {
    String::from_utf8(Package::open(bytes.to_vec()).unwrap().read(name).unwrap()).unwrap()
}

fn has(bytes: &[u8], name: &str) -> bool {
    Package::open(bytes.to_vec()).unwrap().has(name)
}

fn differences(before: &[u8], after: &[u8]) -> BTreeSet<String> {
    let mut a = Package::open(before.to_vec()).unwrap();
    let mut b = Package::open(after.to_vec()).unwrap();
    let names: BTreeSet<String> = a.part_names().into_iter().chain(b.part_names()).collect();
    names
        .into_iter()
        .filter(|name| match (a.has(name), b.has(name)) {
            (true, true) => a.read(name).unwrap() != b.read(name).unwrap(),
            _ => true,
        })
        .collect()
}

/// Read, change the workbook the way the window does, save.
fn edited(source: &[u8], change: impl FnOnce(&mut Workbook)) -> (Vec<u8>, Workbook) {
    let mut book = Xlsx.read(source.to_vec()).unwrap();
    let baseline: Vec<Vec<Picture>> = book.sheets.iter().map(|s| s.pictures.clone()).collect();
    change(&mut book);
    let mut changes = Changes::default();
    for (i, sheet) in book.sheets.iter().enumerate() {
        if let Some(saved) = drawing_changes(&baseline[i], &sheet.pictures) {
            changes.drawings.insert(i, saved);
        }
    }
    let saved = save(source.to_vec(), &book, &changes).unwrap();
    (saved, book)
}

fn two_cell(c0: u32, r0: u32, c1: u32, r1: u32) -> Placement {
    let a = |col, row| Anchor {
        cell: CellRef::new(row, col),
        dx: 0.0,
        dy: 0.0,
    };
    Placement::TwoCell {
        from: a(c0, r0),
        to: a(c1, r1),
    }
}

#[test]
fn the_pictures_are_numbered_without_the_shapes() {
    let book = Xlsx.read(source()).unwrap();
    let p = &book.sheets[0].pictures;
    assert_eq!(p.len(), 3);
    assert_eq!(
        p.iter().map(|p| p.origin).collect::<Vec<_>>(),
        [Some(0), Some(1), Some(2)]
    );
    assert_eq!(p[0].name, "图片 1");
    assert_eq!(p[1].name, "图表 1");
    assert_eq!(p[2].name, "图片 2");
    let ids: BTreeSet<u64> = p.iter().map(|p| p.id).collect();
    assert_eq!(ids.len(), 3);
}

#[test]
fn nothing_changed_writes_the_same_file() {
    let source = source();
    let (saved, _) = edited(&source, |_| {});
    assert!(differences(&source, &saved).is_empty());
}

#[test]
fn a_moved_picture_changes_its_anchor_and_nothing_else() {
    let source = source();
    let (saved, book) = edited(&source, |book| {
        let sheet = &mut book.sheets[0];
        let moved = aster_sheets::object::placement_rect(sheet, &sheet.pictures[0].placement);
        sheet.pictures[0].placement = aster_sheets::object::placed(
            sheet,
            &sheet.pictures[0].placement,
            aster_sheets::object::Rect::new(moved.x + 100.0, moved.y + 40.0, moved.w, moved.h),
        );
    });
    assert_eq!(
        differences(&source, &saved),
        BTreeSet::from(["xl/drawings/drawing1.xml".to_owned()])
    );
    let before = part(&source, "xl/drawings/drawing1.xml");
    let after = part(&saved, "xl/drawings/drawing1.xml");
    // The shape, the chart and the other picture keep their bytes.
    for keep in [
        "<xdr:sp macro=\"\" textlink=\"\">",
        "<c:chart r:id=\"rId2\"/>",
        "<xdr:absoluteAnchor>",
    ] {
        assert!(after.contains(keep), "{keep}");
    }
    let anchor_of = |text: &str, tag: &str| {
        let start = text.find(&format!("<xdr:{tag}")).unwrap();
        let end = text.find(&format!("</xdr:{tag}>")).unwrap();
        text[start..end].to_owned()
    };
    assert_eq!(
        anchor_of(&before, "absoluteAnchor"),
        anchor_of(&after, "absoluteAnchor")
    );
    // The picture's own object is as it was; only its place is new.
    assert!(after.contains("<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"2\" name=\"图片 1\"/>"));
    let again = Xlsx.read(saved).unwrap();
    assert_eq!(
        again.sheets[0].pictures[0].placement,
        book.sheets[0].pictures[0].placement
    );
    assert_eq!(again.sheets[0].pictures.len(), 3);
}

#[test]
fn each_anchor_kind_keeps_its_kind_when_it_moves() {
    let source = source();
    let (saved, book) = edited(&source, |book| {
        let sheet = &mut book.sheets[0];
        for i in 0..3 {
            let r = aster_sheets::object::placement_rect(sheet, &sheet.pictures[i].placement);
            let new =
                aster_sheets::object::Rect::new(r.x + 33.0, r.y + 21.0, r.w + 10.0, r.h + 6.0);
            sheet.pictures[i].placement =
                aster_sheets::object::placed(sheet, &sheet.pictures[i].placement, new);
        }
    });
    let after = part(&saved, "xl/drawings/drawing1.xml");
    assert!(after.contains("<xdr:oneCellAnchor>"));
    assert!(after.contains("<xdr:twoCellAnchor editAs=\"oneCell\">"));
    assert!(after.contains("<xdr:absoluteAnchor>"));
    let again = Xlsx.read(saved).unwrap();
    for i in 0..3 {
        let (a, b) = (
            &again.sheets[0].pictures[i].placement,
            &book.sheets[0].pictures[i].placement,
        );
        assert_eq!(std::mem::discriminant(a), std::mem::discriminant(b));
        let ra = aster_sheets::object::placement_rect(&again.sheets[0], a);
        let rb = aster_sheets::object::placement_rect(&book.sheets[0], b);
        assert!(
            (ra.x - rb.x).abs() < 0.01 && (ra.w - rb.w).abs() < 0.01,
            "{i}"
        );
    }
}

#[test]
fn a_deleted_picture_takes_its_anchor_but_not_the_media_another_uses() {
    let source = source();
    let (saved, _) = edited(&source, |book| {
        book.sheets[0].pictures.remove(0);
    });
    let after = part(&saved, "xl/drawings/drawing1.xml");
    assert!(!after.contains("图片 1"));
    assert!(after.contains("图片 2"));
    // The second picture still points at image1.png.
    assert!(has(&saved, "xl/media/image1.png"));
    assert!(part(&saved, "xl/drawings/_rels/drawing1.xml.rels").contains("image1.png"));
    let again = Xlsx.read(saved.clone()).unwrap();
    assert_eq!(again.sheets[0].pictures.len(), 2);
    assert_eq!(again.sheets[0].pictures[1].name, "图片 2");
    // Taking both away takes the media and its relationship.
    let (saved, _) = edited(&source, |book| {
        book.sheets[0].pictures.retain(|p| p.chart.is_some());
    });
    assert!(!has(&saved, "xl/media/image1.png"));
    assert!(!part(&saved, "xl/drawings/_rels/drawing1.xml.rels").contains("image1.png"));
    let again = Xlsx.read(saved).unwrap();
    assert_eq!(again.sheets[0].pictures.len(), 1);
    assert!(again.sheets[0].pictures[0].chart.is_some());
}

#[test]
fn a_deleted_chart_takes_its_part_and_content_type() {
    let source = source();
    let (saved, _) = edited(&source, |book| {
        book.sheets[0].pictures.retain(|p| p.chart.is_none());
    });
    assert!(!has(&saved, "xl/charts/chart1.xml"));
    assert!(!part(&saved, "[Content_Types].xml").contains("charts/chart1.xml"));
    assert!(!part(&saved, "xl/drawings/_rels/drawing1.xml.rels").contains("chart1"));
    assert_eq!(Xlsx.read(saved).unwrap().sheets[0].pictures.len(), 2);
}

#[test]
fn a_picture_put_on_a_sheet_without_a_drawing_makes_the_drawing() {
    let source = source();
    let (saved, _) = edited(&source, |book| {
        book.sheets[1].pictures.push(Picture::new(
            Placement::OneCell {
                from: Anchor {
                    cell: CellRef::new(2, 1),
                    dx: 0.0,
                    dy: 0.0,
                },
                width: 120.0,
                height: 80.0,
            },
            Some(Arc::from(JPEG)),
            "Picture 1".into(),
            None,
        ));
    });
    let sheet = part(&saved, "xl/worksheets/sheet2.xml");
    // After the page margins, which the schema puts before it.
    let margins = sheet.find("<pageMargins").unwrap();
    let drawing = sheet.find("<drawing ").unwrap();
    assert!(margins < drawing, "{sheet}");
    assert!(sheet.contains("r:id=\"rId1\"/>"));
    let rels = part(&saved, "xl/worksheets/_rels/sheet2.xml.rels");
    assert!(
        rels.contains("Target=\"../drawings/drawing2.xml\""),
        "{rels}"
    );
    assert!(rels.contains("relationships/drawing\""));
    let drawing_xml = part(&saved, "xl/drawings/drawing2.xml");
    assert!(drawing_xml.contains("<xdr:oneCellAnchor"));
    assert!(drawing_xml.contains("r:embed=\"rId1\""));
    assert!(drawing_xml.contains("<xdr:ext cx=\"1143000\" cy=\"762000\"/>"));
    let drels = part(&saved, "xl/drawings/_rels/drawing2.xml.rels");
    assert!(drels.contains("Target=\"../media/image1.jpeg\""), "{drels}");
    let types = part(&saved, "[Content_Types].xml");
    assert!(types.contains("Extension=\"jpeg\""));
    assert!(types.contains("PartName=\"/xl/drawings/drawing2.xml\""));
    // Every other part is as it was.
    let changed = differences(&source, &saved);
    for name in &changed {
        assert!(
            [
                "xl/worksheets/sheet2.xml",
                "[Content_Types].xml",
                "xl/worksheets/_rels/sheet2.xml.rels",
                "xl/drawings/drawing2.xml",
                "xl/drawings/_rels/drawing2.xml.rels",
                "xl/media/image1.jpeg",
            ]
            .contains(&name.as_str()),
            "{name}"
        );
    }
    let again = Xlsx.read(saved).unwrap();
    let pic = &again.sheets[1].pictures[0];
    assert_eq!(pic.image.as_deref(), Some(JPEG));
    assert_eq!(pic.name, "Picture 1");
    assert!(
        matches!(pic.placement, Placement::OneCell { width, .. } if (width - 120.0).abs() < 0.01)
    );
}

#[test]
fn a_picture_put_on_a_sheet_with_a_drawing_is_added_to_it() {
    let source = source();
    let (saved, _) = edited(&source, |book| {
        let copy = book.sheets[0].pictures[0].duplicate();
        book.sheets[0].pictures.push(copy);
    });
    let changed = differences(&source, &saved);
    assert!(changed.contains("xl/drawings/drawing1.xml"));
    assert!(!changed.contains("xl/worksheets/sheet1.xml"));
    // The new picture has its own media (a copy), and ids that are free.
    assert!(has(&saved, "xl/media/image2.png"));
    let xml = part(&saved, "xl/drawings/drawing1.xml");
    assert!(xml.contains("cNvPr id=\"10\""), "{xml}");
    let again = Xlsx.read(saved).unwrap();
    assert_eq!(again.sheets[0].pictures.len(), 4);
    assert_eq!(again.sheets[0].pictures[3].image.as_deref(), Some(PNG));
}

fn book_with_data() -> Workbook {
    Xlsx.read(source()).unwrap()
}

/// What the schema asks of the order of children, by the parent.
fn order_of(parent: &str) -> Option<&'static [&'static str]> {
    Some(match parent {
        "chartSpace" => &[
            "date1904",
            "lang",
            "roundedCorners",
            "AlternateContent",
            "style",
            "clrMapOvr",
            "pivotSource",
            "protection",
            "chart",
            "spPr",
            "txPr",
            "externalData",
            "printSettings",
            "userShapes",
            "extLst",
        ],
        "chart" => &[
            "title",
            "autoTitleDeleted",
            "pivotFmts",
            "view3D",
            "floor",
            "sideWall",
            "backWall",
            "plotArea",
            "legend",
            "plotVisOnly",
            "dispBlanksAs",
            "showDLblsOverMax",
            "extLst",
        ],
        "barChart" => &[
            "barDir",
            "grouping",
            "varyColors",
            "ser",
            "dLbls",
            "gapWidth",
            "overlap",
            "serLines",
            "axId",
            "extLst",
        ],
        "lineChart" => &[
            "grouping",
            "varyColors",
            "ser",
            "dLbls",
            "dropLines",
            "hiLowLines",
            "upDownBars",
            "marker",
            "smooth",
            "axId",
            "extLst",
        ],
        "areaChart" => &[
            "grouping",
            "varyColors",
            "ser",
            "dLbls",
            "dropLines",
            "axId",
            "extLst",
        ],
        "pieChart" => &["varyColors", "ser", "dLbls", "firstSliceAng", "extLst"],
        "doughnutChart" => &[
            "varyColors",
            "ser",
            "dLbls",
            "firstSliceAng",
            "holeSize",
            "extLst",
        ],
        "scatterChart" => &[
            "scatterStyle",
            "varyColors",
            "ser",
            "dLbls",
            "axId",
            "extLst",
        ],
        "barSer" => &[
            "idx",
            "order",
            "tx",
            "spPr",
            "invertIfNegative",
            "pictureOptions",
            "dPt",
            "dLbls",
            "trendline",
            "errBars",
            "cat",
            "val",
            "shape",
            "extLst",
        ],
        "lineSer" | "scatterSer" => &[
            "idx",
            "order",
            "tx",
            "spPr",
            "marker",
            "dPt",
            "dLbls",
            "trendline",
            "errBars",
            "cat",
            "xVal",
            "val",
            "yVal",
            "smooth",
            "extLst",
        ],
        "areaSer" => &[
            "idx",
            "order",
            "tx",
            "spPr",
            "pictureOptions",
            "dPt",
            "dLbls",
            "trendline",
            "errBars",
            "cat",
            "val",
            "extLst",
        ],
        "pieSer" => &[
            "idx",
            "order",
            "tx",
            "spPr",
            "explosion",
            "dPt",
            "dLbls",
            "cat",
            "val",
            "extLst",
        ],
        "catAx" => &[
            "axId",
            "scaling",
            "delete",
            "axPos",
            "majorGridlines",
            "minorGridlines",
            "title",
            "numFmt",
            "majorTickMark",
            "minorTickMark",
            "tickLblPos",
            "spPr",
            "txPr",
            "crossAx",
            "crosses",
            "crossesAt",
            "auto",
            "lblAlgn",
            "lblOffset",
            "tickLblSkip",
            "tickMarkSkip",
            "noMultiLvlLbl",
            "extLst",
        ],
        "valAx" => &[
            "axId",
            "scaling",
            "delete",
            "axPos",
            "majorGridlines",
            "minorGridlines",
            "title",
            "numFmt",
            "majorTickMark",
            "minorTickMark",
            "tickLblPos",
            "spPr",
            "txPr",
            "crossAx",
            "crosses",
            "crossesAt",
            "crossBetween",
            "majorUnit",
            "minorUnit",
            "dispUnits",
            "extLst",
        ],
        "scaling" => &["logBase", "orientation", "max", "min"],
        "title" => &["tx", "layout", "overlay", "spPr", "txPr"],
        "legend" => &[
            "legendPos",
            "legendEntry",
            "layout",
            "overlay",
            "spPr",
            "txPr",
        ],
        "dLbls" => &[
            "dLbl",
            "delete",
            "numFmt",
            "spPr",
            "txPr",
            "dLblPos",
            "showLegendKey",
            "showVal",
            "showCatName",
            "showSerName",
            "showPercent",
            "showBubbleSize",
            "separator",
            "showLeaderLines",
            "leaderLines",
            "extLst",
        ],
        "dPt" => &[
            "idx",
            "invertIfNegative",
            "marker",
            "bubble3D",
            "explosion",
            "spPr",
            "pictureOptions",
            "extLst",
        ],
        "strRef" => &["f", "strCache", "extLst"],
        "numRef" => &["f", "numCache", "extLst"],
        "numCache" => &["formatCode", "ptCount", "pt", "extLst"],
        "strCache" => &["ptCount", "pt", "extLst"],
        _ => return None,
    })
}

/// The children of every element, checked against [`order_of`].
fn check_order(xml: &str) {
    use quick_xml::Reader;
    use quick_xml::events::Event;
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<(String, Vec<String>)> = Vec::new();
    let verify = |parent: &str, seen: &[String]| {
        if let Some(order) = order_of(parent) {
            let mut last = 0usize;
            for child in seen {
                let at = order
                    .iter()
                    .position(|n| n == child)
                    .unwrap_or_else(|| panic!("{child} is not a child of {parent}"));
                assert!(at >= last, "{child} comes too late in {parent}: {seen:?}");
                last = at;
            }
        }
    };
    let tag = |stack: &[(String, Vec<String>)], name: &str| -> String {
        if name != "ser" {
            return name.to_owned();
        }
        match stack.last().map(|(n, _)| n.as_str()) {
            Some("barChart") => "barSer",
            Some("lineChart") => "lineSer",
            Some("areaChart") => "areaSer",
            Some("scatterChart") => "scatterSer",
            _ => "pieSer",
        }
        .to_owned()
    };
    loop {
        match reader.read_event().unwrap() {
            Event::Start(e) => {
                let name = {
                    let n = e.local_name();
                    let n: &str = n.as_ref();
                    n.to_owned()
                };
                let own = tag(&stack, &name);
                if let Some((_, seen)) = stack.last_mut() {
                    seen.push(name);
                }
                stack.push((own, Vec::new()));
            }
            Event::Empty(e) => {
                let name = {
                    let n = e.local_name();
                    let n: &str = n.as_ref();
                    n.to_owned()
                };
                if let Some((_, seen)) = stack.last_mut() {
                    seen.push(name);
                }
            }
            Event::End(_) => {
                let (name, seen) = stack.pop().unwrap();
                verify(&name, &seen);
            }
            Event::Eof => break,
            _ => {}
        }
    }
}

#[test]
fn every_kind_of_new_chart_is_written_in_schema_order_and_read_back() {
    let source = source();
    let book = book_with_data();
    for kind in ChartKind::ALL {
        let chart = book
            .make_chart(0, CellRange::parse("A1:B4").unwrap(), kind, None)
            .unwrap();
        let (saved, _) = edited(&source, |book| {
            book.sheets[1].pictures.push(Picture::new(
                two_cell(3, 3, 9, 18),
                None,
                "Chart 1".into(),
                Some(Arc::new(chart.clone())),
            ));
        });
        let name = "xl/charts/chart2.xml";
        assert!(has(&saved, name), "{kind:?}");
        let xml = part(&saved, name);
        check_order(&xml);
        let types = part(&saved, "[Content_Types].xml");
        assert!(types.contains("PartName=\"/xl/charts/chart2.xml\""));
        let again = Xlsx.read(saved).unwrap();
        let back = again.sheets[1].pictures[0].chart.clone().unwrap();
        assert!(back.not_shown.is_empty(), "{kind:?}: {:?}", back.not_shown);
        assert_eq!(
            aster_sheets::chart_make::ChartKind::of(&back),
            Some(kind),
            "{kind:?}"
        );
        assert_eq!(back.plots[0].series.len(), chart.plots[0].series.len());
        assert_eq!(back.title, chart.title);
        assert_eq!(back.legend, chart.legend);
        assert_eq!(back.axes.len(), chart.axes.len());
        // The cells it plots give the values it draws.
        let drawn = again.resolve_chart(&back);
        let first = &drawn.plots[0].series[0];
        assert_eq!(
            first.ys.iter().copied().filter(|y| !y.is_nan()).count(),
            3,
            "{kind:?}"
        );
    }
}

#[test]
fn an_edited_chart_is_written_in_place_and_reads_back_as_edited() {
    let source = source();
    let (saved, book) = edited(&source, |book| {
        let chart = book.sheets[0].pictures[1].chart.clone().unwrap();
        let chart = set_title(&chart, &TitleSet::Text("年度 <&> 销售".into())).unwrap();
        let chart = set_kind(&chart, ChartKind::Line).unwrap();
        let chart = set_legend(&chart, Some(aster_sheets::chart::LegendPos::Top)).unwrap();
        let chart = set_data_labels(&chart, true).unwrap();
        let chart = set_axis_title(&chart, AxisRole::Vertical, Some("元")).unwrap();
        let chart = set_axis_title(&chart, AxisRole::Horizontal, Some("地区")).unwrap();
        book.sheets[0].pictures[1].chart = Some(Arc::new(chart));
    });
    let changed = differences(&source, &saved);
    assert_eq!(
        changed,
        BTreeSet::from(["xl/charts/chart1.xml".to_owned()]),
        "the chart part is written again in place, nothing else"
    );
    let xml = part(&saved, "xl/charts/chart1.xml");
    check_order(&xml);
    assert!(xml.contains("年度 &lt;&amp;&gt; 销售"));
    let again = Xlsx.read(saved).unwrap();
    let back = again.sheets[0].pictures[1].chart.clone().unwrap();
    let want = book.sheets[0].pictures[1].chart.clone().unwrap();
    assert_eq!(back.title, want.title);
    assert_eq!(back.legend, want.legend);
    assert_eq!(back.plots[0].kind, want.plots[0].kind);
    assert_eq!(
        back.plots[0].series[0].labels,
        want.plots[0].series[0].labels
    );
    assert_eq!(back.axes.len(), want.axes.len());
    assert_eq!(
        back.axes
            .iter()
            .map(|a| a.title.clone())
            .collect::<Vec<_>>(),
        want.axes
            .iter()
            .map(|a| a.title.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        back.plots[0].series[0]
            .values
            .as_ref()
            .and_then(|s| s.formula.clone()),
        want.plots[0].series[0]
            .values
            .as_ref()
            .and_then(|s| s.formula.clone())
    );
}

#[test]
fn a_chart_part_two_anchors_share_is_not_overwritten() {
    // Two frames show chart1; editing one gives it a part of its own.
    let source = {
        let mut drawing = drawing();
        let second = drawing
            .split("<xdr:twoCellAnchor editAs=\"oneCell\">")
            .nth(1)
            .unwrap()
            .split("</xdr:twoCellAnchor>")
            .next()
            .unwrap()
            .to_owned();
        let anchor = format!("<xdr:twoCellAnchor editAs=\"oneCell\">{second}</xdr:twoCellAnchor>")
            .replace("图表 1", "图表 2");
        drawing = drawing.replace("</xdr:wsDr>", &format!("{anchor}</xdr:wsDr>"));
        let base = source();
        let mut package_ = Package::open(base).unwrap();
        let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
        for name in package_.part_names() {
            let bytes = if name == "xl/drawings/drawing1.xml" {
                drawing.clone().into_bytes()
            } else {
                package_.read(&name).unwrap()
            };
            parts.push((name, bytes));
        }
        let refs: Vec<(&str, &[u8])> = parts
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        package(&refs)
    };
    let book = Xlsx.read(source.clone()).unwrap();
    assert_eq!(book.sheets[0].pictures.len(), 4);
    let (saved, _) = edited(&source, |book| {
        let chart = book.sheets[0].pictures[3].chart.clone().unwrap();
        let chart = set_title(&chart, &TitleSet::Text("二".into())).unwrap();
        book.sheets[0].pictures[3].chart = Some(Arc::new(chart));
    });
    assert_eq!(part(&saved, "xl/charts/chart1.xml"), CHART1);
    assert!(has(&saved, "xl/charts/chart2.xml"));
    let again = Xlsx.read(saved).unwrap();
    assert_eq!(
        again.sheets[0].pictures[1].chart.as_ref().unwrap().title,
        None
    );
    assert_eq!(
        again.sheets[0].pictures[3]
            .chart
            .as_ref()
            .unwrap()
            .title
            .as_deref(),
        Some("二")
    );
}

#[test]
fn inserting_rows_moves_anchors_and_chart_ranges_and_the_sheet_is_not_blocked() {
    let source = source();
    let book = Xlsx.read(source.clone()).unwrap();
    assert_eq!(
        book.sheets[0].structure_blocker, None,
        "classic charts over plain ranges follow the lines"
    );
    let mut book = book;
    let lines = aster_sheets::structure::Lines {
        columns: false,
        at: 0,
        count: 2,
        insert: true,
    };
    let others = book.restructure(0, &lines);
    assert!(others.is_empty());
    let mut changes = Changes::default();
    changes.structure.push((0, lines));
    changes.formulas_changed = false;
    for row in book.sheets[0].rows() {
        for cell in &row.cells {
            changes.cells.insert((0, CellRef::new(row.index, cell.col)));
        }
    }
    let saved = save(source.clone(), &book, &changes).unwrap();
    let chart = part(&saved, "xl/charts/chart1.xml");
    assert!(chart.contains("<c:f>数据!$B$4:$B$6</c:f>"), "{chart}");
    assert!(chart.contains("<c:f>数据!$A$4:$A$6</c:f>"), "{chart}");
    assert!(chart.contains("<c:f>数据!$B$3</c:f>"), "{chart}");
    let drawing = part(&saved, "xl/drawings/drawing1.xml");
    assert!(drawing.contains("<xdr:row>3</xdr:row>"), "{drawing}");
    let again = Xlsx.read(saved).unwrap();
    let c = again.sheets[0].pictures[1].chart.clone().unwrap();
    assert_eq!(
        again.resolve_chart(&c).plots[0].series[0].ys,
        [10.0, 30.0, 20.0]
    );
    // The model moved them the same way.
    let model = book.sheets[0].pictures[1].chart.clone().unwrap();
    assert_eq!(
        model.plots[0].series[0].values.as_ref().unwrap().formula,
        c.plots[0].series[0].values.as_ref().unwrap().formula
    );
}

#[test]
fn a_chart_over_a_defined_name_still_holds_its_sheet() {
    let source = {
        let mut package_ = Package::open(source()).unwrap();
        let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
        for name in package_.part_names() {
            let bytes = if name == "xl/charts/chart1.xml" {
                CHART1.replace("数据!$B$2:$B$4", "销售额").into_bytes()
            } else {
                package_.read(&name).unwrap()
            };
            parts.push((name, bytes));
        }
        let refs: Vec<(&str, &[u8])> = parts
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        package(&refs)
    };
    let book = Xlsx.read(source).unwrap();
    assert_eq!(book.sheets[0].structure_blocker.as_deref(), Some("chart"));
}

#[test]
fn a_drawing_that_does_not_match_what_was_read_is_refused_not_damaged() {
    let source = source();
    let mut book = Xlsx.read(source.clone()).unwrap();
    let mut changes = Changes::default();
    // Claim the file had five pictures.
    book.sheets[0].pictures.remove(0);
    let mut saved = drawing_changes(&book.sheets[0].pictures.clone(), &[]).unwrap();
    saved.baseline = 5;
    changes.drawings.insert(0, saved);
    assert!(save(source, &book, &changes).is_err());
}

#[test]
fn hostile_drawings_do_not_panic() {
    // Anchors with no content, nested wrappers, broken XML.
    for body in [
        "<xdr:twoCellAnchor/>",
        "<xdr:oneCellAnchor><xdr:pic/></xdr:oneCellAnchor>",
        "<xdr:twoCellAnchor><xdr:from><xdr:col>x</xdr:col></xdr:from></xdr:twoCellAnchor>",
        "<xdr:twoCellAnchor><xdr:pic><xdr:blipFill><a:blip r:embed=\"nope\"/></xdr:blipFill></xdr:pic>",
        "<mc:AlternateContent xmlns:mc=\"x\"><mc:Choice Requires=\"y\"><xdr:oneCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:row>1</xdr:row></xdr:from><xdr:ext cx=\"5\" cy=\"5\"/><xdr:pic/></xdr:oneCellAnchor></mc:Choice></mc:AlternateContent>",
    ] {
        let drawing = format!("<xdr:wsDr {XDR}>{body}</xdr:wsDr>");
        let mut package_ = Package::open(source()).unwrap();
        let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
        for name in package_.part_names() {
            let bytes = if name == "xl/drawings/drawing1.xml" {
                drawing.clone().into_bytes()
            } else {
                package_.read(&name).unwrap()
            };
            parts.push((name, bytes));
        }
        let refs: Vec<(&str, &[u8])> = parts
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let source = package(&refs);
        let mut book = Xlsx.read(source.clone()).unwrap();
        let baseline = book.sheets[0].pictures.clone();
        book.sheets[0].pictures.push(Picture::new(
            Placement::OneCell {
                from: Anchor::default(),
                width: 10.0,
                height: 10.0,
            },
            Some(Arc::from(PNG)),
            "p".into(),
            None,
        ));
        let mut changes = Changes::default();
        changes.drawings.insert(
            0,
            drawing_changes(&baseline, &book.sheets[0].pictures).unwrap(),
        );
        // Either it saves or says why; it does not panic.
        let _ = save(source, &book, &changes);
    }
    let _ = Value::Empty;
}
