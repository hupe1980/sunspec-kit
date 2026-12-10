//! The model definitions: every model, group and point of the pinned SunSpec Alliance
//! definitions, as static tables.
//!
//! The layout rules follow the SunSpec Device Information Model Specification (DIM) v1.2
//! (SunSpec Alliance, 2024), §4 (model, group and point attributes) and §5 (JSON encoding).

use crate::generated;

/// A model definition: its id and its top-level group.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelDef {
    /// The model id, 1..=65534.
    pub id: u16,
    /// The model's label, e.g. `"Inverter (Three Phase)"`.
    pub label: &'static str,
    /// The top-level group. Its first two points are `ID` and `L`.
    pub group: GroupDef,
}

/// A group of points, possibly repeated, possibly nested.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct GroupDef {
    /// The group's name, e.g. `"Crv"`.
    pub name: &'static str,
    /// The group's label.
    pub label: &'static str,
    /// Whether the group must be read and written as one (DIM §4.1.2, `sync`).
    pub sync: bool,
    /// How many instances the group has.
    pub count: Count,
    /// The group's own points, in register order.
    pub points: &'static [PointDef],
    /// The nested groups, after the points in register order.
    pub groups: &'static [GroupDef],
}

/// How many instances of a group a model holds (DIM §4.2.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Count {
    /// Exactly this many; the top-level group and plain nested groups are `Fixed(1)`.
    Fixed(u16),
    /// As many whole instances as the model's length holds after its fixed part
    /// (count `0` in the JSON; SunSpec Information Models 12041 v1.9 (2015): `n = (l − f) / i`).
    Fill,
    /// The value of the named point of the top-level group.
    Point(&'static str),
}

/// A point definition.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PointDef {
    /// The point's name, unique within its group, e.g. `"W"`.
    pub name: &'static str,
    /// The point's label, e.g. `"Watts"`.
    pub label: &'static str,
    /// The point's type.
    pub ty: PointType,
    /// The point's size in registers.
    pub size: u16,
    /// The scale factor applied to the raw value, if any.
    pub scale: Option<Scale>,
    /// The unit, as the definition spells it (`"W"`, `"Wh"`, `"Pct"`, …).
    pub units: Option<&'static str>,
    /// Whether the point may be written.
    pub writable: bool,
    /// Whether the definition marks the point mandatory.
    pub mandatory: bool,
    /// Whether the definition marks the point static (it does not change at run time).
    pub fixed: bool,
    /// Names for enumeration values or bit positions.
    pub symbols: &'static [Symbol],
}

/// Where a point's scale factor comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Scale {
    /// The value of a `sunssf` point, found in the point's own group or, failing that, in
    /// the enclosing groups outward.
    Point(&'static str),
    /// A constant exponent the definition fixes.
    Fixed(i8),
}

/// A named enumeration value or bit position.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Symbol {
    /// The name, e.g. `"ENABLED"`.
    pub name: &'static str,
    /// The enumeration value, or the bit position for bit fields.
    pub value: u32,
}

/// The SunSpec point types (DIM §4.2.3, §6.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointType {
    /// Signed 16-bit integer.
    Int16,
    /// Unsigned 16-bit integer.
    Uint16,
    /// Unsigned 16-bit repeat count.
    Count,
    /// 16-bit accumulator.
    Acc16,
    /// 16-bit enumeration.
    Enum16,
    /// 16-bit bit field.
    Bitfield16,
    /// A register with no meaning.
    Pad,
    /// Scale factor: a signed decimal exponent.
    Sunssf,
    /// A register with no defined interpretation.
    Raw16,
    /// Signed 32-bit integer.
    Int32,
    /// Unsigned 32-bit integer.
    Uint32,
    /// 32-bit accumulator.
    Acc32,
    /// 32-bit enumeration.
    Enum32,
    /// 32-bit bit field.
    Bitfield32,
    /// IPv4 address.
    Ipaddr,
    /// Signed 64-bit integer.
    Int64,
    /// Unsigned 64-bit integer.
    Uint64,
    /// 64-bit accumulator.
    Acc64,
    /// 64-bit bit field.
    Bitfield64,
    /// IEEE 754 single precision.
    Float32,
    /// IEEE 754 double precision.
    Float64,
    /// UTF-8 text, NUL-terminated or NUL-padded.
    String,
    /// IPv6 address.
    Ipv6addr,
    /// EUI-48 hardware address.
    Eui48,
}

impl PointType {
    /// The type's size in registers; `None` for strings, whose size the point gives.
    pub const fn registers(self) -> Option<u16> {
        Some(match self {
            Self::Int16
            | Self::Uint16
            | Self::Count
            | Self::Acc16
            | Self::Enum16
            | Self::Bitfield16
            | Self::Pad
            | Self::Sunssf
            | Self::Raw16 => 1,
            Self::Int32
            | Self::Uint32
            | Self::Acc32
            | Self::Enum32
            | Self::Bitfield32
            | Self::Ipaddr
            | Self::Float32 => 2,
            Self::Eui48 | Self::Int64 | Self::Uint64 | Self::Acc64 | Self::Bitfield64 | Self::Float64 => 4,
            Self::Ipv6addr => 8,
            Self::String => return None,
        })
    }

    /// The name the definitions use, e.g. `"uint16"`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Int16 => "int16",
            Self::Uint16 => "uint16",
            Self::Count => "count",
            Self::Acc16 => "acc16",
            Self::Enum16 => "enum16",
            Self::Bitfield16 => "bitfield16",
            Self::Pad => "pad",
            Self::Sunssf => "sunssf",
            Self::Raw16 => "raw16",
            Self::Int32 => "int32",
            Self::Uint32 => "uint32",
            Self::Acc32 => "acc32",
            Self::Enum32 => "enum32",
            Self::Bitfield32 => "bitfield32",
            Self::Ipaddr => "ipaddr",
            Self::Int64 => "int64",
            Self::Uint64 => "uint64",
            Self::Acc64 => "acc64",
            Self::Bitfield64 => "bitfield64",
            Self::Float32 => "float32",
            Self::Float64 => "float64",
            Self::String => "string",
            Self::Ipv6addr => "ipv6addr",
            Self::Eui48 => "eui48",
        }
    }

    /// The type of a definition's type name.
    pub fn from_name(name: &str) -> Option<Self> {
        ALL.iter().copied().find(|t| t.name() == name)
    }

    /// Whether the type is an integer that a scale factor may apply to.
    pub(crate) const fn is_integer(self) -> bool {
        matches!(
            self,
            Self::Int16
                | Self::Uint16
                | Self::Count
                | Self::Acc16
                | Self::Int32
                | Self::Uint32
                | Self::Acc32
                | Self::Int64
                | Self::Uint64
                | Self::Acc64
        )
    }

    /// Whether the type is an accumulator, whose zero is "not accumulated" (DIM v1.2
    /// §6.4.1–§6.4.3).
    pub(crate) const fn is_accumulator(self) -> bool {
        matches!(self, Self::Acc16 | Self::Acc32 | Self::Acc64)
    }

    /// The inclusive range of raw values that are values, not the not-implemented marker
    /// (DIM v1.2 §6.4.1–§6.4.3, §6.4.8). `None` for non-integer types.
    pub(crate) const fn range(self) -> Option<(i128, i128)> {
        Some(match self {
            Self::Int16 => (-32_767, 32_767),
            Self::Sunssf => (-10, 10),
            Self::Uint16 | Self::Count | Self::Enum16 => (0, 65_534),
            Self::Acc16 => (0, 65_535),
            Self::Bitfield16 => (0, 0x7FFF),
            Self::Int32 => (-2_147_483_647, 2_147_483_647),
            Self::Uint32 | Self::Enum32 => (0, 4_294_967_294),
            Self::Acc32 => (0, 4_294_967_295),
            Self::Bitfield32 => (0, 0x7FFF_FFFF),
            Self::Int64 => (-9_223_372_036_854_775_807, 9_223_372_036_854_775_807),
            Self::Uint64 => (0, 18_446_744_073_709_551_614),
            Self::Acc64 | Self::Bitfield64 => (0, 0x7FFF_FFFF_FFFF_FFFF),
            _ => return None,
        })
    }

    pub(crate) const fn signed(self) -> bool {
        matches!(self, Self::Int16 | Self::Sunssf | Self::Int32 | Self::Int64)
    }
}

const ALL: [PointType; 24] = [
    PointType::Int16,
    PointType::Uint16,
    PointType::Count,
    PointType::Acc16,
    PointType::Enum16,
    PointType::Bitfield16,
    PointType::Pad,
    PointType::Sunssf,
    PointType::Raw16,
    PointType::Int32,
    PointType::Uint32,
    PointType::Acc32,
    PointType::Enum32,
    PointType::Bitfield32,
    PointType::Ipaddr,
    PointType::Int64,
    PointType::Uint64,
    PointType::Acc64,
    PointType::Bitfield64,
    PointType::Float32,
    PointType::Float64,
    PointType::String,
    PointType::Ipv6addr,
    PointType::Eui48,
];

impl ModelDef {
    /// The model's name: its top-level group's name, e.g. `"inverter"` or `"DERMeasureAC"`.
    pub const fn name(&self) -> &'static str {
        self.group.name
    }

    /// The registers of the model's fixed part (`ID` and `L` included), before any
    /// repeating group.
    pub fn fixed_len(&self) -> u16 {
        self.group.points.iter().map(|p| p.size).sum()
    }
}

impl GroupDef {
    /// A point of this group by name.
    pub fn point(&self, name: &str) -> Option<&'static PointDef> {
        self.points.iter().find(|p| p.name == name)
    }

    /// A nested group by name.
    pub fn group(&self, name: &str) -> Option<&'static GroupDef> {
        self.groups.iter().find(|g| g.name == name)
    }
}

/// The definition of a model, if the pinned revision has one.
///
/// ```
/// let def = sunspec_kit::model(103).unwrap();
/// assert_eq!(def.label, "Inverter (Three Phase)");
/// ```
pub fn model(id: u16) -> Option<&'static ModelDef> {
    let models: &'static [ModelDef] = &generated::MODELS;
    models.binary_search_by_key(&id, |m| m.id).ok().and_then(|i| models.get(i))
}

/// Every model of the pinned revision, by id.
pub fn models() -> &'static [ModelDef] {
    &generated::MODELS
}

/// The revision of the SunSpec Alliance model definitions the tables were generated from.
pub const DEFINITIONS: &str = generated::REVISION;

// Constructors for the generated tables, which keeps `generated.rs` one line per point.

#[allow(clippy::too_many_arguments)] // one positional row per point keeps the tables readable
pub(crate) const fn point(
    name: &'static str,
    label: &'static str,
    ty: PointType,
    size: u16,
    scale: Option<Scale>,
    units: Option<&'static str>,
    flags: u8,
    symbols: &'static [Symbol],
) -> PointDef {
    PointDef {
        name,
        label,
        ty,
        size,
        scale,
        units,
        writable: flags & RW != 0,
        mandatory: flags & M != 0,
        fixed: flags & S != 0,
        symbols,
    }
}

pub(crate) const fn group(
    name: &'static str,
    label: &'static str,
    sync: bool,
    count: Count,
    points: &'static [PointDef],
    groups: &'static [GroupDef],
) -> GroupDef {
    GroupDef { name, label, sync, count, points, groups }
}

pub(crate) const fn symbol(name: &'static str, value: u32) -> Symbol {
    Symbol { name, value }
}

pub(crate) const fn def(id: u16, label: &'static str, group: GroupDef) -> ModelDef {
    ModelDef { id, label, group }
}

/// Point flag: writable.
pub(crate) const RW: u8 = 1;
/// Point flag: mandatory.
pub(crate) const M: u8 = 2;
/// Point flag: static.
pub(crate) const S: u8 = 4;
