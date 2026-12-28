+++
title = "Status"
description = "What sunspec-kit implements, what its tests prove, what they do not, and what is out of scope: models, controls, transports, TLS."
weight = 80

[extra]
head_title = "Supported SunSpec models and test status"
+++

Until 1.0, a minor version may change the API; the changelog says how.

## Implemented

| Part | Scope |
|---|---|
| [Discovery](@/docs/discovery.md) | the `SunS` marker at 40000, 50000, 0 or an address you name; the model chain, bounded |
| [Models](@/docs/decoding.md) | all 112 of the SunSpec Alliance's published definitions, `sunspec/models` at commit `90b4a331` (2026-08-20) |
| [Decoding](@/docs/decoding.md) | every point type, with scale factors, not-implemented values and repeating groups |
| [Controls](@/docs/controls.md) | models 123, 124, 703–712 and 802; any other writable point by path |
| [Transports](@/docs/transports.md) | any blocking or async client; modbus-kit 0.4 built in: TCP, TLS, gateways, RTU |
| [Secure SunSpec Modbus](@/docs/transports.md#secure-sunspec-modbus) | mutual TLS with role certificates, over your TLS stream |
| Targets | `no_std` with `alloc`, MSRV 1.85, `unsafe` forbidden, no required dependencies |

## Proven

CI checks each of these on every change.

- **Two independent implementations**, pysunspec2 and cB-Sigma's sunspec, over Modbus TCP in both
  roles: [Interoperability](@/docs/interop.md).
- **Decoding of every model** against pysunspec2 1.3.8: 4,884 points, with
  [two differences](@/docs/comparison.md#tested-together).
- **Encodings at their limits**: not-implemented values, scale-factor range, accumulators at zero,
  lengths that disagree.
- **Hostile input**: arbitrary register images never panic, and the work stays bounded.
- **Writes**: every writable point of every model planned, applied and decoded back.
- **Curve adoption** against simulated devices that finish, stall, fail or reset the request.
- **The device loop**, blocking and async, under timeouts, refusals and split reads.
- **Mutual TLS** with role certificates; a device certificate from an untrusted CA is refused before
  any request.
- **The generated tables** match the pinned definitions.

## Not proven

- **Physical devices.** No test runs against a real inverter, battery or meter. Try a control on
  equipment you are free to switch before relying on it.
- **Secure SunSpec Modbus with another implementation.** The TLS tests use a device in this
  repository.
- **Conformance.** There is no SunSpec certification. A verified control shows what the registers
  hold, not what the device does or whether it meets a grid code.

## Not in scope

A Modbus implementation (use modbus-kit or another client), vendor registers outside the SunSpec
models, and a SunSpec Modbus server.
