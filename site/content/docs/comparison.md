+++
title = "Compared"
description = "sunspec-kit next to the sunspec crate and pysunspec2: I/O model, decoding, scale factors, controls, and how they were tested together."
weight = 70
+++

The other SunSpec libraries are good at what they set out to do. This page says where
sunspec-kit differs, as read on 2026-12-09 for the versions named.

| | sunspec-kit 0.1 | sunspec 0.9.1 (Rust) | pysunspec2 1.3.7 (Python) |
|---|---|---|---|
| I/O | sans-I/O core; blocking modbus-kit adapter; any client via a two-method trait | async client trait; tokio-modbus adapter (default, optional) | built-in Modbus TCP and RTU clients |
| `no_std` | yes, with `alloc`, no dependencies | no | — |
| Models | all 112 of `sunspec/models` at a pinned commit, one data-driven decoder | one generated struct per model, each behind a Cargo feature | all, interpreted from the JSON definitions at run time |
| Definitions | 2026-08-20, with the errata to models 122 and 64410 | the `sunspec/models` repository | bundled, 2025-06-13 |
| Scale factors | applied, value exact as `Decimal` | the caller multiplies (`w as f32 * 10f32.powf(w_sf)`) | applied (`cvalue`) |
| Not implemented | an error naming the point, for every type and range | `None` for optional points, the raw value for mandatory ones | `None` on exact marker values |
| Controls | typed, ordered, checked plans, read back and verified: power, curves 705–712 with adoption verified, storage 124/802 | point writes | point writes |
| Invalid scale factor | refused | the caller's to check | applied |
| Secure SunSpec Modbus (TLS, roles) | through modbus-kit with your TLS stream, tested end to end with role certificates | not built in; a custom client could provide it | built in: `tls=True` with CA, certificate and key files |

## Where each fits

- **sunspec-kit**: a controller or a gateway that must not act on a wrong number or send a
  wrong write; embedded or async code that brings its own Modbus client; tools that need
  every model without choosing features.
- **sunspec**: async Rust on tokio that wants plain structs per model and is happy to
  apply scale factors itself.
- **pysunspec2**: the SunSpec Alliance's own reference, for scripting, testing devices and
  anything in Python.

## Tested together

sunspec-kit's decoding is checked in CI against pysunspec2 on deterministic register
images for every model of the pinned definitions: 4,884 points, with not-implemented
values, scale factors and repeating groups. They agree on every point except pad
registers, which pysunspec2 returns as `0x8000` and sunspec-kit treats as never a value
(DIM v1.2 §6.4.1).

No code is shared: sunspec-kit is generated from the SunSpec Alliance's published
definitions and written against the specification; the other libraries are references
for results only.
