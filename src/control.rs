//! Typed DER controls: the common requests, ordered and checked.
//!
//! Ordering follows the SunSpec DER Information Model Specification v1.2 (SunSpec Alliance,
//! 2024): a setting written while its function is disabled has no effect, and once enabled,
//! changes apply without enabling again (§3.3); any setting update or re-enable restarts the
//! reversion timer (§3.2). So a control writes its setpoint, then its reversion settings, then
//! the reversion time, then the enable — which is a request of its own, because model 704 places
//! it *before* the setpoint and one request would write it first. Model 123 (legacy immediate
//! controls) takes the same order.
//!
//! A control says all it means: without `revert_after` it lasts until it is changed, so a
//! timeout an earlier control left behind is set to 0, "no reversion" (§3.2).
//!
//! These controls set registers. Whether the device acts on them, and whether doing so meets a
//! grid code, is outside what register agreement can show.

use crate::curve::Reference;
use crate::error::Error;
use crate::model::Model;
use crate::write::{Input, Plan};
use alloc::vec::Vec;

/// A typed control: which models it uses, and how it becomes a [`Plan`].
pub trait Control {
    /// The control's name, for errors.
    fn name(&self) -> &'static str;
    /// The models it can use, in order of preference.
    fn models(&self) -> &'static [u16];

    /// The plan for one model instance, which must be one of [`models`](Self::models).
    ///
    /// # Errors
    ///
    /// [`Error::Unsupported`] for another model, and the refusals of [`Model::plan`].
    fn plan(&self, model: &Model) -> Result<Plan, Error>;
}

/// Limit active power to a percentage of the device's maximum (`WMaxLimPct`).
///
/// ```
/// use sunspec_kit::{Control, Model, PowerLimit};
///
/// let mut model = Model::blank(704, 40_100).unwrap();
/// model.set("WMaxLimPct_SF", -2)?;
/// let plan = PowerLimit::percent(60.0).revert_after(900).plan(&model)?;
/// let order: Vec<_> = plan.steps().iter().map(|s| s.written()[0].path.as_str()).collect();
/// assert_eq!(order, ["WMaxLimPct", "WMaxLimPctRvrtTms", "WMaxLimPctEna"]);
/// # Ok::<(), sunspec_kit::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerLimit {
    percent: f64,
    revert_after: Option<u32>,
    revert_to: Option<f64>,
}

impl PowerLimit {
    /// A limit of `percent` (0..=100) of the device's maximum active power, rounded down to what
    /// the device's scale factor can express: never above the limit asked for.
    pub const fn percent(percent: f64) -> Self {
        Self { percent, revert_after: None, revert_to: None }
    }

    /// Revert after `seconds` unless renewed: a failsafe against a controller that goes away.
    #[must_use]
    pub const fn revert_after(mut self, seconds: u32) -> Self {
        self.revert_after = Some(seconds);
        self
    }

    /// The limit to revert to (model 704 only); without it the limit ends when the timer does.
    #[must_use]
    pub const fn revert_to(mut self, percent: f64) -> Self {
        self.revert_to = Some(percent);
        self
    }
}

fn percent(model: &Model, point: &str, value: f64) -> Result<(), Error> {
    if (0.0..=100.0).contains(&value) {
        Ok(())
    } else {
        Err(Error::Unrepresentable {
            model: model.id(),
            point: point.into(),
            reason: alloc::format!("a limit is 0..=100 %, not {value}"),
        })
    }
}

/// The reversion time to write to `point`: `after`, or 0 when an earlier control left one.
pub(crate) fn reversion(model: &Model, point: &str, after: Option<u32>) -> Option<Input<'static>> {
    if let Some(seconds) = after {
        return Some(seconds.into());
    }
    let stale = model.get(point).ok()?.as_decimal()?.mantissa() != 0;
    stale.then_some(Input::from(0u32))
}

/// Whether to write `point`, the enable of the settings to revert to: to enable it when the
/// control names them, to disable it when an earlier control left it enabled and the timer runs.
fn revert_enable(model: &Model, point: &str, named: bool, timer: bool) -> Option<Input<'static>> {
    let enabled = || model.get(point).ok().and_then(|v| v.as_enum()).is_some_and(|e| e.value() == 1);
    if named { Some("ENABLED".into()) } else { (timer && enabled()).then_some("DISABLED".into()) }
}

pub(crate) fn unsupported<C: Control + ?Sized>(control: &C) -> Error {
    Error::Unsupported { control: control.name(), models: control.models() }
}

impl Control for PowerLimit {
    fn name(&self) -> &'static str {
        "a power limit"
    }

    fn models(&self) -> &'static [u16] {
        &[704, 123]
    }

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        percent(model, "WMaxLimPct", self.percent)?;
        let mut steps: Vec<(&str, Input<'_>)> = Vec::new();
        match model.id() {
            704 => {
                steps.push(("WMaxLimPct", model.at_most("WMaxLimPct", self.percent)?));
                if let Some(to) = self.revert_to {
                    percent(model, "WMaxLimPctRvrt", to)?;
                    steps.push(("WMaxLimPctRvrt", model.at_most("WMaxLimPctRvrt", to)?));
                }
                let (named, timer) = (self.revert_to.is_some(), self.revert_after.is_some());
                if let Some(e) = revert_enable(model, "WMaxLimPctEnaRvrt", named, timer) {
                    steps.push(("WMaxLimPctEnaRvrt", e));
                }
                if let Some(t) = reversion(model, "WMaxLimPctRvrtTms", self.revert_after) {
                    steps.push(("WMaxLimPctRvrtTms", t));
                }
                steps.push(("WMaxLimPctEna", "ENABLED".into()));
            }
            123 => {
                if self.revert_to.is_some() {
                    return Err(Error::Unrepresentable {
                        model: 123,
                        point: "WMaxLimPct".into(),
                        reason: "model 123 has no reversion value; use revert_after".into(),
                    });
                }
                steps.push(("WMaxLimPct", model.at_most("WMaxLimPct", self.percent)?));
                if let Some(t) = reversion(model, "WMaxLimPct_RvrtTms", self.revert_after) {
                    steps.push(("WMaxLimPct_RvrtTms", t));
                }
                steps.push(("WMaxLim_Ena", "ENABLED".into()));
            }
            _ => return Err(unsupported(self)),
        }
        model.plan(steps)
    }
}

/// Set active power in watts (model 704 `WSet`, mode `WATTS`): positive discharges a battery
/// or exports, negative charges or imports, as the DER model defines it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerSetpoint {
    watts: f64,
    revert_after: Option<u32>,
    revert_to: Option<f64>,
}

impl PowerSetpoint {
    /// A setpoint of `watts`.
    pub const fn watts(watts: f64) -> Self {
        Self { watts, revert_after: None, revert_to: None }
    }

    /// Revert after `seconds` unless renewed.
    #[must_use]
    pub const fn revert_after(mut self, seconds: u32) -> Self {
        self.revert_after = Some(seconds);
        self
    }

    /// The setpoint to revert to.
    #[must_use]
    pub const fn revert_to(mut self, watts: f64) -> Self {
        self.revert_to = Some(watts);
        self
    }
}

impl Control for PowerSetpoint {
    fn name(&self) -> &'static str {
        "an active power setpoint"
    }

    fn models(&self) -> &'static [u16] {
        &[704]
    }

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        if model.id() != 704 {
            return Err(unsupported(self));
        }
        let mut steps: Vec<(&str, Input<'_>)> =
            alloc::vec![("WSetMod", "WATTS".into()), ("WSet", self.watts.into())];
        if let Some(to) = self.revert_to {
            steps.push(("WSetRvrt", to.into()));
        }
        let (named, timer) = (self.revert_to.is_some(), self.revert_after.is_some());
        if let Some(e) = revert_enable(model, "WSetEnaRvrt", named, timer) {
            steps.push(("WSetEnaRvrt", e));
        }
        if let Some(t) = reversion(model, "WSetRvrtTms", self.revert_after) {
            steps.push(("WSetRvrtTms", t));
        }
        steps.push(("WSetEna", "ENABLED".into()));
        model.plan(steps)
    }
}

/// Which way a device exchanges reactive power at a fixed power factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Excitation {
    /// Over-excited (`OVER_EXCITED`): the device injects reactive power, as a capacitor does.
    Over,
    /// Under-excited (`UNDER_EXCITED`): the device absorbs reactive power, as an inductor does.
    Under,
}

impl Excitation {
    const fn symbol(self) -> &'static str {
        match self {
            Self::Over => "OVER_EXCITED",
            Self::Under => "UNDER_EXCITED",
        }
    }
}

/// Hold a constant power factor (model 704 `PFWInj`, `PFWAbs`; IEEE 1547-2018 §5.3.2). The
/// factor and its excitation are written in one request, as a `sync` group requires.
///
/// ```
/// use sunspec_kit::{Control, Excitation, Model, PowerFactor};
///
/// let mut model = Model::blank(704, 40_100).unwrap();
/// model.set("PF_SF", -3)?;
/// let plan = PowerFactor::injecting(0.95, Excitation::Under).plan(&model)?;
/// assert_eq!(plan.steps()[0].words(), [950, 1]); // PFWInj.PF, PFWInj.Ext
/// # Ok::<(), sunspec_kit::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerFactor {
    absorbing: bool,
    factor: f64,
    excitation: Excitation,
    revert_after: Option<u32>,
    revert_to: Option<(f64, Excitation)>,
}

impl PowerFactor {
    const fn new(absorbing: bool, factor: f64, excitation: Excitation) -> Self {
        Self { absorbing, factor, excitation, revert_after: None, revert_to: None }
    }

    /// The power factor (above 0, up to 1) while the device injects active power.
    pub const fn injecting(factor: f64, excitation: Excitation) -> Self {
        Self::new(false, factor, excitation)
    }

    /// The power factor (above 0, up to 1) while the device absorbs active power.
    pub const fn absorbing(factor: f64, excitation: Excitation) -> Self {
        Self::new(true, factor, excitation)
    }

    /// Revert after `seconds` unless renewed.
    #[must_use]
    pub const fn revert_after(mut self, seconds: u32) -> Self {
        self.revert_after = Some(seconds);
        self
    }

    /// The power factor to revert to.
    #[must_use]
    pub const fn revert_to(mut self, factor: f64, excitation: Excitation) -> Self {
        self.revert_to = Some((factor, excitation));
        self
    }
}

impl Control for PowerFactor {
    fn name(&self) -> &'static str {
        "a power factor"
    }

    fn models(&self) -> &'static [u16] {
        &[704]
    }

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        if model.id() != 704 {
            return Err(unsupported(self));
        }
        let [pf, ext, pf_to, ext_to, ena_to, tms, ena] = if self.absorbing {
            [
                "PFWAbs.PF",
                "PFWAbs.Ext",
                "PFWAbsRvrt.PF",
                "PFWAbsRvrt.Ext",
                "PFWAbsEnaRvrt",
                "PFWAbsRvrtTms",
                "PFWAbsEna",
            ]
        } else {
            [
                "PFWInj.PF",
                "PFWInj.Ext",
                "PFWInjRvrt.PF",
                "PFWInjRvrt.Ext",
                "PFWInjEnaRvrt",
                "PFWInjRvrtTms",
                "PFWInjEna",
            ]
        };
        let refuse = |point: &str, factor: f64| Error::Unrepresentable {
            model: 704,
            point: point.into(),
            reason: alloc::format!("a power factor is above 0 and at most 1, not {factor}"),
        };
        let mut steps: Vec<(&str, Input<'_>)> = Vec::new();
        for (point, ext, factor, excitation) in [(pf, ext, self.factor, self.excitation)]
            .into_iter()
            .chain(self.revert_to.map(|(f, e)| (pf_to, ext_to, f, e)))
        {
            if !(factor > 0.0 && factor <= 1.0) {
                return Err(refuse(point, factor));
            }
            steps.push((point, factor.into()));
            steps.push((ext, excitation.symbol().into()));
        }
        let (named, timer) = (self.revert_to.is_some(), self.revert_after.is_some());
        if let Some(e) = revert_enable(model, ena_to, named, timer) {
            steps.push((ena_to, e));
        }
        if let Some(t) = reversion(model, tms, self.revert_after) {
            steps.push((tms, t));
        }
        steps.push((ena, "ENABLED".into()));
        model.plan(steps)
    }
}

/// Set reactive power (model 704 `VarSet`, `VarSetPct`; IEEE 1547-2018 §5.3.5): positive injects
/// (over-excited), negative absorbs.
///
/// ```
/// use sunspec_kit::{Control, Model, ReactivePower, Reference};
///
/// let mut model = Model::blank(704, 40_100).unwrap();
/// model.set("VarSetPct_SF", 0)?;
/// let plan = ReactivePower::percent(-30.0, Reference::VarMax).plan(&model)?;
/// let order: Vec<_> = plan.steps().iter().map(|s| s.written()[0].path.as_str()).collect();
/// assert_eq!(order, ["VarSetMod", "VarSetPct", "VarSetEna"]);
/// # Ok::<(), sunspec_kit::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReactivePower {
    value: f64,
    /// `None`: `value` is in vars.
    reference: Option<Reference>,
    revert_after: Option<u32>,
    revert_to: Option<f64>,
}

impl ReactivePower {
    /// A setpoint of `vars`.
    pub const fn vars(vars: f64) -> Self {
        Self { value: vars, reference: None, revert_after: None, revert_to: None }
    }

    /// A setpoint of `percent` (−100..=100) of `reference`; model 704 has no mode for
    /// [`Reference::WAvailable`].
    pub const fn percent(percent: f64, reference: Reference) -> Self {
        Self { value: percent, reference: Some(reference), revert_after: None, revert_to: None }
    }

    /// Revert after `seconds` unless renewed.
    #[must_use]
    pub const fn revert_after(mut self, seconds: u32) -> Self {
        self.revert_after = Some(seconds);
        self
    }

    /// The setpoint to revert to, in the unit of the setpoint.
    #[must_use]
    pub const fn revert_to(mut self, value: f64) -> Self {
        self.revert_to = Some(value);
        self
    }
}

impl Control for ReactivePower {
    fn name(&self) -> &'static str {
        "a reactive power setpoint"
    }

    fn models(&self) -> &'static [u16] {
        &[704]
    }

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        if model.id() != 704 {
            return Err(unsupported(self));
        }
        let refuse = |point: &str, reason| Error::Unrepresentable { model: 704, point: point.into(), reason };
        let (mode, set, to) = match self.reference {
            None => ("VARS", "VarSet", "VarSetRvrt"),
            Some(r) => {
                let mode = match r {
                    Reference::WMax => "W_MAX_PCT",
                    Reference::VarMax => "VAR_MAX_PCT",
                    Reference::VarAvailable => "VAR_AVAIL_PCT",
                    Reference::VaMax => "VA_MAX_PCT",
                    Reference::WAvailable => {
                        return Err(refuse("VarSetMod", "no mode relative to available active power".into()));
                    }
                };
                (mode, "VarSetPct", "VarSetPctRvrt")
            }
        };
        let mut steps: Vec<(&str, Input<'_>)> = alloc::vec![("VarSetMod", mode.into())];
        for (point, value) in [(set, self.value)].into_iter().chain(self.revert_to.map(|v| (to, v))) {
            if self.reference.is_some() && !(-100.0..=100.0).contains(&value) {
                return Err(refuse(point, alloc::format!("a percentage is -100..=100, not {value}")));
            }
            steps.push((point, value.into()));
        }
        let (named, timer) = (self.revert_to.is_some(), self.revert_after.is_some());
        if let Some(e) = revert_enable(model, "VarSetEnaRvrt", named, timer) {
            steps.push(("VarSetEnaRvrt", e));
        }
        if let Some(t) = reversion(model, "VarSetRvrtTms", self.revert_after) {
            steps.push(("VarSetRvrtTms", t));
        }
        steps.push(("VarSetEna", "ENABLED".into()));
        model.plan(steps)
    }
}

/// Take a device off the grid, or let it back.
///
/// On model 703 this is *permit service* (`ES`): disabled, the device "SHALL cease to energize
/// and trip"; enabled, it returns by its enter-service settings and delays (SunSpec DER
/// Information Model Specification v1.2 §4.3). On model 123 it is the `Conn` switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    /// Permit service (703 `ES` ENABLED), or connect (123 `Conn` CONNECT).
    Connect,
    /// Cease to energize and trip (703 `ES` DISABLED), or disconnect (123 `Conn` DISCONNECT).
    Disconnect,
}

impl Control for Connection {
    fn name(&self) -> &'static str {
        "a connection control"
    }

    fn models(&self) -> &'static [u16] {
        &[703, 123]
    }

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        let connect = *self == Self::Connect;
        match model.id() {
            703 => model.write("ES", if connect { "ENABLED" } else { "DISABLED" }),
            123 => {
                // `Conn` acts when written: a stale timeout is cleared before it.
                let mut steps: Vec<(&str, Input<'_>)> = Vec::new();
                if let Some(t) = reversion(model, "Conn_RvrtTms", None) {
                    steps.push(("Conn_RvrtTms", t));
                }
                steps.push(("Conn", if connect { "CONNECT" } else { "DISCONNECT" }.into()));
                model.plan(steps)
            }
            _ => Err(unsupported(self)),
        }
    }
}

/// Disable a control function: the device returns to its own behaviour.
///
/// Trip curves (707–710) have no release: they are protection settings, changed by adopting
/// another curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Release {
    /// The power limit (704 `WMaxLimPctEna`, 123 `WMaxLim_Ena`).
    PowerLimit,
    /// The active power setpoint (704 `WSetEna`).
    PowerSetpoint,
    /// The power factor while injecting (704 `PFWInjEna`).
    PowerFactorInjecting,
    /// The power factor while absorbing (704 `PFWAbsEna`).
    PowerFactorAbsorbing,
    /// The reactive power setpoint (704 `VarSetEna`).
    ReactivePower,
    /// Volt-var (705 `Ena`).
    VoltVar,
    /// Volt-watt (706 `Ena`).
    VoltWatt,
    /// Frequency droop (711 `Ena`).
    FrequencyDroop,
    /// Watt-var (712 `Ena`).
    WattVar,
    /// The charge and discharge limits (124 `StorCtl_Mod` = 0).
    StorageLimit,
}

impl Control for Release {
    fn name(&self) -> &'static str {
        "a release"
    }

    fn models(&self) -> &'static [u16] {
        match self {
            Self::PowerLimit => &[704, 123],
            Self::PowerSetpoint
            | Self::PowerFactorInjecting
            | Self::PowerFactorAbsorbing
            | Self::ReactivePower => &[704],
            Self::VoltVar => &[705],
            Self::VoltWatt => &[706],
            Self::FrequencyDroop => &[711],
            Self::WattVar => &[712],
            Self::StorageLimit => &[124],
        }
    }

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        match (self, model.id()) {
            (Self::PowerLimit, 704) => model.write("WMaxLimPctEna", "DISABLED"),
            (Self::PowerLimit, 123) => model.write("WMaxLim_Ena", "DISABLED"),
            (Self::PowerSetpoint, 704) => model.write("WSetEna", "DISABLED"),
            (Self::PowerFactorInjecting, 704) => model.write("PFWInjEna", "DISABLED"),
            (Self::PowerFactorAbsorbing, 704) => model.write("PFWAbsEna", "DISABLED"),
            (Self::ReactivePower, 704) => model.write("VarSetEna", "DISABLED"),
            (Self::VoltVar, 705)
            | (Self::VoltWatt, 706)
            | (Self::FrequencyDroop, 711)
            | (Self::WattVar, 712) => model.write("Ena", "DISABLED"),
            (Self::StorageLimit, 124) => model.write("StorCtl_Mod", 0u32),
            _ => Err(unsupported(self)),
        }
    }
}
