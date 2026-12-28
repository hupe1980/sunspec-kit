//! The same question for every device family.
//!
//! An inverter's AC power is `W` in the integer models 101–103 (with `W_SF`), in the float
//! models 111–113, and in the DER model 701; a meter's in 201–204 and 211–214. Which one a
//! device publishes depends on its manufacturer and often on a setting. A [`Quantity`] asks
//! once.

use crate::error::Error;
use crate::model::Model;
use crate::value::Value;
use alloc::string::String;

/// A physical quantity most SunSpec devices report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Quantity {
    /// Total AC active power, W. Inverters: positive is production; meters: positive is
    /// import from the grid into the metered side, as the meter models define it.
    AcPower,
    /// Lifetime AC energy produced (inverters) or exported (meters), Wh.
    AcEnergyExported,
    /// Lifetime AC energy imported (meters) or absorbed (701), Wh.
    AcEnergyImported,
    /// Grid frequency, Hz.
    Frequency,
    /// Phase A (or the line-to-neutral average for 701) voltage, V.
    Voltage,
    /// Total AC current, A. (A battery's `W` and `A` in model 802 are on its DC bus: read them
    /// by path.)
    AcCurrent,
    /// Battery state of charge, percent.
    StateOfCharge,
}

/// The point each model family uses for each quantity: (models, quantity, point).
const MAP: &[(&[u16], Quantity, &str)] = &[
    (&[101, 102, 103, 111, 112, 113, 201, 202, 203, 204, 211, 212, 213, 214, 701], Quantity::AcPower, "W"),
    (&[101, 102, 103, 111, 112, 113], Quantity::AcEnergyExported, "WH"),
    (&[201, 202, 203, 204, 211, 212, 213, 214], Quantity::AcEnergyExported, "TotWhExp"),
    (&[701], Quantity::AcEnergyExported, "TotWhInj"),
    (&[201, 202, 203, 204, 211, 212, 213, 214], Quantity::AcEnergyImported, "TotWhImp"),
    (&[701], Quantity::AcEnergyImported, "TotWhAbs"),
    (&[101, 102, 103, 111, 112, 113, 201, 202, 203, 204, 211, 212, 213, 214, 701], Quantity::Frequency, "Hz"),
    (&[101, 102, 103, 111, 112, 113, 201, 202, 203, 204, 211, 212, 213, 214], Quantity::Voltage, "PhVphA"),
    (&[701], Quantity::Voltage, "LNV"),
    (&[101, 102, 103, 111, 112, 113, 201, 202, 203, 204, 211, 212, 213, 214, 701], Quantity::AcCurrent, "A"),
    (&[124], Quantity::StateOfCharge, "ChaState"),
    (&[802, 713], Quantity::StateOfCharge, "SoC"),
];

impl Quantity {
    /// The quantity's unit.
    pub const fn unit(self) -> &'static str {
        match self {
            Self::AcPower => "W",
            Self::AcEnergyExported | Self::AcEnergyImported => "Wh",
            Self::Frequency => "Hz",
            Self::Voltage => "V",
            Self::AcCurrent => "A",
            Self::StateOfCharge => "%",
        }
    }

    /// The point that holds this quantity in a model, if the model has it.
    pub fn point(self, model: u16) -> Option<&'static str> {
        MAP.iter().find(|(ids, q, _)| *q == self && ids.contains(&model)).map(|(_, _, p)| *p)
    }

    /// The models that report this quantity, in the order a device's models are best asked.
    pub fn models(self) -> impl Iterator<Item = u16> {
        MAP.iter().filter(move |(_, q, _)| *q == self).flat_map(|(ids, _, _)| ids.iter().copied())
    }
}

impl Model {
    /// A quantity, from whichever point this model's family uses for it.
    ///
    /// # Errors
    ///
    /// [`Error::Path`] when the model does not report the quantity; otherwise as
    /// [`Model::get`].
    pub fn quantity(&self, quantity: Quantity) -> Result<Value<'_>, Error> {
        let point = quantity.point(self.id()).ok_or_else(|| Error::Path {
            model: self.id(),
            path: alloc::format!("{quantity:?}"),
            reason: "the model does not report this quantity",
        })?;
        self.get(point)
    }
}

/// A device's identity, from the common model (1).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Identity {
    /// Manufacturer (`Mn`).
    pub manufacturer: String,
    /// Model (`Md`).
    pub model: String,
    /// Options (`Opt`); empty when not implemented.
    pub options: String,
    /// Version (`Vr`); empty when not implemented.
    pub version: String,
    /// Serial number (`SN`).
    pub serial: String,
}

impl Identity {
    /// The identity in a common model. Text is unescaped: escape it before writing it to a
    /// terminal or a log (its `Display` does).
    ///
    /// # Errors
    ///
    /// [`Error::Path`] when the model is not model 1.
    pub fn from_model(model: &Model) -> Result<Self, Error> {
        if model.id() != 1 {
            return Err(Error::Path {
                model: model.id(),
                path: String::from("Mn"),
                reason: "identity comes from model 1",
            });
        }
        let text = |name| model.get(name).ok().and_then(|v| v.as_text()).unwrap_or_default();
        Ok(Self {
            manufacturer: text("Mn"),
            model: text("Md"),
            options: text("Opt"),
            version: text("Vr"),
            serial: text("SN"),
        })
    }
}

impl core::fmt::Display for Identity {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use crate::value::Escaped;
        write!(f, "{} {}", Escaped(&self.manufacturer), Escaped(&self.model))?;
        if !self.version.is_empty() {
            write!(f, " {}", Escaped(&self.version))?;
        }
        write!(f, ", serial {}", Escaped(&self.serial))
    }
}
