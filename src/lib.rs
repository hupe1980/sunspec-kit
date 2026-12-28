//! SunSpec Modbus for Rust, sans-I/O, blocking or async: device discovery, model decoding with
//! scale factors, and checked DER controls for inverters, batteries and meters.
//!
//! Every model of the SunSpec Alliance's published definitions is here, generated from a pinned
//! revision ([`DEFINITIONS`]). The crate does no I/O: it tells you which registers to read,
//! decodes what you read, and turns controls into register writes. Your Modbus client moves the
//! bytes, through [`Device`] or, in async code, [`AsyncDevice`]. With the `modbus-kit` feature,
//! [modbus-kit](https://docs.rs/modbus-kit)'s clients work as they are, re-exported as
//! `sunspec_kit::modbus_kit`.
//!
//! ```
//! use sunspec_kit::{Image, Quantity};
//!
//! // A captured or simulated device: model 103 at 40002, W = 2310 with W_SF = -1.
//! let mut inverter = vec![0xFFFFu16; 52];
//! inverter[0] = 103;
//! inverter[1] = 50;
//! inverter[14] = 2310; // W
//! inverter[15] = 0xFFFF; // W_SF = -1
//! let device = Image::sunspec(40_000, &[&inverter]);
//!
//! let inventory = device.discover();
//! let model = device.model(inventory.find(103).unwrap())?;
//! assert_eq!(model.get("W")?.to_string(), "231.0");
//! assert_eq!(model.quantity(Quantity::AcPower)?.as_f64(), Some(231.0));
//! # Ok::<(), sunspec_kit::Error>(())
//! ```
//!
//! Decoding follows the SunSpec Device Information Model Specification v1.2 (SunSpec Alliance,
//! 2024); controls follow the SunSpec DER Information Model Specification v1.2 (2024). The
//! guides are at <https://hupe1980.github.io/sunspec-kit/>.
#![no_std]
#![forbid(unsafe_code)]
#![cfg_attr(docsrs, feature(doc_cfg))]
// Decoding device input must never panic: no indexing, unwrap, expect or panic outside tests.
#![cfg_attr(
    not(test),
    deny(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

extern crate alloc;
#[cfg(feature = "modbus-kit")]
extern crate std;

mod control;
mod curve;
mod def;
mod discovery;
mod error;
#[allow(clippy::pedantic, clippy::all)]
mod generated;
mod image;
#[cfg(feature = "modbus-kit")]
mod modbus;
mod model;
mod quantity;
mod storage;
mod transport;
mod value;
mod write;

/// The modbus-kit crate, whose blocking clients are [`Transport`]s.
#[cfg(feature = "modbus-kit")]
#[cfg_attr(docsrs, doc(cfg(feature = "modbus-kit")))]
pub use ::modbus_kit;
pub use control::{
    Connection, Control, Excitation, PowerFactor, PowerLimit, PowerSetpoint, ReactivePower, Release,
};
pub use curve::{Curve, FrequencyDroop, Reference, Trip, TripKind};
pub use def::{Count, DEFINITIONS, GroupDef, ModelDef, PointDef, PointType, Scale, Symbol, model, models};
pub use discovery::{BASES, DEFAULT_BUDGET, Discovery, END, End, Found, Inventory, MARKER, MAX_READ, Read};
pub use error::{Error, ScaleProblem};
pub use image::Image;
pub use model::{Group, Model, Point, Warning};
pub use quantity::{Identity, Quantity};
pub use storage::{BatteryReserve, StorageLimit};
pub use transport::{
    AsyncDevice, AsyncTransport, Device, DeviceError, Failure, Report, StepOutcome, Transport,
};
pub use value::{Bits, Decimal, Enum, Text, Value};
pub use write::{Input, MAX_WRITE, Mismatch, Plan, Step, Verification, Written};

// The README's examples compile and run as doctests.
#[cfg(all(doctest, feature = "modbus-kit"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
