//! Typed DER controls: the common requests, ordered and checked.
//!
//! Ordering follows the SunSpec DER Information Model Specification v1.2 (SunSpec Alliance,
//! 2024): a setting written while its function is disabled has no effect, and once enabled,
//! changes apply without enabling again (§3.3); any setting update or re-enable restarts the
//! reversion timer (§3.2). So a control writes its setpoint, then its reversion settings, then
//! the reversion time, then the enable — each as its own request, because model 704 places the
//! enable *before* the setpoint and one request would write it first. Model 123 (legacy
//! immediate controls) takes the same order.
//!
//! These controls set registers. Whether the device acts on them, and whether doing so meets a
//! grid code, is outside what register agreement can show.

use crate::error::Error;
use crate::model::Model;
use crate::write::{Input, Plan};
use alloc::vec::Vec;

/// A typed control: which models it uses, and how it becomes a [`Plan`].
pub trait Control {
    /// The control's name, for errors.
    const NAME: &'static str;
    /// The models it can use, in order of preference.
    const MODELS: &'static [u16];

    /// The plan for one model instance, which must be one of [`MODELS`](Self::MODELS).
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
    /// A limit of `percent` (0..=100) of the device's maximum active power.
    pub const fn percent(percent: f64) -> Self {
        Self { percent, revert_after: None, revert_to: None }
    }

    /// Revert after `seconds` unless renewed: a failsafe against a controller that goes away.
    #[must_use]
    pub const fn revert_after(mut self, seconds: u32) -> Self {
        self.revert_after = Some(seconds);
        self
    }

    /// The limit to revert to (model 704 only); without it the device reverts to its default.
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

fn unsupported<C: Control>() -> Error {
    Error::Unsupported { control: C::NAME, models: C::MODELS }
}

impl Control for PowerLimit {
    const NAME: &'static str = "a power limit";
    const MODELS: &'static [u16] = &[704, 123];

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        percent(model, "WMaxLimPct", self.percent)?;
        let mut steps: Vec<(&str, Input<'_>)> = Vec::new();
        match model.id() {
            704 => {
                steps.push(("WMaxLimPct", self.percent.into()));
                if let Some(to) = self.revert_to {
                    percent(model, "WMaxLimPctRvrt", to)?;
                    steps.push(("WMaxLimPctRvrt", to.into()));
                    steps.push(("WMaxLimPctEnaRvrt", "ENABLED".into()));
                }
                if let Some(t) = self.revert_after {
                    steps.push(("WMaxLimPctRvrtTms", t.into()));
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
                steps.push(("WMaxLimPct", self.percent.into()));
                if let Some(t) = self.revert_after {
                    steps.push(("WMaxLimPct_RvrtTms", t.into()));
                }
                steps.push(("WMaxLim_Ena", "ENABLED".into()));
            }
            _ => return Err(unsupported::<Self>()),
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
    const NAME: &'static str = "an active power setpoint";
    const MODELS: &'static [u16] = &[704];

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        if model.id() != 704 {
            return Err(unsupported::<Self>());
        }
        let mut steps: Vec<(&str, Input<'_>)> =
            alloc::vec![("WSetMod", "WATTS".into()), ("WSet", self.watts.into())];
        if let Some(to) = self.revert_to {
            steps.push(("WSetRvrt", to.into()));
            steps.push(("WSetEnaRvrt", "ENABLED".into()));
        }
        if let Some(t) = self.revert_after {
            steps.push(("WSetRvrtTms", t.into()));
        }
        steps.push(("WSetEna", "ENABLED".into()));
        model.plan(steps)
    }
}

/// Disable a control function: the device returns to its own behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Release {
    /// The power limit (704 `WMaxLimPctEna`, 123 `WMaxLim_Ena`).
    PowerLimit,
    /// The active power setpoint (704 `WSetEna`).
    PowerSetpoint,
}

impl Control for Release {
    const NAME: &'static str = "a release";
    const MODELS: &'static [u16] = &[704, 123];

    fn plan(&self, model: &Model) -> Result<Plan, Error> {
        let point = match (self, model.id()) {
            (Self::PowerLimit, 704) => "WMaxLimPctEna",
            (Self::PowerLimit, 123) => "WMaxLim_Ena",
            (Self::PowerSetpoint, 704) => "WSetEna",
            _ => return Err(unsupported::<Self>()),
        };
        model.write(point, "DISABLED")
    }
}
