+++
title = "Discovery"
description = "How sunspec-kit finds the SunS marker and walks the model chain in a bounded number of reads, and how to drive it from your own Modbus client."
weight = 20

[extra]
head_title = "SunSpec discovery: SunS marker and model chain"
+++

A SunSpec device starts its map with the marker `SunS` (`0x5375 0x6E53`) at one of three
base addresses, followed by a chain of models, each with an `ID` and a length `L`,
ended by the end model `0xFFFF` (SunSpec Device Information Model Specification v1.2,
§6.1). The addresses are 0-based wire addresses: the specification's 40000 is
`read_holding_registers(40000, …)`.

## What discovery reads

| Step | Read | Why |
|---|---|---|
| Probe | 4 registers at 40000, then 50000, then 0 | the marker and the first model header in one request |
| Walk | 2 registers per model header | `ID` and `L`; the next header is at `address + 2 + L` |

That is at most three probes plus one read per model, and never more than the budget
(`DEFAULT_BUDGET`, 64 models; set it with `Discovery::with_budget`). A device that answers
with a chain that never ends, a model of length 0 or a chain that runs past the address
space stops discovery with a reason, after a bounded number of reads.

Discovery reads headers only. Reading a model's body is a separate step, in chunks of at
most 125 registers (`MAX_READ`; set a device's limit with `Device::with_max_read`). A chunk
ends between points: a counter is never put together from two reads.

A device that keeps its map elsewhere, at 40001 for example, is found by naming the address:
`Device::discover_at(40_001)`, or `Discovery::at`.

## How it ended

`Inventory::end()` says why discovery stopped, and `is_complete()` whether the chain
reached the end model. An incomplete inventory still lists the models found before the
stop, so a device with a broken tail is still usable.

| `End` | Meaning |
|---|---|
| `Marker` | the end model `0xFFFF`: complete |
| `NotSunSpec` | no marker at any base address probed |
| `Refused { address }` | the device refused the read after the last model with exception 02 (*illegal data address*), as some devices do instead of an end model: complete |
| `Exception { address, code }` | the device refused a header read with another exception (04 device failure, 06 busy, …): the chain may go on |
| `Unterminated` | model id 0 where a header should be |
| `ZeroLength { address, id }` | a model of length 0 |
| `Overflow { address }` | the next header would lie past register 65534 |
| `ShortAnswer { address }` | the device answered with fewer registers than asked |
| `Budget` | more models than the budget |
| `Stopped` | you stopped feeding reads |

A probe that is refused moves on to the next base address; many devices refuse reads of
unmapped registers with exception 02. During the walk only 02 ends the chain: a busy or
failing device does not pass for a complete one. A transport failure (timeout, lost connection) is
not a refusal: `Device::discover` returns it as an error so you can retry later, instead
of reporting a device without SunSpec.

## With your own client

`Discovery` is a state machine: it asks for a read, you perform it, you feed the answer.

```rust
use sunspec_kit::Discovery;

let mut discovery = Discovery::new();
while let Some(read) = discovery.next_read() {
    match my_client.read_holding_registers(read.address, read.count) {
        Ok(words) => discovery.feed(&words),
        Err(e) => match e.exception_code() {
            Some(code) => discovery.refused(code), // the device answered with an exception
            None => return Err(e),                 // a transport failure: try again later
        },
    }
}
let inventory = discovery.finish();

for found in inventory.models() {
    let mut words = Vec::with_capacity(found.registers());
    while let Some(read) = found.next_read(&words, 125) {
        words.extend(my_client.read_holding_registers(read.address, read.count)?);
    }
    let model = found.decode(words)?;
}
```

`Found::decode` checks that the registers still start with the header discovery found;
a device whose map changed in between gives `Error::Length` instead of a misread model.
The same loop works with async clients: the state machine does not care when the answer
arrives.

## Models outside the definitions

A model id that the pinned definitions do not know (a vendor model in the 64xxx range, say)
is still listed, with `Found::def` `None`. Its registers can be read and its length is
known; `Model::get` returns `Error::UnknownModel`.
