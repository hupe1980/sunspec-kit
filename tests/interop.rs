//! Both roles against independent SunSpec stacks: pysunspec2 and cB-Sigma's Go stack, behind the
//! command contract of <https://github.com/otfabric/sunspec-interop> (v0.3.2, MIT).
//!
//! Each peer serves the suite's fixtures to sunspec-kit's client, and scans and writes a device
//! sunspec-kit simulates from the same fixtures. Nothing runs unless the environment names them:
//!
//! - `SUNSPEC_INTEROP_FIXTURES`: the suite's `fixtures/` directory, readable by the peers at the
//!   same path;
//! - `SUNSPEC_INTEROP_PYSUNSPEC2`, `SUNSPEC_INTEROP_CBSIGMA`: the command of each peer.
#![cfg(feature = "modbus-kit")]
#![allow(clippy::cast_possible_truncation)] // fixture registers are 16-bit by construction

mod sim;

use modbus_kit::TcpClient;
use serde_json::Value as Json;
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};
use sunspec_kit::{
    Control, Decimal, Device, Error, Excitation, Failure, Image, Input, Inventory, Model, PointType,
    PowerFactor, PowerLimit, Transport, Value,
};

const FIXTURES: [&str; 4] = ["baseline", "edge", "altbase", "der"];

/// The peers the environment names: `None` when interop is not asked for.
fn peers() -> Option<(String, Vec<(&'static str, String)>)> {
    let Ok(dir) = std::env::var("SUNSPEC_INTEROP_FIXTURES") else {
        eprintln!("skipped: SUNSPEC_INTEROP_FIXTURES is not set");
        return None;
    };
    let named = [("pysunspec2", "SUNSPEC_INTEROP_PYSUNSPEC2"), ("cbsigma", "SUNSPEC_INTEROP_CBSIGMA")];
    // Asked for, but a peer is missing: a failure, not a silent pass.
    let commands = named.map(|(name, var)| (name, std::env::var(var).unwrap_or_else(|_| panic!("{var}"))));
    Some((dir, commands.into()))
}

fn command(peer: &str) -> Command {
    let mut words = peer.split_whitespace();
    let mut command = Command::new(words.next().unwrap());
    command.args(words);
    command
}

fn fixture(dir: &str, name: &str) -> Json {
    serde_json::from_slice(&std::fs::read(format!("{dir}/{name}/fixture.json")).unwrap()).unwrap()
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        // SIGTERM, which the contract handles and `docker run` forwards; `Child::kill` is SIGKILL.
        let _ = Command::new("kill").arg(self.0.id().to_string()).status();
        let _ = self.0.wait();
    }
}

/// A loopback port nothing listens on, below the ranges systems take client ports from (32768 and
/// up). It is asked by connecting: a listener opened here to try the port could leak into a peer
/// another test starts at that moment (macOS sets close-on-exec only after opening a socket).
fn free_port() -> SocketAddr {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let first = 10_000 + (std::process::id() % 1_000) as u16 * 20;
    loop {
        let addr = SocketAddr::from(([127, 0, 0, 1], first + NEXT.fetch_add(1, Ordering::Relaxed)));
        if TcpStream::connect(addr).is_err() {
            return addr;
        }
    }
}

/// A peer's device serving a fixture on a free loopback port.
fn serve(peer: &str, dir: &str, name: &str) -> (Server, SocketAddr) {
    let addr = free_port();
    let ready = std::env::temp_dir().join(format!("sunspec-interop-{}-{}", std::process::id(), addr.port()));
    let mut command = command(peer);
    command.args(["server", "--bind-address", "127.0.0.1", "--port", &addr.port().to_string()]);
    command.args(["--fixture", &format!("{dir}/{name}/fixture.json"), "--ready-file"]).arg(ready);
    let mut server = Server(command.stdout(Stdio::null()).spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    while TcpStream::connect(addr).is_err() {
        assert!(server.0.try_wait().unwrap().is_none(), "the peer's server ended");
        assert!(Instant::now() < deadline, "the peer's server did not listen");
        std::thread::sleep(Duration::from_millis(50));
    }
    (server, addr)
}

/// A peer's client against a device: its exit code and its document.
fn client(peer: &str, addr: SocketAddr, unit: u8, args: &[&str]) -> (i32, Json) {
    let mut command = command(peer);
    command.args(["client", args[0], "--host", "127.0.0.1", "--port", &addr.port().to_string()]);
    command.args(["--unit-id", &unit.to_string()]).args(&args[1..]);
    let output = command.output().unwrap();
    let document = serde_json::from_slice(&output.stdout).unwrap_or(Json::Null);
    (output.status.code().unwrap_or(-1), document)
}

fn connect(addr: SocketAddr, unit: u8) -> (Device<TcpClient>, Inventory) {
    let mut device = Device::new(TcpClient::connect(addr, unit).unwrap());
    let inventory = device.discover().unwrap();
    assert!(inventory.is_complete(), "{inventory}");
    (device, inventory)
}

/// A fixture's raw value as sunspec-kit decodes it, `null` for a point without one.
fn raw(model: &Model, path: &str) -> Json {
    let point = model.point(path).unwrap();
    match point.value() {
        Ok(Value::Number(d)) => i64::try_from(d.mantissa()).unwrap().into(),
        Ok(Value::Float(f)) => f.into(),
        Ok(Value::Enum(e)) => e.value().into(),
        Ok(Value::Bits(b)) => b.value().into(),
        Ok(Value::Text(t)) => t.to_string_lossy().into(),
        Ok(v) => v.to_string().into(),
        Err(Error::NotImplemented { .. }) => Json::Null,
        // An optional counter at zero has no value of its own; the register holds 0.
        Err(Error::NotAccumulated { .. }) => 0.into(),
        Err(e) => panic!("{e}"),
    }
}

fn same(a: &Json, b: &Json) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() <= a.abs() * 1e-6, // float32 fixtures are decimal text
        _ => a == b,
    }
}

/// Every value of `model` equals the fixture's; what the fixture leaves out is not implemented.
fn compare(model: &Model, expected: &Json, who: &str) -> usize {
    let mut compared = 0;
    for p in model.points() {
        let path = p.path();
        if matches!(path.as_str(), "ID" | "L") || p.def().ty == PointType::Pad {
            continue;
        }
        let mut at = expected;
        for part in path.split(['.', '[', ']']).filter(|s| !s.is_empty()) {
            at = part.parse::<usize>().map_or_else(|_| &at[part], |i| &at[i]);
        }
        let ours = raw(model, &path);
        let accumulator = matches!(p.def().ty, PointType::Acc16 | PointType::Acc32 | PointType::Acc64);
        // A counter the fixture leaves out is served as 0, its "not accumulated" value.
        let absent_counter = accumulator && at.is_null() && ours == 0;
        assert!(
            absent_counter || same(at, &ours),
            "{who}: model {} {path}: {at} is read as {ours}",
            model.id()
        );
        compared += 1;
    }
    compared
}

/// The fixture as a device sunspec-kit simulates.
fn simulate(fixture: &Json) -> Image {
    fn set(model: &mut Model, prefix: &str, values: &Json) {
        for (name, value) in values.as_object().unwrap() {
            let path = format!("{prefix}{name}");
            match value {
                Json::Object(_) => set(model, &format!("{path}."), value),
                Json::Array(items) => {
                    for (i, item) in items.iter().enumerate() {
                        set(model, &format!("{path}[{i}]."), item);
                    }
                }
                Json::String(s) => model.set(&path, s.as_str()).unwrap(),
                Json::Number(n) if n.is_f64() => model.set(&path, n.as_f64().unwrap()).unwrap(),
                Json::Number(n) => {
                    let def = model.point(&path).unwrap().def();
                    let exponent = match def.scale {
                        Some(sunspec_kit::Scale::Fixed(e)) => e,
                        Some(sunspec_kit::Scale::Point(sf)) => {
                            i8::try_from(model.get(sf).unwrap().as_decimal().unwrap().mantissa()).unwrap()
                        }
                        _ => 0,
                    };
                    let value = n.as_i64().unwrap();
                    let input = if matches!(def.ty, PointType::Float32 | PointType::Float64) {
                        Input::Number(n.as_f64().unwrap())
                    } else {
                        Input::Decimal(Decimal::new(value.into(), exponent))
                    };
                    model.set(&path, input).unwrap();
                }
                _ => {}
            }
        }
    }
    /// The longest list anywhere in a model's values.
    fn longest(values: &Json) -> usize {
        match values {
            Json::Array(a) => a.len().max(a.iter().map(longest).max().unwrap_or(0)),
            Json::Object(o) => o.values().map(longest).max().unwrap_or(0),
            _ => 0,
        }
    }
    let mut images = Vec::new();
    for values in fixture["models"].as_array().unwrap() {
        let id = values["ID"].as_u64().unwrap() as u16;
        let mut model = Model::blank_with(id, 0, longest(values).max(1) as u16).unwrap();
        // Scale factors and counts first: the other values and the layout depend on them.
        let (first, rest): (Vec<_>, Vec<_>) = values
            .as_object()
            .unwrap()
            .iter()
            .filter(|(name, _)| !matches!(name.as_str(), "ID" | "L"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .partition(|(name, _)| name.ends_with("_SF") || matches!(name.as_str(), "N" | "NPt" | "NCrv"));
        set(&mut model, "", &Json::Object(first.into_iter().collect()));
        set(&mut model, "", &Json::Object(rest.into_iter().collect()));
        let end = model.points().map(|p| p.address() + p.def().size).max().unwrap();
        let mut words = model.words()[..usize::from(end)].to_vec();
        words[1] = end - 2;
        images.push(words);
    }
    let images: Vec<&[u16]> = images.iter().map(Vec::as_slice).collect();
    Image::sunspec(fixture["baseAddress"].as_u64().unwrap() as u16, &images)
}

#[test]
fn sunspec_kit_reads_every_fixture_the_peers_serve() {
    let Some((dir, peers)) = peers() else { return };
    for (peer, command) in &peers {
        for name in FIXTURES {
            let fixture = fixture(&dir, name);
            let unit = fixture["unitId"].as_u64().unwrap() as u8;
            let (_server, addr) = serve(command, &dir, name);
            let (mut device, inventory) = connect(addr, unit);
            assert_eq!(inventory.base().map(u64::from), fixture["baseAddress"].as_u64());
            let expected = fixture["models"].as_array().unwrap();
            assert_eq!(inventory.models().len(), expected.len());
            let mut points = 0;
            for (found, expected) in inventory.models().iter().zip(expected) {
                let model = device.read(found).unwrap();
                assert!(model.warnings().is_empty(), "{:?}", model.warnings());
                points += compare(&model, expected, peer);
            }
            println!("{peer} serves {name}: {points} points agree");
            // Another unit: exception 0B, which is no answer about SunSpec.
            let mut other = Device::new(TcpClient::connect(addr, unit + 1).unwrap());
            assert!(!other.discover().unwrap().is_complete());
        }
    }
}

#[test]
fn sunspec_kit_controls_the_peers_devices() {
    let Some((dir, peers)) = peers() else { return };
    for (peer, command) in &peers {
        let (_server, addr) = serve(command, &dir, "der");
        let (mut device, inventory) = connect(addr, 3);
        let controls: [&dyn Control; 2] =
            [&PowerFactor::injecting(0.97, Excitation::Under), &PowerLimit::percent(60.0).revert_after(900)];
        for control in controls {
            let report = device.control(&inventory, control).unwrap();
            assert!(report.is_verified(), "{peer}: {} {report}", control.name());
        }
        // A stored curve's points, and a read-only register behind the planner's back.
        let curves = device.read(inventory.find(705).unwrap()).unwrap();
        let plan = curves.plan([("Crv[1].Pt[2].V", 109.into()), ("Crv[1].Pt[2].Var", (-20).into())]).unwrap();
        assert!(device.apply(&plan).is_verified(), "{peer}");
        let result = curves.point("AdptCrvRslt").unwrap().address();
        assert!(matches!(device.transport().write(result, &[2]), Err(Failure::Refused(_))), "{peer}");

        let (_server, addr) = serve(command, &dir, "baseline");
        let (mut device, inventory) = connect(addr, 1);
        let report = device.control(&inventory, &PowerLimit::percent(75.0)).unwrap();
        assert!(report.is_verified(), "{peer}: {report}");
        println!("{peer}: controls verified");
    }
}

#[test]
fn the_peers_read_and_write_a_device_sunspec_kit_simulates() {
    let Some((dir, peers)) = peers() else { return };
    for (peer, command) in &peers {
        for name in FIXTURES {
            let fixture = fixture(&dir, name);
            let unit = fixture["unitId"].as_u64().unwrap() as u8;
            let image = simulate(&fixture);
            // The image is the fixture, by sunspec-kit's own reading …
            for (found, expected) in
                image.discover().models().iter().zip(fixture["models"].as_array().unwrap())
            {
                compare(&image.model(found).unwrap(), expected, "sunspec-kit");
            }
            // … and by the peer's.
            let (code, scan) = client(command, sim::serve(image, unit), unit, &["scan"]);
            assert_eq!((code, &scan["ok"]), (0, &Json::Bool(true)), "{peer} {name}: {scan}");
            assert_eq!(scan["result"]["baseAddress"], fixture["baseAddress"]);
            let models = scan["result"]["models"].as_array().unwrap();
            for (found, expected) in models.iter().zip(fixture["models"].as_array().unwrap()) {
                covers(&found["values"], expected, &format!("{peer} {name} model {}", expected["ID"]));
            }
            assert_eq!(models.len(), fixture["models"].as_array().unwrap().len());
            println!("{peer} scans {name}");
        }
        let addr = sim::serve(simulate(&fixture(&dir, "der")), 3);
        for (operation, model, point, value, expected) in [
            ("write", "704", "WSetPct", "-500", 0),
            ("write-group", "704", "PFWInj.PF", "970", 0),
            ("write-group", "705", "Crv[1].Pt[2].V", "1090", 0),
            ("write", "705", "AdptCrvRslt", "2", 1),
        ] {
            let args = [operation, "--model", model, "--point", point, "--value", value];
            let (code, document) = client(command, addr, 3, &args);
            assert_eq!(code, expected, "{peer}: {args:?}: {document}");
            let (mut device, inventory) = connect(addr, 3);
            let read = device.read(inventory.find(model.parse().unwrap()).unwrap()).unwrap();
            let landed = raw(&read, point) == value.parse::<i64>().unwrap();
            assert_eq!(landed, expected == 0, "{peer}: {args:?}");
        }
        println!("{peer}: writes land or are refused");
    }
}

/// Every value of `expected` is in `values`, whatever else is there.
fn covers(values: &Json, expected: &Json, at: &str) {
    match expected {
        Json::Object(o) => o.iter().for_each(|(k, v)| covers(&values[k], v, &format!("{at} {k}"))),
        Json::Array(a) => {
            a.iter().enumerate().for_each(|(i, v)| covers(&values[i], v, &format!("{at}[{i}]")));
        }
        _ => assert!(same(expected, values), "{at}: {expected} is read as {values}"),
    }
}
