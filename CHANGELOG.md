# Changelog

## 0.5.0 (2026-12-28)

Breaking changes:

- The `modbus-kit` feature needs modbus-kit 0.4, re-exported as `sunspec_kit::modbus_kit`;
  sunspec-kit's own API is unchanged. `TcpClient::connect` takes `"host:502"` or a `SocketAddr`, no
  longer a `(host, port)` pair; `get_ref`, `get_mut` and `into_inner` return an `Option`. The
  [modbus-kit changelog](https://github.com/hupe1980/modbus-kit/blob/main/CHANGELOG.md) has the rest.

Fixed, through modbus-kit 0.4:

- Over plain TCP, a connection the device closed while idle is reopened before the next request instead
  of failing it.
- A connection that went silent is reopened after three timeouts without a byte.

## 0.4.0 (2026-12-28)

Breaking changes:

- `Found::next_read(&words, max)` replaces `Found::reads(max)`. A read no longer ends inside a point
  or a `sync` group; a model over 125 registers (211–214, 160, 807, long curves) could give a value
  from two moments.
- A write answered with exception 04, 05, 0B or an unknown code is `StepOutcome::Indeterminate`, not
  `Refused`: the device may have carried it out. The variant holds the exception `code`.
- `Report` has a `plan` field, to verify again with `Device::verify`.
- `PowerLimit` and `StorageLimit` round toward zero.
- Refused: a nonzero number that would round to 0, and a plan that names a point twice.
- `Quantity::Current` is `Quantity::AcCurrent`. It and `AcPower` no longer read model 802, whose `W`
  and `A` are DC.
- `Decimal` compares and hashes by value: `60.0 == 60`.

Added:

- `AsyncDevice` and `AsyncTransport`, for any async client, `no_std` included; `examples/tokio.rs`.
- `PowerFactor`, `ReactivePower` (704) and `Connection` (703, 123); `Release` for the first two.
- `Device::discover_at`, `Discovery::at`: a map at another base address.
- `Decimal::from_f64`.

Fixed:

- A control without `revert_after` clears a reversion timer left in the device, which would have
  ended it early; a stale reversion value is disabled.
- `BatteryReserve::min` is refused above the battery's maximum, and a band moved up writes its maximum
  first.
- `Curve` and `FrequencyDroop` refuse a `revert_to` that names no stored curve or the one being
  written.
- An answer with the wrong number of registers is `Error::Length`.
- `Group::raw` leaves out nested groups.

## 0.3.0 (2026-12-10)

Breaking changes:

- A mandatory accumulator at zero (`WH`, `TotWhExp`, `TotWhImp`) is the value 0 instead of
  `Error::NotImplemented`: a meter that never exported reads 0 Wh. Its scale factor must be
  usable (DIM v1.2 §4.2.11, §6.4).
- An optional accumulator at zero is `Error::NotAccumulated` (`Error::is_not_accumulated`): nothing
  counted, or not implemented. A printed model shows `0 or not implemented`.
- A `sunssf` point outside −10..=10 is refused with `Error::Scale` when read, and refused by
  `Model::set` and `Model::plan`.
- `sunspec_kit::modbus_kit` is the modbus-kit crate itself: no second dependency, no version to
  keep in step.

Fixed:

- `Model::set` accepts zero for accumulators.

## 0.2.0 (2026-12-09)

Breaking changes:

- `Control` has `name(&self)` and `models(&self)` instead of the `NAME` and `MODELS`
  constants: one control type can serve several models.
- A plan writes consecutive steps over contiguous registers in one request, in the same
  order: fewer round trips, and fewer `StepOutcome`s per report.

Added:

- `Curve`: volt-var (705), volt-watt (706), watt-var (712) and trip curves (707–710, with
  `Trip` and `TripKind`). A stored curve is written, adopted and enabled; settings not given
  are kept from the active curve; points, slots and read-only curves are checked first.
- `FrequencyDroop` (711), adopted the same way.
- `StorageLimit` (124 charge and discharge rates, reversion) and `BatteryReserve` (802 band
  within `SoCMin`..`SoCMax`, 124 minimum).
- `Release` for volt-var, volt-watt, watt-var, frequency droop and the storage limits.
- Verification of an adoption: the result must read `COMPLETED` and the active curve hold the
  planned registers; `Verification::Pending` while `IN_PROGRESS`, `Device::verify` to check
  again, `Report::is_pending`, `Step::is_command`.

## 0.1.1 (2026-12-09)

- Requires modbus-kit 0.3.1.
- Secure SunSpec Modbus: tested against a device restricted to the GCM suites rustls
  offers (TLS 1.2 `ECDHE_ECDSA_WITH_AES_128_GCM_SHA256`, TLS 1.3 `AES_128_GCM_SHA256`)
  and 512-byte records; the transports guide covers suites and record size.

## 0.1.0 (2026-12-09)

The first release with an API; it replaces the 0.0.1 placeholder.

- Discovery: the `SunS` marker at 40000, 50000 and 0, the model chain to the end model,
  bounded; `Discovery` (sans-I/O) and `Device::discover`. Only exception 02 after the last
  model ends a chain as complete; any other refusal ends it incomplete (`End::Exception`).
- Models: all 112 models of `sunspec/models` at commit `90b4a331` (2026-08-20), as static
  tables; `model`, `models`, `DEFINITIONS`.
- Decoding: every point type, scale factors, not-implemented and out-of-range values
  refused, repeating and nested groups, paths such as `Crv[0].Pt[2].V`; lengths and counts
  that disagree with the definitions read as far as they hold, with `Warning`s. Exact
  `Decimal` values; `Enum`, `Bits`, `Text`; `Quantity` across model families; `Identity`.
- Controls: `PowerLimit`, `PowerSetpoint`, `Release`; `Model::write` and `Model::plan` for
  any writable point, checked before sending, `sync` groups written whole; `Plan::verify`.
- Transport: the `Transport` trait; `Device` with chunked reads, writes without retries,
  indeterminate outcomes and verification by re-read; `Image` as a simulated device.
- `modbus-kit` feature: modbus-kit 0.3's `TcpClient`, plain or TLS, and every unit of any
  client. Secure SunSpec Modbus (port 802, mutual TLS, role certificates) through
  `TcpClient::connect_with`; exception 01 is reported as a possible role refusal.
- `no_std` + `alloc`, no dependencies without features, MSRV 1.85.

## 0.0.1 (2026-12-09)

Reserves the name. No API yet.
