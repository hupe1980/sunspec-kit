+++
title = "Decoding"
description = "Points, paths, scale factors, not-implemented values, repeating groups and the exact Decimal: how sunspec-kit turns registers into values, and when it refuses."
weight = 30
+++

Every model of the SunSpec Alliance's published definitions is compiled into the crate
(`sunspec_kit::models()`, 112 models, revision in `DEFINITIONS`), and one decoder serves
them all. A point is either decoded with its scale factor and not-implemented value
applied, or refused with an error that names the model, the point's path and its address.
There is no third outcome: no raw register passed off as a value.

## Paths

| Path | Means |
|---|---|
| `"W"` | a point of the model's top-level group |
| `"Crv[0].Pt[2].V"` | point `V` of the third `Pt` of the first `Crv` (indices 0-based) |
| `"PFWInj.PF"` | a group that occurs exactly once needs no index (model 704) |

`Model::get(path)` returns the `Value`, `Model::point(path)` the `Point` (definition,
address, raw registers). `Model::points()` iterates every point in register order;
`Model::group(name, index)` and `Group::points()` walk the tree.

## Values

| Point type | `Value` |
|---|---|
| int16 … uint64, acc16 … acc64, count | `Number(Decimal)`: the integer with the scale factor as exponent |
| float32, float64 | `Float(f64)` |
| enum16, enum32 | `Enum`: the value and its symbol name, `"MPPT"` |
| bitfield16 … bitfield64 | `Bits`: the bits and the names of those set |
| string | `Text`: bytes up to the first NUL; `to_string_lossy` trims padding |
| ipaddr, ipv6addr, eui48 | `Ipv4`, `Ipv6`, `Eui48` |
| sunssf | `Number` with exponent 0 |
| raw16 | `Raw(u16)`, always: the type has no not-implemented value |

`Decimal` is exact: mantissa and power-of-ten exponent, as the device sent them. It prints
without rounding (`2310 × 10⁻¹` is `231.0`), and `to_f64()` converts when you want a float.
`Value::as_f64()` works for numbers and floats alike.

## Not implemented

Each type has a value that means "this device does not implement the point" (DIM v1.2
§6.4): `0x8000` for int16, `0xFFFF` for uint16 and enum16, `0` for accumulators, NaN for
floats, all zeros for strings and addresses. sunspec-kit also treats a value outside the
type's range as not implemented, as the specification prescribes for bitfields (a set
most significant bit). The result is `Error::NotImplemented`, and `is_not_implemented()`
tells it apart from real errors. A pad register is never a value.

## Scale factors

A scaled point names its scale-factor point (DIM v1.2 §4.2.8); sunspec-kit looks for it in
the point's own group instance first, then in the groups around it. The value is refused
with `Error::Scale` when the scale factor is

| `ScaleProblem` | |
|---|---|
| `Missing` | not in any enclosing group, or outside the published registers |
| `NotImplemented` | `0x8000` |
| `OutOfRange(sf)` | outside −10..10 |

An out-of-range scale factor is not clamped to the nearest legal value: that would turn a
device fault into a plausible wrong number.

## Repeating groups and lengths

A repeating group's instance count comes from its count point, or from the model's length
for a group that fills the rest (DIM v1.2 §4.2.6, §6.1.2). Real devices disagree with
their own length; sunspec-kit reads what fits and says what did not, in
`Model::warnings()`:

| `Warning` | |
|---|---|
| `Short { missing }` | the model is shorter than its fixed part: the missing points are `Error::Absent` |
| `CountCut { group, declared, fits }` | a count promises more instances than `L` holds: the ones that fit are kept |
| `Trailing { registers }` | registers after the last group that belong to no instance |

The layout's work is bounded by `L`: a count of 65535 costs no more than a count of 2.

## Quantities and identity

Different models name the same measurement differently. `Model::quantity` reads it
by meaning:

```rust
use sunspec_kit::{Identity, Quantity};

let power = inverter.quantity(Quantity::AcPower)?;   // W: inverters, meters, 701, 802
let soc = battery.quantity(Quantity::StateOfCharge)?; // SoC in 124, 713, 802
let who = Identity::from_model(&common)?;            // manufacturer, model, version, serial
```

`Quantity::models()` lists the models that carry a quantity and `Quantity::unit()` its unit.

## Checked against pysunspec2

Every model of the pinned definitions is checked in CI against pysunspec2 1.3.7 on the
same deterministic register images: 4,884 points, with not-implemented values, scale
factors and repeating groups. They agree except for pad registers, which pysunspec2
returns as `0x8000` and sunspec-kit never as a value.

## Cost

A model binds in about 65 ns (model 103), a scaled point decodes in about 35 ns, and
discovery over an image of four models takes under 200 ns, on an Apple M-series laptop
with `--release`. A value that decodes allocates nothing; an error allocates its path.
