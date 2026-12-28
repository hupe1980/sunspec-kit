//! Decoded values.

use crate::def::Symbol;
use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::fmt;
use core::hash::{Hash, Hasher};
use core::net::{Ipv4Addr, Ipv6Addr};

/// An exact decimal number: `mantissa × 10^exponent`.
///
/// A SunSpec integer point and its scale factor are exactly this, so nothing is lost: an
/// energy counter of `uint64` range keeps every digit, and `230.1` stays `2301e-1` rather
/// than the nearest binary float.
///
/// ```
/// use sunspec_kit::Decimal;
/// let d = Decimal::new(2301, -1);
/// assert_eq!(d.to_string(), "230.1");
/// assert_eq!(d.to_f64(), 230.1);
///
/// // Compared as numbers, whatever the scale factor.
/// assert_eq!(Decimal::new(2310, -1), Decimal::new(231, 0));
/// assert!(d < Decimal::new(231, 0));
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Decimal {
    mantissa: i128,
    exponent: i8,
}

const POW10: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18,
    1e19, 1e20, 1e21, 1e22,
];

impl Decimal {
    /// `mantissa × 10^exponent`.
    pub const fn new(mantissa: i128, exponent: i8) -> Self {
        Self { mantissa, exponent }
    }

    /// The integer part before scaling: the raw register value.
    pub const fn mantissa(self) -> i128 {
        self.mantissa
    }

    /// The decimal exponent: the scale factor.
    pub const fn exponent(self) -> i8 {
        self.exponent
    }

    /// The shortest decimal that reads back as `v`: `0.1` is `1e-1`, not the binary fraction
    /// next to it. `None` when `v` is not finite or its exponent does not fit.
    ///
    /// ```
    /// use sunspec_kit::Decimal;
    /// assert_eq!(Decimal::from_f64(0.285), Some(Decimal::new(285, -3)));
    /// assert_eq!(Decimal::from_f64(f64::NAN), None);
    /// ```
    pub fn from_f64(v: f64) -> Option<Self> {
        if !v.is_finite() {
            return None;
        }
        // `{:e}` prints the shortest digits that read back as `v`: at most 17 of them.
        let text = alloc::format!("{v:e}");
        let (digits, exponent) = text.split_once('e')?;
        let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
        let mantissa = alloc::format!("{int}{frac}").parse().ok()?;
        let exponent = exponent.parse::<i32>().ok()? - i32::try_from(frac.len()).ok()?;
        Some(Self { mantissa, exponent: i8::try_from(exponent).ok()? })
    }

    /// Mantissa and exponent without trailing zeros: the same for equal numbers.
    const fn reduced(self) -> (i128, i16) {
        let (mut m, mut e) = (self.mantissa, self.exponent as i16);
        if m == 0 {
            return (0, 0);
        }
        while m % 10 == 0 {
            m /= 10;
            e += 1;
        }
        (m, e)
    }

    /// The nearest `f64`. Exact for every scale factor SunSpec allows and every mantissa up
    /// to 2^53, because `10^k` for `k ≤ 22` is exact in `f64` and division rounds once.
    #[allow(clippy::cast_precision_loss)]
    pub fn to_f64(self) -> f64 {
        let m = self.mantissa as f64;
        let k = usize::from(self.exponent.unsigned_abs());
        match POW10.get(k) {
            Some(p) if self.exponent >= 0 => m * p,
            Some(p) => m / p,
            None => {
                // Outside SunSpec's range; reached only by `Decimal::new` with a large exponent.
                let mut v = m;
                for _ in 0..k {
                    if self.exponent >= 0 { v *= 10.0 } else { v /= 10.0 }
                }
                v
            }
        }
    }
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Self) -> bool {
        self.reduced() == other.reduced()
    }
}

impl Eq for Decimal {}

impl Hash for Decimal {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.reduced().hash(state);
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        let ((a, ea), (b, eb)) = (self.reduced(), other.reduced());
        if a.signum() != b.signum() || a == 0 {
            return a.signum().cmp(&b.signum());
        }
        // Bring the larger exponent down to the smaller. When that does not fit an i128, its
        // magnitude is beyond any mantissa, so its sign decides.
        let scaled = |m: i128, by: i16| {
            10i128.checked_pow(u32::from(by.unsigned_abs())).and_then(|p| m.checked_mul(p))
        };
        if ea >= eb {
            scaled(a, ea - eb).map_or_else(|| a.signum().cmp(&0), |a| a.cmp(&b))
        } else {
            scaled(b, eb - ea).map_or_else(|| 0.cmp(&b.signum()), |b| a.cmp(&b))
        }
    }
}

impl fmt::Display for Decimal {
    /// Exact: as many fractional digits as the exponent says, `2310e-1` is `231.0`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let negative = self.mantissa < 0;
        let digits = alloc::format!("{}", self.mantissa.unsigned_abs());
        let mut out = String::with_capacity(digits.len() + 4);
        if negative {
            out.push('-');
        }
        if self.exponent >= 0 {
            out.push_str(&digits);
            if self.mantissa != 0 {
                for _ in 0..self.exponent {
                    out.push('0');
                }
            }
        } else {
            let frac = usize::from(self.exponent.unsigned_abs());
            if digits.len() > frac {
                let (int, rest) = digits.split_at(digits.len() - frac);
                out.push_str(int);
                out.push('.');
                out.push_str(rest);
            } else {
                out.push_str("0.");
                for _ in digits.len()..frac {
                    out.push('0');
                }
                out.push_str(&digits);
            }
        }
        f.pad(&out)
    }
}

/// An enumeration value and its name, if the definition names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enum {
    value: u32,
    symbols: &'static [Symbol],
}

impl Enum {
    pub(crate) const fn new(value: u32, symbols: &'static [Symbol]) -> Self {
        Self { value, symbols }
    }

    /// The raw value.
    pub const fn value(self) -> u32 {
        self.value
    }

    /// The definition's name for the value, e.g. `"ENABLED"`; `None` for a value the
    /// definition does not list.
    pub fn name(self) -> Option<&'static str> {
        self.symbols.iter().find(|s| s.value == self.value).map(|s| s.name)
    }
}

impl fmt::Display for Enum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(n) => f.write_str(n),
            None => write!(f, "{}", self.value),
        }
    }
}

/// A bit field and the names of its bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bits {
    value: u64,
    symbols: &'static [Symbol],
}

impl Bits {
    pub(crate) const fn new(value: u64, symbols: &'static [Symbol]) -> Self {
        Self { value, symbols }
    }

    /// The raw value.
    pub const fn value(self) -> u64 {
        self.value
    }

    /// Whether the named bit is set; `false` for a name the definition does not have.
    pub fn is_set(self, name: &str) -> bool {
        self.symbols.iter().any(|s| s.name == name && s.value < 64 && self.value & (1 << s.value) != 0)
    }

    /// The names of the set bits the definition names.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        self.symbols.iter().filter(move |s| s.value < 64 && self.value & (1 << s.value) != 0).map(|s| s.name)
    }

    /// The set bits the definition does not name.
    pub fn unnamed(self) -> u64 {
        let named = self.symbols.iter().filter(|s| s.value < 64).fold(0u64, |m, s| m | (1 << s.value));
        self.value & !named
    }
}

impl fmt::Display for Bits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for name in self.names() {
            if !first {
                f.write_str("|")?;
            }
            f.write_str(name)?;
            first = false;
        }
        let rest = self.unnamed();
        if rest != 0 || first {
            if !first {
                f.write_str("|")?;
            }
            write!(f, "{rest:#x}")?;
        }
        Ok(())
    }
}

/// Text from a `string` point, borrowed from the model's registers.
///
/// The text ends at the first NUL (DIM v1.2 §6.4.5). It is UTF-8 by the specification, but it
/// comes from a device: invalid sequences become U+FFFD, and [`Display`](fmt::Display)
/// escapes control characters so a device cannot write terminal sequences to a log.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Text<'m> {
    words: &'m [u16],
}

impl<'m> Text<'m> {
    pub(crate) const fn new(words: &'m [u16]) -> Self {
        Self { words }
    }

    /// The bytes before the first NUL.
    pub fn bytes(self) -> impl Iterator<Item = u8> + 'm {
        self.words.iter().flat_map(|w| w.to_be_bytes()).take_while(|b| *b != 0)
    }

    /// The text with invalid UTF-8 replaced and trailing spaces removed, unescaped: for
    /// programs, not terminals.
    pub fn to_string_lossy(self) -> String {
        let bytes: Vec<u8> = self.bytes().collect();
        let s = String::from_utf8_lossy(&bytes);
        String::from(s.trim_end())
    }
}

impl fmt::Display for Text<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&Escaped(&self.to_string_lossy()), f)
    }
}

impl fmt::Debug for Text<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.to_string_lossy(), f)
    }
}

/// Displays a string with control characters escaped.
pub(crate) struct Escaped<'a>(pub &'a str);

impl fmt::Display for Escaped<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for c in self.0.chars() {
            if c.is_control() {
                write!(f, "{}", c.escape_default())?;
            } else {
                fmt::Write::write_char(f, c)?;
            }
        }
        Ok(())
    }
}

/// A decoded point value: the scale factor applied, the not-implemented value recognised.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Value<'m> {
    /// An integer with its scale factor applied: `int*`, `uint*`, `acc*`, `count`, `sunssf`.
    Number(Decimal),
    /// A floating-point value: `float32`, `float64`.
    Float(f64),
    /// An enumeration: `enum16`, `enum32`.
    Enum(Enum),
    /// A bit field: `bitfield16`, `bitfield32`, `bitfield64`.
    Bits(Bits),
    /// Text: `string`.
    Text(Text<'m>),
    /// `ipaddr`.
    Ipv4(Ipv4Addr),
    /// `ipv6addr`.
    Ipv6(Ipv6Addr),
    /// `eui48`.
    Eui48([u8; 6]),
    /// `raw16`: a register with no defined interpretation.
    Raw(u16),
}

impl Value<'_> {
    /// The value as `f64`, for numbers and floats.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(d) => Some(d.to_f64()),
            Self::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// The exact decimal, for integer points.
    pub fn as_decimal(&self) -> Option<Decimal> {
        match self {
            Self::Number(d) => Some(*d),
            _ => None,
        }
    }

    /// The enumeration, for `enum` points.
    pub fn as_enum(&self) -> Option<Enum> {
        match self {
            Self::Enum(e) => Some(*e),
            _ => None,
        }
    }

    /// The text, unescaped, for `string` points.
    pub fn as_text(&self) -> Option<String> {
        match self {
            Self::Text(t) => Some(t.to_string_lossy()),
            _ => None,
        }
    }
}

impl fmt::Display for Value<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(d) => fmt::Display::fmt(d, f),
            Self::Float(v) => fmt::Display::fmt(v, f),
            Self::Enum(e) => fmt::Display::fmt(e, f),
            Self::Bits(b) => fmt::Display::fmt(b, f),
            Self::Text(t) => fmt::Display::fmt(t, f),
            Self::Ipv4(a) => fmt::Display::fmt(a, f),
            Self::Ipv6(a) => fmt::Display::fmt(a, f),
            Self::Eui48(b) => {
                write!(f, "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", b[0], b[1], b[2], b[3], b[4], b[5])
            }
            Self::Raw(w) => write!(f, "{w:#06x}"),
        }
    }
}
