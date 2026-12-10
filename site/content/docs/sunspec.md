+++
title = "SunSpec in five minutes"
description = "SunSpec Modbus explained: the SunS marker, the model chain, points, scale factors, not-implemented values, DER controls and Secure SunSpec Modbus."
weight = 5

[extra]
head_title = "What is SunSpec Modbus? Models, scale factors, controls"
+++

SunSpec is an open standard from the [SunSpec Alliance](https://sunspec.org) that gives
solar inverters, batteries, meters and DER controllers one shared register layout over
Modbus. A client that speaks SunSpec can read and control a device from any vendor without a
vendor-specific register map. This page covers the parts of the standard sunspec-kit works
with; the [Device Information Model Specification](https://sunspec.org/specifications/) (DIM
v1.2, SunSpec Alliance, 2024) is the normative source, and
[sunspec/models](https://github.com/sunspec/models) holds the model definitions.

## Modbus registers

Modbus addresses 16-bit *holding registers*. A client reads a block of them with function
03 and writes with function 16; a device refuses a request with an *exception code*: 02 for
an address it does not have, 01 for a function it will not perform, 06 when it is busy.
SunSpec defines nothing about transport: Modbus TCP (port 502), RTU over RS-485 and TLS all
carry the same registers.

## The marker and the model chain

A SunSpec device puts the ASCII text `SunS` (`0x5375 0x6E53`) at one of three base
addresses: 40000, 50000 or 0. Right after it comes a chain of *models*, each with a
two-register header, its *id* and its *length* in registers, followed by its body
(DIM §4.1). The chain ends with id `0xFFFF`.

```text
40000  SunS
40002  model 1    length 66     common: manufacturer, model, serial, version
40070  model 103  length 50     three-phase inverter: voltages, currents, power
40122  model 704  length 57     DER AC controls: power limit, setpoint
 …
       0xFFFF     length 0      end
```

Model 1 always comes first. The others are whatever the device implements: inverters
101–103 (single, split and three phase) or the newer 701; meters 201–204; batteries 802;
DER curves and settings 702–714. [Discovery](@/docs/discovery.md) walks this chain.

## Points

A model body is a sequence of *points*. Each point has a name (`W`, `PhVphA`, `WMaxLimPct`),
a type (`int16`, `uint32`, `acc32`, `enum16`, `bitfield32`, `string`, `float32`, …), a unit,
and an access mode: read-only or read-write. Some models contain *groups*: a fixed block, or
one repeated a number of times given by a count point, such as the curves and their points
in model 705. sunspec-kit names every point by a path like `W` or `Crv[0].Pt[2].V`.

## Scale factors

Most measurements are integers with a separate *scale factor*: a `sunssf` point holding a
power of ten between −10 and 10 (DIM §6.4.8). The value is `register × 10^sf`, so
`W = 2310` with `W_SF = -1` means 231.0 W. The scale factor can change at run time, so it is
read together with the value. Using the raw register is the most common SunSpec bug;
sunspec-kit always applies the factor and refuses the value when the factor is missing or out
of range.

## Not-implemented values

A device leaves an optional point it does not support at a reserved *not-implemented* value
(DIM §6.4): `0x8000` for `int16` and `sunssf`, `0xFFFF` for `uint16` and `enum16`, NaN
for floats, all zeros for strings. These look like real numbers:
`0xFFFF` read as watts is 65535 W. sunspec-kit reports such a point as not implemented, with
the model, point and register address, and prints it as `—`.

Accumulators (`acc32` energy counters and the like) are the exception: their zero can be a count
or a missing counter. [Accumulators at zero](@/docs/decoding.md#accumulators-at-zero) says how
sunspec-kit tells them apart.

## DER controls

Distributed energy resources such as inverters and batteries are steered through writable
points: a power limit, a power factor, a reactive power mode, voltage-watt curves. The DER
models 701–714 follow IEEE 1547-2018 (SunSpec DER Information Model Specification v1.2,
2024); the older 120–160 range covers earlier inverters. A control is a set of writes in a
required order: values first, then the enable point, often with a revert timeout after which
the device returns to its default. Curves are stored in numbered slots: curve 1 is the
active one, and a client writes another and asks the device to adopt it.
[Controls](@/docs/controls.md) shows how sunspec-kit checks, orders and verifies them.

## Secure SunSpec Modbus

Secure SunSpec Modbus v1.0 (SunSpec Alliance, 2025) runs Modbus over mutual TLS, on port 802
by default. Both sides present certificates. The client certificate carries a *role* such as
`ReadOnlySunSpec` or `GridServiceSunSpec`, and the device refuses a request the role does not
allow with exception 01. [Transports](@/docs/transports.md#secure-sunspec-modbus) shows the
setup with rustls.
