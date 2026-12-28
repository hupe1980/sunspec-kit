//! A real Modbus TCP exchange on loopback: modbus-kit's server simulating a SunSpec device,
//! modbus-kit's client driving discovery, a read and a curtailment.
#![cfg(feature = "modbus-kit")]

mod sim;

use modbus_kit::TcpClient;
use sunspec_kit::{Device, Image, Model, PowerLimit, Quantity};

#[test]
fn discover_read_and_curtail_over_tcp() {
    let mut inverter = Model::blank(103, 0).unwrap();
    inverter.set("W_SF", 0).unwrap();
    inverter.set("W", 4200).unwrap();
    let mut der = Model::blank(704, 0).unwrap();
    der.set("WMaxLimPct_SF", -1).unwrap();
    let image = Image::sunspec(40_000, &[Model::blank(1, 0).unwrap().words(), inverter.words(), der.words()]);

    let addr = sim::serve(image, 1);
    let mut device = Device::new(TcpClient::connect(addr, 1).unwrap());
    let inventory = device.discover().unwrap();
    assert!(inventory.is_complete(), "{inventory}");
    assert_eq!(inventory.models().iter().map(|m| m.id).collect::<Vec<_>>(), [1, 103, 704]);

    let model = device.read(inventory.find(103).unwrap()).unwrap();
    assert_eq!(model.quantity(Quantity::AcPower).unwrap().as_f64(), Some(4200.0));

    let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900)).unwrap();
    assert!(report.is_verified(), "{report}");
    let der = device.read(inventory.find(704).unwrap()).unwrap();
    assert_eq!(der.get("WMaxLimPct").unwrap().to_string(), "60.0");
    assert_eq!(der.get("WMaxLimPctEna").unwrap().to_string(), "ENABLED");
}
