+++
title = "Decoding"
description = "How SunSpec registers become values: paths, scale factors, not-implemented values, accumulators at zero, repeating groups, and when a value is refused."
weight = 30

[extra]
head_title = "Decode SunSpec registers and scale factors"
+++

Every model of the SunSpec Alliance's published definitions is compiled into the crate
(`sunspec_kit::models()`, 112 models, revision in `DEFINITIONS`), and one decoder serves
them all. A point is either decoded with its scale factor and not-implemented value
applied, or refused with an error that names the model, the point's path and its address.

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
`Value::as_f64()` works for numbers and floats alike. Decimals compare by value: 60.0
equals 60.

## Not implemented

Each type has a value that means "this device does not implement the point" (DIM v1.2
§6.4): `0x8000` for int16, `0xFFFF` for uint16 and enum16, NaN for floats, all zeros for
strings and addresses. sunspec-kit also treats a value outside the
type's range as not implemented, as the specification prescribes for bitfields (a set
most significant bit). The result is `Error::NotImplemented`, and `is_not_implemented()`
tells it apart from real errors. A pad register is never a value.

## Accumulators at zero

An accumulator (acc16, acc32, acc64) has no such value: zero is in its range and also means
"not accumulated" (§6.4). The definition and the scale factor decide:

| Accumulator at zero | Result |
|---|---|
| mandatory: `WH` (101–103), `TotWhExp` and `TotWhImp` (201–204, 220) | the value 0, because a mandatory point always has a valid value (§4.2.11) |
| optional: per-phase, VAh and varh counters, `DCWH`, … | `Error::NotAccumulated`: nothing counted, or not implemented |
| scale factor not implemented | `Error::NotImplemented` |
| scale factor missing or out of range | `Error::Scale` |

Where you know the device has an optional counter, read it as zero:

```rust
let exported = match meter.get("TotWhExpPhA") {
    Err(e) if e.is_not_accumulated() => 0.0,
    other => other?.as_f64().unwrap_or_default(),
};
```

Float models (111–113, 211–214) and the uint64 counters of model 701 have a
not-implemented value of their own, so their zero is always a value.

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
device fault into a plausible wrong number. Reading the `sunssf` point itself gives the same
error.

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

let power = inverter.quantity(Quantity::AcPower)?;   // W: inverters, meters, 701
let soc = battery.quantity(Quantity::StateOfCharge)?; // SoC in 124, 713, 802
let who = Identity::from_model(&common)?;            // manufacturer, model, version, serial
```

`Quantity::models()` lists the models that carry a quantity and `Quantity::unit()` its unit.
`AcPower` and `AcCurrent` cover the AC side: read a battery's DC power, `W` in model 802, by path.

## Cost

A model binds in about 65 ns (model 103), a scaled point decodes in about 35 ns, and
discovery over an image of four models takes under 200 ns, on an Apple M-series laptop
with `--release`. A value that decodes allocates nothing; an error allocates its path.
