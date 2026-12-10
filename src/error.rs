//! Errors.

use alloc::string::String;
use core::fmt;

/// Why a value could not be decoded, a model not read, or a write not planned.
///
/// Every variant names the model id and, where one is involved, the point's path and the
/// register address, so a log line says where to look on the device.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The point holds its type's not-implemented value (DIM v1.2 §6.4).
    NotImplemented {
        /// Model id.
        model: u16,
        /// Point path, e.g. `"W"` or `"Crv[1].Pt[0].V"`.
        point: String,
        /// Address of the point's first register.
        address: u16,
    },
    /// An optional accumulator at zero (DIM v1.2 §6.4: "not accumulated"): it has counted
    /// nothing, or the device does not implement it, and the registers do not say which. A
    /// mandatory one is a value, since a mandatory point always has a valid one (§4.2.11).
    NotAccumulated {
        /// Model id.
        model: u16,
        /// Point path, e.g. `"TotWhExpPhA"`.
        point: String,
        /// Address of the point's first register.
        address: u16,
    },
    /// The point's scale factor cannot be applied.
    Scale {
        /// Model id.
        model: u16,
        /// Point path.
        point: String,
        /// The scale-factor point's name.
        scale: &'static str,
        /// What is wrong with it.
        problem: ScaleProblem,
    },
    /// The point's registers lie outside the model the device published: the model is
    /// shorter than its definition, or a repeating group was cut to fit the model's length.
    Absent {
        /// Model id.
        model: u16,
        /// Point path.
        point: String,
    },
    /// The model or the path does not define this point or group.
    Path {
        /// Model id.
        model: u16,
        /// The path asked for.
        path: String,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// The model id has no definition in the pinned revision; only its registers are known.
    UnknownModel {
        /// Model id.
        model: u16,
    },
    /// The registers do not hold the model: fewer than its header says, or a different id
    /// or length than discovery found (the device's map changed).
    Length {
        /// Model id as expected.
        model: u16,
        /// Address of the model's ID register.
        address: u16,
        /// Registers expected.
        expected: usize,
        /// Registers supplied, or the length the header now states.
        got: usize,
    },
    /// The point is read-only.
    ReadOnly {
        /// Model id.
        model: u16,
        /// Point path.
        point: String,
    },
    /// The value cannot be written to the point: not finite, out of the type's range after
    /// scaling, the not-implemented marker, a name the definition does not list, or the
    /// wrong kind of value for the type.
    Unrepresentable {
        /// Model id.
        model: u16,
        /// Point path.
        point: String,
        /// Why.
        reason: String,
    },
    /// The device publishes none of the models a control needs.
    Unsupported {
        /// The control.
        control: &'static str,
        /// The models it can use.
        models: &'static [u16],
    },
}

/// What is wrong with a scale factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScaleProblem {
    /// No `sunssf` point of that name in the point's group or the groups around it.
    Missing,
    /// It holds the not-implemented value `0x8000`.
    NotImplemented,
    /// It lies outside −10..=10 (DIM v1.2 §6.4.8).
    OutOfRange(i16),
}

impl Error {
    /// Whether the device does not implement the point: [`Error::NotImplemented`].
    pub const fn is_not_implemented(&self) -> bool {
        matches!(self, Self::NotImplemented { .. })
    }

    /// Whether the point is an optional accumulator at zero: [`Error::NotAccumulated`].
    ///
    /// Where the device is known to have the counter, read it as zero:
    ///
    /// ```
    /// use sunspec_kit::{Decimal, Error, Model};
    ///
    /// fn counter(meter: &Model, path: &str) -> Result<Option<Decimal>, Error> {
    ///     match meter.get(path) {
    ///         Err(e) if e.is_not_accumulated() => Ok(Some(Decimal::new(0, 0))),
    ///         other => other.map(|v| v.as_decimal()),
    ///     }
    /// }
    /// ```
    pub const fn is_not_accumulated(&self) -> bool {
        matches!(self, Self::NotAccumulated { .. })
    }

    /// The model id the error concerns.
    pub const fn model(&self) -> Option<u16> {
        match self {
            Self::NotImplemented { model, .. }
            | Self::NotAccumulated { model, .. }
            | Self::Scale { model, .. }
            | Self::Absent { model, .. }
            | Self::Path { model, .. }
            | Self::UnknownModel { model }
            | Self::Length { model, .. }
            | Self::ReadOnly { model, .. }
            | Self::Unrepresentable { model, .. } => Some(*model),
            Self::Unsupported { .. } => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use crate::value::Escaped;
        match self {
            Self::NotImplemented { model, point, address } => {
                write!(f, "model {model}: {point} at {address} is not implemented")
            }
            Self::NotAccumulated { model, point, address } => {
                write!(f, "model {model}: {point} at {address} is zero: nothing counted, or not implemented")
            }
            Self::Scale { model, point, scale, problem } => {
                write!(f, "model {model}: {point}: scale factor {scale} ")?;
                match problem {
                    ScaleProblem::Missing => f.write_str("is not defined"),
                    ScaleProblem::NotImplemented => f.write_str("is not implemented"),
                    ScaleProblem::OutOfRange(v) => write!(f, "is {v}, outside -10..=10"),
                }
            }
            Self::Absent { model, point } => {
                write!(f, "model {model}: {point} lies outside the registers the device published")
            }
            Self::Path { model, path, reason } => {
                write!(f, "model {model}: {}: {reason}", Escaped(path))
            }
            Self::UnknownModel { model } => write!(f, "model {model} has no definition"),
            Self::Length { model, address, expected, got } => {
                write!(f, "model {model} at {address}: expected {expected} registers, got {got}")
            }
            Self::ReadOnly { model, point } => write!(f, "model {model}: {point} is read-only"),
            Self::Unrepresentable { model, point, reason } => {
                write!(f, "model {model}: {point}: {}", Escaped(reason))
            }
            Self::Unsupported { control, models } => {
                write!(f, "{control} needs one of the models {models:?}, and the device publishes none")
            }
        }
    }
}

impl core::error::Error for Error {}
