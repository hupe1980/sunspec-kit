+++
title = "Compared"
description = "sunspec-kit, the sunspec crate and pysunspec2 compared: I/O model, scale factors, not-implemented values, controls, and how their results agree."
weight = 70

[extra]
head_title = "sunspec-kit vs sunspec crate vs pysunspec2"
+++

How sunspec-kit differs from the other SunSpec libraries, at the versions named.

| | sunspec-kit | sunspec 0.9.1 (Rust) | pysunspec2 1.3.8 (Python) |
|---|---|---|---|
| I/O | sans-I/O core; blocking and async device loop over a two-method trait; blocking modbus-kit adapter | async client trait; tokio-modbus adapter (default, optional) | built-in Modbus TCP and RTU clients |
| `no_std` | yes, with `alloc`, no dependencies | no | — |
| Models | all 112 of `sunspec/models` at a pinned commit, one data-driven decoder | one generated struct per model, each behind a Cargo feature | all, interpreted from the JSON definitions at run time |
| Definitions | 2026-08-20, with the errata to models 122 and 64410 | the `sunspec/models` repository | bundled, the same revision |
| Scale factors | applied, value exact as `Decimal` | the caller multiplies (`w as f32 * 10f32.powf(w_sf)`) | applied (`cvalue`) |
| Not implemented | an error naming the point, for every type and range | `None` for optional points, the raw value for mandatory ones | `None` on exact marker values |
| Accumulator at zero | 0 if mandatory, a distinct error if optional | 0, also for a counter the device lacks | `None`, also for a total that is 0 |
| Controls | typed, ordered, checked plans, read back and verified: power, power factor, reactive power, connection, curves 705–712 with adoption verified, storage 124/802 | point writes | point writes |
| Invalid scale factor | refused | the caller's to check | applied |
| Secure SunSpec Modbus (TLS, roles) | through modbus-kit with your TLS stream, tested end to end with role certificates | not built in; a custom client could provide it | built in: `tls=True` with CA, certificate and key files |

## Where each fits

- **sunspec-kit**: a controller or a gateway that must not act on a wrong number or send a
  wrong write; embedded or async code that brings its own Modbus client; tools that need
  every model without choosing features.
- **sunspec**: async Rust that wants plain structs per model and is happy to
  apply scale factors itself.
- **pysunspec2**: the SunSpec Alliance's own reference, for scripting, testing devices and
  anything in Python.

## Tested together

sunspec-kit's decoding is checked in CI against pysunspec2 on deterministic register
images for every model of the pinned definitions: 4,884 points, with not-implemented
values, scale factors and repeating groups. There are two differences:

- **Pad registers**: pysunspec2 returns `0x8000`; sunspec-kit never treats one as a value
  (DIM v1.2 §6.4.1).
- **Mandatory accumulators at zero**: pysunspec2 has no value; sunspec-kit reads 0, because a
  mandatory point always has a valid value (§4.2.11).

[Interoperability](@/docs/interop.md) has the tests over Modbus TCP. No code is shared: sunspec-kit is generated from the SunSpec Alliance's published
definitions and written against the specification; the other libraries are references
for results only.
