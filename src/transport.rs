//! Driving a real device: any Modbus client behind a small trait, and the read/write loop.
//!
//! The core stays sans-I/O; [`Device`] is the loop most programs would otherwise write. It never
//! retries: after a request was sent, a failure leaves its effect unknown, and repeating a
//! control write could apply it twice or after something newer.

use crate::control::Control;
use crate::discovery::{Discovery, Found, Inventory, MAX_READ};
use crate::error::Error;
use crate::model::Model;
use crate::write::{Plan, Verification};
use alloc::vec::Vec;
use core::fmt;

/// Holding-register reads and writes on one device (one unit id).
///
/// Implemented for `modbus-kit`'s clients with the `modbus-kit` feature; implement it for any
/// other client in a few lines. A Secure SunSpec Modbus (TLS) client is just another
/// implementation.
pub trait Transport {
    /// The client's error.
    type Error;

    /// Read `count` holding registers from `address` (function 03).
    ///
    /// # Errors
    ///
    /// [`Failure::Refused`] when the device answered with an exception, [`Failure::Failed`]
    /// when there was no valid answer.
    fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<Self::Error>>;

    /// Write holding registers from `address` (function 16).
    ///
    /// # Errors
    ///
    /// As [`read`](Self::read). After a [`Failure::Failed`] the write's effect is unknown.
    fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<Self::Error>>;
}

/// A Modbus exception code, displayed with its name (MODBUS Application Protocol
/// Specification V1.1b3, Modbus Organization, 2012, §7) and, for 01, what it means under Secure
/// SunSpec Modbus: the client's role may not make the request (Secure SunSpec Modbus
/// Specification v1.0, SunSpec Alliance, 2025, SunSpecTCP-32, SunSpecTCP-40).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ExceptionCode(pub(crate) u8);

impl fmt::Display for ExceptionCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.0 {
            0x01 => "illegal function; over Secure SunSpec Modbus: not permitted for the client's role",
            0x02 => "illegal data address",
            0x03 => "illegal data value",
            0x04 => "server device failure",
            0x05 => "acknowledge",
            0x06 => "server device busy",
            0x08 => "memory parity error",
            0x0A => "gateway path unavailable",
            0x0B => "gateway target device failed to respond",
            _ => return write!(f, "exception {:02X}", self.0),
        };
        write!(f, "exception {:02X} ({name})", self.0)
    }
}

/// Why a request failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure<E> {
    /// The device answered with this exception code: it did not carry out the request
    /// (SunSpec Device Information Model Specification v1.2 §6.6: 02, 03 or 04 for an
    /// unimplemented, invalid or read-only register; Secure SunSpec Modbus v1.0
    /// SunSpecTCP-40: 01 when the client's role may not make the request).
    Refused(u8),
    /// No valid answer: a timeout, a lost connection, a broken frame.
    Failed(E),
}

/// Why a [`Device`] operation failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum DeviceError<E> {
    /// The transport failed.
    Transport(E),
    /// The device refused a read.
    Refused {
        /// The address read.
        address: u16,
        /// The exception code.
        code: u8,
    },
    /// The registers could not be decoded, or a control could not be planned.
    Sunspec(Error),
}

impl<E> From<Error> for DeviceError<E> {
    fn from(e: Error) -> Self {
        Self::Sunspec(e)
    }
}

impl<E: fmt::Display> fmt::Display for DeviceError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(e) => write!(f, "transport: {e}"),
            Self::Refused { address, code } => {
                write!(f, "the device refused the read at {address}: {}", ExceptionCode(*code))
            }
            Self::Sunspec(e) => fmt::Display::fmt(e, f),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> core::error::Error for DeviceError<E> {}

/// What happened to one step of a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StepOutcome {
    /// The device acknowledged the write.
    Acknowledged,
    /// The device refused it with this exception code; nothing was written.
    Refused(u8),
    /// The request was sent and no valid answer came: it may or may not have been applied.
    Indeterminate,
    /// Not sent, because an earlier step did not succeed.
    NotSent,
}

impl fmt::Display for StepOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Acknowledged => f.write_str("acknowledged"),
            Self::Refused(code) => write!(f, "refused, {}", ExceptionCode(*code)),
            Self::Indeterminate => f.write_str("indeterminate: no valid answer, it may have been applied"),
            Self::NotSent => f.write_str("not sent"),
        }
    }
}

/// The outcome of applying a plan.
#[derive(Debug)]
pub struct Report<E> {
    /// One outcome per step, in order.
    pub steps: Vec<StepOutcome>,
    /// The comparison with a re-read, when every step was acknowledged and the re-read
    /// succeeded.
    pub verification: Option<Verification>,
    /// The transport failure that made a step indeterminate or the re-read fail.
    pub error: Option<DeviceError<E>>,
}

impl<E> Report<E> {
    /// Whether every step was acknowledged and the re-read matched.
    pub fn is_verified(&self) -> bool {
        self.verification.as_ref().is_some_and(Verification::is_verified)
    }

    /// Whether the device is still adopting the settings: call
    /// [`Device::verify`] again later.
    pub const fn is_pending(&self) -> bool {
        matches!(self.verification, Some(Verification::Pending { .. }))
    }

    /// Whether some step's effect is unknown: reconcile by reading the device before acting
    /// again.
    pub fn is_indeterminate(&self) -> bool {
        self.steps.contains(&StepOutcome::Indeterminate)
    }
}

impl<E: fmt::Display> fmt::Display for Report<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, s) in self.steps.iter().enumerate() {
            writeln!(f, "  step {}: {s}", i + 1)?;
        }
        match (&self.verification, &self.error) {
            (Some(v), _) => write!(f, "  {v}"),
            (None, Some(e)) => write!(f, "  not verified: {e}"),
            (None, None) => write!(f, "  not verified"),
        }
    }
}

/// A device behind a [`Transport`]: discovery, model reads, plans and controls.
///
/// ```
/// use sunspec_kit::{Device, Failure, Image, Model, PowerLimit, Transport};
///
/// // A simulated device: an `Image` is a `Transport`.
/// let mut der = Model::blank(704, 40_002).unwrap();
/// der.set("WMaxLimPct_SF", 0)?;
/// let mut device = Device::new(Image::sunspec(40_000, &[der.words()]));
///
/// let inventory = device.discover()?;
/// let report = device.control(&inventory, &PowerLimit::percent(60.0))?;
/// assert!(report.is_verified());
/// # Ok::<(), Box<dyn core::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct Device<T> {
    transport: T,
    max_read: u16,
}

impl<T: Transport> Device<T> {
    /// A device behind `transport`.
    pub const fn new(transport: T) -> Self {
        Self { transport, max_read: MAX_READ }
    }

    /// Read at most `registers` per request (1..=125); some devices refuse long reads.
    #[must_use]
    pub fn with_max_read(mut self, registers: u16) -> Self {
        self.max_read = registers.clamp(1, MAX_READ);
        self
    }

    /// The transport.
    pub fn transport(&mut self) -> &mut T {
        &mut self.transport
    }

    /// The transport, giving up the device.
    pub fn into_inner(self) -> T {
        self.transport
    }

    /// Discover the device's models. A refusal ends the chain or moves to the next base
    /// address; a transport failure stops discovery.
    ///
    /// # Errors
    ///
    /// [`DeviceError::Transport`].
    pub fn discover(&mut self) -> Result<Inventory, DeviceError<T::Error>> {
        let mut discovery = Discovery::new();
        while let Some(read) = discovery.next_read() {
            match self.transport.read(read.address, read.count) {
                Ok(words) => discovery.feed(&words),
                Err(Failure::Refused(code)) => discovery.refused(code),
                Err(Failure::Failed(e)) => return Err(DeviceError::Transport(e)),
            }
        }
        Ok(discovery.finish())
    }

    /// Read and decode one model, in requests of at most the configured size.
    ///
    /// # Errors
    ///
    /// [`DeviceError::Transport`], [`DeviceError::Refused`], or [`DeviceError::Sunspec`] when
    /// the registers no longer hold the model discovery found.
    pub fn read(&mut self, found: &Found) -> Result<Model, DeviceError<T::Error>> {
        let mut words = Vec::with_capacity(found.registers());
        for read in found.reads(self.max_read) {
            match self.transport.read(read.address, read.count) {
                Ok(w) => words.extend_from_slice(&w),
                Err(Failure::Refused(code)) => {
                    return Err(DeviceError::Refused { address: read.address, code });
                }
                Err(Failure::Failed(e)) => return Err(DeviceError::Transport(e)),
            }
        }
        Ok(found.decode(words)?)
    }

    /// Send a plan's steps in order, stopping at the first that is not acknowledged; then, if
    /// all were, re-read the model and verify. Nothing is retried.
    pub fn apply(&mut self, plan: &Plan) -> Report<T::Error> {
        let mut report =
            Report { steps: Vec::with_capacity(plan.steps().len()), verification: None, error: None };
        for step in plan.steps() {
            if report.steps.last().is_some_and(|s| *s != StepOutcome::Acknowledged) {
                report.steps.push(StepOutcome::NotSent);
                continue;
            }
            report.steps.push(match self.transport.write(step.address(), step.words()) {
                Ok(()) => StepOutcome::Acknowledged,
                Err(Failure::Refused(code)) => StepOutcome::Refused(code),
                Err(Failure::Failed(e)) => {
                    report.error = Some(DeviceError::Transport(e));
                    StepOutcome::Indeterminate
                }
            });
        }
        if report.steps.iter().all(|s| *s == StepOutcome::Acknowledged) {
            match self.verify(plan) {
                Ok(v) => report.verification = Some(v),
                Err(e) => report.error = Some(e),
            }
        }
        report
    }

    /// Re-read the plan's model and compare it with the plan, writing nothing: after
    /// [`Verification::Pending`], once the device has had time to adopt.
    ///
    /// # Errors
    ///
    /// A failed or refused read.
    pub fn verify(&mut self, plan: &Plan) -> Result<Verification, DeviceError<T::Error>> {
        let found = plan_len(plan, &mut self.transport)?;
        if found.id != plan.model() {
            // Another model now sits at the plan's address: nothing to compare with.
            return Ok(Verification::WrongModel {
                expected: (plan.model(), plan.address()),
                found: (found.id, plan.address()),
            });
        }
        Ok(plan.verify(&self.read(&found)?))
    }

    /// Find the model a control uses, read it, plan the control, apply and verify it.
    ///
    /// # Errors
    ///
    /// [`Error::Unsupported`] when the device publishes none of the control's models; a read
    /// failure; a refusal of the plan. Failures while applying are in the [`Report`].
    pub fn control<C: Control>(
        &mut self,
        inventory: &Inventory,
        control: &C,
    ) -> Result<Report<T::Error>, DeviceError<T::Error>> {
        let found =
            inventory.first_of(control.models()).ok_or_else(|| crate::control::unsupported(control))?;
        let model = self.read(found)?;
        let plan = control.plan(&model)?;
        Ok(self.apply(&plan))
    }
}

/// The model header at the plan's address as the device now has it, to re-read the whole model.
fn plan_len<T: Transport>(plan: &Plan, transport: &mut T) -> Result<Found, DeviceError<T::Error>> {
    let header = match transport.read(plan.address(), 2) {
        Ok(w) => w,
        Err(Failure::Refused(code)) => return Err(DeviceError::Refused { address: plan.address(), code }),
        Err(Failure::Failed(e)) => return Err(DeviceError::Transport(e)),
    };
    match header.as_slice() {
        [id, len] => Ok(Found { id: *id, address: plan.address(), len: *len, def: crate::def::model(*id) }),
        _ => Err(DeviceError::Sunspec(Error::Length {
            model: plan.model(),
            address: plan.address(),
            expected: 2,
            got: header.len(),
        })),
    }
}

/// An [`Image`](crate::Image) is a simulated device: reads of missing registers are refused
/// with exception 02, writes are stored.
impl Transport for crate::Image {
    type Error = core::convert::Infallible;

    fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<Self::Error>> {
        crate::Image::read(self, crate::Read { address, count }).ok_or(Failure::Refused(0x02))
    }

    fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<Self::Error>> {
        let read = crate::Read { address, count: u16::try_from(words.len()).unwrap_or(u16::MAX) };
        if crate::Image::read(self, read).is_none() {
            return Err(Failure::Refused(0x02));
        }
        crate::Image::write(self, address, words);
        Ok(())
    }
}
