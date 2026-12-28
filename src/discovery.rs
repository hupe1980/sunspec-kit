//! Finding the models a device publishes, sans-I/O.
//!
//! A SunSpec device publishes no catalogue but a chain: the marker `SunS` at one of three
//! base addresses, then `(ID, L, body…)` blocks up to an end model. SunSpec Device Information
//! Model Specification (DIM) v1.2 (SunSpec Alliance, 2024): §6.1.1 (base addresses 0, 40000,
//! 50000 as 0-based protocol addresses; marker `0x5375 0x6E53`), §6.1.2 (L counts the
//! registers after itself), §6.1.3 (end model `0xFFFF`), §6.2 (discovery).

use crate::def::{self, ModelDef};
use crate::error::Error;
use crate::model::Model;
use crate::transport::ExceptionCode;
use alloc::vec::Vec;
use core::fmt;

/// The base addresses probed, in order: 40000 first because nearly every device answers there,
/// and reading address 0 of a device that is not SunSpec returns plausible noise more often.
pub const BASES: [u16; 3] = [40_000, 50_000, 0];

/// `SunS` as two registers.
pub const MARKER: [u16; 2] = [0x5375, 0x6E53];

/// The id of the end model.
pub const END: u16 = 0xFFFF;

/// The most registers one Modbus read returns (function 03).
pub const MAX_READ: u16 = 125;

/// A register read the caller should perform: holding registers `address..address + count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Read {
    /// First register address, 0-based as on the wire.
    pub address: u16,
    /// Number of registers, at most [`MAX_READ`].
    pub count: u16,
}

/// Discovery as a state machine: ask [`next_read`](Self::next_read), perform the read, hand
/// the answer to [`feed`](Self::feed) or a refusal to [`refused`](Self::refused), repeat; then
/// [`finish`](Self::finish).
///
/// ```
/// use sunspec_kit::{Discovery, End, Image};
///
/// // A device at 40000 with model 1 and nothing else.
/// let mut common = vec![0u16; 68];
/// common[0] = 1;
/// common[1] = 66;
/// let device = Image::sunspec(40_000, &[&common]);
///
/// let mut discovery = Discovery::new();
/// while let Some(read) = discovery.next_read() {
///     match device.read(read) {
///         Some(words) => discovery.feed(&words),
///         None => discovery.refused(2), // what an Image answers for a missing register
///     }
/// }
/// let inventory = discovery.finish();
/// assert_eq!(inventory.end(), End::Marker);
/// assert_eq!(inventory.models()[0].id, 1);
/// ```
#[derive(Debug, Clone)]
pub struct Discovery {
    step: Step,
    /// The one base to probe, instead of [`BASES`].
    only: Option<u16>,
    budget: u16,
    base: Option<u16>,
    models: Vec<Found>,
    end: Option<End>,
    /// The first probe refused with a code other than 02.
    probe_refusal: Option<(u16, u8)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Probe(usize),
    Header(u16),
    Done,
}

/// Why discovery stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum End {
    /// The end model: the inventory is complete.
    Marker,
    /// The device refused the read after the last model with exception 02 *illegal data
    /// address*, as some devices do instead of an end model: complete.
    Refused {
        /// The address that was refused.
        address: u16,
    },
    /// The device refused a header read with another exception (01 *illegal function*, which
    /// over Secure SunSpec Modbus means the client's role may not read it; 04 *server device
    /// failure*; 06 *busy*; …): the chain may go on. Also the end when no base address holds the
    /// marker and a probe was refused with a code other than 02: the device may hold SunSpec
    /// but did not let us look. Incomplete.
    Exception {
        /// The address that was refused.
        address: u16,
        /// The exception code.
        code: u8,
    },
    /// No base address holds the marker.
    NotSunSpec,
    /// A header with id 0 where a model or the end model should be: blank registers after a
    /// model whose length runs past the real end (pysunspec2 issue #128). Incomplete.
    Unterminated {
        /// Address of the header.
        address: u16,
    },
    /// A header with length 0, which cannot be a model. Incomplete.
    ZeroLength {
        /// Address of the header.
        address: u16,
        /// Its model id.
        id: u16,
    },
    /// A length that carries the next header past the address space. Incomplete.
    Overflow {
        /// Address of the header.
        address: u16,
    },
    /// The answer held fewer registers than asked. Incomplete.
    ShortAnswer {
        /// The read's address.
        address: u16,
    },
    /// More models than the budget. Incomplete.
    Budget,
    /// [`Discovery::finish`] was called before discovery ended. Incomplete.
    Stopped,
}

impl End {
    /// Whether the chain was walked to its end.
    pub const fn is_complete(self) -> bool {
        matches!(self, Self::Marker | Self::Refused { .. })
    }
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Marker => f.write_str("ended by the end model"),
            Self::Refused { address } => write!(f, "ended by the device refusing {address}"),
            Self::Exception { address, code } => {
                write!(
                    f,
                    "incomplete: the device answered the read at {address} with {}",
                    ExceptionCode(*code)
                )
            }
            Self::NotSunSpec => f.write_str("no SunSpec marker at any base address probed"),
            Self::Unterminated { address } => {
                write!(f, "incomplete: id 0 at {address} instead of a model or the end model")
            }
            Self::ZeroLength { address, id } => write!(f, "incomplete: model {id} at {address} has length 0"),
            Self::Overflow { address } => {
                write!(f, "incomplete: the model at {address} runs past the address space")
            }
            Self::ShortAnswer { address } => write!(f, "incomplete: short answer to the read at {address}"),
            Self::Budget => f.write_str("incomplete: more models than the budget"),
            Self::Stopped => f.write_str("incomplete: stopped before the end"),
        }
    }
}

/// Modbus exception 02, *illegal data address*.
const ILLEGAL_DATA_ADDRESS: u8 = 2;

/// The default model budget: far above the eleven models of the largest real device in
/// ems-drv's field experience, far below an endless chain.
pub const DEFAULT_BUDGET: u16 = 64;

impl Default for Discovery {
    fn default() -> Self {
        Self::new()
    }
}

impl Discovery {
    /// Discovery with the default budget of [`DEFAULT_BUDGET`] models.
    pub const fn new() -> Self {
        Self {
            step: Step::Probe(0),
            only: None,
            budget: DEFAULT_BUDGET,
            base: None,
            models: Vec::new(),
            end: None,
            probe_refusal: None,
        }
    }

    /// Discovery of a map at `base` alone, where a device keeps it at none of [`BASES`]: at 40001,
    /// say, when its maker counted registers from one.
    pub const fn at(base: u16) -> Self {
        let mut discovery = Self::new();
        discovery.only = Some(base);
        discovery
    }

    /// The address of probe `i`.
    fn probe(&self, i: usize) -> Option<u16> {
        match self.only {
            Some(base) => (i == 0).then_some(base),
            None => BASES.get(i).copied(),
        }
    }

    /// At most `models` models; discovery then stops with [`End::Budget`]. The number of reads
    /// is at most three probes plus `models + 1` header reads.
    #[must_use]
    pub const fn with_budget(mut self, models: u16) -> Self {
        self.budget = models;
        self
    }

    /// The next read to perform, or `None` when discovery has ended.
    pub fn next_read(&self) -> Option<Read> {
        match self.step {
            // The marker and the first header in one read.
            Step::Probe(i) => self.probe(i).map(|address| Read { address, count: 4 }),
            Step::Header(address) => Some(Read { address, count: 2 }),
            Step::Done => None,
        }
    }

    /// The answer to the last [`Read`].
    pub fn feed(&mut self, words: &[u16]) {
        match self.step {
            Step::Probe(i) => {
                let Some(base) = self.probe(i) else { return self.done(End::NotSunSpec) };
                if words.get(..2) != Some(&MARKER[..]) {
                    return self.probe_next(i);
                }
                self.base = Some(base);
                let Some(first) = base.checked_add(2) else {
                    return self.done(End::Overflow { address: base });
                };
                match words.get(2..4) {
                    Some(&[id, len]) => self.header(first, id, len),
                    _ => self.step = Step::Header(first),
                }
            }
            Step::Header(address) => match words {
                [id, len, ..] => self.header(address, *id, *len),
                _ => self.done(End::ShortAnswer { address }),
            },
            Step::Done => {}
        }
    }

    /// The device refused the last [`Read`] with exception `code`. A probe moves on to the
    /// next base address; if none holds the marker, the first refusal other than 02 ends
    /// discovery ([`End::Exception`]) instead of [`End::NotSunSpec`]. During the walk, 02
    /// *illegal data address* ends the chain (the registers after the last model are not
    /// mapped); any other code ends discovery incomplete, because the chain may go on.
    ///
    /// Transport failures (timeouts, lost connections) are not refusals: stop and retry
    /// discovery later instead.
    pub fn refused(&mut self, code: u8) {
        match self.step {
            Step::Probe(i) => {
                if code != ILLEGAL_DATA_ADDRESS && self.probe_refusal.is_none() {
                    self.probe_refusal = self.probe(i).map(|address| (address, code));
                }
                self.probe_next(i);
            }
            Step::Header(address) if code == ILLEGAL_DATA_ADDRESS => self.done(End::Refused { address }),
            Step::Header(address) => self.done(End::Exception { address, code }),
            Step::Done => {}
        }
    }

    /// The inventory found so far, and how discovery ended.
    pub fn finish(self) -> Inventory {
        Inventory { base: self.base, models: self.models, end: self.end.unwrap_or(End::Stopped) }
    }

    fn probe_next(&mut self, i: usize) {
        if self.probe(i + 1).is_some() {
            self.step = Step::Probe(i + 1);
        } else {
            let end = self
                .probe_refusal
                .map_or(End::NotSunSpec, |(address, code)| End::Exception { address, code });
            self.done(end);
        }
    }

    fn done(&mut self, end: End) {
        self.step = Step::Done;
        self.end = Some(end);
    }

    fn header(&mut self, address: u16, id: u16, len: u16) {
        if id == END {
            return self.done(End::Marker);
        }
        if id == 0 {
            return self.done(End::Unterminated { address });
        }
        if len == 0 {
            return self.done(End::ZeroLength { address, id });
        }
        if self.models.len() >= usize::from(self.budget) {
            return self.done(End::Budget);
        }
        // The next header's two registers must lie inside the 16-bit address space.
        let next = u32::from(address) + 2 + u32::from(len);
        let Some(next) = u16::try_from(next).ok().filter(|n| *n < u16::MAX) else {
            return self.done(End::Overflow { address });
        };
        self.models.push(Found { id, address, len, def: def::model(id) });
        self.step = Step::Header(next);
    }
}

/// A model found by discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// Model id.
    pub id: u16,
    /// Address of its `ID` register.
    pub address: u16,
    /// Its length `L`.
    pub len: u16,
    /// Its definition, if the pinned revision has one.
    pub def: Option<&'static ModelDef>,
}

impl Found {
    /// The next read that fetches the model (`ID`, `L` and body), at most `max` registers, or
    /// `None` once `words` holds all of it. Append each answer to `words` and ask again.
    ///
    /// A device may change a value between two requests, so a read never ends inside a point or
    /// a `sync` group: half of an old counter and half of a new one is a number the device never
    /// had. Only a point longer than `max` is cut.
    ///
    /// ```
    /// use sunspec_kit::{Image, Model};
    ///
    /// let meter = Model::blank(213, 0).unwrap(); // 126 registers, a bitfield32 at 124 and 125
    /// let device = Image::sunspec(40_000, &[meter.words()]);
    /// let inventory = device.discover();
    /// let found = &inventory.models()[0];
    ///
    /// let mut words = Vec::new();
    /// let mut counts = Vec::new();
    /// while let Some(read) = found.next_read(&words, 125) {
    ///     counts.push(read.count);
    ///     words.extend(device.read(read).unwrap());
    /// }
    /// assert_eq!(counts, [124, 2]);
    /// assert_eq!(found.decode(words)?.id(), 213);
    /// # Ok::<(), sunspec_kit::Error>(())
    /// ```
    pub fn next_read(&self, words: &[u16], max: u16) -> Option<Read> {
        let (have, total) = (words.len(), self.registers());
        if have >= total {
            return None;
        }
        let mut limit = have + usize::from(max.clamp(1, MAX_READ));
        if limit >= total {
            limit = total;
        } else {
            // The definition comes from the discovered id, also before the header is read.
            let mut known = Vec::with_capacity(total);
            known.extend_from_slice(words);
            known.resize(total, 0);
            if let Some(id) = known.first_mut() {
                *id = self.id;
            }
            limit = Model::from_parts(self.address, known).cut(have, limit);
        }
        Some(Read {
            address: u16::try_from(usize::from(self.address) + have).ok()?,
            count: u16::try_from(limit - have).ok()?,
        })
    }

    /// Registers in the model, header included.
    pub fn registers(&self) -> usize {
        usize::from(self.len) + 2
    }

    /// Decode the model from its registers as read with [`next_read`](Self::next_read).
    ///
    /// # Errors
    ///
    /// [`Error::Length`] when the registers are fewer than the model, or their header no longer
    /// matches what discovery found (the device's map changed).
    pub fn decode(&self, words: impl Into<Vec<u16>>) -> Result<Model, Error> {
        let words = words.into();
        if words.first() != Some(&self.id) || words.get(1) != Some(&self.len) {
            return Err(Error::Length {
                model: self.id,
                address: self.address,
                expected: self.registers(),
                got: words.get(1).map_or(words.len(), |l| usize::from(*l) + 2),
            });
        }
        Model::new(self.address, words)
    }
}

/// What a device publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    base: Option<u16>,
    models: Vec<Found>,
    end: End,
}

impl Inventory {
    /// The base address holding the marker.
    pub const fn base(&self) -> Option<u16> {
        self.base
    }

    /// The models in chain order, unknown ids and duplicates included.
    pub fn models(&self) -> &[Found] {
        &self.models
    }

    /// How discovery ended.
    pub const fn end(&self) -> End {
        self.end
    }

    /// Whether the chain was walked to its end.
    pub const fn is_complete(&self) -> bool {
        self.end.is_complete()
    }

    /// The first instance of a model.
    pub fn find(&self, id: u16) -> Option<&Found> {
        self.models.iter().find(|m| m.id == id)
    }

    /// Every instance of a model, e.g. two meters.
    pub fn find_all(&self, id: u16) -> impl Iterator<Item = &Found> {
        self.models.iter().filter(move |m| m.id == id)
    }

    /// The first model of the first id in `ids` the device publishes: a preference order.
    pub fn first_of(&self, ids: &[u16]) -> Option<&Found> {
        ids.iter().find_map(|id| self.find(*id))
    }
}

impl fmt::Display for Inventory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.base {
            Some(base) => writeln!(f, "SunSpec at {base}, {}", self.end)?,
            None => writeln!(f, "{}", self.end)?,
        }
        for m in &self.models {
            let name = m.def.map_or("unknown", ModelDef::name);
            writeln!(f, "  {:>5}  {name:<32} at {:>5}, {} registers", m.id, m.address, m.len)?;
        }
        Ok(())
    }
}
