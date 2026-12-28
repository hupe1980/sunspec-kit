+++
title = "Interoperability"
description = "sunspec-kit works with pysunspec2 and cB-Sigma's sunspec over Modbus TCP, as client and as device: versions, results, and what the tests do not cover."
weight = 75

[extra]
head_title = "SunSpec interoperability: tested peers and results"
+++

sunspec-kit is tested over Modbus TCP against two independent SunSpec implementations, in both
roles: it reads and controls the devices they simulate, and their clients read and write a
device that it simulates. The peers come from
[sunspec-interop](https://github.com/otfabric/sunspec-interop) 0.3.2 (OT Fabric, MIT), with
four register fixtures and the values each must decode to.

## Peers and results

| Peer | Version | sunspec-kit as client | sunspec-kit as device |
|---|---|---|---|
| [pysunspec2](https://github.com/sunspec/pysunspec2), the SunSpec Alliance's reference (Python) | 1.3.8 | 4 fixtures, 502 points agree; controls verified | scanned, read and written |
| [cB-Sigma sunspec](https://github.com/cB-Sigma/sunspec) with sunspec-sim (Go) | 0.3.0 | 4 fixtures, 502 points agree; controls verified | scanned, read and written |

| Fixture | Points | What it holds |
|---|---|---|
| `baseline` | 125 | common, three-phase inverter, nameplate, model 123 controls and an MPPT group, at 40000 |
| `edge` | 119 | full-width strings, not-implemented values, extreme scale factors and 64-bit accumulators, at 0 |
| `altbase` | 37 | 32-bit float values, at 50000 |
| `der` | 221 | IEEE 1547-2018 DER measurements, capacity, AC controls and a volt-var curve set, at 40000 |

As a client, sunspec-kit must read every value of the fixture, and its controls (power factor, power
limits on models 704 and 123, points of a stored curve) must read back as planned. As a device,
it must give the peer's client the fixture's values, take a write, and refuse one to a read-only
point.

## Run it

[interop.yml](https://github.com/hupe1980/sunspec-kit/blob/main/.github/workflows/interop.yml) runs
`tests/interop.rs` with the peers' container images, pinned by digest. `just interop` does the same on
Linux with Docker.

## Not covered

Both peers are software: no result is from a physical inverter, battery or meter. Secure SunSpec
Modbus is tested only against a device in this repository. None of this is SunSpec certification.
