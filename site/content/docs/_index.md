+++
title = "Documentation"
description = "Guides for sunspec-kit, SunSpec for Rust: discover devices, decode models with scale factors, set power limits, volt-var curves and battery limits, connect over Modbus TCP, TLS or RTU."
sort_by = "weight"
template = "section.html"
page_template = "page.html"
+++

New to SunSpec? [SunSpec in five minutes](@/docs/sunspec.md) explains registers, models,
scale factors and controls. [Getting started](@/docs/getting-started.md) reads a device,
decodes a value and curtails an inverter. The rest, as you need it:

- [Discovery](@/docs/discovery.md): how the model chain is found, and driving it from your own client.
- [Decoding](@/docs/decoding.md): paths, values, scale factors, not-implemented values, lengths that disagree.
- [Controls](@/docs/controls.md): power limits, volt-var and other curves, frequency droop, battery limits; checked, ordered, verified.
- [Transports](@/docs/transports.md): modbus-kit, your own client, async, microcontrollers, simulated devices.
- [Security](@/docs/security.md): what is guaranteed on hostile input and before a write.
- [Compared](@/docs/comparison.md): next to the sunspec crate and pysunspec2.
- [Scope and testing](@/docs/status.md): what is implemented, how it is tested, what is out of scope.

The API reference is on [docs.rs](https://docs.rs/sunspec-kit).
