+++
title = "Controls"
description = "Curtail, set and release DER functions with checked, ordered register writes, read back and verified; what an indeterminate outcome means and how to plan writes of your own."
weight = 40
+++

A control is a few register writes in the right order. sunspec-kit builds them as a
**plan** that is checked before anything is sent, sends them one step at a time, and
reads the model back to verify.

## Typed controls

| Control | Models | Writes, in order |
|---|---|---|
| `PowerLimit::percent(p)` | 704, then 123 | `WMaxLimPct`, reversion settings, `WMaxLimPctRvrtTms`, `WMaxLimPctEna` |
| `PowerSetpoint::watts(w)` | 704 | `WSetMod`, `WSet`, reversion settings, `WSetRvrtTms`, `WSetEna` |
| `Release::PowerLimit`, `Release::PowerSetpoint` | 704 (123 for the limit) | the enable, `DISABLED` |

```rust
use sunspec_kit::{PowerLimit, Release};

let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900).revert_to(100.0))?;
// … later
let report = device.control(&inventory, &Release::PowerLimit)?;
```

`revert_after(seconds)` sets the reversion timer: the device returns to `revert_to` (or its
default) unless the control is renewed in time. Set it whenever the controller could go
away; renewing the control restarts the timer.

### Why this order

The SunSpec DER Information Model Specification v1.2 says that a setting written while its
function is disabled has no effect, and that once enabled, changes apply without enabling
again (§3.3); any setting update or re-enable restarts the reversion timer (§3.2). So a
control writes its setpoint, then its reversion settings, then the enable last. Model 704
places the enable before the setpoint, so one write of the whole range would enable first;
each step is its own request instead.

## Checked before sending

A plan is refused, and nothing is sent, when a value

- is outside the point's type: a negative value for a uint16, 70 000 for an int16;
- is the type's not-implemented value, which a device would read as "not implemented";
- cannot be represented with the device's scale factor: 60.005 % with `WMaxLimPct_SF = -2`;
- names a read-only point, a point the model lacks, or an enum symbol it does not define;
- falls outside the control's own range: a limit outside 0..=100 %.

The scale factors the encoding used are part of the plan: verification fails if the device
changed one in between, because the written integer would then mean something else.

## Applying and verifying

`Device::apply` sends the steps in order and stops at the first one that is not
acknowledged. Nothing is retried. The `Report` holds one outcome per step:

| `StepOutcome` | |
|---|---|
| `Acknowledged` | the device answered the write |
| `Refused(code)` | the device answered with exception `code`: not applied |
| `Indeterminate` | no valid answer (timeout, lost connection): it may or may not have been applied |
| `NotSent` | an earlier step did not succeed |

When every step is acknowledged, the model is read again and compared with the plan:
`Verified`, `Mismatch` (each point with what was planned and what was read), or
`WrongModel` when the device's map changed. `report.is_verified()` is the one check most
code needs; `report.is_indeterminate()` means: read the device before acting again.

The re-read follows the write directly: the specification expects a device to reflect a
successful write within 1000 ms (DIM v1.2 §6.5). Verified means the registers agree, and
by the same section it "does not imply any updates to operational behavior": that shows
in the device's measurements, and whether it meets a grid code is outside what registers
can show.

A device refuses an invalid value, a read-only or an unimplemented register with
exception 2, 3 or 4 (DIM v1.2 §6.6); the step's outcome is `Refused(code)`.

## Plans of your own

Any writable point can be planned by path, with the same checks:

```rust
let model = device.read(inventory.find(705).ok_or("no volt-var")?)?;
let plan = model.plan([
    ("Crv[0].Pt[0].V", 92.0.into()),
    ("Crv[0].Pt[0].Var", 30.0.into()),
    ("Ena", "ENABLED".into()),
])?;
print!("{plan}");
let report = device.apply(&plan);
```

Values are numbers (scaled with the point's scale factor), enum symbols by name (`"ENABLED"`),
strings, or bits. The steps follow the order given; points in the same `sync` group
instance (DIM v1.2 §4.1.2: read and written atomically) share one step that writes the whole group.
A step is at most 123 registers (`MAX_WRITE`). `Plan::then` joins plans for the same model.

`Model::apply(&plan)` applies a plan to a model in memory, which with `Image` makes a
simulated device for testing a controller.
