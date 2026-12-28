//! Checked writes: point settings turned into register writes, and their read-back verified.
//!
//! Encoding is the inverse of decoding (SunSpec Device Information Model Specification v1.2,
//! SunSpec Alliance, 2024, §6.4) with the same refusals: the scale factor comes from the same
//! snapshot and must be implemented and within −10..=10 (§6.4.8); a value outside the type's
//! range or equal to its not-implemented marker is not written. Points of a `sync` group are
//! written together (§4.1.2).

use crate::def::{Count, PointDef, PointType, Scale};
use crate::error::Error;
use crate::model::{Model, Point};
use crate::value::Decimal;
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

/// The most registers one "write multiple registers" request carries (function 16).
pub const MAX_WRITE: usize = 123;

/// A value to write.
///
/// Numbers convert from `f64`, `i32`, `i64`, `u32` and [`Decimal`]; a `&str` is an
/// enumeration symbol for `enum` points and text for `string` points.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Input<'a> {
    /// A number in the point's unit, taken as the shortest decimal that reads back as it, then
    /// scaled and rounded to the nearest representable value. [`Written::value`] shows the
    /// result. A nonzero number that would round to zero is refused.
    Number(f64),
    /// An exact number in the point's unit, scaled and rounded in the same way.
    Decimal(Decimal),
    /// An enumeration symbol (`"ENABLED"`) or text, by the point's type.
    Str(&'a str),
    /// A bit field's raw value.
    Bits(u64),
}

impl From<f64> for Input<'_> {
    fn from(v: f64) -> Self {
        Self::Number(v)
    }
}

impl From<i32> for Input<'_> {
    fn from(v: i32) -> Self {
        Self::Decimal(Decimal::new(i128::from(v), 0))
    }
}

impl From<i64> for Input<'_> {
    fn from(v: i64) -> Self {
        Self::Decimal(Decimal::new(i128::from(v), 0))
    }
}

impl From<u32> for Input<'_> {
    fn from(v: u32) -> Self {
        Self::Decimal(Decimal::new(i128::from(v), 0))
    }
}

impl From<Decimal> for Input<'_> {
    fn from(v: Decimal) -> Self {
        Self::Decimal(v)
    }
}

impl<'a> From<&'a str> for Input<'a> {
    fn from(v: &'a str) -> Self {
        Self::Str(v)
    }
}

/// An ordered list of register writes for one model instance, checked before anything is
/// sent. Build one with [`Model::write`], [`Model::plan`] or a [control](crate::PowerLimit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    model: u16,
    address: u16,
    steps: Vec<Step>,
    scales: Vec<ScaleUsed>,
    /// Registers a re-read must show besides those written, e.g. an adopted curve.
    expect: Vec<Expect>,
    /// The point reporting an adoption's result: `COMPLETED` (1), `IN_PROGRESS` (0), `FAILED` (2).
    adoption: Option<(String, u16)>,
}

/// One write request: contiguous registers from `address`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    address: u16,
    words: Vec<u16>,
    written: Vec<Written>,
    /// The sync group instance the step writes whole, if any.
    sync: Option<usize>,
    /// A request the device acts on and may reset (an adopt request): not compared on re-read.
    command: bool,
}

/// A point a step sets, and the value the device will hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The point's path.
    pub path: String,
    /// The address of its first register.
    pub address: u16,
    /// Its registers as written.
    pub words: Vec<u16>,
    /// The value as the device will report it: the rounded number, the symbol, the text.
    pub value: String,
}

/// Where a planned point's registers come from.
#[derive(Clone)]
pub(crate) enum Source<'a> {
    /// A value to encode with the point's checks.
    Set(Input<'a>),
    /// Registers copied as they are (from the active curve), and how the device shows them.
    Keep(Vec<u16>, String),
}

/// Registers a re-read must show that the plan does not write itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Expect {
    pub(crate) path: String,
    pub(crate) address: u16,
    pub(crate) words: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScaleUsed {
    path: String,
    address: u16,
    raw: u16,
}

impl Step {
    /// The first register.
    pub const fn address(&self) -> u16 {
        self.address
    }

    /// The registers to write.
    pub fn words(&self) -> &[u16] {
        &self.words
    }

    /// The points the step sets.
    pub fn written(&self) -> &[Written] {
        &self.written
    }

    /// Whether the step is a request the device acts on, such as adopting a curve: its
    /// register is not compared on re-read, because the device may reset it.
    pub const fn is_command(&self) -> bool {
        self.command
    }
}

impl Plan {
    /// The model id the plan was built for.
    pub const fn model(&self) -> u16 {
        self.model
    }

    /// The address of that model instance's `ID` register.
    pub const fn address(&self) -> u16 {
        self.address
    }

    /// The writes, in the order they must be sent.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Mark every step a command: sent, never compared on re-read.
    pub(crate) fn into_command(mut self) -> Self {
        for s in &mut self.steps {
            s.command = true;
        }
        self
    }

    /// Require a re-read to show `expect`, and the adoption result at `result` COMPLETED.
    pub(crate) fn expecting(mut self, expect: Vec<Expect>, result: Option<(String, u16)>) -> Self {
        self.expect.extend(expect);
        self.adoption = result.or(self.adoption);
        self
    }

    /// Append another plan for the same model instance.
    ///
    /// # Errors
    ///
    /// [`Error::Path`] when `next` was built for another model or address.
    pub fn then(mut self, next: Self) -> Result<Self, Error> {
        if (next.model, next.address) != (self.model, self.address) {
            return Err(Error::Path {
                model: next.model,
                path: format!("model {} at {}", next.model, next.address),
                reason: "a plan covers one model instance",
            });
        }
        self.steps.extend(next.steps);
        for s in next.scales {
            if !self.scales.contains(&s) {
                self.scales.push(s);
            }
        }
        self.expect.extend(next.expect);
        self.adoption = self.adoption.or(next.adoption);
        Ok(self)
    }

    /// Compare a re-read of the model with the plan: every written register and every scale
    /// factor the encoding used must read back as planned.
    ///
    /// Verified means the registers agree. It does not mean the device acted on them: that is
    /// for its measurements to show.
    pub fn verify(&self, reread: &Model) -> Verification {
        if (reread.id(), reread.address()) != (self.model, self.address) {
            return Verification::WrongModel {
                expected: (self.model, self.address),
                found: (reread.id(), reread.address()),
            };
        }
        let at = |address: u16, n: usize| {
            let offset = usize::from(address.wrapping_sub(self.address));
            reread.words().get(offset..offset + n).map(<[u16]>::to_vec).unwrap_or_default()
        };
        let mut mismatches = Vec::new();
        if let Some((path, address)) = &self.adoption {
            match at(*address, 1).as_slice() {
                [1] => {}
                [0] => return Verification::Pending { path: path.clone() },
                observed => {
                    mismatches.push(Mismatch {
                        path: path.clone(),
                        planned: vec![1],
                        observed: observed.to_vec(),
                    });
                }
            }
        }
        for e in &self.expect {
            let observed = at(e.address, e.words.len());
            if observed != e.words {
                mismatches.push(Mismatch { path: e.path.clone(), planned: e.words.clone(), observed });
            }
        }
        for s in &self.scales {
            let observed = at(s.address, 1);
            if observed != [s.raw] {
                mismatches.push(Mismatch { path: s.path.clone(), planned: vec![s.raw], observed });
            }
        }
        for w in self.steps.iter().filter(|s| !s.command).flat_map(|s| &s.written) {
            let observed = at(w.address, w.words.len());
            if observed != w.words {
                mismatches.push(Mismatch { path: w.path.clone(), planned: w.words.clone(), observed });
            }
        }
        if mismatches.is_empty() { Verification::Verified } else { Verification::Mismatch(mismatches) }
    }
}

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "model {} at {}:", self.model, self.address)?;
        for (i, s) in self.steps.iter().enumerate() {
            let points: Vec<_> = s.written.iter().map(|w| format!("{} = {}", w.path, w.value)).collect();
            writeln!(f, "  {}. write {} at {}: {}", i + 1, s.words.len(), s.address, points.join(", "))?;
        }
        Ok(())
    }
}

/// The result of comparing a re-read with a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Verification {
    /// Every written register and every scale factor used reads back as planned.
    Verified,
    /// Some do not.
    Mismatch(Vec<Mismatch>),
    /// The device is still adopting the settings (its result point reads `IN_PROGRESS`): verify
    /// again later with [`Device::verify`](crate::Device::verify).
    Pending {
        /// The result point.
        path: String,
    },
    /// The re-read is another model or another instance: `(id, address)` expected and found.
    WrongModel {
        /// The plan's model.
        expected: (u16, u16),
        /// The re-read's model.
        found: (u16, u16),
    },
}

impl Verification {
    /// Whether the registers agree.
    pub const fn is_verified(&self) -> bool {
        matches!(self, Self::Verified)
    }
}

/// A point or scale factor that reads back differently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    /// Its path.
    pub path: String,
    /// The registers planned.
    pub planned: Vec<u16>,
    /// The registers read back.
    pub observed: Vec<u16>,
}

impl fmt::Display for Verification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Verified => f.write_str("verified: the registers read back as written"),
            Self::Mismatch(m) => {
                f.write_str("mismatch:")?;
                for m in m {
                    write!(f, " {} planned {:04x?} read {:04x?};", m.path, m.planned, m.observed)?;
                }
                Ok(())
            }
            Self::Pending { path } => write!(f, "pending: {path} reads IN_PROGRESS, verify again later"),
            Self::WrongModel { expected, found } => write!(
                f,
                "the re-read is model {} at {}, the plan is for model {} at {}",
                found.0, found.1, expected.0, expected.1
            ),
        }
    }
}

impl Model {
    /// Plan writing one point.
    ///
    /// ```
    /// use sunspec_kit::Model;
    ///
    /// let mut model = Model::blank(704, 40_100).unwrap();
    /// model.set("WMaxLimPct_SF", -2)?;
    /// let plan = model.write("WMaxLimPct", 60.0)?;
    /// assert_eq!(plan.steps()[0].words(), [6000]);
    /// # Ok::<(), sunspec_kit::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`], [`Error::Scale`], [`Error::Unrepresentable`], [`Error::Path`].
    pub fn write<'a>(&self, path: &str, value: impl Into<Input<'a>>) -> Result<Plan, Error> {
        self.plan([(path, value.into())])
    }

    /// Plan writing several points in the given order. Points of the same `sync` group instance
    /// share one step, which writes the whole group; consecutive points in contiguous ascending
    /// registers share one request. A point may be planned once.
    ///
    /// # Errors
    ///
    /// As [`write`](Self::write). Nothing is planned if any point is refused.
    pub fn plan<'a, 'p>(
        &self,
        points: impl IntoIterator<Item = (&'p str, Input<'a>)>,
    ) -> Result<Plan, Error> {
        self.plan_sources(points.into_iter().map(|(p, i)| (p, Source::Set(i))))
    }

    pub(crate) fn plan_sources<'a, 'p>(
        &self,
        points: impl IntoIterator<Item = (&'p str, Source<'a>)>,
    ) -> Result<Plan, Error> {
        let mut plan = Plan {
            model: self.id(),
            address: self.address(),
            steps: Vec::new(),
            scales: Vec::new(),
            expect: Vec::new(),
            adoption: None,
        };
        let mut planned = BTreeSet::new();
        for (path, source) in points {
            let point = self.point(path)?;
            if !planned.insert(point.address()) {
                return Err(Error::Path {
                    model: self.id(),
                    path: point.path(),
                    reason: "planned twice: a plan sets each point once",
                });
            }
            if !point.def().writable {
                return Err(Error::ReadOnly { model: self.id(), point: point.path() });
            }
            let (words, value) = match source {
                Source::Set(input) => {
                    let (exponent, scale) = scale_of(&point)?;
                    if let Some(s) = scale.filter(|s| !plan.scales.contains(s)) {
                        plan.scales.push(s);
                    }
                    encode(self.id(), &point, input, exponent)?
                }
                Source::Keep(words, shown) if words.len() == usize::from(point.def().size) => (words, shown),
                Source::Keep(..) => return Err(absent(self, &point)),
            };
            let written = Written { path: point.path(), address: point.address(), words, value };
            // The outermost sync group around the point: a nested sync group is part of it,
            // and the whole is written in one request (§4.1.2).
            let mut group = None;
            let mut at = point.group();
            while let Some(g) = at {
                if g.def().sync {
                    group = Some(g);
                }
                at = g.parent();
            }
            match group {
                Some(g) => {
                    let start = g.address();
                    let existing = plan.steps.iter_mut().find(|s| s.sync == Some(g.instance()));
                    let step = if let Some(s) = existing {
                        s
                    } else {
                        let words = g.span().map(<[u16]>::to_vec).unwrap_or_default();
                        plan.steps.push(Step {
                            address: start,
                            words,
                            written: Vec::new(),
                            sync: Some(g.instance()),
                            command: false,
                        });
                        plan.steps.last_mut().ok_or_else(|| absent(self, &point))?
                    };
                    let offset = usize::from(written.address.wrapping_sub(start));
                    let slot = step
                        .words
                        .get_mut(offset..offset + written.words.len())
                        .ok_or_else(|| absent(self, &point))?;
                    slot.copy_from_slice(&written.words);
                    step.written.push(written);
                }
                None => plan.steps.push(Step {
                    address: written.address,
                    words: written.words.clone(),
                    written: vec![written],
                    sync: None,
                    command: false,
                }),
            }
        }
        // Consecutive steps over contiguous registers go in one request: the registers ascend
        // in the order the steps were planned, so the order is kept with fewer round trips.
        let mut merged: Vec<Step> = Vec::with_capacity(plan.steps.len());
        for step in plan.steps {
            match merged.last_mut() {
                Some(prev)
                    if usize::from(step.address) == usize::from(prev.address) + prev.words.len()
                        && prev.words.len() + step.words.len() <= MAX_WRITE =>
                {
                    prev.words.extend_from_slice(&step.words);
                    prev.written.extend(step.written);
                }
                _ => merged.push(step),
            }
        }
        plan.steps = merged;
        if let Some(s) = plan.steps.iter().find(|s| s.words.len() > MAX_WRITE) {
            return Err(Error::Unrepresentable {
                model: self.id(),
                point: s.written.first().map(|w| w.path.clone()).unwrap_or_default(),
                reason: format!(
                    "a step of {} registers exceeds one write request ({MAX_WRITE})",
                    s.words.len()
                ),
            });
        }
        Ok(plan)
    }

    /// `value` rounded toward zero at the device's scale factor: a limit rounded away from it
    /// would allow more than was asked.
    pub(crate) fn at_most(&self, path: &str, value: f64) -> Result<Input<'static>, Error> {
        let (exponent, _) = scale_of(&self.point(path)?)?;
        let floor = Decimal::from_f64(value).and_then(|d| rescale(d, exponent));
        Ok(floor.map_or(Input::Number(value), |(q, _)| Input::Decimal(Decimal::new(q, exponent))))
    }

    /// A model filled with not-implemented values, for simulating a device: `ID` and `L` set,
    /// every repeating group with `repeats` instances (count points set accordingly). `None`
    /// for an id without a definition.
    pub fn blank(id: u16, address: u16) -> Option<Self> {
        Self::blank_with(id, address, 1)
    }

    /// As [`blank`](Self::blank), with `repeats` instances of every repeating group.
    pub fn blank_with(id: u16, address: u16, repeats: u16) -> Option<Self> {
        let def = crate::def::model(id)?;
        let mut words = Vec::new();
        let counts: Vec<&str> = count_points(&def.group);
        fill(&def.group, repeats, &counts, true, &mut words);
        if let Some(w) = words.first_mut() {
            *w = id;
        }
        let len = u16::try_from(words.len().saturating_sub(2)).ok()?;
        if let Some(w) = words.get_mut(1) {
            *w = len;
        }
        Some(Self::from_parts(address, words))
    }

    /// Set a point in this copy of the model, whether or not it is writable: for simulators and
    /// tests. Devices are changed with a [`Plan`].
    ///
    /// # Errors
    ///
    /// [`Error::Scale`], [`Error::Unrepresentable`], [`Error::Path`].
    pub fn set<'a>(&mut self, path: &str, value: impl Into<Input<'a>>) -> Result<(), Error> {
        let point = self.point(path)?;
        let (exponent, _) = scale_of(&point)?;
        let (words, _) = encode(self.id(), &point, value.into(), exponent)?;
        let offset = point.offset();
        let id = self.id();
        let slot = self
            .words_mut()
            .get_mut(offset..offset + words.len())
            .ok_or_else(|| Error::Absent { model: id, point: String::from(path) })?;
        slot.copy_from_slice(&words);
        self.relayout();
        Ok(())
    }

    /// Apply a plan's writes to this copy of the model, as a simulated device would.
    ///
    /// # Errors
    ///
    /// [`Error::Path`] when the plan is for another model instance.
    pub fn apply(&mut self, plan: &Plan) -> Result<(), Error> {
        if (plan.model, plan.address) != (self.id(), self.address()) {
            return Err(Error::Path {
                model: plan.model,
                path: String::new(),
                reason: "the plan is for another model instance",
            });
        }
        let base = self.address();
        for step in &plan.steps {
            let offset = usize::from(step.address.wrapping_sub(base));
            if let Some(slot) = self.words_mut().get_mut(offset..offset + step.words.len()) {
                slot.copy_from_slice(&step.words);
            }
        }
        self.relayout();
        Ok(())
    }
}

fn absent(model: &Model, point: &Point<'_>) -> Error {
    Error::Absent { model: model.id(), point: point.path() }
}

fn scale_of(point: &Point<'_>) -> Result<(i8, Option<ScaleUsed>), Error> {
    match point.def().scale {
        None => Ok((0, None)),
        Some(Scale::Fixed(e)) => Ok((e, None)),
        Some(Scale::Point(name)) => {
            let (e, sf) = point.scale(name)?;
            let raw = sf.raw().and_then(|r| r.first()).copied().unwrap_or_default();
            Ok((e, Some(ScaleUsed { path: sf.path(), address: sf.address(), raw })))
        }
    }
}

fn count_points(g: &crate::def::GroupDef) -> Vec<&'static str> {
    let mut out = Vec::new();
    for c in g.groups {
        if let Count::Point(name) = c.count {
            out.push(name);
        }
        out.extend(count_points(c));
    }
    out
}

fn fill(g: &crate::def::GroupDef, repeats: u16, counts: &[&str], top: bool, out: &mut Vec<u16>) {
    for p in g.points {
        if top && counts.contains(&p.name) {
            out.push(repeats);
            continue;
        }
        out.extend(not_implemented(p));
    }
    for c in g.groups {
        let n = match c.count {
            Count::Fixed(n) => n,
            Count::Fill | Count::Point(_) => repeats,
        };
        for _ in 0..n {
            fill(c, repeats, counts, false, out);
        }
    }
}

/// A point's not-implemented registers (DIM v1.2 §6.4).
fn not_implemented(p: &PointDef) -> Vec<u16> {
    let n = usize::from(p.size);
    let first = match p.ty {
        PointType::Int16 | PointType::Sunssf | PointType::Pad | PointType::Int32 | PointType::Int64 => 0x8000,
        PointType::Float32 => 0x7FC0,
        PointType::Float64 => 0x7FF8,
        PointType::Acc16
        | PointType::Acc32
        | PointType::Acc64
        | PointType::Ipaddr
        | PointType::Ipv6addr
        | PointType::Eui48
        | PointType::String
        | PointType::Raw16 => 0,
        _ => 0xFFFF,
    };
    let rest = if first == 0xFFFF { 0xFFFF } else { 0 };
    let mut words = vec![rest; n];
    if let Some(w) = words.first_mut() {
        *w = first;
    }
    words
}

/// The low `n` registers of `bits`, high word first.
#[allow(clippy::cast_possible_truncation)] // taking 16 bits at a time is the point
fn split(bits: u64, n: u32) -> Vec<u16> {
    (0..n).rev().map(|i| (bits >> (16 * i)) as u16).collect()
}

fn pow10(k: u32) -> Option<i128> {
    10i128.checked_pow(k)
}

/// `value` in units of `10^exponent`: the quotient toward zero, and whether the rest is at
/// least half a unit. `None` when it does not fit.
fn rescale(value: Decimal, exponent: i8) -> Option<(i128, bool)> {
    let shift = i32::from(value.exponent()) - i32::from(exponent);
    if shift >= 0 {
        return Some((value.mantissa().checked_mul(pow10(shift.unsigned_abs())?)?, false));
    }
    // A divisor beyond i128 exceeds every mantissa by far: nothing is left.
    let Some(d) = pow10(shift.unsigned_abs()) else { return Some((0, false)) };
    let (q, r) = (value.mantissa() / d, (value.mantissa() % d).abs());
    Some((q, r >= d - r))
}

/// `value` in units of `10^exponent`, rounded half away from zero.
fn nearest(value: Decimal, exponent: i8) -> Option<i128> {
    rescale(value, exponent).map(|(q, half)| if half { q + value.mantissa().signum() } else { q })
}

fn encode(
    model: u16,
    point: &Point<'_>,
    input: Input<'_>,
    exponent: i8,
) -> Result<(Vec<u16>, String), Error> {
    let def = point.def();
    let refuse = |reason: String| Error::Unrepresentable { model, point: point.path(), reason };
    let size = usize::from(def.size);
    match def.ty {
        PointType::Float32 | PointType::Float64 => {
            let v = match input {
                Input::Number(v) => v,
                Input::Decimal(d) => d.to_f64(),
                _ => return Err(refuse(String::from("a float point takes a number"))),
            };
            if !v.is_finite() {
                return Err(refuse(String::from("not finite")));
            }
            if def.ty == PointType::Float32 {
                #[allow(clippy::cast_possible_truncation)]
                let f = v as f32;
                if !f.is_finite() {
                    return Err(refuse(String::from("outside the float32 range")));
                }
                Ok((split(u64::from(f.to_bits()), 2), f.to_string()))
            } else {
                Ok((split(v.to_bits(), 4), v.to_string()))
            }
        }
        PointType::String => {
            let Input::Str(s) = input else { return Err(refuse(String::from("a string point takes text"))) };
            if s.is_empty() || s.len() > size * 2 || s.contains('\0') {
                return Err(refuse(format!("text must be 1..={} bytes without NUL", size * 2)));
            }
            let mut bytes = s.as_bytes().to_vec();
            bytes.resize(size * 2, 0);
            let words = bytes
                .chunks(2)
                .map(|c| {
                    u16::from_be_bytes([c.first().copied().unwrap_or(0), c.get(1).copied().unwrap_or(0)])
                })
                .collect();
            Ok((words, String::from(s)))
        }
        PointType::Enum16
        | PointType::Enum32
        | PointType::Bitfield16
        | PointType::Bitfield32
        | PointType::Bitfield64 => {
            let raw = match input {
                Input::Str(name) => match def.symbols.iter().find(|s| s.name == name) {
                    Some(s) if matches!(def.ty, PointType::Enum16 | PointType::Enum32) => i128::from(s.value),
                    _ => return Err(refuse(format!("no symbol {name}"))),
                },
                Input::Bits(b) => i128::from(b),
                Input::Decimal(d) => whole(d).ok_or_else(|| refuse(String::from("takes a whole number")))?,
                Input::Number(v) => Decimal::from_f64(v)
                    .and_then(whole)
                    .ok_or_else(|| refuse(String::from("takes a whole number")))?,
            };
            let words = integer_words(def.ty, size, raw).ok_or_else(|| refuse(range_reason(def.ty)))?;
            // As decoding will show it: the symbol's name, or the set bits' names.
            let value = match def.ty {
                PointType::Enum16 | PointType::Enum32 => {
                    crate::value::Enum::new(u32::try_from(raw).unwrap_or_default(), def.symbols).to_string()
                }
                _ => crate::value::Bits::new(u64::try_from(raw).unwrap_or_default(), def.symbols).to_string(),
            };
            Ok((words, value))
        }
        ty if ty.is_integer() || matches!(ty, PointType::Raw16 | PointType::Sunssf) => {
            let number = match input {
                Input::Number(v) if v.is_finite() => {
                    Decimal::from_f64(v).ok_or_else(|| refuse(range_reason(ty)))?
                }
                Input::Number(_) => return Err(refuse(String::from("not finite"))),
                Input::Decimal(d) => d,
                Input::Bits(b) => Decimal::new(i128::from(b), exponent),
                Input::Str(_) => return Err(refuse(String::from("a number point takes a number"))),
            };
            let decimal =
                Decimal::new(nearest(number, exponent).ok_or_else(|| refuse(range_reason(ty)))?, exponent);
            if decimal.mantissa() == 0 && number.mantissa() != 0 {
                return Err(refuse(format!("{number} rounds to 0 at the scale factor {exponent}")));
            }
            let words =
                integer_words(ty, size, decimal.mantissa()).ok_or_else(|| refuse(range_reason(ty)))?;
            Ok((words, decimal.to_string()))
        }
        _ => Err(refuse(format!("{} points are not written", def.ty.name()))),
    }
}

/// `d` as an integer, if it is one.
fn whole(d: Decimal) -> Option<i128> {
    let (q, _) = rescale(d, 0)?;
    (Decimal::new(q, 0) == d).then_some(q)
}

fn range_reason(ty: PointType) -> String {
    match ty.range() {
        Some((lo, hi)) => {
            format!("the raw {} must lie in {lo}..={hi}", ty.name())
        }
        None => format!("{} has no integer range", ty.name()),
    }
}

/// An integer as the type's registers, `None` outside the type's range of values.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn integer_words(ty: PointType, size: usize, raw: i128) -> Option<Vec<u16>> {
    if ty == PointType::Raw16 {
        return u16::try_from(raw).ok().map(|w| vec![w]);
    }
    let (lo, hi) = ty.range()?;
    if raw < lo || raw > hi {
        return None;
    }
    let bits = raw as u128;
    Some((0..size).rev().map(|i| (bits >> (16 * i)) as u16).collect())
}
