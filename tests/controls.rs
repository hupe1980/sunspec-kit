//! Checked writes and typed controls against simulated models.

use sunspec_kit::{Control, Error, Model, PowerLimit, PowerSetpoint, Release, ScaleProblem, Verification};

fn der(sf: i32) -> Model {
    let mut m = Model::blank(704, 40_100).unwrap();
    m.set("WMaxLimPct_SF", sf).unwrap();
    m.set("WSet_SF", 0).unwrap();
    m
}

/// Every point the plan writes, in the order it is sent.
fn order(plan: &sunspec_kit::Plan) -> Vec<String> {
    plan.steps().iter().flat_map(sunspec_kit::Step::written).map(|w| w.path.clone()).collect()
}

#[test]
fn a_limit_is_scaled_with_the_snapshot_and_ordered() {
    let plan = PowerLimit::percent(60.0).revert_after(900).plan(&der(-2)).unwrap();
    assert_eq!(order(&plan), ["WMaxLimPct", "WMaxLimPctRvrtTms", "WMaxLimPctEna"]);
    assert_eq!(plan.steps()[0].words(), [6000]);
    assert_eq!(plan.steps()[0].written()[0].value, "60.00");
    assert_eq!(plan.steps()[1].words(), [0, 900]);
    assert_eq!(plan.steps()[2].words(), [1]);
    assert_eq!((plan.model(), plan.address()), (704, 40_100));
}

#[test]
fn a_reversion_value_comes_before_the_reversion_time() {
    let plan = PowerLimit::percent(30.0).revert_to(100.0).revert_after(60).plan(&der(0)).unwrap();
    assert_eq!(
        order(&plan),
        ["WMaxLimPct", "WMaxLimPctRvrt", "WMaxLimPctEnaRvrt", "WMaxLimPctRvrtTms", "WMaxLimPctEna"]
    );
    assert_eq!(plan.steps()[0].written().len(), 4); // contiguous: one request, planned order
}

#[test]
fn model_123_takes_the_same_order() {
    let mut m = Model::blank(123, 40_100).unwrap();
    m.set("WMaxLimPct_SF", -1).unwrap();
    let plan = PowerLimit::percent(55.5).revert_after(120).plan(&m).unwrap();
    assert_eq!(order(&plan), ["WMaxLimPct", "WMaxLimPct_RvrtTms", "WMaxLim_Ena"]);
    assert_eq!(plan.steps()[0].words(), [555]);
    assert!(PowerLimit::percent(50.0).revert_to(100.0).plan(&m).is_err());
}

#[test]
fn an_unusable_scale_factor_refuses_the_plan() {
    let m = Model::blank(704, 40_100).unwrap(); // WMaxLimPct_SF not implemented
    match PowerLimit::percent(60.0).plan(&m) {
        Err(Error::Scale { scale: "WMaxLimPct_SF", problem: ScaleProblem::NotImplemented, .. }) => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn limits_outside_0_to_100_percent_are_refused() {
    for p in [-1.0, 100.5, f64::NAN, f64::INFINITY] {
        assert!(matches!(PowerLimit::percent(p).plan(&der(0)), Err(Error::Unrepresentable { .. })), "{p}");
    }
}

#[test]
fn read_only_points_are_refused() {
    assert!(matches!(der(0).write("WMaxLimPctRvrtRem", 1), Err(Error::ReadOnly { .. })));
}

#[test]
fn values_encoding_to_the_marker_or_out_of_range_are_refused() {
    let m = der(0);
    // uint16: 65535 is the not-implemented marker.
    assert!(matches!(m.write("WMaxLimPct", 65_535), Err(Error::Unrepresentable { .. })));
    assert!(matches!(m.write("WMaxLimPct", -1), Err(Error::Unrepresentable { .. })));
    // int32 WSet: i32::MIN is the marker.
    assert!(matches!(m.write("WSet", i64::from(i32::MIN)), Err(Error::Unrepresentable { .. })));
    assert!(m.write("WSet", i64::from(i32::MIN) + 1).is_ok());
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        match m.write("WSet", v) {
            Err(Error::Unrepresentable { reason, .. }) => assert_eq!(reason, "not finite", "{v}"),
            other => panic!("{v}: {other:?}"),
        }
    }
    assert!(matches!(m.write("WMaxLimPctEna", "MAYBE"), Err(Error::Unrepresentable { .. })));
}

#[test]
fn precision_beyond_the_scale_rounds_half_away_from_zero() {
    let m = der(-1);
    assert_eq!(m.write("WMaxLimPct", 33.35).unwrap().steps()[0].words(), [334]);
    assert_eq!(m.write("WMaxLimPct", 33.34).unwrap().steps()[0].words(), [333]);
    let exact = sunspec_kit::Decimal::new(3335, -2);
    assert_eq!(m.write("WMaxLimPct", exact).unwrap().steps()[0].words(), [334]);
    assert_eq!(m.write("WMaxLimPct", 33.35).unwrap().steps()[0].written()[0].value, "33.4");
}

#[test]
fn a_sync_group_is_written_whole_in_one_step() {
    let mut m = der(0);
    m.set("PF_SF", -3).unwrap();
    let plan = m.plan([("PFWInjRvrt.PF", 0.95.into()), ("PFWInjRvrt.Ext", "UNDER_EXCITED".into())]).unwrap();
    assert_eq!(plan.steps().len(), 1);
    let step = &plan.steps()[0];
    assert_eq!(step.words(), [950, 1]);
    assert_eq!(step.written().len(), 2);
    // One point of a sync group: the rest of the group is written with its current registers.
    let plan = m.write("PFWInjRvrt.PF", 0.9).unwrap();
    assert_eq!(plan.steps()[0].words().len(), 2);
}

#[test]
fn a_setpoint_selects_watts_mode_first() {
    let plan = PowerSetpoint::watts(-2500.0).revert_after(30).plan(&der(0)).unwrap();
    assert_eq!(order(&plan), ["WSetMod", "WSet", "WSetRvrtTms", "WSetEna"]);
    // WSetMod and WSet are contiguous: one request, mode first.
    assert_eq!(plan.steps()[0].words(), [1, 0xFFFF, 0xF63C]); // WATTS, then -2500
}

#[test]
fn release_disables_the_function() {
    let plan = Release::PowerLimit.plan(&der(0)).unwrap();
    assert_eq!(order(&plan), ["WMaxLimPctEna"]);
    assert_eq!(plan.steps()[0].words(), [0]);
}

#[test]
fn controls_on_other_models_are_unsupported() {
    let m = Model::blank(103, 0).unwrap();
    assert!(matches!(PowerLimit::percent(1.0).plan(&m), Err(Error::Unsupported { .. })));
    assert!(matches!(
        PowerSetpoint::watts(1.0).plan(&Model::blank(123, 0).unwrap()),
        Err(Error::Unsupported { .. })
    ));
}

#[test]
fn verification_compares_registers_and_scale_factors() {
    let before = der(-2);
    let plan = PowerLimit::percent(60.0).plan(&before).unwrap();

    let mut after = before.clone();
    after.apply(&plan).unwrap();
    assert_eq!(plan.verify(&after), Verification::Verified);

    // The device clamped the limit.
    let mut clamped = after.clone();
    clamped.set("WMaxLimPct", 50.0).unwrap();
    let Verification::Mismatch(m) = plan.verify(&clamped) else { panic!() };
    assert_eq!(
        (m[0].path.as_str(), m[0].planned.as_slice(), m[0].observed.as_slice()),
        ("WMaxLimPct", &[6000][..], &[5000][..])
    );

    // Same raw value, different scale factor: not verified.
    let mut rescaled = after.clone();
    rescaled.set("WMaxLimPct_SF", -1).unwrap();
    let Verification::Mismatch(m) = plan.verify(&rescaled) else { panic!() };
    assert_eq!(m[0].path, "WMaxLimPct_SF");

    // Another instance.
    let other = Model::new(40_200, after.words().to_vec()).unwrap();
    assert!(matches!(plan.verify(&other), Verification::WrongModel { .. }));
}

#[test]
fn every_writable_point_round_trips() {
    // Every writable point of every model: plan a value, apply it, read it back verified.
    let mut checked = 0;
    for def in sunspec_kit::models() {
        let mut m = Model::blank_with(def.id, 0, 1).unwrap();
        for sf in m
            .points()
            .filter(|p| p.def().ty == sunspec_kit::PointType::Sunssf)
            .map(|p| p.path())
            .collect::<Vec<_>>()
        {
            m.set(sf.as_str(), -1).unwrap();
        }
        let writable: Vec<_> = m
            .points()
            .filter(|p| p.def().writable)
            .map(|p| (p.path(), p.def().ty, p.def().symbols.first().map(|s| s.name)))
            .collect();
        for (path, ty, symbol) in writable {
            use sunspec_kit::PointType as T;
            let input: sunspec_kit::Input = match ty {
                T::Enum16 | T::Enum32 => match symbol {
                    Some(s) => s.into(),
                    None => 1.into(),
                },
                T::String => "ok".into(),
                T::Bitfield16 | T::Bitfield32 | T::Bitfield64 => sunspec_kit::Input::Bits(1),
                T::Float32 | T::Float64 => 1.5.into(),
                T::Ipaddr | T::Ipv6addr | T::Eui48 | T::Pad => continue,
                _ => 1.into(),
            };
            let plan = m.write(&path, input).unwrap_or_else(|e| panic!("model {} {path}: {e}", def.id));
            let mut after = m.clone();
            after.apply(&plan).unwrap();
            assert!(plan.verify(&after).is_verified(), "model {} {path}", def.id);
            let expected =
                &plan.steps().last().unwrap().written().iter().find(|w| w.path == path).unwrap().value;
            let read = after.get(&path).unwrap().to_string();
            assert_eq!(&read, expected, "model {} {path}", def.id);
            checked += 1;
        }
    }
    assert!(checked > 1_000, "{checked}");
}
