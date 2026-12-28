+++
title = "Controls"
description = "Set SunSpec power limits, power factor, volt-var curves, frequency droop and battery limits with register writes that are checked, ordered and verified."
weight = 40

[extra]
head_title = "SunSpec DER controls: power limit, volt-var"
+++

A control is a few register writes in the right order. sunspec-kit builds them as a
**plan** that is checked before anything is sent, sends them in order, and reads the model
back to verify.

## Typed controls

| Control | Models | Writes, in order |
|---|---|---|
| `PowerLimit::percent(p)` | 704, then 123 | `WMaxLimPct`, reversion settings, `WMaxLimPctEna` |
| `PowerSetpoint::watts(w)` | 704 | `WSetMod`, `WSet`, reversion settings, `WSetEna`; negative charges a battery |
| `PowerFactor::injecting(pf, excitation)`, `::absorbing` | 704 | `PFWInj` (factor and excitation in one write), reversion settings, `PFWInjEna` |
| `ReactivePower::vars(q)`, `::percent(p, reference)` | 704 | `VarSetMod`, `VarSet` or `VarSetPct`, reversion settings, `VarSetEna`; positive injects |
| `Connection::Connect`, `::Disconnect` | 703, then 123 | `ES` (permit service), or `Conn` |
| `Curve::volt_var(points)` | 705 | stored curve 2, `AdptCrvReq`, `Ena` |
| `Curve::volt_watt(points)` | 706 | as volt-var |
| `Curve::watt_var(points)` | 712 | as volt-var |
| `Curve::trip(trip, kind, points)` | 707–710 | stored curve set 2, `AdptCrvReq`, `Ena` |
| `FrequencyDroop::symmetric(db, k, t)` | 711 | stored control 2, `AdptCtlReq`, `Ena` |
| `StorageLimit::charge(p)`, `::discharge(p)` | 124 | `InWRte`, `OutWRte`, `InOutWRte_RvrtTms`, `StorCtl_Mod` |
| `BatteryReserve::between(min, max)`, `::min(p)` | 802, then 124 | `SoCRsvMin`, `SocRsvMax` (124: `MinRsvPct`) |
| `Release::…` | per function | the enable, `DISABLED` (124: `StorCtl_Mod` = 0) |

```rust
use sunspec_kit::{PowerLimit, Release};

let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900).revert_to(100.0))?;
// … later
let report = device.control(&inventory, &Release::PowerLimit)?;
```

**Reversion.** `revert_after(seconds)` makes the device return to `revert_to`, or its default,
unless the control is renewed in time. Set it whenever the controller could go away. Without it
the control holds until it is released: a timer an earlier control left in the device is set to
0, no reversion (§3.2), and a reversion value left enabled is disabled when the new control has
a timer but names none.

**Rounding.** A limit is rounded toward zero to what the device's scale factor can express:
66.7 % becomes 66 % on a device that takes whole percents. Setpoints round to the nearest value.

**Connection.** On model 703, `Disconnect` disables `ES`: the device "SHALL cease to energize and
trip" (§4.3). `Connect` enables it, and the device returns by its enter-service settings.

### Why this order

The SunSpec DER Information Model Specification v1.2 says that a setting written while its
function is disabled has no effect, and that once enabled, changes apply without enabling
again (§3.3); any setting update or re-enable restarts the reversion timer (§3.2). So a
control writes its settings, then its reversion settings, then the enable last. Steps over
contiguous registers go in one request, in the same order; model 704 places each enable
before its setpoint, so the enable is always a request of its own.

## Curves

A curve function (volt-var, volt-watt, watt-var, the trip curves) stores several curves.
Curve 1 is the active one and read-only. To change it, a client writes a stored curve and
asks the device to adopt it: the index "SHALL be greater than one (1)" and adopting copies
that curve "to the active curve settings" (DER Information Model Specification v1.0.1,
curve management). Frequency droop (711) stores controls the same way.

```rust
use sunspec_kit::Curve;

// IEEE 1547-2018 category B volt-var: volts in % of nominal, vars in % of VAMax.
let curve = Curve::volt_var(&[(92.0, 44.0), (98.0, 0.0), (102.0, 0.0), (108.0, -44.0)])
    .response_time(5.0)
    .revert_after(3600);
let report = device.control(&inventory, &curve)?;
```

The plan writes stored curve 2 (`.slot(n)` picks another), then the reversion settings,
`AdptCrvReq` and `Ena`. Every writable setting of the curve that you do not set is copied
from the active curve, so adopting changes only what you asked; registers are copied as
they are, and a value the device reports as not implemented is left alone.

The plan is refused, before anything is sent, when

- the curve has no points, or more than the device supports (`NPt`);
- x does not strictly increase (volt-var, volt-watt, watt-var);
- the slot is 1, beyond `NCrv`, or read-only;
- `revert_to` names no stored curve, or the one being written;
- the point encodings cannot hold a value.

`relative_to(Reference::VarMax)` changes what y is a percentage of.

A trip model (707 low voltage, 708 high voltage, 709 low frequency, 710 high frequency)
holds must-trip, may-trip and momentary-cessation curves as one set. `Curve::trip` changes
one of them; the set's other two are copied from the active set. Trip curves are protection
settings: a Secure SunSpec device may refuse them for the `GridServiceSunSpec` role with
exception 01, and `Release` has no trip variant.

**Verification of an adoption.** The re-read must show `AdptCrvRslt` = `COMPLETED` and the
active curve holding every planned register. `AdptCrvReq` is not compared: a device may
reset it. While the device reports `IN_PROGRESS`, the report is pending:

```rust
let report = device.control(&inventory, &curve)?;
if report.is_pending() {
    // later, without writing again:
    let verification = device.verify(&report.plan)?;
}
```

`FAILED` is a mismatch naming `AdptCrvRslt`: the device rejected the curve.

## Storage

Charging and discharging at a set power is `PowerSetpoint` on model 704, negative to
charge. Many batteries publish the older storage model 124 instead, which limits the rates:

```rust
use sunspec_kit::{BatteryReserve, StorageLimit};

// Charge at up to 50 %, discharge at up to 100 % of the maximum rates, for 15 minutes.
let limit = StorageLimit::charge(50.0).with_discharge(100.0).revert_after(900);
let report = device.control(&inventory, &limit)?;

// Keep 20..90 % state of charge (model 802; model 124 takes a minimum only).
let report = device.control(&inventory, &BatteryReserve::between(20.0, 90.0))?;
```

`StorCtl_Mod` is written last and enables only the limits set: CHARGE for a charge limit,
DISCHARGE for a discharge limit. Rates are −100..=100 %; a negative rate is the vendor's to
define (forced charging or discharging, on some devices). A reserve on model 802
must lie within the battery's own `SoCMin`..`SoCMax`, and a minimum given alone must not exceed the
maximum in force.

## Checked before sending

A plan is refused, and nothing is sent, when it names a point that is read-only, missing from the
model or already in the plan, or when a value

- is outside the point's type: a negative value for a uint16, 70 000 for an int16;
- is the type's not-implemented value, which a device would read as "not implemented";
- would round to 0 without being 0: a setpoint of 0.4 W on a device that takes whole watts;
- is an enum symbol the point does not define;
- falls outside the control's own range: a limit outside 0..=100 %.

The scale factors the encoding used are part of the plan: verification fails if the device
changed one in between, because the written integer would then mean something else.

## Applying and verifying

`Device::apply` sends the steps in order and stops at the first one that is not
acknowledged. Nothing is retried. The `Report` holds one outcome per step:

| `StepOutcome` | |
|---|---|
| `Acknowledged` | the device confirmed the write |
| `Refused(code)` | exception 01, 02, 03, 06 or 0A: not applied |
| `Indeterminate { code }` | no valid answer, or exception 04, 05, 0B or an unknown one: it may have been applied |
| `NotSent` | an earlier step did not succeed |

Exception 04 can mean a failure while carrying the write out, 05 that the device is still working
on it, and 0B that a gateway heard nothing from the device (MODBUS Application Protocol
Specification V1.1b3, §7). Some SunSpec devices also refuse an invalid value with 04 (DIM v1.2
§6.6), so read the device to know.

When every step is acknowledged, the model is read again and compared with the plan:
`Verified`, `Mismatch` (each point with what was planned and what was read), `Pending`
(an adoption in progress), or `WrongModel` when the device's map changed.

- `report.is_verified()` is the one check most code needs.
- After `report.is_indeterminate()`, `device.verify(&report.plan)` reads the registers back and
  settles it, without writing.

Verified means that the registers agree. It "does not imply any updates to operational behavior"
(DIM v1.2 §6.5): that shows in the device's measurements, and compliance with a grid code is
outside what registers can show.

## Plans of your own

Any writable point can be planned by path, with the same checks:

```rust
let model = device.read(inventory.find(704).ok_or("no DER controls")?)?;
let plan = model.plan([("WRmp", 20.into()), ("AntiIslEna", "ENABLED".into())])?;
print!("{plan}");
let report = device.apply(&plan);
```

Values are numbers (scaled with the point's scale factor), enum symbols by name (`"ENABLED"`),
strings, or bits. The steps follow the order given. Points in the same `sync` group
instance (DIM v1.2 §4.1.2: read and written atomically) share one step that writes the
whole group. A step is at most 123 registers (`MAX_WRITE`).
`Plan::then` joins plans for the same model.

`Model::apply(&plan)` applies a plan to a model in memory, which with `Image` makes a
simulated device for testing a controller.
