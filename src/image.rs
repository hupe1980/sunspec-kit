//! A register image: registers captured from a device, or a simulated one.

use crate::discovery::{Discovery, END, Found, Inventory, MARKER, Read};
use crate::error::Error;
use crate::model::Model;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// A sparse image of holding registers: what a device answered, a capture to replay, or a
/// simulated device for tests. Reading a register it does not hold is a refusal, as a device
/// answers exception 02 for an address it does not have.
///
/// ```
/// use sunspec_kit::Image;
///
/// let mut common = vec![0u16; 68];
/// common[0] = 1;
/// common[1] = 66;
/// let image = Image::sunspec(40_000, &[&common]);
/// let inventory = image.discover();
/// let model = image.model(&inventory.models()[0])?;
/// assert_eq!(model.id(), 1);
/// # Ok::<(), sunspec_kit::Error>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Image {
    registers: BTreeMap<u16, u16>,
}

impl Image {
    /// An empty image.
    pub const fn new() -> Self {
        Self { registers: BTreeMap::new() }
    }

    /// A SunSpec device: the marker at `base`, the given models (each `ID`, `L`, body) one after
    /// another, and the end model.
    pub fn sunspec(base: u16, models: &[&[u16]]) -> Self {
        let mut image = Self::new();
        image.write(base, &MARKER);
        let mut at = base.wrapping_add(2);
        for words in models {
            image.write(at, words);
            at = at.wrapping_add(u16::try_from(words.len()).unwrap_or(u16::MAX));
        }
        image.write(at, &[END, 0]);
        image
    }

    /// The image with `words` written from `address`.
    #[must_use]
    pub fn with(mut self, address: u16, words: &[u16]) -> Self {
        self.write(address, words);
        self
    }

    /// Write `words` from `address`; registers past 65535 are dropped.
    pub fn write(&mut self, address: u16, words: &[u16]) {
        for (a, w) in (address..=u16::MAX).zip(words) {
            self.registers.insert(a, *w);
        }
    }

    /// The registers of a read, or `None` when any of them is missing (a refusal).
    pub fn read(&self, read: Read) -> Option<Vec<u16>> {
        let end = u32::from(read.address) + u32::from(read.count);
        (u32::from(read.address)..end)
            .map(|a| u16::try_from(a).ok().and_then(|a| self.registers.get(&a).copied()))
            .collect()
    }

    /// Discover the models in the image.
    pub fn discover(&self) -> Inventory {
        let mut discovery = Discovery::new();
        while let Some(read) = discovery.next_read() {
            match self.read(read) {
                Some(words) => discovery.feed(&words),
                None => discovery.refused(2),
            }
        }
        discovery.finish()
    }

    /// Read and decode a found model.
    ///
    /// # Errors
    ///
    /// [`Error::Length`] when the image lacks some of its registers or the header changed.
    pub fn model(&self, found: &Found) -> Result<Model, Error> {
        let read =
            Read { address: found.address, count: u16::try_from(found.registers()).unwrap_or(u16::MAX) };
        let words = self.read(read).ok_or(Error::Length {
            model: found.id,
            address: found.address,
            expected: found.registers(),
            got: 0,
        })?;
        found.decode(words)
    }
}
