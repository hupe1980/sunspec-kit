# sunspec-kit

**SunSpec information models for Rust, sans-I/O: device discovery, model decoding with scale factors, and DER controls for inverters, batteries and meters.**

[![CI](https://github.com/hupe1980/sunspec-kit/actions/workflows/ci.yml/badge.svg)](https://github.com/hupe1980/sunspec-kit/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)
[![unsafe](https://img.shields.io/badge/unsafe-forbidden-success)](https://github.com/hupe1980/sunspec-kit/blob/main/src/lib.rs)

**[Documentation](https://hupe1980.github.io/sunspec-kit/) · [API reference](https://docs.rs/sunspec-kit)**

> 🚧 **Reserved.** Version 0.0.1 holds the name and the project setup; it has no API yet.

## What it will do

| | In the first release |
|---|---|
| Discovery | the `SunS` marker at the usual base addresses and the model chain to its end marker |
| Models | generated from the SunSpec Alliance's published model definitions at a pinned release: common, inverters, meters, storage and the DER models |
| Decoding | scale factors, not-implemented values, repeating groups and typed units applied to every point |
| Controls | DER control writes checked against the model's limits before they are produced, and read back |
| Transport | sans-I/O: register images in, typed models out, register writes out; a `modbus-kit` adapter behind a feature |
| Checked against | pysunspec2 on the same register images, in CI |

sans-I/O: the crate turns register images into typed models and controls into register
writes; your Modbus client moves the bytes. `modbus-kit` fits, any other client works.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
