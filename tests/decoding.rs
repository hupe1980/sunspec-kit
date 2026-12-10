//! Decoding boundary cases, derived from the SunSpec Device Information Model Specification
//! v1.2 §6.4 rather than from another decoder.

use sunspec_kit::{Error, Identity, Model, PointType, Quantity, ScaleProblem, Value, Warning};

fn blank(id: u16) -> Model {
    Model::blank(id, 40_002).unwrap()
}

#[test]
fn a_scale_factor_is_applied_exactly() {
    let mut m = blank(103);
    m.set("W_SF", -1).unwrap();
    m.set("W", 231.0).unwrap();
    assert_eq!(m.point("W").unwrap().raw(), Some(&[2310][..]));
    let v = m.get("W").unwrap();
    assert_eq!(v.to_string(), "231.0");
    assert_eq!(v.as_f64(), Some(231.0));
    assert_eq!(v.as_decimal().unwrap().mantissa(), 2310);
}

#[test]
fn every_not_implemented_value_is_refused() {
    // A blank model holds every type's not-implemented value.
    for def in sunspec_kit::models() {
        let m = Model::blank(def.id, 0).unwrap();
        for p in m.points() {
            let ty = p.def().ty;
            if matches!(ty, PointType::Raw16) || ["ID", "L"].contains(&p.def().name) {
                continue;
            }
            if is_count_point(&def.group, p.def().name) {
                continue; // count points are set to the repeat count
            }
            match p.value() {
                Err(Error::NotImplemented { .. }) => {}
                // Without a scale factor, nothing tells an accumulator's zero from absence.
                Err(Error::NotAccumulated { .. }) if is_accumulator(ty) && p.def().scale.is_none() => {}
                other => panic!("model {} {}: {ty:?} gave {other:?}", def.id, p.path()),
            }
        }
    }
}

#[test]
fn integer_sentinels_and_extremes() {
    let mut m = blank(103);
    m.set("W_SF", 0).unwrap();
    let w = m.point("W").unwrap().offset_for_test();
    let cases: [(u16, Option<i128>); 4] =
        [(0x8000, None), (0x8001, Some(-32_767)), (0x7FFF, Some(32_767)), (0, Some(0))];
    for (raw, expected) in cases {
        let mut words = m.words().to_vec();
        words[w] = raw;
        let m = Model::new(40_002, words).unwrap();
        assert_eq!(
            m.get("W").ok().and_then(|v| v.as_decimal()).map(sunspec_kit::Decimal::mantissa),
            expected,
            "{raw:#x}"
        );
    }
}

const fn is_accumulator(ty: PointType) -> bool {
    matches!(ty, PointType::Acc16 | PointType::Acc32 | PointType::Acc64)
}

/// `model` with every register of every scale factor set to `raw`.
fn with_scale_factors(model: &Model, raw: i16) -> Model {
    let mut words = model.words().to_vec();
    for p in model.points().filter(|p| p.def().ty == PointType::Sunssf) {
        words[usize::from(p.address() - model.address())] = u16::from_ne_bytes(raw.to_ne_bytes());
    }
    Model::new(model.address(), words).unwrap()
}

/// DIM v1.2 §4.2.11: a mandatory point always has a valid value; an optional one may not.
#[test]
fn an_accumulator_at_zero_is_a_value_when_mandatory_and_ambiguous_when_not() {
    let (mut mandatory, mut optional) = (0, 0);
    for def in sunspec_kit::models() {
        let blank = Model::blank(def.id, 0).unwrap();
        let usable = with_scale_factors(&blank, -1);
        let broken = with_scale_factors(&blank, 11);
        for p in usable.points().filter(|p| is_accumulator(p.def().ty)) {
            let at = format!("model {} {}", def.id, p.path());
            match p.value() {
                Ok(v) if p.def().mandatory => {
                    assert_eq!(v.as_f64(), Some(0.0), "{at}");
                    mandatory += 1;
                }
                Err(e) if !p.def().mandatory => {
                    assert!(e.is_not_accumulated() && !e.is_not_implemented(), "{at}: {e}");
                    assert_eq!(e.model(), Some(def.id));
                    optional += 1;
                }
                other => panic!("{at}: {other:?}"),
            }
            if p.def().scale.is_some() {
                assert!(blank.get(&p.path()).unwrap_err().is_not_implemented(), "{at}");
                assert!(
                    matches!(
                        broken.get(&p.path()),
                        Err(Error::Scale { problem: ScaleProblem::OutOfRange(11), .. })
                    ),
                    "{at}"
                );
            }
        }
    }
    assert_eq!(mandatory, 13);
    assert!(optional > 100, "{optional}");
}

#[test]
fn a_meter_that_never_exported_reads_zero() {
    let mut m = blank(203);
    m.set("TotWh_SF", 1).unwrap();
    m.set("TotWhImp", 1500).unwrap();
    assert_eq!(m.quantity(Quantity::AcEnergyExported).unwrap().as_f64(), Some(0.0));
    assert_eq!(m.quantity(Quantity::AcEnergyImported).unwrap().as_f64(), Some(1500.0));

    let e = m.get("TotWhExpPhA").unwrap_err();
    assert!(e.is_not_accumulated());
    assert_eq!(e.to_string(), "model 203: TotWhExpPhA at 40042 is zero: nothing counted, or not implemented");
    let table = m.to_string();
    let line = |name: &str| table.lines().find(|l| l.split_whitespace().next() == Some(name)).unwrap();
    assert!(line("TotWhExp").ends_with(" 0 Wh"), "{table}");
    assert!(line("TotWhExpPhA").ends_with(" 0 or not implemented"), "{table}");
    assert!(line("TotVAhExpPhA").ends_with('—'), "{table}");

    // The scale factor lies outside the published registers.
    let sf = usize::from(m.point("TotWh_SF").unwrap().address() - m.address());
    let mut words = m.words()[..sf].to_vec();
    words[1] = u16::try_from(sf - 2).unwrap();
    let short = Model::new(m.address(), words).unwrap();
    assert!(matches!(short.get("TotWhExp"), Err(Error::Scale { problem: ScaleProblem::Missing, .. })));
}

#[test]
fn a_scale_factor_is_a_value_only_in_its_range() {
    let m = blank(103);
    for (raw, valid) in [(-11, false), (-10, true), (0, true), (10, true), (11, false), (i16::MAX, false)] {
        match with_scale_factors(&m, raw).get("W_SF") {
            Ok(v) => assert!(valid && v.as_f64() == Some(f64::from(raw)), "{raw}: {v}"),
            Err(Error::Scale { scale: "W_SF", problem: ScaleProblem::OutOfRange(v), .. }) => {
                assert!(!valid && v == raw, "{raw}");
            }
            Err(e) => panic!("{raw}: {e}"),
        }
    }
    assert!(m.get("W_SF").unwrap_err().is_not_implemented());
}

#[test]
fn uint64_counters_keep_every_digit() {
    let mut m = blank(701);
    m.set("TotWh_SF", 0).unwrap();
    m.set("TotWhInj", sunspec_kit::Decimal::new(18_446_744_073_709_551_614, 0)).unwrap();
    assert_eq!(m.get("TotWhInj").unwrap().to_string(), "18446744073709551614");
}

#[test]
fn a_not_implemented_scale_factor_is_refused_by_name() {
    let mut m = blank(103);
    let w = m.point("W").unwrap().offset_for_test();
    let mut words = m.words().to_vec();
    words[w] = 100;
    m = Model::new(40_002, words).unwrap();
    match m.get("W") {
        Err(Error::Scale { scale: "W_SF", problem: ScaleProblem::NotImplemented, .. }) => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_out_of_range_scale_factor_is_refused_with_its_value() {
    let mut m = blank(103);
    m.set("W_SF", 11).unwrap_err();
    m = with_scale_factors(&m, 11);
    m.set("W", 0).unwrap_err(); // cannot even encode with it
    let w = m.point("W").unwrap().offset_for_test();
    let mut words = m.words().to_vec();
    words[w] = 5;
    let m = Model::new(40_002, words).unwrap();
    match m.get("W") {
        Err(Error::Scale { problem: ScaleProblem::OutOfRange(11), .. }) => {}
        other => panic!("{other:?}"),
    }
    let e = m.get("W").unwrap_err().to_string();
    assert!(e.contains("W_SF") && e.contains("11"), "{e}");
}

#[test]
fn bitfields_with_the_top_bit_set_are_not_values() {
    let mut m = blank(103);
    let at = m.point("Evt1").unwrap().offset_for_test();
    let mut words = m.words().to_vec();
    words[at] = 0x8000;
    words[at + 1] = 0x0001;
    m = Model::new(40_002, words.clone()).unwrap();
    assert!(m.get("Evt1").unwrap_err().is_not_implemented());
    words[at] = 0;
    words[at + 1] = 0b101;
    m = Model::new(40_002, words).unwrap();
    let Value::Bits(b) = m.get("Evt1").unwrap() else { panic!() };
    assert_eq!(b.value(), 0b101);
    assert!(b.is_set("GROUND_FAULT"));
    assert_eq!(b.names().collect::<Vec<_>>(), ["GROUND_FAULT", "AC_DISCONNECT"]);
}

#[test]
fn enums_name_their_symbols_and_keep_unknown_values() {
    let mut m = blank(103);
    m.set("St", "MPPT").unwrap();
    let e = m.get("St").unwrap().as_enum().unwrap();
    assert_eq!(e.name(), Some("MPPT"));
    let at = m.point("St").unwrap().offset_for_test();
    let mut words = m.words().to_vec();
    words[at] = 999;
    let m = Model::new(40_002, words).unwrap();
    let e = m.get("St").unwrap().as_enum().unwrap();
    assert_eq!((e.value(), e.name()), (999, None));
}

#[test]
fn floats_decode_and_nan_is_not_implemented() {
    let mut m = blank(113);
    m.set("W", 1234.5).unwrap();
    assert_eq!(m.get("W").unwrap(), Value::Float(1234.5));
    let at = m.point("W").unwrap().offset_for_test();
    let mut words = m.words().to_vec();
    words[at] = 0x7FC0;
    words[at + 1] = 0;
    assert!(Model::new(40_002, words.clone()).unwrap().get("W").unwrap_err().is_not_implemented());
    words[at] = 0x7F80; // +infinity is a value
    assert_eq!(Model::new(40_002, words).unwrap().get("W").unwrap().as_f64(), Some(f64::INFINITY));
}

#[test]
fn text_ends_at_nul_and_invalid_utf8_is_replaced() {
    let mut m = blank(1);
    m.set("Mn", "Acme").unwrap();
    assert_eq!(m.get("Mn").unwrap().as_text().unwrap(), "Acme");
    let at = m.point("Mn").unwrap().offset_for_test();
    let mut words = m.words().to_vec();
    words[at] = u16::from_be_bytes([b'A', 0xFF]);
    words[at + 1] = u16::from_be_bytes([b'B', 0]);
    words[at + 2] = u16::from_be_bytes(*b"CD");
    let m = Model::new(40_002, words).unwrap();
    assert_eq!(m.get("Mn").unwrap().as_text().unwrap(), "A\u{FFFD}B");
}

#[test]
fn device_text_is_escaped_when_displayed() {
    let mut m = blank(1);
    m.set("Mn", "Evil\u{1b}[2J").unwrap();
    m.set("SN", "1").unwrap();
    let shown = m.to_string();
    assert!(!shown.contains('\u{1b}'), "{shown}");
    assert!(shown.contains("Evil\\u{1b}[2J"), "{shown}");
    assert!(!m.get("Mn").unwrap().to_string().contains('\u{1b}'));
    let id = Identity::from_model(&m).unwrap();
    assert_eq!(id.manufacturer, "Evil\u{1b}[2J");
    assert!(!id.to_string().contains('\u{1b}'));
}

#[test]
fn nested_repeating_groups_use_the_right_registers_and_scale() {
    let mut m = Model::blank_with(705, 40_002, 2).unwrap();
    assert!(m.warnings().is_empty(), "{:?}", m.warnings());
    m.set("V_SF", -2).unwrap();
    m.set("Crv[1].Pt[1].V", 101.25).unwrap();
    m.set("Crv[0].Pt[1].V", 99.0).unwrap();
    assert_eq!(m.get("Crv[1].Pt[1].V").unwrap().to_string(), "101.25");
    assert_eq!(m.get("Crv[0].Pt[1].V").unwrap().to_string(), "99.00");
    let curve = m.group("Crv", 1).unwrap();
    assert_eq!(curve.path(), "Crv[1]");
    assert_eq!(curve.group("Pt", 1).unwrap().get("V").unwrap().to_string(), "101.25");
    assert_eq!(m.groups("Crv").count(), 2);
    assert_eq!(curve.groups("Pt").count(), 2);
    let p = m.point("Crv[1].Pt[1].V").unwrap();
    assert_eq!(p.path(), "Crv[1].Pt[1].V");
    assert!(p.address() > m.point("Crv[0].Pt[1].V").unwrap().address());
}

#[test]
fn an_oversized_count_is_cut_to_the_length_with_a_warning() {
    let mut m = Model::blank_with(705, 40_002, 1).unwrap();
    let npt = m.point("NPt").unwrap().offset_for_test();
    let mut words = m.words().to_vec();
    words[npt] = 65_535 - 1;
    m = Model::new(40_002, words).unwrap();
    assert!(
        matches!(m.warnings().first(), Some(Warning::CountCut { group: "Pt", declared: 65_534, .. })),
        "{:?}",
        m.warnings()
    );
    assert!(matches!(m.get("Crv[0].Pt[60000].V"), Err(Error::Absent { .. })));
    // Work and memory stay bounded by the model's length, not by the count.
    assert!(m.points().count() <= usize::from(m.len()));
}

#[test]
fn a_short_model_keeps_what_it_has() {
    let full = blank(1);
    let mut words = full.words()[..60].to_vec();
    words[1] = 58;
    let m = Model::new(40_002, words).unwrap();
    assert!(matches!(m.warnings(), [Warning::Short { missing: 8 }]));
    assert!(matches!(m.get("DA"), Err(Error::Absent { .. })));
}

#[test]
fn truncated_input_is_a_length_error() {
    assert!(matches!(Model::new(0, vec![1]), Err(Error::Length { .. })));
    assert!(matches!(Model::new(0, vec![1, 66, 0, 0]), Err(Error::Length { expected: 68, got: 4, .. })));
}

#[test]
fn unknown_models_keep_their_registers() {
    let m = Model::new(0, vec![64_999, 2, 7, 8]).unwrap();
    assert_eq!(m.words(), [64_999, 2, 7, 8]);
    assert!(matches!(m.get("X"), Err(Error::UnknownModel { model: 64_999 })));
}

#[test]
fn paths_report_what_is_wrong() {
    let m = Model::blank_with(705, 0, 2).unwrap();
    for (path, reason) in [
        ("Nope", "no such point"),
        ("Crv.Pt[0].V", "give an index"),
        ("Crv[x].V", "malformed"),
        ("Nope[0].V", "no such group"),
    ] {
        let e = m.get(path).unwrap_err().to_string();
        assert!(e.contains(reason), "{path}: {e}");
    }
}

#[test]
fn the_same_quantity_from_every_family() {
    let mut int = blank(103);
    int.set("W_SF", 1).unwrap();
    int.set("W", 4560.0).unwrap();
    let mut float = blank(113);
    float.set("W", 4560.0).unwrap();
    let mut der = blank(701);
    der.set("W_SF", 0).unwrap();
    der.set("W", 4560).unwrap();
    for m in [&int, &float, &der] {
        assert_eq!(m.quantity(Quantity::AcPower).unwrap().as_f64(), Some(4560.0), "model {}", m.id());
    }
    assert!(blank(1).quantity(Quantity::AcPower).is_err());
    assert_eq!(Quantity::StateOfCharge.point(802), Some("SoC"));
    assert!(Quantity::Voltage.models().any(|m| m == 701));
}

#[test]
fn a_model_displays_every_point() {
    let mut m = blank(103);
    m.set("W_SF", 0).unwrap();
    m.set("W", 500).unwrap();
    let a = m.point("A").unwrap().offset_for_test();
    let mut words = m.words().to_vec();
    words[a] = 5; // A implemented, A_SF not
    let m = Model::new(40_002, words).unwrap();
    let shown = m.to_string();
    assert!(shown.starts_with("model 103 (inverter_three_phase) at 40002"));
    assert!(shown.lines().any(|l| l.trim_start().starts_with("W ") && l.contains("500 W")), "{shown}");
    assert!(shown.lines().any(|l| l.trim_start().starts_with("A ") && l.contains('?')), "{shown}");
    assert!(shown.lines().any(|l| l.trim_start().starts_with("St ") && l.contains('—')), "{shown}");
}

fn is_count_point(g: &sunspec_kit::GroupDef, name: &str) -> bool {
    g.groups
        .iter()
        .any(|c| matches!(c.count, sunspec_kit::Count::Point(n) if n == name) || is_count_point(c, name))
}

trait OffsetForTest {
    fn offset_for_test(&self) -> usize;
}

impl OffsetForTest for sunspec_kit::Point<'_> {
    fn offset_for_test(&self) -> usize {
        usize::from(self.address() - 40_002)
    }
}

#[test]
fn a_group_that_occurs_once_needs_no_index() {
    let mut der = Model::blank(704, 40_002).unwrap();
    der.set("PF_SF", -3).unwrap();
    der.set("PFWInj.PF", 0.95).unwrap();
    assert_eq!(der.get("PFWInj.PF").unwrap().to_string(), "0.950");
    assert_eq!(der.point("PFWInj.PF").unwrap().path(), "PFWInj.PF");
}
