//! Driving a real device: any Modbus client behind a small trait, and the read/write loop.
//!
//! The core stays sans-I/O; [`Device`] and [`AsyncDevice`] are the loop most programs would
//! otherwise write, for blocking and for async clients. They never retry: after a request was
//! sent, a failure leaves its effect unknown, and repeating a control write could apply it twice
//! or after something newer.

use crate::control::Control;
use crate::discovery::{Discovery, Found, Inventory, MAX_READ, Read};
use crate::error::Error;
use crate::model::Model;
use crate::write::{Plan, Verification};
use alloc::vec::Vec;
use core::fmt;
use core::future::{Future, ready};
use core::pin::pin;
use core::task::{Context, Poll, Waker};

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

/// As [`Transport`], for an async client, on any runtime or none: implement the two methods as
/// `async fn`.
///
/// ```
/// use sunspec_kit::{AsyncTransport, Failure};
/// # struct Client;
/// # struct Timeout;
/// # impl Client {
/// #     async fn read_holding(&mut self, _: u16, n: u16) -> Result<Result<Vec<u16>, u8>, Timeout> { Ok(Ok(vec![0; n.into()])) }
/// #     async fn write_multiple(&mut self, _: u16, _: &[u16]) -> Result<Result<(), u8>, Timeout> { Ok(Ok(())) }
/// # }
/// impl AsyncTransport for Client {
///     type Error = Timeout;
///
///     async fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<Timeout>> {
///         self.read_holding(address, count).await.map_err(Failure::Failed)?.map_err(Failure::Refused)
///     }
///
///     async fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<Timeout>> {
///         self.write_multiple(address, words).await.map_err(Failure::Failed)?.map_err(Failure::Refused)
///     }
/// }
/// ```
pub trait AsyncTransport {
    /// The client's error.
    type Error;

    /// Read `count` holding registers from `address` (function 03).
    ///
    /// # Errors
    ///
    /// As [`Transport::read`].
    fn read(
        &mut self,
        address: u16,
        count: u16,
    ) -> impl Future<Output = Result<Vec<u16>, Failure<Self::Error>>>;

    /// Write holding registers from `address` (function 16).
    ///
    /// # Errors
    ///
    /// As [`Transport::write`].
    fn write(
        &mut self,
        address: u16,
        words: &[u16],
    ) -> impl Future<Output = Result<(), Failure<Self::Error>>>;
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
    /// The device, or a gateway before it, answered with this exception code. Pass every code
    /// on as it is: what it says about a write is [`StepOutcome`]'s to decide.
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
    /// The device refused it with this exception code before carrying it out: 01, 02, 03, 06
    /// (busy) or 0A (the gateway found no path to it). Nothing was written.
    Refused(u8),
    /// The request was sent and may or may not have been applied: no valid answer came, or an
    /// exception that does not say. Those are 04 (the device failed "while … attempting to
    /// perform the requested action"; SunSpec devices also refuse with it, DIM v1.2 §6.6), 05
    /// (accepted, still "processing it"), 0B (the gateway got no response from the device), and
    /// any other code (MODBUS Application Protocol Specification V1.1b3, 2012, §7).
    Indeterminate {
        /// The exception code, if one came.
        code: Option<u8>,
    },
    /// Not sent, because an earlier step did not succeed.
    NotSent,
}

impl StepOutcome {
    /// What an exception in answer to a write says about its effect.
    const fn of_exception(code: u8) -> Self {
        match code {
            0x01 | 0x02 | 0x03 | 0x06 | 0x0A => Self::Refused(code),
            _ => Self::Indeterminate { code: Some(code) },
        }
    }
}

impl fmt::Display for StepOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Acknowledged => f.write_str("acknowledged"),
            Self::Refused(code) => write!(f, "refused, {}", ExceptionCode(*code)),
            Self::Indeterminate { code: None } => {
                f.write_str("indeterminate: no valid answer, it may have been applied")
            }
            Self::Indeterminate { code: Some(code) } => {
                write!(f, "indeterminate, {}: it may have been applied", ExceptionCode(*code))
            }
            Self::NotSent => f.write_str("not sent"),
        }
    }
}

/// The outcome of applying a plan.
#[derive(Debug)]
pub struct Report<E> {
    /// The plan, to [`verify`](Device::verify) again.
    pub plan: Plan,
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

    /// Whether the device is still adopting the settings: call [`Device::verify`] with
    /// [`plan`](Self::plan) later.
    pub const fn is_pending(&self) -> bool {
        matches!(self.verification, Some(Verification::Pending { .. }))
    }

    /// Whether some step's effect is unknown: reconcile by reading the device before acting
    /// again.
    pub fn is_indeterminate(&self) -> bool {
        self.steps.iter().any(|s| matches!(s, StepOutcome::Indeterminate { .. }))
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
/// use sunspec_kit::{Device, Image, Model, PowerLimit};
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
    inner: AsyncDevice<Blocking<T>>,
}

/// A blocking transport as an async one whose futures are ready at once.
#[derive(Debug)]
struct Blocking<T>(T);

impl<T: Transport> AsyncTransport for Blocking<T> {
    type Error = T::Error;

    fn read(
        &mut self,
        address: u16,
        count: u16,
    ) -> impl Future<Output = Result<Vec<u16>, Failure<T::Error>>> {
        ready(self.0.read(address, count))
    }

    fn write(&mut self, address: u16, words: &[u16]) -> impl Future<Output = Result<(), Failure<T::Error>>> {
        ready(self.0.write(address, words))
    }
}

/// The result of a future over [`Blocking`], which never waits: the first poll completes it.
fn now<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

impl<T: Transport> Device<T> {
    /// A device behind `transport`.
    pub const fn new(transport: T) -> Self {
        Self { inner: AsyncDevice::new(Blocking(transport)) }
    }

    /// Read at most `registers` per request (8..=125, so that every number fits one request);
    /// some devices refuse long reads.
    #[must_use]
    pub fn with_max_read(mut self, registers: u16) -> Self {
        self.inner = self.inner.with_max_read(registers);
        self
    }

    /// The transport.
    pub fn transport(&mut self) -> &mut T {
        &mut self.inner.transport.0
    }

    /// The transport, giving up the device.
    pub fn into_inner(self) -> T {
        self.inner.transport.0
    }

    /// Discover the device's models. A refusal ends the chain or moves to the next base
    /// address; a transport failure stops discovery.
    ///
    /// # Errors
    ///
    /// [`DeviceError::Transport`].
    pub fn discover(&mut self) -> Result<Inventory, DeviceError<T::Error>> {
        now(self.inner.discover())
    }

    /// As [`discover`](Self::discover), for a device whose map starts at `base` instead of one of
    /// [`BASES`](crate::BASES).
    ///
    /// # Errors
    ///
    /// As [`discover`](Self::discover).
    pub fn discover_at(&mut self, base: u16) -> Result<Inventory, DeviceError<T::Error>> {
        now(self.inner.discover_at(base))
    }

    /// Read and decode one model, in requests of at most the configured size that never cut a
    /// value in two ([`Found::next_read`]).
    ///
    /// # Errors
    ///
    /// [`DeviceError::Transport`], [`DeviceError::Refused`], or [`DeviceError::Sunspec`] when an
    /// answer has another length than asked, or the registers no longer hold the model discovery
    /// found.
    pub fn read(&mut self, found: &Found) -> Result<Model, DeviceError<T::Error>> {
        now(self.inner.read(found))
    }

    /// Send a plan's steps in order, stopping at the first that is not acknowledged; then, if
    /// all were, re-read the model and verify. Nothing is retried.
    pub fn apply(&mut self, plan: &Plan) -> Report<T::Error> {
        now(self.inner.apply(plan))
    }

    /// Re-read the plan's model and compare it with the plan, writing nothing: after
    /// [`Verification::Pending`], once the device has had time to adopt, or to settle an
    /// indeterminate step.
    ///
    /// # Errors
    ///
    /// A failed or refused read.
    pub fn verify(&mut self, plan: &Plan) -> Result<Verification, DeviceError<T::Error>> {
        now(self.inner.verify(plan))
    }

    /// Find the model a control uses, read it, plan the control, apply and verify it.
    ///
    /// # Errors
    ///
    /// [`Error::Unsupported`] when the device publishes none of the control's models; a read
    /// failure; a refusal of the plan. Failures while applying are in the [`Report`].
    pub fn control<C: Control + ?Sized>(
        &mut self,
        inventory: &Inventory,
        control: &C,
    ) -> Result<Report<T::Error>, DeviceError<T::Error>> {
        now(self.inner.control(inventory, control))
    }
}

/// [`Device`] over an [`AsyncTransport`]: the same operations, awaited. Its futures are `Send`
/// when the transport's are.
///
/// Dropping one of its futures while a write is under way leaves that write's effect unknown,
/// and nothing reports it: put timeouts into the transport, as [`Failure::Failed`], not around
/// [`apply`](Self::apply) or [`control`](Self::control).
#[derive(Debug)]
pub struct AsyncDevice<T> {
    transport: T,
    max_read: u16,
}

/// The shortest read [`Device::with_max_read`] allows: the longest point that is a number or an
/// address, `ipv6addr`.
const MIN_READ: u16 = 8;

impl<T: AsyncTransport> AsyncDevice<T> {
    /// A device behind `transport`.
    pub const fn new(transport: T) -> Self {
        Self { transport, max_read: MAX_READ }
    }

    /// As [`Device::with_max_read`].
    #[must_use]
    pub fn with_max_read(mut self, registers: u16) -> Self {
        self.max_read = registers.clamp(MIN_READ, MAX_READ);
        self
    }

    /// The transport.
    pub const fn transport(&mut self) -> &mut T {
        &mut self.transport
    }

    /// The transport, giving up the device.
    pub fn into_inner(self) -> T {
        self.transport
    }

    /// As [`Device::discover`].
    ///
    /// # Errors
    ///
    /// As [`Device::discover`].
    pub async fn discover(&mut self) -> Result<Inventory, DeviceError<T::Error>> {
        self.walk(Discovery::new()).await
    }

    /// As [`Device::discover_at`].
    ///
    /// # Errors
    ///
    /// As [`Device::discover`].
    pub async fn discover_at(&mut self, base: u16) -> Result<Inventory, DeviceError<T::Error>> {
        self.walk(Discovery::at(base)).await
    }

    async fn walk(&mut self, mut discovery: Discovery) -> Result<Inventory, DeviceError<T::Error>> {
        while let Some(read) = discovery.next_read() {
            match self.transport.read(read.address, read.count).await {
                Ok(words) => discovery.feed(&words),
                Err(Failure::Refused(code)) => discovery.refused(code),
                Err(Failure::Failed(e)) => return Err(DeviceError::Transport(e)),
            }
        }
        Ok(discovery.finish())
    }

    /// As [`Device::read`].
    ///
    /// # Errors
    ///
    /// As [`Device::read`].
    pub async fn read(&mut self, found: &Found) -> Result<Model, DeviceError<T::Error>> {
        let mut words = Vec::with_capacity(found.registers());
        while let Some(read) = found.next_read(&words, self.max_read) {
            words.extend(self.registers(found.id, read).await?);
        }
        Ok(found.decode(words)?)
    }

    /// Exactly the registers of `read`: an answer of another length would shift every value
    /// after it.
    async fn registers(&mut self, model: u16, read: Read) -> Result<Vec<u16>, DeviceError<T::Error>> {
        let Read { address, count } = read;
        match self.transport.read(address, count).await {
            Ok(words) if words.len() == usize::from(count) => Ok(words),
            Ok(words) => {
                Err(Error::Length { model, address, expected: usize::from(count), got: words.len() }.into())
            }
            Err(Failure::Refused(code)) => Err(DeviceError::Refused { address, code }),
            Err(Failure::Failed(e)) => Err(DeviceError::Transport(e)),
        }
    }

    /// As [`Device::apply`].
    pub async fn apply(&mut self, plan: &Plan) -> Report<T::Error> {
        let mut report = Report {
            plan: plan.clone(),
            steps: Vec::with_capacity(plan.steps().len()),
            verification: None,
            error: None,
        };
        for step in plan.steps() {
            if report.steps.last().is_some_and(|s| *s != StepOutcome::Acknowledged) {
                report.steps.push(StepOutcome::NotSent);
                continue;
            }
            report.steps.push(match self.transport.write(step.address(), step.words()).await {
                Ok(()) => StepOutcome::Acknowledged,
                Err(Failure::Refused(code)) => StepOutcome::of_exception(code),
                Err(Failure::Failed(e)) => {
                    report.error = Some(DeviceError::Transport(e));
                    StepOutcome::Indeterminate { code: None }
                }
            });
        }
        if report.steps.iter().all(|s| *s == StepOutcome::Acknowledged) {
            match self.verify(plan).await {
                Ok(v) => report.verification = Some(v),
                Err(e) => report.error = Some(e),
            }
        }
        report
    }

    /// As [`Device::verify`].
    ///
    /// # Errors
    ///
    /// As [`Device::verify`].
    pub async fn verify(&mut self, plan: &Plan) -> Result<Verification, DeviceError<T::Error>> {
        // The header as the device has it now: the model may have moved or changed its length.
        let address = plan.address();
        let header = self.registers(plan.model(), Read { address, count: 2 }).await?;
        let (id, len) = match header.as_slice() {
            [id, len, ..] => (*id, *len),
            _ => (0, 0),
        };
        if id != plan.model() {
            return Ok(Verification::WrongModel { expected: (plan.model(), address), found: (id, address) });
        }
        let found = Found { id, address, len, def: crate::def::model(id) };
        Ok(plan.verify(&self.read(&found).await?))
    }

    /// As [`Device::control`].
    ///
    /// # Errors
    ///
    /// As [`Device::control`].
    pub async fn control<C: Control + ?Sized>(
        &mut self,
        inventory: &Inventory,
        control: &C,
    ) -> Result<Report<T::Error>, DeviceError<T::Error>> {
        let found =
            inventory.first_of(control.models()).ok_or_else(|| crate::control::unsupported(control))?;
        let model = self.read(found).await?;
        let plan = control.plan(&model)?;
        Ok(self.apply(&plan).await)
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
