//! Storage controls: charge and discharge limits (model 124) and the reserve band (802, 124).
//!
//! Charging and discharging at a set power is [`PowerSetpoint`](crate::PowerSetpoint) on model
//! 704 (negative charges). Model 124, the storage model many field devices publish, limits
//! the rates instead: `InWRte` and `OutWRte` in % of the maximum rates, made active by the
//! `StorCtl_Mod` bits, CHARGE (0) and DISCHARGE (1). A plan writes the rates, then the
//! reversion time, then `StorCtl_Mod` last, as it enables them (model 124 definition,
//! sunspec/models). The battery model 802 bounds the reserve by `SoCMin` and `SoCMax`.

use crate::control::{Control, reversion, unsupported};
use crate::error::Error;
use crate::model::Model;
use crate::write::{Input, Plan};
use alloc::format;
use alloc::vec::Vec;

/// Charge and discharge rate limits in % of the maximum rates (model 124).
///
/// A limit not set is lifted: `StorCtl_Mod` gets only the bits of the limits set. Rates are
/// rounded toward zero, to what the device's scale factor can express.
///
/// ```
/// use sunspec_kit::{Control, Model, StorageLimit};
///
/// let mut model = Model::blank(124, 40_100).unwrap();
/// model.set("InOutWRte_SF", 0)?;
/// let plan = StorageLimit::charge(50.0).with_discharge(100.0).revert_after(900).plan(&model)?;
/// let order: Vec<_> = plan.steps().iter().map(|s| s.written()[0].path.as_str()).collect();
/// assert_eq!(order, ["InWRte", "OutWRte", "InOutWRte_RvrtTms", "StorCtl_Mod"]);
/// # Ok::<(), sunspec_kit::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StorageLimit {
    charge: Option<f64>,
    discharge: Option<f64>,
    revert_after: Option<u32>,
}

impl StorageLimit {
    /// Limit charging to `percent` of the maximum charge rate (`InWRte`), −100..=100. A
    /// negative rate is defined by the vendor (forced discharging or charging, on some devices).
    pub const fn charge(percent: f64) -> Self {
        Self { charge: Some(percent), discharge: None, revert_after: None }
    }

    /// Limit discharging to `percent` of the maximum discharge rate (`OutWRte`).
    pub const fn discharge(percent: f64) -> Self {
        Self { charge: None, discharge: Some(percent), revert_after: None }
    }

    /// Also limit charging.
    #[must_use]
    pub const fn with_charge(mut self, percent: f64) -> Self {
        self.charge = Some(percent);
        self
    }

    /// Also limit discharging.
    #[must_use]
    pub const fn with_discharge(mut self, percent: f64) -> Self {
        self.discharge = Some(percent);
        self
    }

    /// Revert after `seconds` unless renewed (`InOutWRte_RvrtTms`, up to 65534).
    #[must_use]
    pub const fn revert_after(mut self, seconds: u32) -> Self {
        self.revert_after = Some(seconds);
        self
    }
}

fn percent(model: &Model, point: &str, value: f64, lo: f64) -> Result<(), Error> {
    if (lo..=100.0).contains(&value) {
        Ok(())
    } else {
        Err(Error::Unrepresentable {
            model: model.id(),
            point: point.into(),
            reason: format!("{point} is {lo}..=100 %, not {value}"),
        })
    }
}

impl Control for StorageLimit {
    fn name(&self) -> &'static str {
        "a storage limit"
    }

    fn models(&self) -> &'static [u16] {
        &[124]
    }

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        if model.id() != 124 {
            return Err(unsupported(self));
        }
        let mut steps: Vec<(&str, Input<'_>)> = Vec::new();
        let mut bits = 0u32;
        if let Some(c) = self.charge {
            percent(model, "InWRte", c, -100.0)?;
            steps.push(("InWRte", model.at_most("InWRte", c)?));
            bits |= 1;
        }
        if let Some(d) = self.discharge {
            percent(model, "OutWRte", d, -100.0)?;
            steps.push(("OutWRte", model.at_most("OutWRte", d)?));
            bits |= 2;
        }
        if let Some(t) = reversion(model, "InOutWRte_RvrtTms", self.revert_after) {
            steps.push(("InOutWRte_RvrtTms", t));
        }
        steps.push(("StorCtl_Mod", bits.into()));
        model.plan(steps)
    }
}

/// The state-of-charge band the battery keeps in reserve, in % (802 `SoCRsvMin`,
/// `SocRsvMax`; 124 `MinRsvPct`, minimum only).
///
/// ```
/// use sunspec_kit::{BatteryReserve, Control, Model};
///
/// let mut model = Model::blank(802, 40_100).unwrap();
/// model.set("SoC_SF", 0)?;
/// model.set("SoCMin", 5)?;
/// model.set("SoCMax", 95)?;
/// assert!(BatteryReserve::between(20.0, 90.0).plan(&model).is_ok());
/// assert!(BatteryReserve::between(2.0, 90.0).plan(&model).is_err()); // below SoCMin
/// # Ok::<(), sunspec_kit::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BatteryReserve {
    min: f64,
    max: Option<f64>,
}

impl BatteryReserve {
    /// Keep at least `percent` state of charge.
    pub const fn min(percent: f64) -> Self {
        Self { min: percent, max: None }
    }

    /// Keep the state of charge between `min` and `max` % (model 802).
    pub const fn between(min: f64, max: f64) -> Self {
        Self { min, max: Some(max) }
    }
}

impl Control for BatteryReserve {
    fn name(&self) -> &'static str {
        "a battery reserve"
    }

    fn models(&self) -> &'static [u16] {
        &[802, 124]
    }

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        let refuse =
            |point: &str, reason| Error::Unrepresentable { model: model.id(), point: point.into(), reason };
        match model.id() {
            802 => {
                percent(model, "SoCRsvMin", self.min, 0.0)?;
                let bound = |p: &str| model.get(p).ok().and_then(|v| v.as_f64());
                if let Some(lo) = bound("SoCMin").filter(|lo| self.min < *lo) {
                    return Err(refuse("SoCRsvMin", format!("{} % is below SoCMin, {lo} %", self.min)));
                }
                if let Some(hi) = bound("SoCMax").filter(|hi| self.min > *hi) {
                    return Err(refuse("SoCRsvMin", format!("{} % is above SoCMax, {hi} %", self.min)));
                }
                let current_max = bound("SocRsvMax");
                if let Some(hi) = current_max.filter(|hi| self.max.is_none() && self.min > *hi) {
                    return Err(refuse(
                        "SoCRsvMin",
                        format!("{} % is above the device's SocRsvMax, {hi} %: set both", self.min),
                    ));
                }
                let mut steps: Vec<(&str, Input<'_>)> = alloc::vec![("SoCRsvMin", self.min.into())];
                if let Some(max) = self.max {
                    percent(model, "SocRsvMax", max, 0.0)?;
                    if max < self.min {
                        return Err(refuse(
                            "SocRsvMax",
                            format!("{max} % is below the minimum, {} %", self.min),
                        ));
                    }
                    if let Some(hi) = bound("SoCMax").filter(|hi| max > *hi) {
                        return Err(refuse("SocRsvMax", format!("{max} % is above SoCMax, {hi} %")));
                    }
                    steps.push(("SocRsvMax", max.into()));
                    // Raise the maximum first when the new minimum lies above the old one: the
                    // band is never upside down in between.
                    if current_max.is_some_and(|old| self.min > old) {
                        steps.reverse();
                    }
                }
                model.plan(steps)
            }
            124 => {
                if self.max.is_some() {
                    return Err(refuse("MinRsvPct", "model 124 has only a minimum reserve".into()));
                }
                percent(model, "MinRsvPct", self.min, 0.0)?;
                model.write("MinRsvPct", self.min)
            }
            _ => Err(unsupported(self)),
        }
    }
}
