//! Storage controls: rate limits on model 124, the reserve band on 802 and 124.

use sunspec_kit::{BatteryReserve, Control, Device, Error, Image, Model, Release, StorageLimit};

fn storage() -> Model {
    let mut m = Model::blank(124, 40_002).unwrap();
    m.set("InOutWRte_SF", -1).unwrap();
    m.set("MinRsvPct_SF", 0).unwrap();
    m
}

fn battery() -> Model {
    let mut m = Model::blank(802, 40_002).unwrap();
    m.set("SoC_SF", 0).unwrap();
    m.set("SoCMin", 5).unwrap();
    m.set("SoCMax", 95).unwrap();
    m
}

fn order(plan: &sunspec_kit::Plan) -> Vec<String> {
    plan.steps().iter().flat_map(sunspec_kit::Step::written).map(|w| w.path.clone()).collect()
}

fn reason(control: &impl Control, model: &Model) -> String {
    match control.plan(model) {
        Err(Error::Unrepresentable { point, reason, .. }) => format!("{point}: {reason}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn rate_limits_are_written_then_enabled_and_verified() {
    let mut device = Device::new(Image::sunspec(40_000, &[storage().words()]));
    let inventory = device.discover().unwrap();
    let limit = StorageLimit::charge(50.0).with_discharge(100.0).revert_after(900);
    let report = device.control(&inventory, &limit).unwrap();
    assert!(report.is_verified(), "{report}");

    let m = device.read(inventory.find(124).unwrap()).unwrap();
    assert_eq!(m.get("InWRte").unwrap().to_string(), "50.0");
    assert_eq!(m.get("OutWRte").unwrap().to_string(), "100.0");
    assert_eq!(m.get("StorCtl_Mod").unwrap().to_string(), "CHARGE|DiSCHARGE"); // the symbol as published
}

#[test]
fn only_the_limits_set_are_enabled() {
    let plan = StorageLimit::discharge(20.0).plan(&storage()).unwrap();
    assert_eq!(order(&plan), ["OutWRte", "StorCtl_Mod"]);
    assert_eq!(plan.steps().last().unwrap().words(), [0b10]);
    // A negative rate is allowed: vendors use it for forced charging or discharging.
    assert!(StorageLimit::charge(-30.0).plan(&storage()).is_ok());
}

#[test]
fn rates_and_reversion_outside_the_registers_are_refused() {
    assert!(reason(&StorageLimit::charge(150.0), &storage()).starts_with("InWRte"));
    assert!(reason(&StorageLimit::discharge(-101.0), &storage()).starts_with("OutWRte"));
    assert!(reason(&StorageLimit::charge(f64::NAN), &storage()).starts_with("InWRte"));
    // InOutWRte_RvrtTms is a uint16: 70 000 s does not fit.
    assert!(StorageLimit::charge(50.0).revert_after(70_000).plan(&storage()).is_err());
    assert!(matches!(StorageLimit::charge(50.0).plan(&battery()), Err(Error::Unsupported { .. })));
}

#[test]
fn releasing_the_limits_clears_the_mode() {
    let plan = Release::StorageLimit.plan(&storage()).unwrap();
    assert_eq!(order(&plan), ["StorCtl_Mod"]);
    assert_eq!(plan.steps()[0].words(), [0]);
}

#[test]
fn a_reserve_band_is_set_within_the_battery_s_limits() {
    let mut device = Device::new(Image::sunspec(40_000, &[battery().words()]));
    let inventory = device.discover().unwrap();
    let report = device.control(&inventory, &BatteryReserve::between(20.0, 90.0)).unwrap();
    assert!(report.is_verified(), "{report}");

    assert!(reason(&BatteryReserve::between(2.0, 90.0), &battery()).contains("below SoCMin"));
    assert!(reason(&BatteryReserve::between(20.0, 99.0), &battery()).contains("above SoCMax"));
    assert!(reason(&BatteryReserve::between(60.0, 40.0), &battery()).contains("below the minimum"));
    assert!(reason(&BatteryReserve::min(101.0), &battery()).starts_with("SoCRsvMin"));
}

#[test]
fn model_124_takes_a_minimum_reserve_only() {
    let plan = BatteryReserve::min(15.0).plan(&storage()).unwrap();
    assert_eq!(order(&plan), ["MinRsvPct"]);
    assert!(reason(&BatteryReserve::between(15.0, 90.0), &storage()).contains("only a minimum"));
}

#[test]
fn a_minimum_alone_stays_inside_the_band_the_device_has() {
    assert!(reason(&BatteryReserve::min(96.0), &battery()).contains("above SoCMax"));
    let mut m = battery();
    m.set("SoCRsvMin", 10).unwrap();
    m.set("SocRsvMax", 60).unwrap();
    assert!(reason(&BatteryReserve::min(70.0), &m).contains("SocRsvMax"));
    assert!(BatteryReserve::min(50.0).plan(&m).is_ok());
    // Moving the band up: the maximum first, or the band would be upside down in between.
    assert_eq!(order(&BatteryReserve::between(70.0, 90.0).plan(&m).unwrap()), ["SocRsvMax", "SoCRsvMin"]);
    assert_eq!(order(&BatteryReserve::between(20.0, 50.0).plan(&m).unwrap()), ["SoCRsvMin", "SocRsvMax"]);
}

#[test]
fn a_rate_limit_without_reversion_clears_an_old_timeout() {
    let mut m = storage();
    m.set("InOutWRte_RvrtTms", 300).unwrap();
    let plan = StorageLimit::charge(50.0).plan(&m).unwrap();
    assert_eq!(order(&plan), ["InWRte", "InOutWRte_RvrtTms", "StorCtl_Mod"]);
}

#[test]
fn a_rate_limit_is_never_rounded_up() {
    let mut m = Model::blank(124, 40_100).unwrap();
    m.set("InOutWRte_SF", 0).unwrap();
    let plan = StorageLimit::charge(50.9).with_discharge(-50.9).plan(&m).unwrap();
    assert_eq!(m.apply(&plan).map(|()| m.get("InWRte").unwrap().to_string()).unwrap(), "50");
    assert_eq!(m.get("OutWRte").unwrap().to_string(), "-50");
}
