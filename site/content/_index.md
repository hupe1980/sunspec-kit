+++
title = "sunspec-kit"
template = "index.html"

[[extra.features]]
title = "Decoded or refused"
text = "Every point comes with its scale factor and not-implemented value applied, as an exact decimal, or as an error naming the model, point and register address."
link = "@/docs/decoding.md"

[[extra.features]]
title = "Every model"
text = "All 112 models of the SunSpec Alliance's published definitions, at a pinned commit, through one decoder. Paths like Crv[0].Pt[2].V reach any point."
link = "@/docs/decoding.md"

[[extra.features]]
title = "Real devices"
text = "Lengths and repeat counts that disagree with the definitions are read as far as they hold, with warnings. Discovery is bounded and says why it stopped."
link = "@/docs/discovery.md"

[[extra.features]]
title = "Checked controls"
text = "Power limits, power factor, volt-var and other curves, frequency droop, battery limits: checked against the device's own limits before they are sent, ordered as the DER specification requires, read back. A curve counts as set once the device reports it adopted."
link = "@/docs/controls.md"

[[extra.features]]
title = "Sans-I/O, no_std"
text = "No dependencies, only an allocator. Any Modbus client fits a two-method trait. modbus-kit TCP, RTU and gateways come with a feature; an async device loop and microcontrollers work too."
link = "@/docs/transports.md"

[[extra.features]]
title = "Secure SunSpec Modbus"
text = "Mutual TLS on port 802 with role certificates, over modbus-kit and rustls, tested end to end. A role refusal (exception 01) is reported as one."
link = "@/docs/security.md"

[[extra.faq]]
q = "What is sunspec-kit?"
a = "A Rust library for SunSpec, the information models inverters, batteries and meters expose over Modbus: it finds the models on a device, decodes them with their scale factors, and builds checked DER control writes. It does no I/O itself, so any Modbus client fits, blocking or async."

[[extra.faq]]
q = "Which devices does it work with?"
a = "Any device that publishes SunSpec models over Modbus: inverters, batteries, meters and DER controllers. All 112 models of the SunSpec Alliance's published definitions are built in, and a device's lengths and counts that disagree with its definitions are read as far as they hold, with a warning."

[[extra.faq]]
q = "What has sunspec-kit been tested with?"
a = "Two independent SunSpec implementations over Modbus TCP, as client and as device: pysunspec2, the SunSpec Alliance's reference, and cB-Sigma's sunspec. Decoding of all 112 models is also checked against pysunspec2, 4,884 points in total. It has not been tested against physical devices, and it is not certified."

[[extra.faq]]
q = "What happens when a device reports a value as not implemented?"
a = "You get an error that names the model, the point and its register address, never a number. The same holds for a missing or out-of-range scale factor: sunspec-kit does not guess."

[[extra.faq]]
q = "Why does a SunSpec energy counter read 0 or not implemented?"
a = "SunSpec accumulators (acc16, acc32, acc64) use 0 for 'not accumulated', so the register alone cannot say whether a counter is at zero or missing. A mandatory total such as WH, TotWhExp or TotWhImp always has a valid value, so sunspec-kit reads its zero as 0 Wh. An optional counter, such as a per-phase total, is refused with Error::NotAccumulated, and you decide."

[[extra.faq]]
q = "Is it safe to write controls with it?"
a = "Every write is checked against the point's type, range, scale factor and access before it is sent, written in the order the DER specification requires, and read back. A limit is never rounded up. A write that got no answer is reported as indeterminate and never retried blindly."

[[extra.faq]]
q = "What is SunSpec Modbus?"
a = "An open standard from the SunSpec Alliance for how solar inverters, batteries, meters and DER controllers lay out their data in Modbus registers: a SunS marker at 40000, 50000 or 0, then a chain of numbered models with named points, units and scale factors. IEEE 1547-2018 names it as one of the interfaces a distributed energy resource may offer."

[[extra.faq]]
q = "How do I curtail an inverter over SunSpec Modbus in Rust?"
a = "device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900)) limits it to 60 % on model 704 or 123, checks the value, writes the limit before its enable, and reads it back. The device returns to normal after 15 minutes unless the limit is renewed. PowerFactor, ReactivePower and Connection work the same way."

[[extra.faq]]
q = "Can it set volt-var curves and battery limits?"
a = "Yes. Curve::volt_var, volt_watt, watt_var and trip write a stored curve, ask the device to adopt it and verify that the active curve holds it; FrequencyDroop does the same for model 711. StorageLimit limits charge and discharge rates on model 124, BatteryReserve sets the reserve band on 802 or 124, and PowerSetpoint charges or discharges at a set power on 704."

[[extra.faq]]
q = "Does it support Secure SunSpec Modbus over TLS?"
a = "Yes. With the modbus-kit feature, a TLS stream you build (for example with rustls) carries the same discovery, reads and controls: port 802, mutual TLS and role certificates as Secure SunSpec Modbus v1.0 specifies. A request the role does not allow comes back as exception 01 and is reported as a role refusal."

[[extra.faq]]
q = "Can I use SunSpec with async Rust and tokio, or on a microcontroller?"
a = "Yes. The core is sans-I/O and no_std with alloc, and needs no runtime. AsyncDevice runs discovery, reads and verified controls over any async client, such as tokio-modbus; the transports guide shows how."

[[extra.faq]]
q = "How does it relate to the sunspec crate?"
a = "It is an independent implementation. sunspec-kit is sans-I/O and no_std, works with any Modbus client, applies scale factors and refuses not-implemented values for you, and plans checked DER controls. The sunspec crate generates a struct per model with an async client trait and a tokio-modbus adapter, and leaves scale factors to the caller. The comparison page has the detail."
+++

```rust
use sunspec_kit::modbus_kit::TcpClient;
use sunspec_kit::{Device, PowerLimit, Quantity};

let mut device = Device::new(TcpClient::connect("192.0.2.10:502", 1)?);
let inventory = device.discover()?;

let inverter = device.read(inventory.first_of(&[103, 102, 101, 701]).ok_or("no inverter")?)?;
println!("{} W", inverter.quantity(Quantity::AcPower)?); // W × 10^W_SF, exact

// 60 %, back to normal after 15 minutes unless renewed.
let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900))?;
assert!(report.is_verified());
```
