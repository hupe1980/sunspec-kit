//! A model read from a device: its registers bound to its definition.
//!
//! Layout and decoding follow the SunSpec Device Information Model Specification (DIM) v1.2
//! (SunSpec Alliance, 2024): §4.2.6 (repeat counts), §4.2.8 (scale factors), §6.1.2 (the
//! length L and contiguous groups), §6.4 (value encodings and not-implemented values).

use crate::def::{self, Count, GroupDef, ModelDef, PointDef, PointType, Scale};
use crate::error::{Error, ScaleProblem};
use crate::value::{Bits, Decimal, Enum, Text, Value};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use core::net::{Ipv4Addr, Ipv6Addr};

/// One model as the device published it: `ID`, `L` and `L` registers of body.
///
/// ```
/// use sunspec_kit::Model;
///
/// // Model 1 (common), 66 registers of body; manufacturer "Acme".
/// let mut words = vec![0u16; 68];
/// words[0] = 1;
/// words[1] = 66;
/// words[2] = u16::from_be_bytes(*b"Ac");
/// words[3] = u16::from_be_bytes(*b"me");
/// let model = Model::new(40002, words)?;
/// assert_eq!(model.get("Mn")?.to_string(), "Acme");
/// # Ok::<(), sunspec_kit::Error>(())
/// ```
#[derive(Clone, PartialEq)]
pub struct Model {
    address: u16,
    words: Vec<u16>,
    def: Option<&'static ModelDef>,
    instances: Vec<Instance>,
    warnings: Vec<Warning>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Instance {
    def: &'static GroupDef,
    parent: Option<usize>,
    index: u16,
    /// Word offset of the instance's first point in `words`.
    offset: usize,
}

/// Something about a model's layout that did not match its definition, but did not stop it
/// from being read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Warning {
    /// The model is shorter than its definition's fixed part: points past the end are absent.
    Short {
        /// Registers missing.
        missing: usize,
    },
    /// A repeating group declares more instances than the model's length holds; the
    /// instances that fit are kept (pysunspec2 issue #119 shows such devices).
    CountCut {
        /// The group.
        group: &'static str,
        /// Instances declared.
        declared: u16,
        /// Instances that fit.
        fits: u16,
    },
    /// Registers after the last group that belong to no instance.
    Trailing {
        /// How many.
        registers: usize,
    },
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Short { missing } => write!(f, "{missing} registers shorter than its definition"),
            Self::CountCut { group, declared, fits } => {
                write!(f, "{group} declares {declared} instances, {fits} fit")
            }
            Self::Trailing { registers } => write!(f, "{registers} registers after the last group"),
        }
    }
}

impl Model {
    /// Bind registers to their definition. `address` is the address of the `ID` register;
    /// `words` starts with `ID` and `L` and holds at least `L + 2` registers (more are ignored).
    ///
    /// An id without a definition gives a model whose registers are kept but whose points
    /// cannot be read ([`Error::UnknownModel`]).
    ///
    /// # Errors
    ///
    /// [`Error::Length`] when `words` holds fewer than two or fewer than `L + 2` registers.
    pub fn new(address: u16, words: impl Into<Vec<u16>>) -> Result<Self, Error> {
        let mut words = words.into();
        let (id, len) = match words.as_slice() {
            [id, len, ..] => (*id, usize::from(*len)),
            _ => return Err(Error::Length { model: 0, address, expected: 2, got: words.len() }),
        };
        let expected = len + 2;
        if words.len() < expected {
            return Err(Error::Length { model: id, address, expected, got: words.len() });
        }
        words.truncate(expected);
        let def = def::model(id);
        let mut model = Self { address, words, def, instances: Vec::new(), warnings: Vec::new() };
        if let Some(def) = def {
            model.layout(def);
        }
        Ok(model)
    }

    /// The model id.
    pub fn id(&self) -> u16 {
        self.words.first().copied().unwrap_or_default()
    }

    /// The length `L`: registers after the header.
    pub fn len(&self) -> u16 {
        self.words.get(1).copied().unwrap_or_default()
    }

    /// Whether the model has no body.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The address of the `ID` register.
    pub const fn address(&self) -> u16 {
        self.address
    }

    /// The registers: `ID`, `L`, body.
    pub fn words(&self) -> &[u16] {
        &self.words
    }

    /// The definition, if the pinned revision has one.
    pub const fn def(&self) -> Option<&'static ModelDef> {
        self.def
    }

    /// Where the layout differed from the definition without stopping the read.
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// A point's value by path: `"W"`, `"Crv[1].Pt[2].V"`. Indices count from 0; a group
    /// that does not repeat needs none (`"PFWInj.PF"`).
    ///
    /// # Errors
    ///
    /// [`Error::NotImplemented`], [`Error::NotAccumulated`], [`Error::Scale`],
    /// [`Error::Absent`], [`Error::Path`],
    /// [`Error::UnknownModel`].
    pub fn get(&self, path: &str) -> Result<Value<'_>, Error> {
        self.point(path)?.value()
    }

    /// A point by path, for its definition, address and raw registers as well as its value.
    ///
    /// # Errors
    ///
    /// [`Error::Path`] or [`Error::UnknownModel`].
    pub fn point(&self, path: &str) -> Result<Point<'_>, Error> {
        let (groups, name) = match path.rsplit_once('.') {
            Some((g, n)) => (Some(g), n),
            None => (None, path),
        };
        let mut group = self.root()?;
        if let Some(groups) = groups {
            for segment in groups.split('.') {
                let (gname, index) =
                    parse_segment(segment).ok_or_else(|| self.path_error(path, "malformed index"))?;
                let child =
                    group.inst().def.group(gname).ok_or_else(|| self.path_error(path, "no such group"))?;
                let index = match (index, child.count) {
                    (Some(i), _) => i,
                    (None, Count::Fixed(1)) => 0,
                    (None, _) => {
                        return Err(self.path_error(path, "the group repeats: give an index, e.g. Crv[0]"));
                    }
                };
                group = group.group(gname, index)?;
            }
        }
        group.point(name).ok_or_else(|| self.path_error(path, "no such point"))
    }

    /// The top-level group.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownModel`] when the model has no definition.
    pub fn root(&self) -> Result<Group<'_>, Error> {
        Group::at(self, 0).ok_or(Error::UnknownModel { model: self.id() })
    }

    /// Instance `index` of a top-level repeating group.
    ///
    /// # Errors
    ///
    /// [`Error::Path`] when there is no such group or instance.
    pub fn group(&self, name: &str, index: u16) -> Result<Group<'_>, Error> {
        self.root()?.group(name, index)
    }

    /// The instances of a top-level repeating group.
    pub fn groups<'m>(&'m self, name: &'m str) -> impl Iterator<Item = Group<'m>> + 'm {
        self.children(0).filter(move |g| g.name() == name)
    }

    /// Every point of every group instance, in register order.
    pub fn points(&self) -> impl Iterator<Item = Point<'_>> {
        (0..self.instances.len()).filter_map(move |inst| Group::at(self, inst)).flat_map(Group::points)
    }

    fn children(&self, parent: usize) -> impl Iterator<Item = Group<'_>> {
        self.instances
            .iter()
            .enumerate()
            .filter(move |(_, i)| i.parent == Some(parent))
            .map(move |(inst, node)| Group { model: self, inst, node })
    }

    fn path_error(&self, path: &str, reason: &'static str) -> Error {
        Error::Path { model: self.id(), path: path.to_string(), reason }
    }

    pub(crate) fn words_mut(&mut self) -> &mut [u16] {
        &mut self.words
    }

    /// Lay the model out again after its registers changed (a count point may have).
    pub(crate) fn relayout(&mut self) {
        self.instances.clear();
        self.warnings.clear();
        if let Some(def) = self.def {
            self.layout(def);
        }
    }

    pub(crate) fn from_parts(address: u16, words: Vec<u16>) -> Self {
        let def = words.first().and_then(|id| def::model(*id));
        let mut model = Self { address, words, def, instances: Vec::new(), warnings: Vec::new() };
        model.relayout();
        model
    }

    /// Where a read of this model may stop at or before `limit` without cutting a value in two:
    /// not inside a point, nor inside a `sync` group ("MUST be read and written atomically", DIM
    /// §4.1.2). The first `have` registers are known, the rest not yet read. `limit` itself when a
    /// single unit is longer than the read.
    pub(crate) fn cut(&self, have: usize, limit: usize) -> usize {
        let Some(def) = self.def else { return limit };
        // The repeat counts lie in the fixed part: until it is read, nothing after it has a layout.
        let fixed = own_size(&def.group);
        if have < fixed && fixed < limit && counts_points(&def.group) {
            return fixed;
        }
        let max = limit - have;
        let straddles = |start: usize, size: usize| start > have && start < limit && limit < start + size;
        let group = self
            .instances
            .iter()
            .find(|i| {
                let size = static_size(i.def);
                i.def.sync && size <= max && straddles(i.offset, size)
            })
            .map(|i| i.offset);
        group
            .or_else(|| {
                self.points().find(|p| straddles(p.offset, usize::from(p.def.size))).map(|p| p.offset)
            })
            .unwrap_or(limit)
    }

    // Layout: DIM §6.1.2 — points before groups, instances contiguous, no gaps.

    fn layout(&mut self, def: &'static ModelDef) {
        let end = self.words.len();
        let fixed: usize = def.group.points.iter().map(|p| usize::from(p.size)).sum();
        if fixed > end {
            self.warnings.push(Warning::Short { missing: fixed - end });
        }
        let after = self.lay(&def.group, None, 0, 0, end);
        if after < end {
            self.warnings.push(Warning::Trailing { registers: end - after });
        }
    }

    /// Lays out one instance and its nested groups from `offset`; returns where it ends.
    /// Every loop either consumes at least one register or stops, so the work is bounded by
    /// the model's length whatever the counts say.
    fn lay(
        &mut self,
        g: &'static GroupDef,
        parent: Option<usize>,
        index: u16,
        offset: usize,
        end: usize,
    ) -> usize {
        let me = self.instances.len();
        self.instances.push(Instance { def: g, parent, index, offset });
        let mut cursor = offset + g.points.iter().map(|p| usize::from(p.size)).sum::<usize>();
        for child in g.groups {
            let declared = match child.count {
                Count::Fixed(n) => n,
                Count::Point(name) => self.count_point(name),
                Count::Fill => {
                    let size = static_size(child).max(1);
                    let room = end.saturating_sub(cursor);
                    u16::try_from(room / size).unwrap_or(u16::MAX)
                }
            };
            let mut fits = 0;
            while fits < declared {
                if cursor >= end {
                    break;
                }
                let mark = self.instances.len();
                let next = self.lay(child, Some(me), fits, cursor, end);
                if next > end || next == cursor {
                    self.instances.truncate(mark);
                    break;
                }
                cursor = next;
                fits += 1;
            }
            if fits < declared {
                self.warnings.push(Warning::CountCut { group: child.name, declared, fits });
            }
        }
        cursor
    }

    /// A repeat count from a top-level point (DIM §4.2.6); 0 when not implemented or absent.
    fn count_point(&self, name: &str) -> u16 {
        let Some(def) = self.def else { return 0 };
        let mut offset = 0usize;
        for p in def.group.points {
            if p.name == name {
                return match self.words.get(offset) {
                    Some(&w) if w != 0xFFFF => w,
                    _ => 0,
                };
            }
            offset += usize::from(p.size);
        }
        0
    }
}

/// Registers of a group's own points.
fn own_size(g: &GroupDef) -> usize {
    g.points.iter().map(|p| usize::from(p.size)).sum()
}

/// Registers of one instance of a group whose nested groups all have fixed counts.
fn static_size(g: &GroupDef) -> usize {
    own_size(g)
        + g.groups
            .iter()
            .map(|c| match c.count {
                Count::Fixed(n) => usize::from(n) * static_size(c),
                _ => 0,
            })
            .sum::<usize>()
}

/// Whether some group in `g` repeats as often as a point says.
fn counts_points(g: &GroupDef) -> bool {
    g.groups.iter().any(|c| matches!(c.count, Count::Point(_)) || counts_points(c))
}

fn parse_segment(segment: &str) -> Option<(&str, Option<u16>)> {
    match segment.split_once('[') {
        None => Some((segment, None)),
        Some((name, rest)) => {
            let index = rest.strip_suffix(']')?.parse().ok()?;
            Some((name, Some(index)))
        }
    }
}

/// One instance of a group within a model.
#[derive(Clone, Copy)]
pub struct Group<'m> {
    model: &'m Model,
    inst: usize,
    node: &'m Instance,
}

impl<'m> Group<'m> {
    fn inst(&self) -> &'m Instance {
        self.node
    }

    fn at(model: &'m Model, inst: usize) -> Option<Self> {
        model.instances.get(inst).map(|node| Self { model, inst, node })
    }

    /// The enclosing group instance, `None` for the model's top level.
    pub(crate) fn parent(&self) -> Option<Self> {
        self.node.parent.and_then(|p| Self::at(self.model, p))
    }

    /// The instance's position in the model's layout: equal for the same instance.
    pub(crate) const fn instance(&self) -> usize {
        self.inst
    }

    /// The group's name.
    pub fn name(&self) -> &'static str {
        self.inst().def.name
    }

    /// The instance's index among its siblings.
    pub fn index(&self) -> u16 {
        self.inst().index
    }

    /// The group's definition.
    pub fn def(&self) -> &'static GroupDef {
        self.inst().def
    }

    /// The instance's path, e.g. `"Crv[1].Pt[2]"`; empty for the top-level group.
    pub fn path(&self) -> String {
        let mut parts = Vec::new();
        let mut at = Some(self.node);
        while let Some(i) = at {
            let Some(parent) = i.parent else { break };
            parts.push(match i.def.count {
                Count::Fixed(1) => String::from(i.def.name),
                _ => format!("{}[{}]", i.def.name, i.index),
            });
            at = self.model.instances.get(parent);
        }
        parts.reverse();
        parts.join(".")
    }

    /// A point's value by name.
    ///
    /// # Errors
    ///
    /// As [`Model::get`].
    pub fn get(&self, name: &str) -> Result<Value<'m>, Error> {
        self.point(name).ok_or_else(|| self.model.path_error(name, "no such point"))?.value()
    }

    /// A point by name.
    pub fn point(&self, name: &str) -> Option<Point<'m>> {
        let i = self.inst();
        let mut offset = i.offset;
        for p in i.def.points {
            if p.name == name {
                return Some(Point { model: self.model, inst: self.inst, def: p, offset });
            }
            offset += usize::from(p.size);
        }
        None
    }

    /// Instance `index` of a nested group.
    ///
    /// # Errors
    ///
    /// [`Error::Path`] when there is no such group, or [`Error::Absent`] when the instance
    /// is defined but lies outside the registers the device published.
    pub fn group(&self, name: &str, index: u16) -> Result<Group<'m>, Error> {
        let Some(def) = self.inst().def.group(name) else {
            return Err(self.model.path_error(name, "no such group"));
        };
        self.model.children(self.inst).find(|g| g.name() == name && g.index() == index).ok_or_else(|| {
            Error::Absent {
                model: self.model.id(),
                point: join(&self.path(), &format!("{}[{index}]", def.name)),
            }
        })
    }

    /// The instances of a nested group.
    pub fn groups(&self, name: &'m str) -> impl Iterator<Item = Group<'m>> + 'm {
        self.model.children(self.inst).filter(move |g| g.name() == name)
    }

    /// The address of the instance's first register.
    pub fn address(&self) -> u16 {
        u16::try_from(usize::from(self.model.address) + self.node.offset).unwrap_or(u16::MAX)
    }

    /// The instance's own registers, without its nested groups; `None` when some lie outside
    /// the model.
    pub fn raw(&self) -> Option<&'m [u16]> {
        self.model.words.get(self.node.offset..self.node.offset + own_size(self.node.def))
    }

    /// The instance's registers with every nested group's: what writing it whole writes.
    pub(crate) fn span(&self) -> Option<&'m [u16]> {
        let start = self.node.offset;
        let mut end = start + static_size(self.node.def);
        for inst in &self.model.instances {
            let mut up = inst.parent;
            while let Some(p) = up {
                if p == self.inst {
                    end = end.max(inst.offset + static_size(inst.def));
                    break;
                }
                up = self.model.instances.get(p).and_then(|i| i.parent);
            }
        }
        self.model.words.get(start..end)
    }

    /// The group's own points, in register order.
    pub fn points(self) -> impl Iterator<Item = Point<'m>> {
        let (model, inst) = (self.model, self.inst);
        let i = self.inst();
        i.def.points.iter().scan(i.offset, move |offset, def| {
            let at = *offset;
            *offset += usize::from(def.size);
            Some(Point { model, inst, def, offset: at })
        })
    }
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() { String::from(name) } else { format!("{prefix}.{name}") }
}

/// One point of one group instance.
#[derive(Clone, Copy)]
pub struct Point<'m> {
    model: &'m Model,
    inst: usize,
    def: &'static PointDef,
    offset: usize,
}

impl<'m> Point<'m> {
    /// The point's definition: type, unit, access, label.
    pub const fn def(&self) -> &'static PointDef {
        self.def
    }

    /// The point's path within the model, e.g. `"Crv[1].Pt[2].V"`.
    pub fn path(&self) -> String {
        let group = Group::at(self.model, self.inst).map(|g| g.path()).unwrap_or_default();
        join(&group, self.def.name)
    }

    /// The address of the point's first register.
    pub fn address(&self) -> u16 {
        // Offsets are bounded by the model's length, and the model ends below 65 536.
        u16::try_from(usize::from(self.model.address) + self.offset).unwrap_or(u16::MAX)
    }

    /// The point's registers; `None` when they lie outside the model.
    pub fn raw(&self) -> Option<&'m [u16]> {
        self.model.words.get(self.offset..self.offset + usize::from(self.def.size))
    }

    pub(crate) const fn offset(&self) -> usize {
        self.offset
    }

    /// The group instance the point belongs to.
    pub fn group(&self) -> Option<Group<'m>> {
        Group::at(self.model, self.inst)
    }

    /// The decoded value.
    ///
    /// # Errors
    ///
    /// [`Error::NotImplemented`] for the type's not-implemented value,
    /// [`Error::NotAccumulated`] for an optional accumulator at zero, [`Error::Scale`] when
    /// the scale factor is missing, not implemented or out of range, [`Error::Absent`] when
    /// the registers lie outside the model.
    pub fn value(&self) -> Result<Value<'m>, Error> {
        let Some(raw) = self.raw() else {
            return Err(Error::Absent { model: self.model.id(), point: self.path() });
        };
        let not_implemented =
            || Error::NotImplemented { model: self.model.id(), point: self.path(), address: self.address() };
        let ty = self.def.ty;
        if ty.is_integer()
            || matches!(ty, PointType::Sunssf | PointType::Enum16 | PointType::Enum32)
            || is_bits(ty)
        {
            let v = integer(ty, raw);
            let Some((lo, hi)) = ty.range() else { return Err(not_implemented()) };
            if v < lo || v > hi {
                return Err(match i16::try_from(v) {
                    Ok(sf) if ty == PointType::Sunssf && sf != i16::MIN => Error::Scale {
                        model: self.model.id(),
                        point: self.path(),
                        scale: self.def.name,
                        problem: ScaleProblem::OutOfRange(sf),
                    },
                    _ => not_implemented(),
                });
            }
            return Ok(match ty {
                PointType::Enum16 | PointType::Enum32 => {
                    Value::Enum(Enum::new(u32::try_from(v).unwrap_or_default(), self.def.symbols))
                }
                _ if is_bits(ty) => {
                    Value::Bits(Bits::new(u64::try_from(v).unwrap_or_default(), self.def.symbols))
                }
                _ => {
                    let zero_count = v == 0 && ty.is_accumulator();
                    let exponent = match self.def.scale {
                        None => 0,
                        Some(Scale::Fixed(e)) => e,
                        Some(Scale::Point(name)) => match self.scale(name) {
                            Ok((e, _)) => e,
                            // Neither counted nor scaled: the device leaves the counter out.
                            Err(Error::Scale { problem: ScaleProblem::NotImplemented, .. }) if zero_count => {
                                return Err(not_implemented());
                            }
                            Err(e) => return Err(e),
                        },
                    };
                    // "Points specified as mandatory MUST always have a valid value" (DIM v1.2
                    // §4.2.11): their zero is a count. An optional one may be unimplemented.
                    if zero_count && !self.def.mandatory {
                        return Err(Error::NotAccumulated {
                            model: self.model.id(),
                            point: self.path(),
                            address: self.address(),
                        });
                    }
                    Value::Number(Decimal::new(v, exponent))
                }
            });
        }
        match ty {
            PointType::Float32 => {
                let f = f32::from_bits(join32(raw));
                if f.is_nan() { Err(not_implemented()) } else { Ok(Value::Float(f64::from(f))) }
            }
            PointType::Float64 => {
                let f = f64::from_bits(join64(raw));
                if f.is_nan() { Err(not_implemented()) } else { Ok(Value::Float(f)) }
            }
            PointType::String => {
                if raw.iter().all(|w| *w == 0) {
                    Err(not_implemented())
                } else {
                    Ok(Value::Text(Text::new(raw)))
                }
            }
            PointType::Ipaddr => match join32(raw) {
                0 => Err(not_implemented()),
                v => Ok(Value::Ipv4(Ipv4Addr::from(v))),
            },
            PointType::Ipv6addr => {
                let mut v = 0u128;
                for w in raw {
                    v = (v << 16) | u128::from(*w);
                }
                if v == 0 { Err(not_implemented()) } else { Ok(Value::Ipv6(Ipv6Addr::from(v))) }
            }
            PointType::Eui48 => {
                let b = join64(raw).to_be_bytes();
                let mac = [b[2], b[3], b[4], b[5], b[6], b[7]];
                if mac == [0; 6] { Err(not_implemented()) } else { Ok(Value::Eui48(mac)) }
            }
            PointType::Raw16 => Ok(Value::Raw(raw.first().copied().unwrap_or_default())),
            // pad: "always returns 0x8000" (DIM v1.2 §6.4.1), never a value.
            _ => Err(not_implemented()),
        }
    }

    /// The scale factor `name`, found in this instance's group or the groups around it
    /// (DIM §4.2.8).
    pub(crate) fn scale(&self, name: &'static str) -> Result<(i8, Point<'m>), Error> {
        let err = |problem| Error::Scale { model: self.model.id(), point: self.path(), scale: name, problem };
        let mut at = Some(self.inst);
        while let Some(group) = at.and_then(|inst| Group::at(self.model, inst)) {
            let inst = group.inst;
            if let Some(sf) = group.point(name) {
                let raw =
                    sf.raw().and_then(|r| r.first()).copied().ok_or_else(|| err(ScaleProblem::Missing))?;
                #[allow(clippy::cast_possible_wrap)]
                let v = raw as i16;
                return match v {
                    i16::MIN => Err(err(ScaleProblem::NotImplemented)),
                    -10..=10 => Ok((i8::try_from(v).unwrap_or_default(), sf)),
                    _ => Err(err(ScaleProblem::OutOfRange(v))),
                };
            }
            at = self.model.instances.get(inst).and_then(|i| i.parent);
        }
        Err(err(ScaleProblem::Missing))
    }
}

const fn is_bits(ty: PointType) -> bool {
    matches!(ty, PointType::Bitfield16 | PointType::Bitfield32 | PointType::Bitfield64)
}

fn join32(raw: &[u16]) -> u32 {
    raw.iter().take(2).fold(0u32, |v, w| (v << 16) | u32::from(*w))
}

fn join64(raw: &[u16]) -> u64 {
    raw.iter().take(4).fold(0u64, |v, w| (v << 16) | u64::from(*w))
}

/// A register image as the type's integer: big-endian, high word first (DIM v1.2 §6.4).
#[allow(clippy::cast_possible_wrap)]
pub(crate) fn integer(ty: PointType, raw: &[u16]) -> i128 {
    let first = raw.first().copied().unwrap_or_default();
    match ty.registers() {
        Some(1) if ty.signed() => i128::from(first as i16),
        Some(1) => i128::from(first),
        Some(2) if ty.signed() => i128::from(join32(raw) as i32),
        Some(2) => i128::from(join32(raw)),
        _ if ty.signed() => i128::from(join64(raw) as i64),
        _ => i128::from(join64(raw)),
    }
}

impl fmt::Debug for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Model")
            .field("id", &self.id())
            .field("address", &self.address)
            .field("len", &self.len())
            .field("warnings", &self.warnings)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Group<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Group").field("path", &self.path()).finish()
    }
}

impl fmt::Debug for Point<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Point").field("path", &self.path()).field("address", &self.address()).finish()
    }
}

impl fmt::Display for Model {
    /// The model as a table: every point with its value and unit, or why it has none.
    /// Device text is escaped.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.def.map_or("unknown", ModelDef::name);
        writeln!(f, "model {} ({name}) at {}, {} registers", self.id(), self.address, self.len())?;
        for w in &self.warnings {
            writeln!(f, "  ! {w}")?;
        }
        let points: Vec<_> = self.points().filter(|p| !matches!(p.def.ty, PointType::Pad)).collect();
        let width = points.iter().map(|p| p.path().len()).max().unwrap_or(0);
        for p in points {
            let path = p.path();
            match p.value() {
                Ok(v) => match p.def.units {
                    Some(unit) => writeln!(f, "  {path:<width$}  {v} {}", crate::value::Escaped(unit))?,
                    None => writeln!(f, "  {path:<width$}  {v}")?,
                },
                Err(Error::NotImplemented { .. }) => writeln!(f, "  {path:<width$}  —")?,
                Err(Error::NotAccumulated { .. }) => writeln!(f, "  {path:<width$}  0 or not implemented")?,
                Err(Error::Scale { scale, problem, .. }) => {
                    writeln!(f, "  {path:<width$}  ? ({scale} {problem:?})")?;
                }
                Err(e) => writeln!(f, "  {path:<width$}  ? ({e})")?,
            }
        }
        Ok(())
    }
}
