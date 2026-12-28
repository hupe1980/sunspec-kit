//! Curve controls (models 705–710, 712) and frequency droop (711): stored settings, adopted.
//!
//! A DER curve function keeps several stored curves. Curve 1 is the active one and read-only;
//! a client writes a stored curve and requests its adoption, and "the index value SHALL be
//! greater than one (1)", copying "the settings at the specified curve index … to the active
//! curve settings" (SunSpec DER Information Model Specification v1.0.1, SunSpec Alliance,
//! published 2025, curve management). Frequency droop (711) does the same with stored controls.
//!
//! A plan here writes the stored curve, which the device ignores until it is adopted, in as
//! few requests as its contiguous registers allow; then the reversion settings, the adopt
//! request and `Ena`. Every setting of the curve the caller does not name is the
//! device's active one, so adopting changes only what was asked. A re-read verifies that the
//! adoption COMPLETED and the active curve holds the planned registers.

use crate::control::{Control, reversion, unsupported};
use crate::error::Error;
use crate::model::Model;
use crate::write::{Expect, Input, Plan, Source};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// A trip model (707–710): must-trip, may-trip and momentary-cessation curves for one
/// protection function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trip {
    /// Low voltage (707): x is voltage in % of nominal.
    LowVoltage,
    /// High voltage (708): x is voltage in % of nominal.
    HighVoltage,
    /// Low frequency (709): x is frequency in Hz.
    LowFrequency,
    /// High frequency (710): x is frequency in Hz.
    HighFrequency,
}

/// Which curve of a trip model's curve set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TripKind {
    /// The DER must trip (cease to energize and disconnect) beyond the curve.
    MustTrip,
    /// The DER may trip.
    MayTrip,
    /// The DER must cease to energize, and resume when the condition clears.
    MomentaryCessation,
}

/// The quantity a percentage refers to: a curve's y values (`DeptRef`), or a
/// [`ReactivePower`](crate::ReactivePower) setpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reference {
    /// Maximum active power, `WMax`.
    WMax,
    /// Available active power (volt-watt).
    WAvailable,
    /// Maximum reactive power, `VarMax`.
    VarMax,
    /// Available reactive power.
    VarAvailable,
    /// Maximum apparent power, `VAMax`: IEEE 1547-2018 gives reactive power in % of the
    /// nameplate apparent power rating.
    VaMax,
}

impl Reference {
    const fn symbol(self) -> &'static str {
        match self {
            Self::WMax => "W_MAX_PCT",
            Self::WAvailable => "W_AVAL_PCT",
            Self::VarMax => "VAR_MAX_PCT",
            Self::VarAvailable => "VAR_AVAL_PCT",
            Self::VaMax => "VA_MAX_PCT",
        }
    }
}

/// A curve for one DER curve function, adopted as the active curve.
///
/// ```
/// use sunspec_kit::{Control, Curve, Model};
///
/// let mut model = Model::blank_with(705, 40_100, 3).unwrap(); // three stored curves
/// model.set("NPt", 4)?;
/// model.set("NCrv", 3)?;
/// model.set("V_SF", 0)?;
/// model.set("DeptRef_SF", 0)?;
///
/// // IEEE 1547-2018 category B defaults: volts in % of nominal, vars in % of VAMax.
/// let curve = Curve::volt_var(&[(92.0, 44.0), (98.0, 0.0), (102.0, 0.0), (108.0, -44.0)]);
/// let plan = curve.plan(&model)?;
/// let order: Vec<_> = plan.steps().iter().map(|s| s.written()[0].path.as_str()).collect();
/// // Curve 2 (its header, then its points), adopt it, enable.
/// assert_eq!(order, ["Crv[1].ActPt", "Crv[1].Pt[0].V", "AdptCrvReq", "Ena"]);
/// # Ok::<(), sunspec_kit::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    model: u16,
    kind: Option<TripKind>,
    points: Vec<(f64, f64)>,
    reference: Option<Reference>,
    slot: u16,
    response_time: Option<f64>,
    revert_after: Option<u32>,
    revert_to: Option<u16>,
}

impl Curve {
    fn new(model: u16, kind: Option<TripKind>, points: &[(f64, f64)], reference: Option<Reference>) -> Self {
        Self {
            model,
            kind,
            points: points.to_vec(),
            reference,
            slot: 2,
            response_time: None,
            revert_after: None,
            revert_to: None,
        }
    }

    /// Volt-var (705, IEEE 1547-2018 §5.3.3): `(volts in % of nominal, vars in % of VAMax)`,
    /// volts increasing. Positive vars inject (capacitive).
    pub fn volt_var(points: &[(f64, f64)]) -> Self {
        Self::new(705, None, points, Some(Reference::VaMax))
    }

    /// Volt-watt (706, IEEE 1547-2018 §5.4.2): `(volts in % of nominal, watts in % of WMax)`,
    /// volts increasing.
    pub fn volt_watt(points: &[(f64, f64)]) -> Self {
        Self::new(706, None, points, Some(Reference::WMax))
    }

    /// Watt-var (712, IEEE 1547-2018 §5.3.4): `(watts in % of WMax, vars in % of VAMax)`,
    /// watts increasing.
    pub fn watt_var(points: &[(f64, f64)]) -> Self {
        Self::new(712, None, points, Some(Reference::VaMax))
    }

    /// One curve of a trip model's set: `(volts in % of nominal or hertz, seconds)`. The set's
    /// other two curves stay as the device has them active.
    pub fn trip(trip: Trip, kind: TripKind, points: &[(f64, f64)]) -> Self {
        let model = match trip {
            Trip::LowVoltage => 707,
            Trip::HighVoltage => 708,
            Trip::LowFrequency => 709,
            Trip::HighFrequency => 710,
        };
        Self::new(model, Some(kind), points, None)
    }

    /// What y is a percentage of, when not the default: `VarMax` instead of `VaMax`, say.
    #[must_use]
    pub const fn relative_to(mut self, reference: Reference) -> Self {
        self.reference = Some(reference);
        self
    }

    /// The stored curve to write and adopt, 2 or higher (default 2; 1 is the active curve).
    #[must_use]
    pub const fn slot(mut self, index: u16) -> Self {
        self.slot = index;
        self
    }

    /// The open-loop response time in seconds (`RspTms`; not on trip curves).
    #[must_use]
    pub const fn response_time(mut self, seconds: f64) -> Self {
        self.response_time = Some(seconds);
        self
    }

    /// Revert after `seconds` unless renewed (`RvrtTms`; not on trip curves).
    #[must_use]
    pub const fn revert_after(mut self, seconds: u32) -> Self {
        self.revert_after = Some(seconds);
        self
    }

    /// The stored curve the device reverts to (`RvrtCrv`).
    #[must_use]
    pub const fn revert_to(mut self, index: u16) -> Self {
        self.revert_to = Some(index);
        self
    }
}

const fn names(model: u16) -> &'static [u16] {
    match model {
        705 => &[705],
        706 => &[706],
        707 => &[707],
        708 => &[708],
        709 => &[709],
        710 => &[710],
        _ => &[712],
    }
}

impl Control for Curve {
    fn name(&self) -> &'static str {
        match self.model {
            705 => "a volt-var curve",
            706 => "a volt-watt curve",
            712 => "a watt-var curve",
            _ => "a trip curve",
        }
    }

    fn models(&self) -> &'static [u16] {
        names(self.model)
    }

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        if model.id() != self.model {
            return Err(unsupported(self));
        }
        let refuse = |point: &str, reason: String| Error::Unrepresentable {
            model: model.id(),
            point: point.into(),
            reason,
        };
        let n = self.points.len();
        if n == 0 {
            return Err(refuse("ActPt", "a curve needs at least one point".into()));
        }
        if let Some(max) = model.get("NPt").ok().and_then(|v| v.as_decimal()) {
            if i128::try_from(n).unwrap_or(i128::MAX) > max.mantissa() {
                return Err(refuse("NPt", format!("{n} points, the device supports {max}")));
            }
        }
        if self.kind.is_none() && self.points.windows(2).any(|w| !matches!(w, [a, b] if a.0 < b.0)) {
            return Err(refuse("Pt", "x values must strictly increase".into()));
        }
        let (prefix, x, y) = match (self.model, self.kind) {
            (707 | 708, Some(k)) => (trip_group(k), "V", "Tms"),
            (709 | 710, Some(k)) => (trip_group(k), "Hz", "Tms"),
            (706, _) => ("", "V", "W"),
            (712, _) => ("", "W", "Var"),
            _ => ("", "V", "Var"),
        };
        let mut settings: Vec<(String, Input<'_>)> = Vec::new();
        settings.push((format!("{prefix}ActPt"), u32::try_from(n).unwrap_or(u32::MAX).into()));
        if let Some(r) = self.reference {
            settings.push(("DeptRef".into(), r.symbol().into()));
        }
        if let Some(t) = self.response_time {
            settings.push(("RspTms".into(), t.into()));
        }
        for (i, (vx, vy)) in self.points.iter().enumerate() {
            settings.push((format!("{prefix}Pt[{i}].{x}"), (*vx).into()));
            settings.push((format!("{prefix}Pt[{i}].{y}"), (*vy).into()));
        }
        let mut top: Vec<(&str, Input<'_>)> = Vec::new();
        if self.kind.is_some() && (self.revert_after.is_some() || self.revert_to.is_some()) {
            return Err(refuse("RvrtTms", "trip curves have no reversion".into()));
        }
        if self.kind.is_none() {
            top = revert(model, CURVE, self.slot, self.revert_after, self.revert_to)?;
        }
        let stored = if self.kind.is_some() { TRIP } else { CURVE };
        adopt(model, stored, self.slot, &settings, top)
    }
}

const fn trip_group(kind: TripKind) -> &'static str {
    match kind {
        TripKind::MustTrip => "MustTrip.",
        TripKind::MayTrip => "MayTrip.",
        TripKind::MomentaryCessation => "MomCess.",
    }
}

/// Frequency droop (711; IEEE 1547-2018 frequency-droop settings): deadbands, droops and
/// response time, written to a stored control and adopted.
///
/// ```
/// use sunspec_kit::{Control, FrequencyDroop, Model};
///
/// let mut model = Model::blank_with(711, 40_100, 2).unwrap();
/// for sf in ["Db_SF", "K_SF", "RspTms_SF"] {
///     model.set(sf, -3)?;
/// }
/// // IEEE 1547-2018 defaults: 0.036 Hz deadband, 5 % droop, 5 s response.
/// let plan = FrequencyDroop::symmetric(0.036, 0.05, 5.0).plan(&model)?;
/// assert_eq!(plan.steps().len(), 3); // control 2 in one request, AdptCtlReq, Ena
/// # Ok::<(), sunspec_kit::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrequencyDroop {
    /// Over-frequency deadband in Hz (`DbOf`).
    pub deadband_over: f64,
    /// Under-frequency deadband in Hz (`DbUf`).
    pub deadband_under: f64,
    /// Over-frequency droop, per-unit frequency change for a per-unit power change (`KOf`).
    pub droop_over: f64,
    /// Under-frequency droop (`KUf`).
    pub droop_under: f64,
    /// Open-loop response time in seconds (`RspTms`).
    pub response_time: f64,
    min_power: Option<f64>,
    slot: u16,
    revert_after: Option<u32>,
    revert_to: Option<u16>,
}

impl FrequencyDroop {
    /// The same deadband and droop for over- and under-frequency.
    pub const fn symmetric(deadband: f64, droop: f64, response_time: f64) -> Self {
        Self::new(deadband, deadband, droop, droop, response_time)
    }

    /// Separate deadbands and droops for over- and under-frequency.
    pub const fn new(
        deadband_over: f64,
        deadband_under: f64,
        droop_over: f64,
        droop_under: f64,
        response_time: f64,
    ) -> Self {
        Self {
            deadband_over,
            deadband_under,
            droop_over,
            droop_under,
            response_time,
            min_power: None,
            slot: 2,
            revert_after: None,
            revert_to: None,
        }
    }

    /// The minimum active power in % of the rating, −100..=100 (`PMin`).
    #[must_use]
    pub const fn min_power(mut self, percent: f64) -> Self {
        self.min_power = Some(percent);
        self
    }

    /// The stored control to write and adopt, 2 or higher (default 2).
    #[must_use]
    pub const fn slot(mut self, index: u16) -> Self {
        self.slot = index;
        self
    }

    /// Revert after `seconds` unless renewed (`RvrtTms`).
    #[must_use]
    pub const fn revert_after(mut self, seconds: u32) -> Self {
        self.revert_after = Some(seconds);
        self
    }

    /// The stored control the device reverts to (`RvrtCtl`).
    #[must_use]
    pub const fn revert_to(mut self, index: u16) -> Self {
        self.revert_to = Some(index);
        self
    }
}

impl Control for FrequencyDroop {
    fn name(&self) -> &'static str {
        "a frequency droop"
    }

    fn models(&self) -> &'static [u16] {
        &[711]
    }

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        if model.id() != 711 {
            return Err(unsupported(self));
        }
        if let Some(p) = self.min_power.filter(|p| !(-100.0..=100.0).contains(p)) {
            return Err(Error::Unrepresentable {
                model: 711,
                point: "PMin".into(),
                reason: format!("PMin is −100..=100 %, not {p}"),
            });
        }
        let mut settings: Vec<(String, Input<'_>)> = alloc::vec![
            ("DbOf".into(), self.deadband_over.into()),
            ("DbUf".into(), self.deadband_under.into()),
            ("KOf".into(), self.droop_over.into()),
            ("KUf".into(), self.droop_under.into()),
            ("RspTms".into(), self.response_time.into()),
        ];
        if let Some(p) = self.min_power {
            settings.push(("PMin".into(), p.into()));
        }
        let top = revert(model, DROOP, self.slot, self.revert_after, self.revert_to)?;
        adopt(model, DROOP, self.slot, &settings, top)
    }
}

/// How a model stores and adopts settings.
#[derive(Clone, Copy)]
struct Stored {
    group: &'static str,
    count: &'static str,
    request: &'static str,
    result: &'static str,
    revert: &'static str,
}

const CURVE: Stored =
    Stored { group: "Crv", count: "NCrv", request: "AdptCrvReq", result: "AdptCrvRslt", revert: "RvrtCrv" };
const TRIP: Stored = Stored {
    group: "Crv",
    count: "NCrvSet",
    request: "AdptCrvReq",
    result: "AdptCrvRslt",
    revert: "RvrtCrv",
};
const DROOP: Stored =
    Stored { group: "Ctl", count: "NCtl", request: "AdptCtlReq", result: "AdptCtlRslt", revert: "RvrtCtl" };

/// The reversion settings: the time, 0 when an earlier control left one, and the stored set.
fn revert(
    model: &Model,
    s: Stored,
    slot: u16,
    after: Option<u32>,
    to: Option<u16>,
) -> Result<Vec<(&'static str, Input<'static>)>, Error> {
    let mut top = Vec::new();
    if let Some(t) = reversion(model, "RvrtTms", after) {
        top.push(("RvrtTms", t));
    }
    if let Some(to) = to {
        let stored =
            model.get(s.count).ok().and_then(|v| v.as_decimal()).map(crate::value::Decimal::mantissa);
        let problem = if to == 0 || stored.is_some_and(|n| i128::from(to) > n) {
            Some("does not exist")
        } else if to == slot {
            Some("is the one being replaced: reverting to it changes nothing")
        } else {
            None
        };
        if let Some(problem) = problem {
            return Err(Error::Unrepresentable {
                model: model.id(),
                point: s.revert.into(),
                reason: format!("{} {to} {problem}", s.group),
            });
        }
        top.push((s.revert, u32::from(to).into()));
    }
    Ok(top)
}

/// Write stored set `slot` with the active set's writable registers and `settings` (paths
/// relative to the set), then `top` (reversion), the adopt request and `Ena`.
fn adopt(
    model: &Model,
    s: Stored,
    slot: u16,
    settings: &[(String, Input<'_>)],
    top: Vec<(&str, Input<'_>)>,
) -> Result<Plan, Error> {
    let refuse = |point: &str, reason: String| Error::Unrepresentable {
        model: model.id(),
        point: point.into(),
        reason,
    };
    if slot < 2 {
        return Err(refuse(
            s.request,
            format!("{} 1 is the active set and read-only; adopt from 2 or higher", s.group),
        ));
    }
    if let Some(n) = model.get(s.count).ok().and_then(|v| v.as_decimal()) {
        if i128::from(slot) > n.mantissa() {
            return Err(refuse(s.count, format!("{} {slot} does not exist: the device stores {n}", s.group)));
        }
    }
    let active = model.group(s.group, 0)?;
    let target = model.group(s.group, slot - 1)?;
    if let Some(e) = target.get("ReadOnly").ok().and_then(|v| v.as_enum()) {
        if e.value() == 1 {
            return Err(refuse(
                &format!("{}[{}].ReadOnly", s.group, slot - 1),
                "the stored set is read-only".into(),
            ));
        }
    }
    // Every writable register of the slot, in register order: the caller's setting, else the
    // active set's, so adopting changes only what the caller asked. Registers are copied, never
    // decoded into numbers; a not-implemented active value is left alone, as a device may refuse
    // it as a written value.
    let (from, to) = (active.address(), target.address());
    let (at, active_at) = (format!("{}[{}].", s.group, slot - 1), format!("{}[0].", s.group));
    for (rel, _) in settings {
        model.point(&format!("{at}{rel}"))?;
    }
    let span = u16::try_from(target.span().map_or(0, <[u16]>::len)).unwrap_or(u16::MAX);
    let mut sources: Vec<(String, Source<'_>)> = Vec::new();
    for p in model.points().filter(|p| p.def().writable && p.address() >= to && p.address() - to < span) {
        let path = p.path();
        let rel = path.strip_prefix(&at).unwrap_or(&path);
        if let Some((_, input)) = settings.iter().find(|(r, _)| r == rel) {
            sources.push((path.clone(), Source::Set(*input)));
        } else if let Ok(kept) = model.point(&format!("{active_at}{rel}")) {
            if let (Ok(value), Some(raw)) = (kept.value(), kept.raw()) {
                sources.push((path.clone(), Source::Keep(raw.to_vec(), value.to_string())));
            }
        }
    }
    let stored = model.plan_sources(sources.iter().map(|(p, v)| (p.as_str(), v.clone())))?;
    // What adoption must show: the active set holding every register written to the slot.
    let expect = stored
        .steps()
        .iter()
        .flat_map(crate::write::Step::written)
        .map(|w| Expect {
            path: w.path.replacen(&at, &active_at, 1),
            address: from + (w.address - to),
            words: w.words.clone(),
        })
        .collect();
    let result = model.point(s.result)?;
    let mut plan = stored;
    if !top.is_empty() {
        plan = plan.then(model.plan(top)?)?;
    }
    plan.then(model.write(s.request, u32::from(slot))?.into_command())?
        .then(model.write("Ena", "ENABLED")?)
        .map(|p| p.expecting(expect, Some((result.path(), result.address()))))
}
