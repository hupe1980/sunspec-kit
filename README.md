# sunspec-kit

**SunSpec information models for Rust, sans-I/O: device discovery, model decoding with scale factors, and checked DER controls for inverters, batteries and meters.**

[![CI](https://github.com/hupe1980/sunspec-kit/actions/workflows/ci.yml/badge.svg)](https://github.com/hupe1980/sunspec-kit/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/sunspec-kit.svg)](https://crates.io/crates/sunspec-kit)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)
[![unsafe](https://img.shields.io/badge/unsafe-forbidden-success)](https://github.com/hupe1980/sunspec-kit/blob/main/src/lib.rs)

**[Documentation](https://hupe1980.github.io/sunspec-kit/) · [API reference](https://docs.rs/sunspec-kit)**

```sh
cargo add sunspec-kit --features modbus-kit
```

```rust,no_run
use sunspec_kit::modbus_kit::TcpClient;
use sunspec_kit::{Device, PowerLimit, Quantity};

let mut device = Device::new(TcpClient::connect("192.0.2.10:502", 1)?);
let inventory = device.discover()?;

let inverter = device.read(inventory.first_of(&[103, 102, 101, 701]).ok_or("no inverter")?)?;
println!("{} W", inverter.quantity(Quantity::AcPower)?); // W × 10^W_SF, exact

// 60 %, back to normal after 15 minutes unless renewed; checked, ordered, read back.
let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900))?;
assert!(report.is_verified());
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Why sunspec-kit

- **Decoded or refused.** Every point comes with its scale factor and not-implemented value
  applied, as an exact `Decimal`, or as an error that names the model, the point and its
  register address. Never a raw register that looks like a value. An energy total at zero
  reads as zero; an optional counter at zero says that it may not be implemented.
- **Every model.** All 112 models of the SunSpec Alliance's published definitions, at a
  pinned commit, through one decoder; paths like `Crv[0].Pt[2].V` reach any point.
- **Real devices.** Lengths and repeat counts that disagree with the definitions are read
  as far as they hold, with warnings; discovery is bounded and says why it stopped.
- **Checked controls.** Power limits and setpoints, volt-var, volt-watt, watt-var and trip
  curves, frequency droop, battery rate limits and reserve. Writes are checked against type,
  range, scale factor and the device's own limits before they are sent, ordered as the DER
  specification requires, and verified by re-read; a curve counts as set only once the
  device reports it adopted. A write without an answer is indeterminate, never retried.
- **Sans-I/O.** `no_std` + `alloc`, no dependencies. Any Modbus client fits a two-method
  trait; [modbus-kit](https://crates.io/crates/modbus-kit) TCP, RTU and gateways come with
  the `modbus-kit` feature.
- **Secure SunSpec Modbus.** Over modbus-kit with your TLS stream (port 802, mutual TLS,
  role certificates), tested end to end; a role refusal (exception 01) is reported as one,
  never as the end of a model chain.
- **Checked against pysunspec2**, the SunSpec Alliance's reference: 4,884 points across
  every model, with [two documented differences](https://hupe1980.github.io/sunspec-kit/docs/comparison/#tested-together).

## Without a device

```rust
use sunspec_kit::{Image, Model};

let mut inverter = Model::blank(103, 0).unwrap();
inverter.set("W_SF", -1)?;
inverter.set("W", 231.0)?;
let device = Image::sunspec(40_000, &[inverter.words()]); // a simulated device

let inventory = device.discover();
let model = device.model(inventory.find(103).unwrap())?;
assert_eq!(model.get("W")?.to_string(), "231.0");
# Ok::<(), sunspec_kit::Error>(())
```

`cargo run --example inspect` prints a whole simulated device;
`cargo run --features modbus-kit --example curtail -- <addr> <unit> <percent>` curtails a
real one.

## Features

| Feature | Adds |
|---|---|
| `modbus-kit` | `sunspec_kit::modbus_kit`, and `Transport` for modbus-kit 0.3's `TcpClient` (plain or TLS) and every unit of any client (`client.unit(n)`, RTU included); needs `std` |

MSRV 1.85. The core builds for bare-metal targets with an allocator.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

The model tables in `src/generated.rs` are generated from the SunSpec Alliance's
[model definitions](https://github.com/sunspec/models), Copyright SunSpec Alliance,
licensed under the Apache License, Version 2.0; `definitions/` holds the pinned copy and
its licence.
