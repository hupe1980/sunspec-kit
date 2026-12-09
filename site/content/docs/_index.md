+++
title = "Documentation"
description = "Guides for sunspec-kit: SunSpec information models for Rust."
sort_by = "weight"
template = "section.html"
page_template = "page.html"
+++

New to SunSpec? [SunSpec in five minutes](@/docs/sunspec.md) explains registers, models,
scale factors and controls. Then start with [getting started](@/docs/getting-started.md): read a device, decode a value,
curtail an inverter. Then, as you need them:

- [Discovery](@/docs/discovery.md): how the model chain is found, and driving it from your own client.
- [Decoding](@/docs/decoding.md): paths, values, scale factors, not-implemented values, lengths that disagree.
- [Controls](@/docs/controls.md): checked, ordered writes, verified by re-read.
- [Transports](@/docs/transports.md): modbus-kit, your own client, async, microcontrollers, simulated devices.
- [Security](@/docs/security.md): what is guaranteed on hostile input and before a write.
- [Compared](@/docs/comparison.md): next to the sunspec crate and pysunspec2.
- [Scope and testing](@/docs/status.md): what is implemented, how it is tested, what is out of scope.

The API reference is on [docs.rs](https://docs.rs/sunspec-kit).
