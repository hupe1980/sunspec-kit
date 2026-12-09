+++
title = "Status"
description = "What sunspec-kit implements today, and what the first release brings."
weight = 120
+++

sunspec-kit is **reserved**: version 0.0.1 holds the name and the project
setup, and has no API yet.

## Planned for the first release

| Part | Scope |
|---|---|
| Discovery | the `SunS` marker at the usual base addresses and the model chain to its end marker |
| Models | generated from the SunSpec Alliance's published model definitions at a pinned release: common, inverters, meters, storage and the DER models |
| Decoding | scale factors, not-implemented values, repeating groups and typed units applied to every point |
| Controls | DER control writes checked against the model's limits before they are produced, and read back |
| Transport | sans-I/O: register images in, typed models out, register writes out; a `modbus-kit` adapter behind a feature |
| Checked against | pysunspec2 on the same register images, in CI |

## Not in scope

A Modbus transport (use `modbus-kit` or another client) and vendor registers outside the SunSpec models.
