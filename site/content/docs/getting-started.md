+++
title = "Getting started"
description = "Read a SunSpec inverter over Modbus TCP in Rust: find its models, decode a value with its scale factor, and curtail it with a verified power limit."
weight = 10

[extra]
head_title = "Read a SunSpec inverter in Rust"
+++

SunSpec is how inverters, batteries and meters describe themselves over Modbus: a chain of
numbered *models* (1 common, 103 three-phase inverter, 704 DER controls, …) starting at a
`SunS` marker. sunspec-kit finds that chain, decodes every point with its scale factor, and
turns controls into checked register writes. It does no I/O itself: your Modbus client
moves the registers.

## Add the crate

```toml
[dependencies]
sunspec-kit = { version = "0.3", features = ["modbus-kit"] }
# Without a transport, for your own client or a microcontroller (no_std + alloc):
# sunspec-kit = "0.3"
```

## Read a device over Modbus TCP

```rust
use sunspec_kit::modbus_kit::TcpClient;
use sunspec_kit::{Device, Quantity};

let mut device = Device::new(TcpClient::connect("192.0.2.10:502", 1)?);
let inventory = device.discover()?;
print!("{inventory}");

let inverter = device.read(inventory.first_of(&[103, 102, 101, 701]).ok_or("no inverter")?)?;
println!("{} {}", inverter.quantity(Quantity::AcPower)?, Quantity::AcPower.unit());
println!("{inverter}");
```

`discover` finds the marker at 40000, 50000 or 0 and walks the model headers to the end
model. The inventory prints as a table:

```text
SunSpec at 40000, ended by the end model
      1  common                           at 40002, 66 registers
    103  inverter_three_phase             at 40070, 50 registers
```

A model prints every point with its unit; `—` marks a point the device does not
implement, `0 or not implemented` an optional counter at zero:

```text
model 103 (inverter_three_phase) at 40070, 50 registers
  PhVphA   231.4 V
  PhVphB   —
  W        7450 W
  Hz       50.01 Hz
  WH       12345678 Wh
```

## One point, by path

```rust
let w = inverter.get("W")?;          // scale factor W_SF applied: Value::Number(Decimal)
let watts: f64 = w.as_f64().unwrap_or_default();
let v = curves.get("Crv[0].Pt[2].V")?; // model 705: repeating groups take a 0-based index
```

A value is exact: `Decimal` keeps the register's integer and the scale factor's exponent,
so `2310 × 10⁻¹` prints as `231.0`, not `230.99999`. A point the device marks as not
implemented, or whose scale factor is missing, is an error that says so, never a number.
[Decoding](@/docs/decoding.md) has the detail.

## Curtail an inverter

```rust
use sunspec_kit::PowerLimit;

let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900))?;
println!("{report}");
assert!(report.is_verified());
```

The control picks model 704 (or 123 on older devices), checks the value against the
point's type and scale factor before anything is sent, writes the setting before the enable,
and reads the model back to verify. `revert_after(900)` makes the device fall back after
15 minutes unless the control is renewed. [Controls](@/docs/controls.md) explains the order
and what an indeterminate outcome means.

## Without a device

`Image` is a register image you build or capture; it discovers, decodes, and acts as a
simulated device for tests:

```rust
use sunspec_kit::{Image, Model};

let mut inverter = Model::blank(103, 0).unwrap();
inverter.set("W_SF", -1)?;
inverter.set("W", 231.0)?;
let image = Image::sunspec(40_000, &[inverter.words()]);
let inventory = image.discover();
assert_eq!(image.model(inventory.find(103).unwrap())?.get("W")?.to_string(), "231.0");
```

`cargo run --example inspect` prints a whole simulated device.
