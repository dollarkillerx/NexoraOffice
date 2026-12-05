//! Editing the rules of a sheet and saving them: conditional formats (the
//! rules the editor does not understand stay as the file had them, new
//! looks go to the end of the styles' `dxfs` once each), data validation of
//! every kind, and the conditions of an autofilter.

mod common;

use aster_ooxml::xlsx_save::{Changes, save};
use aster_ooxml::{FormatCodec, Package, Xlsx};
use aster_sheets::cond::{Compare, Kind, Period, Rule};
use aster_sheets::cond_edit::{Highlight, ICON_SETS, Preset, Ranking, SCALES, data_bar, icon_set};
use aster_sheets::filter::{ColumnRule, Condition, DateFilter, FilterOp};
use aster_sheets::validation::{Allow, ErrorStyle, ListSource, Operator, Validation};
use aster_sheets::{CellRange, Workbook};
use common::{CONTENT_TYPES_HEAD, package, rels, root_rels};

const WORKBOOK: &str = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="数据" sheetId="1" r:id="rId1"/></sheets></workbook>"#;

const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>
<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
<cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs>
<dxfs count="2"><dxf><font><b/><color rgb="FF9C0006"/></font><fill><patternFill><bgColor rgb="FFFFC7CE"/></patternFill></fill></dxf><dxf><numFmt numFmtId="165" formatCode="0.0%"/></dxf></dxfs>
<tableStyles count="0" defaultTableStyle="TableStyleMedium2"/>
</styleSheet>"#;

const KNOWN: &str = r#"<conditionalFormatting sqref="A1:A10"><cfRule type="cellIs" dxfId="0" priority="2" operator="greaterThan"><formula>5</formula></cfRule></conditionalFormatting>"#;
const ODD: &str = r#"<cfRule type="frobnicate" dxfId="1" priority="3" foo="bar"><formula>A1&gt;&quot;x&quot;</formula></cfRule>"#;
const PINNED: &str = r#"<conditionalFormatting sqref="B1:B10">{ODD}</conditionalFormatting>"#;
const X14: &str = r#"<extLst><ext uri="{78C0D931-6437-407d-A8EE-F0AAD7539E65}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:conditionalFormattings><x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule type="dataBar" id="{1}"><x14:dataBar minLength="0" maxLength="100"><x14:cfvo type="autoMin"/><x14:cfvo type="autoMax"/></x14:dataBar></x14:cfRule><xm:sqref>E1:E5</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>"#;
const VALIDATION: &str = r#"<dataValidations count="1"><dataValidation type="list" allowBlank="1" showErrorMessage="1" sqref="C1:C5"><formula1>"是,否"</formula1></dataValidation></dataValidations>"#;

fn sheet_xml() -> String {
    let mut rows = String::new();
    for r in 1..=10 {
        rows.push_str(&format!(
            r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c><c r="B{r}"><v>{}</v></c></row>"#,
            r * 3 % 7
        ));
    }
    let pinned = PINNED.replace("{ODD}", ODD);
    format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</sheetData><autoFilter ref="A1:B10"/>{KNOWN}{pinned}{VALIDATION}<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/>{X14}</worksheet>"#
    )
}

fn workbook() -> Vec<u8> {
    let content_types = format!(
        r#"{CONTENT_TYPES_HEAD}<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#
    );
    let workbook_rels = rels(&[
        ("rId1", "worksheet", "worksheets/sheet1.xml"),
        ("rId2", "styles", "styles.xml"),
    ]);
    package(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels("xl/workbook.xml").as_bytes()),
        ("xl/workbook.xml", WORKBOOK.as_bytes()),
        ("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes()),
        ("xl/styles.xml", STYLES.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet_xml().as_bytes()),
    ])
}

fn part(bytes: &[u8], name: &str) -> String {
    String::from_utf8(Package::open(bytes.to_vec()).unwrap().read(name).unwrap()).unwrap()
}

fn range(text: &str) -> CellRange {
    CellRange::parse(text).unwrap()
}

fn save_rules(book: &Workbook, conditionals: bool, validations: bool, filters: bool) -> Vec<u8> {
    let mut changes = Changes::default();
    if conditionals {
        changes.conditionals.insert(0);
    }
    if validations {
        changes.validations.insert(0);
    }
    if filters {
        changes.filters.insert(0);
    }
    save(workbook(), book, &changes).unwrap()
}

#[test]
fn rules_the_editor_does_not_understand_are_read_as_pinned_and_kept_verbatim() {
    let book = Xlsx.read(workbook()).unwrap();
    let sheet = &book.sheets[0];
    assert_eq!(sheet.cond_formats.len(), 2);
    let odd = &sheet.cond_formats[1].rules[0];
    assert!(odd.is_pinned());
    assert_eq!(odd.raw.as_deref(), Some(ODD));
    assert!(!sheet.cond_formats[0].rules[0].is_pinned());
    assert_eq!(sheet.cond_formats[0].rules[0].dxf_id, Some(0));
}

#[test]
fn new_rules_are_saved_with_their_looks_added_once_and_the_rest_untouched() {
    let mut book = Xlsx.read(workbook()).unwrap();
    let sheet = &mut book.sheets[0];
    let red = Preset::LightRedFillDarkRedText.dxf();
    let kinds = [
        Highlight::Compare(Compare::Between, "1".into(), Some("=$D$1".into()))
            .kind()
            .unwrap(),
        Highlight::Text("东\"京".into()).kind().unwrap(),
        Highlight::Dates(Period::LastWeek).kind().unwrap(),
        Highlight::Duplicates { unique: true }.kind().unwrap(),
        Ranking::TopPercent(10).kind(),
        Ranking::Below.kind(),
    ];
    // Six rules with one look, a seventh with another.
    for kind in kinds {
        sheet
            .add_cond_rule(vec![range("C2:D6")], Rule::new(kind, Some(red.clone())))
            .unwrap();
    }
    sheet
        .add_cond_rule(
            vec![range("C2:D6")],
            Rule::new(Kind::Blanks(true), Some(Preset::RedBorder.dxf())),
        )
        .unwrap();
    sheet
        .add_cond_rule(vec![range("F1:F9")], Rule::new(SCALES[1].kind(), None))
        .unwrap();
    sheet
        .add_cond_rule(
            vec![range("G1:G9")],
            Rule::new(data_bar([0x63, 0x8E, 0xC6, 0xff]), None),
        )
        .unwrap();
    sheet
        .add_cond_rule(
            vec![range("H1:H9")],
            Rule::new(icon_set(ICON_SETS[12]), None),
        )
        .unwrap();
    let saved = save_rules(&book, true, false, false);
    let styles = part(&saved, "xl/styles.xml");
    assert_eq!(
        styles.matches("<dxf>").count(),
        4,
        "two of the file, two new: {styles}"
    );
    assert!(styles.contains(r#"<dxfs count="4">"#), "{styles}");
    // The file's own dxfs are where they were.
    assert!(styles.contains(r#"<dxf><font><b/><color rgb="FF9C0006"/></font><fill><patternFill><bgColor rgb="FFFFC7CE"/></patternFill></fill></dxf><dxf><numFmt numFmtId="165" formatCode="0.0%"/></dxf>"#));
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    // What was not rules, and the newer rules, are as they were.
    // Ten rules came in above: the file's priorities moved down ten, and
    // the rule the editor does not know is otherwise as it was.
    for kept in [
        X14,
        VALIDATION,
        &ODD.replace("priority=\"3\"", "priority=\"13\""),
    ] {
        assert!(xml.contains(kept), "{kept}");
    }
    assert!(
        xml.contains(r#"<cfRule type="cellIs" dxfId="0" priority="12" operator="greaterThan">"#),
        "{xml}"
    );
    assert!(xml.contains("<sheetData>"));
    // The rules come back as they went.
    let again = Xlsx.read(saved).unwrap();
    let before = book.sheets[0].cond_rules();
    let after = again.sheets[0].cond_rules();
    assert_eq!(before.len(), after.len());
    for (b, a) in before.iter().zip(&after) {
        assert_eq!(b.rule.kind, a.rule.kind);
        assert_eq!(b.rule.priority, a.rule.priority);
        assert_eq!(b.rule.dxf, a.rule.dxf, "{:?}", b.rule.kind);
        assert_eq!(b.ranges, a.ranges);
        assert_eq!(b.rule.raw, a.rule.raw);
    }
    // A text with a quote is escaped in the formula and the attribute.
    assert!(
        xml.contains("SEARCH(&quot;东&quot;&quot;京&quot;,C2)"),
        "{xml}"
    );
}

#[test]
fn deleting_and_moving_rules_renumbers_the_pinned_one_and_writes_nothing_else() {
    let mut book = Xlsx.read(workbook()).unwrap();
    let sheet = &mut book.sheets[0];
    let known = sheet.cond_rules()[0].id;
    sheet.delete_cond_rule(known).unwrap();
    let odd = sheet.cond_rules()[0].id;
    sheet.set_cond_stop(odd, true).unwrap();
    sheet
        .add_cond_rule(vec![range("A1")], Rule::new(Kind::Errors(true), None))
        .unwrap();
    // The new rule is first, the pinned one second.
    let pinned = sheet.cond_rules()[1].id;
    assert!(!sheet.move_cond_rule(pinned, false));
    assert!(sheet.move_cond_rule(pinned, true));
    let saved = save_rules(&book, true, false, false);
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(
        xml.contains(
            r#"<cfRule type="frobnicate" dxfId="1" priority="1" foo="bar" stopIfTrue="1">"#
        ),
        "{xml}"
    );
    assert!(!xml.contains("greaterThan"));
    // No look was needed: the styles are as they were.
    assert_eq!(part(&saved, "xl/styles.xml"), STYLES);
    // Clearing every rule takes the elements away and no rule is left.
    book.sheets[0].clear_all_cond();
    let saved = save_rules(&book, true, false, false);
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(!xml.contains("conditionalFormatting sqref"), "{xml}");
    assert!(xml.contains("<autoFilter ref=\"A1:B10\"/>") && xml.contains(VALIDATION));
    // The x14 block of newer rules stays in the file.
    assert!(xml.contains(X14));
}

#[test]
fn an_unchanged_sheet_is_saved_byte_for_byte() {
    let book = Xlsx.read(workbook()).unwrap();
    let saved = save(workbook(), &book, &Changes::default()).unwrap();
    assert_eq!(part(&saved, "xl/worksheets/sheet1.xml"), sheet_xml());
    assert_eq!(part(&saved, "xl/styles.xml"), STYLES);
}

#[test]
fn validation_of_every_kind_is_read_and_written() {
    let mut book = Xlsx.read(workbook()).unwrap();
    let sheet = &mut book.sheets[0];
    assert_eq!(sheet.validations.len(), 1);
    assert_eq!(sheet.validations[0].allow, Allow::List);
    let base = |allow, operator, first: &str, second: &str, at: &str| Validation {
        ranges: vec![range(at)],
        allow,
        operator,
        first: first.to_owned(),
        second: second.to_owned(),
        allow_blank: true,
        show_error: true,
        style: ErrorStyle::Warning,
        error_title: "标题".into(),
        error: "不行 \"x\" <y> & z".into(),
        input_title: "提示".into(),
        input: "请输入\n两行".into(),
        ..Validation::default()
    };
    sheet.validations = vec![
        base(Allow::Whole, Operator::Between, "1", "10", "D1:D3"),
        base(Allow::Decimal, Operator::NotBetween, "$A$1", "A2*2", "D4"),
        base(Allow::Date, Operator::GreaterEqual, "46023", "", "E1"),
        base(Allow::Time, Operator::Less, "0.5", "", "E2"),
        base(Allow::Length, Operator::LessEqual, "3", "", "E3"),
        base(
            Allow::Custom,
            Operator::Between,
            "COUNTIF($A:$A,A1)=1",
            "",
            "E4",
        ),
        Validation {
            ranges: vec![range("F1:F4")],
            allow: Allow::List,
            source: ListSource::Items(vec!["红".into(), "绿".into()]),
            show_arrow: false,
            ..Validation::default()
        },
        Validation {
            ranges: vec![range("G1")],
            allow: Allow::List,
            source: ListSource::Formula("Lists!$A$1:$A$3".into()),
            ..Validation::default()
        },
        Validation {
            ranges: vec![range("H1")],
            allow: Allow::Any,
            input_title: "只是提示".into(),
            input: "这里写点什么".into(),
            ..Validation::default()
        },
    ];
    let saved = save_rules(&book, false, true, false);
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(r#"<dataValidation type="whole" errorStyle="warning" allowBlank="1" showInputMessage="1" showErrorMessage="1" errorTitle="标题""#), "{xml}");
    assert!(xml.contains("<formula1>1</formula1><formula2>10</formula2>"));
    assert!(xml.contains(r#"operator="notBetween""#));
    assert!(xml.contains(r#"showDropDown="1""#));
    assert!(xml.contains("<formula1>\"红,绿\"</formula1>"));
    // The sheet is otherwise as it was, and the schema order holds.
    assert!(xml.contains(KNOWN) && xml.contains(X14));
    assert!(xml.find("<dataValidations").unwrap() < xml.find("<pageMargins").unwrap());
    assert!(xml.find("<conditionalFormatting").unwrap() < xml.find("<dataValidations").unwrap());
    let again = Xlsx.read(saved).unwrap();
    assert_eq!(again.sheets[0].validations, book.sheets[0].validations);
    // Taking every rule away takes the element away.
    book.sheets[0].validations.clear();
    let saved = save_rules(&book, false, true, false);
    assert!(!part(&saved, "xl/worksheets/sheet1.xml").contains("dataValidation"));
}

#[test]
fn titles_and_messages_are_cut_to_what_excel_takes() {
    let mut book = Xlsx.read(workbook()).unwrap();
    book.sheets[0].validations = vec![Validation {
        ranges: vec![range("A1")],
        allow: Allow::Whole,
        first: "1".into(),
        second: "2".into(),
        input_title: "t".repeat(60),
        input: "m".repeat(400),
        error_title: "e".repeat(40),
        error: "x".repeat(300),
        ..Validation::default()
    }];
    let saved = save_rules(&book, false, true, false);
    let again = Xlsx.read(saved).unwrap();
    let rule = &again.sheets[0].validations[0];
    assert_eq!(rule.input_title.chars().count(), 32);
    assert_eq!(rule.input.chars().count(), 255);
    assert_eq!(rule.error_title.chars().count(), 32);
    assert_eq!(rule.error.chars().count(), 255);
}

#[test]
fn filter_conditions_are_written_in_excels_forms_and_read_back() {
    let mut book = Xlsx.read(workbook()).unwrap();
    let filter = book.sheets[0].auto_filter.as_mut().unwrap();
    filter.rules.insert(
        0,
        ColumnRule::Custom {
            first: Condition {
                op: FilterOp::GreaterEqual,
                value: "3".into(),
            },
            second: Some((
                false,
                Condition {
                    op: FilterOp::Equal,
                    value: "东*".into(),
                },
            )),
        },
    );
    filter.rules.insert(
        1,
        ColumnRule::Top {
            top: false,
            percent: true,
            count: 25.0,
        },
    );
    let saved = save_rules(&book, false, false, true);
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(r#"<filterColumn colId="0"><customFilters><customFilter operator="greaterThanOrEqual" val="3"/><customFilter val="东*"/></customFilters></filterColumn>"#), "{xml}");
    assert!(
        xml.contains(
            r#"<filterColumn colId="1"><top10 top="0" percent="1" val="25"/></filterColumn>"#
        ),
        "{xml}"
    );
    let again = Xlsx.read(saved).unwrap();
    assert_eq!(
        again.sheets[0].auto_filter.as_ref().unwrap().rules,
        book.sheets[0].auto_filter.as_ref().unwrap().rules
    );
    // The date and average filters, and "and".
    let filter = book.sheets[0].auto_filter.as_mut().unwrap();
    filter.rules.clear();
    filter
        .rules
        .insert(0, ColumnRule::Dates(DateFilter::LastQuarter));
    filter.rules.insert(1, ColumnRule::Average { above: false });
    let saved = save_rules(&book, false, false, true);
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(
        xml.contains(r#"<dynamicFilter type="lastQuarter"/>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<dynamicFilter type="belowAverage"/>"#),
        "{xml}"
    );
    let again = Xlsx.read(saved).unwrap();
    assert_eq!(
        again.sheets[0].auto_filter.as_ref().unwrap().rules,
        book.sheets[0].auto_filter.as_ref().unwrap().rules
    );
}

#[test]
fn a_column_filtered_by_colour_stays_as_the_file_has_it() {
    let sheet = sheet_xml().replace(
        r#"<autoFilter ref="A1:B10"/>"#,
        r#"<autoFilter ref="A1:B10"><filterColumn colId="1"><colorFilter dxfId="0"/></filterColumn></autoFilter>"#,
    );
    let source = package(&[
        ("[Content_Types].xml", format!(r#"{CONTENT_TYPES_HEAD}<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#).as_bytes()),
        ("_rels/.rels", root_rels("xl/workbook.xml").as_bytes()),
        ("xl/workbook.xml", WORKBOOK.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.xml"), ("rId2", "styles", "styles.xml")]).as_bytes()),
        ("xl/styles.xml", STYLES.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ]);
    let mut book = Xlsx.read(source.clone()).unwrap();
    let filter = book.sheets[0].auto_filter.as_mut().unwrap();
    assert!(filter.others.contains(&1));
    filter.rules.insert(
        0,
        ColumnRule::Custom {
            first: Condition {
                op: FilterOp::Greater,
                value: "1".into(),
            },
            second: None,
        },
    );
    let mut changes = Changes::default();
    changes.filters.insert(0);
    let saved = save(source, &book, &changes).unwrap();
    let xml = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(r#"<colorFilter dxfId="0"/>"#), "{xml}");
    assert!(xml.contains("customFilters"));
}

#[test]
fn a_styles_part_without_dxfs_gets_one_in_schema_order() {
    let styles = STYLES.replace(
        r#"<dxfs count="2"><dxf><font><b/><color rgb="FF9C0006"/></font><fill><patternFill><bgColor rgb="FFFFC7CE"/></patternFill></fill></dxf><dxf><numFmt numFmtId="165" formatCode="0.0%"/></dxf></dxfs>"#,
        "",
    );
    let sheet = sheet_xml()
        .replace(KNOWN, "")
        .replace(&PINNED.replace("{ODD}", ODD), "");
    let source = package(&[
        ("[Content_Types].xml", format!(r#"{CONTENT_TYPES_HEAD}<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#).as_bytes()),
        ("_rels/.rels", root_rels("xl/workbook.xml").as_bytes()),
        ("xl/workbook.xml", WORKBOOK.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.xml"), ("rId2", "styles", "styles.xml")]).as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ]);
    let mut book = Xlsx.read(source.clone()).unwrap();
    book.sheets[0]
        .add_cond_rule(
            vec![range("A1:A3")],
            Rule::new(Kind::Blanks(false), Some(Preset::RedText.dxf())),
        )
        .unwrap();
    let mut changes = Changes::default();
    changes.conditionals.insert(0);
    let saved = save(source, &book, &changes).unwrap();
    let styles = part(&saved, "xl/styles.xml");
    let dxfs = styles.find("<dxfs count=\"1\">").expect(&styles);
    assert!(dxfs < styles.find("<tableStyles").unwrap(), "{styles}");
    let again = Xlsx.read(saved).unwrap();
    assert_eq!(
        again.sheets[0].cond_formats[0].rules[0].dxf.as_deref(),
        Some(&Preset::RedText.dxf())
    );
}
