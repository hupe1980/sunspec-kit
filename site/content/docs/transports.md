+++
title = "Transports"
description = "Use SunSpec over Modbus TCP, TLS (Secure SunSpec Modbus) or RTU with modbus-kit, over any other Modbus client, from async code or a microcontroller."
weight = 50

[extra]
head_title = "SunSpec over Modbus TCP, TLS and RTU in Rust"
+++

The core of sunspec-kit does no I/O. Connect it through modbus-kit, through your own blocking or
async client, or drive its parts yourself.

## modbus-kit

With the `modbus-kit` feature, [modbus-kit](https://docs.rs/modbus-kit) 0.4's blocking
clients are transports: every `TcpClient`, plain or over TLS, and every unit of any client.
The crate is re-exported as `sunspec_kit::modbus_kit`, so you need no second dependency.

```rust
use sunspec_kit::modbus_kit::{RtuClient, TcpClient};
use sunspec_kit::Device;

let mut inverter = Device::new(TcpClient::connect("192.0.2.10:502", 1)?);

// Behind a gateway: one connection, a unit per device.
let mut gateway = TcpClient::connect("192.0.2.20:502", 1)?;
let mut battery = Device::new(gateway.unit(7));

// An RTU bus: one device per unit, each borrowing the bus. `port` is any serial port
// (`Read + Write` with a short read timeout), e.g. from the serialport crate.
let mut bus = RtuClient::new(port, 9600);
let mut meter = Device::new(bus.unit(3));
```

A Modbus exception becomes a refusal (`Failure::Refused(code)`), anything else a failure
(`Failure::Failed`): the difference that lets discovery skip a base address that is not
mapped, but stop on a timeout.

**Lost connections.** `TcpClient` opens a new connection before the next request after an I/O
error, after three timeouts without a byte, or, over plain TCP, when the device has closed an idle
one. Over TLS, the first request after an idle close fails. No request is sent twice.

## Secure SunSpec Modbus

The Secure SunSpec Modbus Specification v1.0 (SunSpec Alliance, 2025) runs Modbus over TLS
(*mbaps*): port 802, TLS 1.2 (1.3 optional), mutual authentication with X.509v3
certificates, and a **role** in the controller's certificate that the device uses to decide
what it may do. modbus-kit's `TcpClient::connect_with` takes the stream; here with
[rustls](https://docs.rs/rustls):

```rust
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::{io, net::TcpStream, sync::Arc, time::Duration};
use sunspec_kit::modbus_kit::TcpClient;
use sunspec_kit::{Device, PowerLimit};

// Trust only the deployment's CA, and present the controller's certificate, which carries
// its role (e.g. GridServiceSunSpec) in extension 1.3.6.1.4.1.50316.802.1.
let mut roots = RootCertStore::empty();
roots.add(deployment_ca)?;
let mut config = ClientConfig::builder()
    .with_root_certificates(roots)
    .with_client_auth_cert(controller_chain, controller_key)?;
config.max_fragment_size = Some(512); // records a constrained device accepts
let config = Arc::new(config);

let open = move || {
    let tcp = TcpStream::connect("192.0.2.10:802")?;
    tcp.set_nodelay(true)?;
    // Required: without a read timeout beneath TLS, a silent device blocks the thread.
    tcp.set_read_timeout(Some(Duration::from_millis(100)))?;
    let name = "inverter.example".try_into().map_err(io::Error::other)?;
    let tls = ClientConnection::new(Arc::clone(&config), name).map_err(io::Error::other)?;
    Ok(StreamOwned::new(tls, tcp))
};
// The client calls `open` now, and again before the next request after the connection was
// lost. A request is never sent twice: a write cut off mid-way is indeterminate.
let mut device = Device::new(TcpClient::connect_with(open, 1)?);
let inventory = device.discover()?;
let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900))?;
```

Nothing in sunspec-kit is specific to TLS, and it adds no TLS dependency: the stream is
yours. The repository's `tests/secure.rs` runs this setup end to end with a generated CA,
role certificates and a device that authorizes by role.

**Suites and record size.** A device must offer TLS 1.2 `ECDHE_ECDSA_WITH_AES_128_GCM_SHA256`
and `…_AES_128_CCM_8`, and for TLS 1.3 `AES_128_GCM_SHA256` (§3.1). rustls has no CCM
suites, so it connects through GCM, which needs the device to hold an ECDSA certificate.
A device may also accept TLS records of only 512 bytes (SunSpecTCP-59). rustls does not
negotiate a smaller record size, so `max_fragment_size` keeps the records it sends at 512
bytes. `tests/secure.rs` runs both suites against a device restricted to them.

**Roles.** Every device supports `ReadOnlySunSpec` (read everything, write nothing),
`GridServiceSunSpec` (write commanded and autonomous DER functions, not protection or
networking), `NetworkAdministratorSunSpec` and `SuperAdministratorSunSpec`; a vendor may add
the IEC 62351-8 roles. The rights per point come from the SunSpec Alliance's map
([sunspec/rbac](https://github.com/sunspec/rbac)). A controller curtailing a DER needs
`GridServiceSunSpec` or more.

**Exception 01.** A device refuses a request the role may not make with exception 01,
*illegal function*, and no further detail (SunSpecTCP-40, -41); also when the certificate
carries no role (SunSpecTCP-32). sunspec-kit reports it as such:

```text
  step 1: refused, exception 01 (illegal function; over Secure SunSpec Modbus: not permitted for the client's role)
  step 2: not sent
  not verified
```

Discovery never takes 01 for the end of a model chain: only 02 ends it. If the marker
cannot be read and a probe was refused with 01, discovery ends with that exception rather
than "no SunSpec marker".

## The `Transport` trait

Any client fits in two methods:

```rust
use sunspec_kit::{Failure, Transport};

impl Transport for MyClient {
    type Error = MyError;

    fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<MyError>> {
        self.read_holding(address, count).map_err(|e| match e.exception_code() {
            Some(code) => Failure::Refused(code), // the device answered with an exception
            None => Failure::Failed(e),           // no valid answer
        })
    }

    fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<MyError>> {
        self.write_multiple(address, words).map_err(/* the same */)
    }
}
```

Pass every exception code on as it is: [Controls](@/docs/controls.md#applying-and-verifying) says what
each means for a write.

`Device` adds discovery, model reads in requests of at most 125 registers (less with
`with_max_read`) that never split a value, and controls applied and verified.

## Async

`AsyncDevice` is `Device` with `async` methods, over an `AsyncTransport`: the same two methods,
as `async fn`. It needs no runtime of its own and works without `std`. With
[tokio-modbus](https://docs.rs/tokio-modbus):

```rust
use sunspec_kit::{AsyncDevice, AsyncTransport, Failure, PowerLimit};
use tokio_modbus::client::{Context, Reader, Writer};

struct Client(Context);

impl AsyncTransport for Client {
    type Error = std::io::Error;

    async fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<Self::Error>> {
        settle(tokio::time::timeout(TIMEOUT, self.0.read_holding_registers(address, count)).await)
    }

    async fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<Self::Error>> {
        settle(tokio::time::timeout(TIMEOUT, self.0.write_multiple_registers(address, words)).await)
    }
}

let mut device = AsyncDevice::new(Client(context));
let inventory = device.discover().await?;
let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900)).await?;
```

`settle` turns an exception into `Refused` and everything else into `Failed`;
[examples/tokio.rs](https://github.com/hupe1980/sunspec-kit/blob/main/examples/tokio.rs) is the
whole program. Put the timeout around one request, in the transport: around `control` it could
cancel a write, with no report to say how far it got. The device's futures are `Send` when the
transport's are.

## A client of your own design

`Device` is built from sans-I/O pieces that you can drive from an event loop:

| Step | Piece |
|---|---|
| find the models | `Discovery`: `next_read`, `feed`, `refused`, `finish` |
| read a model | `Found::next_read(&words, max)` gives the next request, `Found::decode(words)` the `Model` |
| plan a control | `Control::plan(&model)` or `Model::plan(points)` |
| send it | `Plan::steps()`: one write request each, in order |
| verify | read the model again, `Plan::verify(&model)` |

[Discovery](@/docs/discovery.md) shows the loop.

## Microcontrollers

Without features the crate builds for bare-metal targets with an allocator (CI builds
`thumbv7em-none-eabihf`). The definitions of all 112 models are static tables in flash,
about 230 KB on `thumbv7em`, plus the code you use: plan for 512 KB of flash or more. A decoded
model holds its registers and a small index in RAM.

## Simulated devices

`Image` is a sparse register image and a `Transport`: reads of registers it does not hold
are refused with exception 02, writes are stored. Build one from models
(`Image::sunspec(40_000, &[common.words(), inverter.words()])`), or from a capture
(`Image::new().with(40_000, &words)`), and test a controller against it without hardware.
