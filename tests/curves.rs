//! Curve controls and frequency droop against a simulated device that adopts stored sets as
//! the SunSpec DER Information Model Specification describes: a write of index k to the adopt
//! request copies set k into set 1 and reports the result.
#![allow(clippy::cast_possible_truncation)] // fixture registers are 16-bit by construction

use sunspec_kit::{
    Control, Curve, Device, Error, Failure, FrequencyDroop, Image, Inventory, Model, Release, Transport,
    Trip, TripKind, Verification,
};

/// How the simulated device answers an adopt request.
#[derive(Clone, Copy, PartialEq)]
enum Adopts {
    /// Copies at once and reports COMPLETED.
    AtOnce,
    /// Reports `IN_PROGRESS` until `finish` is called.
    Later,
    /// Reports FAILED and copies nothing.
    Fails,
    /// Copies, reports COMPLETED, and resets the request register to 0.
    AndResets,
}

struct Adopting {
    image: Image,
    model: (u16, u16),
    adopts: Adopts,
    pending: Option<u16>,
    writes: usize,
}

impl Adopting {
    fn new(model: &Model, adopts: Adopts) -> Self {
        let image = Image::sunspec(40_000, &[model.words()]);
        Self { image, model: (model.id(), 40_002), adopts, pending: None, writes: 0 }
    }

    fn current(&self) -> Model {
        let inv = self.image.discover();
        self.image.model(inv.find(self.model.0).unwrap()).unwrap()
    }

    fn names(&self) -> (&'static str, &'static str, &'static str) {
        if self.model.0 == 711 {
            ("Ctl", "AdptCtlReq", "AdptCtlRslt")
        } else {
            ("Crv", "AdptCrvReq", "AdptCrvRslt")
        }
    }

    /// Copy set `k` into set 1 (its writable registers) and report COMPLETED.
    fn finish(&mut self) {
        let Some(k) = self.pending.take() else { return };
        let m = self.current();
        let (group, _, result) = self.names();
        let (from, to) = (m.group(group, k - 1).unwrap().address(), m.group(group, 0).unwrap().address());
        let stride = from - to;
        let copies: Vec<(u16, Vec<u16>)> = m
            .points()
            .filter(|p| p.address() >= from && p.address() < from + stride && p.def().writable)
            .map(|p| (p.address() - stride, p.raw().unwrap().to_vec()))
            .collect();
        for (address, words) in copies {
            self.image.write(address, &words);
        }
        let result = m.point(result).unwrap().address();
        self.image.write(result, &[1]);
    }
}

impl Transport for Adopting {
    type Error = core::convert::Infallible;

    fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<Self::Error>> {
        self.image.read(sunspec_kit::Read { address, count }).ok_or(Failure::Refused(2))
    }

    fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<Self::Error>> {
        self.writes += 1;
        self.image.write(address, words);
        let m = self.current();
        let (_, request, result) = self.names();
        let (request, result) = (m.point(request).unwrap().address(), m.point(result).unwrap().address());
        if address == request {
            self.pending = Some(words[0]);
            match self.adopts {
                Adopts::AtOnce => self.finish(),
                Adopts::Later => self.image.write(result, &[0]),
                Adopts::Fails => {
                    self.pending = None;
                    self.image.write(result, &[2]);
                }
                Adopts::AndResets => {
                    self.finish();
                    self.image.write(request, &[0]);
                }
            }
        }
        Ok(())
    }
}

/// Model 705 with four stored curves of four points; curve 1 active, read-only.
fn volt_var() -> Model {
    let mut m = Model::blank_with(705, 40_002, 4).unwrap();
    for sf in ["V_SF", "DeptRef_SF", "RspTms_SF"] {
        m.set(sf, 0).unwrap();
    }
    m.set("Crv[0].ReadOnly", "R").unwrap();
    m.set("Crv[0].VRef", 100).unwrap();
    m.set("Ena", "DISABLED").unwrap();
    m
}

const CATEGORY_B: [(f64, f64); 4] = [(92.0, 44.0), (98.0, 0.0), (102.0, 0.0), (108.0, -44.0)];

fn device(model: &Model, adopts: Adopts) -> (Device<Adopting>, Inventory) {
    let mut device = Device::new(Adopting::new(model, adopts));
    let inventory = device.discover().unwrap();
    (device, inventory)
}

#[test]
fn a_volt_var_curve_is_written_adopted_enabled_and_verified() {
    let (mut device, inventory) = device(&volt_var(), Adopts::AtOnce);
    let report = device.control(&inventory, &Curve::volt_var(&CATEGORY_B)).unwrap();
    assert!(report.is_verified(), "{report}");
    // Curve 2 in runs of writable registers (read-only VRefAuto and ReadOnly split them), then
    // the adopt request and Ena.
    assert_eq!(device.transport().writes, 5);

    let active = device.transport().current();
    assert_eq!(active.get("Crv[0].ActPt").unwrap().to_string(), "4");
    assert_eq!(active.get("Crv[0].Pt[3].Var").unwrap().to_string(), "-44");
    assert_eq!(active.get("Crv[0].DeptRef").unwrap().to_string(), "VA_MAX_PCT");
    assert_eq!(active.get("Ena").unwrap().to_string(), "ENABLED");
    assert_eq!(active.get("Crv[0].ReadOnly").unwrap().to_string(), "R", "the active curve stays read-only");
}

#[test]
fn settings_the_caller_does_not_name_stay_as_the_device_has_them_active() {
    let mut model = volt_var();
    model.set("Crv[1].VRef", 90).unwrap(); // stale content in the stored curve
    let (mut device, inventory) = device(&model, Adopts::AtOnce);
    assert!(device.control(&inventory, &Curve::volt_var(&CATEGORY_B)).unwrap().is_verified());
    assert_eq!(device.transport().current().get("Crv[0].VRef").unwrap().to_string(), "100");
}

#[test]
fn an_adoption_in_progress_is_pending_and_verifies_later() {
    let (mut device, inventory) = device(&volt_var(), Adopts::Later);
    let model = device.read(inventory.find(705).unwrap()).unwrap();
    let plan = Curve::volt_var(&CATEGORY_B).plan(&model).unwrap();
    let report = device.apply(&plan);
    assert!(report.is_pending() && !report.is_verified(), "{report}");
    assert!(report.to_string().contains("AdptCrvRslt reads IN_PROGRESS"), "{report}");

    device.transport().finish();
    assert_eq!(device.verify(&plan).unwrap(), Verification::Verified);
}

#[test]
fn a_failed_adoption_is_a_mismatch_naming_the_result() {
    let (mut device, inventory) = device(&volt_var(), Adopts::Fails);
    let report = device.control(&inventory, &Curve::volt_var(&CATEGORY_B)).unwrap();
    let Some(Verification::Mismatch(m)) = &report.verification else { panic!("{report}") };
    assert_eq!(m[0].path, "AdptCrvRslt");
    assert_eq!(m[0].observed, [2]);
}

#[test]
fn a_device_that_resets_the_adopt_request_still_verifies() {
    let (mut device, inventory) = device(&volt_var(), Adopts::AndResets);
    let report = device.control(&inventory, &Curve::volt_var(&CATEGORY_B)).unwrap();
    assert!(report.is_verified(), "{report}");
}

#[test]
fn the_other_curve_functions_are_adopted_the_same_way() {
    let cases: [(u16, &[&str], Curve); 2] = [
        (706, &["V_SF", "DeptRef_SF", "RspTms_SF"], Curve::volt_watt(&[(106.0, 100.0), (110.0, 20.0)])),
        (
            712,
            &["W_SF", "DeptRef_SF"],
            Curve::watt_var(&[(-100.0, 44.0), (20.0, 0.0), (50.0, 0.0), (100.0, -44.0)]),
        ),
    ];
    for (id, scales, curve) in cases {
        let mut m = Model::blank_with(id, 40_002, 4).unwrap();
        for sf in scales {
            m.set(sf, 0).unwrap();
        }
        let (mut device, inventory) = device(&m, Adopts::AtOnce);
        let report = device.control(&inventory, &curve).unwrap();
        assert!(report.is_verified(), "{id}: {report}");
    }
}

#[test]
fn a_trip_curve_changes_one_curve_and_keeps_the_set_s_others() {
    for (id, trip, x) in [
        (707, Trip::LowVoltage, "V"),
        (708, Trip::HighVoltage, "V"),
        (709, Trip::LowFrequency, "Hz"),
        (710, Trip::HighFrequency, "Hz"),
    ] {
        let mut m = Model::blank_with(id, 40_002, 3).unwrap();
        m.set(if x == "V" { "V_SF" } else { "Hz_SF" }, -2).unwrap();
        m.set("Tms_SF", -2).unwrap();
        m.set("Crv[0].MayTrip.ActPt", 1).unwrap();
        m.set(&format!("Crv[0].MayTrip.Pt[0].{x}"), 50.0).unwrap();
        m.set("Crv[0].MayTrip.Pt[0].Tms", 2.0).unwrap();
        let (mut device, inventory) = device(&m, Adopts::AtOnce);

        let curve = Curve::trip(trip, TripKind::MustTrip, &[(45.0, 0.16), (60.0, 1.5)]);
        assert!(device.control(&inventory, &curve).unwrap().is_verified(), "{id}");
        let active = device.transport().current();
        assert_eq!(active.get(&format!("Crv[0].MustTrip.Pt[1].{x}")).unwrap().to_string(), "60.00");
        assert_eq!(active.get(&format!("Crv[0].MayTrip.Pt[0].{x}")).unwrap().to_string(), "50.00", "{id}");
    }
}

#[test]
fn a_frequency_droop_is_adopted_and_verified() {
    let mut m = Model::blank_with(711, 40_002, 3).unwrap();
    for sf in ["Db_SF", "K_SF", "RspTms_SF"] {
        m.set(sf, -3).unwrap();
    }
    let (mut device, inventory) = device(&m, Adopts::AtOnce);
    let droop = FrequencyDroop::symmetric(0.036, 0.05, 5.0).min_power(-100.0).revert_after(900);
    let report = device.control(&inventory, &droop).unwrap();
    assert!(report.is_verified(), "{report}");
    let active = device.transport().current();
    assert_eq!(active.get("Ctl[0].DbOf").unwrap().to_string(), "0.036");
    assert_eq!(active.get("RvrtTms").unwrap().to_string(), "900");
}

fn refusal(curve: &impl Control, model: &Model) -> String {
    match curve.plan(model) {
        Err(Error::Unrepresentable { point, reason, .. }) => format!("{point}: {reason}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn curves_the_device_cannot_take_are_refused_before_anything_is_sent() {
    let m = volt_var();
    let five = [(90.0, 44.0), (95.0, 20.0), (100.0, 0.0), (105.0, -20.0), (110.0, -44.0)];
    assert!(refusal(&Curve::volt_var(&five), &m).contains("supports 4"));
    assert!(refusal(&Curve::volt_var(&[]), &m).contains("at least one point"));
    assert!(refusal(&Curve::volt_var(&[(100.0, 0.0), (98.0, 0.0)]), &m).contains("strictly increase"));
    assert!(refusal(&Curve::volt_var(&[(f64::NAN, 0.0), (98.0, 0.0)]), &m).contains("strictly increase"));
    assert!(refusal(&Curve::volt_var(&CATEGORY_B).slot(1), &m).contains("read-only"));
    assert!(refusal(&Curve::volt_var(&CATEGORY_B).slot(5), &m).contains("does not exist"));

    let mut locked = volt_var();
    locked.set("Crv[1].ReadOnly", "R").unwrap();
    assert!(refusal(&Curve::volt_var(&CATEGORY_B), &locked).starts_with("Crv[1].ReadOnly"));

    let trip = Curve::trip(Trip::LowVoltage, TripKind::MustTrip, &[(50.0, 1.0)]).revert_after(60);
    let mut lv = Model::blank_with(707, 40_002, 2).unwrap();
    lv.set("V_SF", 0).unwrap();
    assert!(refusal(&trip, &lv).contains("no reversion"));

    assert!(
        refusal(
            &FrequencyDroop::symmetric(0.036, 0.05, 5.0).min_power(120.0),
            &Model::blank(711, 0).unwrap()
        )
        .starts_with("PMin")
    );
    assert!(matches!(Curve::volt_watt(&CATEGORY_B).plan(&m), Err(Error::Unsupported { .. })));
}

#[test]
fn a_released_curve_function_is_disabled() {
    let plan = Release::VoltVar.plan(&volt_var()).unwrap();
    assert_eq!(plan.steps().len(), 1);
    assert_eq!(plan.steps()[0].written()[0].path, "Ena");
    assert_eq!(plan.steps()[0].written()[0].value, "DISABLED");
}

#[test]
fn a_device_that_never_adopts_is_not_verified() {
    // A plain image stores the writes and adopts nothing: the result and the active curve
    // stay as they were, so acknowledged writes are not taken for an adopted curve.
    let mut device = Device::new(Image::sunspec(40_000, &[volt_var().words()]));
    let inventory = device.discover().unwrap();
    let report = device.control(&inventory, &Curve::volt_var(&CATEGORY_B)).unwrap();
    assert!(!report.is_verified() && !report.is_pending(), "{report}");
    let Some(Verification::Mismatch(m)) = &report.verification else { panic!("{report}") };
    assert_eq!(m[0].path, "AdptCrvRslt");
    assert!(m.iter().any(|m| m.path == "Crv[0].Pt[3].Var"));
}

#[test]
fn a_curve_longer_than_one_request_is_split_and_still_adopted() {
    let mut m = Model::blank_with(705, 40_002, 62).unwrap(); // 62 points: 124 registers
    for sf in ["V_SF", "DeptRef_SF", "RspTms_SF"] {
        m.set(sf, 0).unwrap();
    }
    let points: Vec<(f64, f64)> = (0..62).map(|i| (80.0 + f64::from(i), 0.0)).collect();
    let curve = Curve::volt_var(&points);
    let plan = curve.plan(&m).unwrap();
    assert!(plan.steps().iter().all(|s| s.words().len() <= sunspec_kit::MAX_WRITE));
    let (mut device, inventory) = device(&m, Adopts::AtOnce);
    assert!(device.control(&inventory, &curve).unwrap().is_verified());
}

#[test]
fn a_reversion_names_another_stored_curve_or_clears_an_old_timeout() {
    let mut m = Model::blank_with(705, 40_002, 3).unwrap();
    for (point, value) in [("NPt", 3), ("NCrv", 3), ("V_SF", 0), ("DeptRef_SF", 0), ("RvrtTms", 600)] {
        m.set(point, value).unwrap();
    }
    let curve = || Curve::volt_var(&[(95.0, 30.0), (105.0, -30.0)]);
    let written = |plan: &sunspec_kit::Plan, path: &str| {
        plan.steps()
            .iter()
            .flat_map(sunspec_kit::Step::written)
            .find(|w| w.path == path)
            .map(|w| w.words.clone())
    };
    let plan = curve().plan(&m).unwrap();
    assert_eq!(written(&plan, "RvrtTms"), Some(vec![0, 0]), "the old timeout would end the new curve");
    let plan = curve().revert_after(60).revert_to(3).plan(&m).unwrap();
    assert_eq!((written(&plan, "RvrtTms"), written(&plan, "RvrtCrv")), (Some(vec![0, 60]), Some(vec![3])));
    // Curve 0 and 4 do not exist; 2 is the one being replaced.
    for to in [0, 4, 2] {
        assert!(curve().revert_after(60).revert_to(to).plan(&m).is_err(), "{to}");
    }
}
