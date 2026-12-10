+++
title = "Scope and testing"
description = "The SunSpec models, values, controls and transports sunspec-kit implements, how each is tested, and what is out of scope."
weight = 80

[extra]
head_title = "Supported SunSpec models and testing"
+++

Until 1.0, a minor version may change the API; the changelog says how.

## Implemented

| Part | Scope |
|---|---|
| Discovery | the `SunS` marker at 40000, 50000 and 0; the model chain to the end model, bounded by a model budget; a sans-I/O state machine and a blocking loop |
| Models | all 112 models of the SunSpec Alliance's published definitions, `sunspec/models` at commit `90b4a331` (2026-08-20) |
| Decoding | every point type; scale factors from the enclosing groups; not-implemented values and out-of-range values refused; a mandatory accumulator at zero read as zero, an optional one told apart; repeating and nested groups; tolerant of lengths and counts that disagree, with warnings |
| Values | exact `Decimal`, enum and bitfield symbols, text, addresses; `Quantity` across model families; `Identity` from model 1 |
| Controls | `PowerLimit` (704, 123), `PowerSetpoint` (704); `Curve` for volt-var (705), volt-watt (706), watt-var (712) and trips (707–710), `FrequencyDroop` (711), adopted and verified; `StorageLimit` (124), `BatteryReserve` (802, 124); `Release`; plans of any writable points, checked, ordered, contiguous registers in one request, `sync` groups written whole |
| Transport | the `Transport` trait; `Device` with chunked reads, step-by-step writes without retries, verification by re-read; `Image` as a simulated device; modbus-kit 0.3 behind the `modbus-kit` feature: TCP, TLS, gateways, RTU |
| Secure SunSpec Modbus | mutual TLS with role certificates over modbus-kit and your TLS stream; tested on the GCM suites of Secure SunSpec §3.1 with 512-byte records; exception 01 reported as a possible role refusal |
| Targets | `no_std` + `alloc`, MSRV 1.85, `unsafe` forbidden, no dependencies without features |

## How it is tested

- Decoding against pysunspec2 1.3.7 for every model, 4,884 points, with
  [two differences](@/docs/comparison.md#tested-together).
- Boundary cases from the specification's encodings: every type's not-implemented value,
  every accumulator at zero,
  scale-factor range, string padding, lengths that disagree.
- Property tests: arbitrary register images never panic, and the work stays bounded.
- Every writable point of every model planned, applied and decoded back.
- Every curve model and frequency droop against a simulated device that adopts, reports
  adoption in progress, fails it, or resets the request; every refusal of a curve and a
  storage control.
- The device loop against a scripted transport (timeouts, refusals, chunking), over real
  Modbus TCP to a modbus-kit server, and over mutual TLS with role certificates to a device
  that authorizes by role (rustls; a device certificate from an untrusted CA is refused
  before any request).
- The generated tables are checked against the definitions in CI: a changed definition
  without regenerating fails the build.

## Not in scope

A Modbus implementation of its own (use modbus-kit or another client), vendor registers
outside the SunSpec models, and the SunSpec Modbus server side.
