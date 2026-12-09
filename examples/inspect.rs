//! Decode a register image and print what the device publishes.
//!
//! ```sh
//! cargo run --example inspect
//! ```
//!
//! The image here is simulated; a capture from a real device (the registers from 40000 on)
//! works the same way with `Image::new().with(40_000, &words)`.

use sunspec_kit::{Identity, Image, Model, Quantity};

fn main() -> Result<(), sunspec_kit::Error> {
    let mut common = Model::blank(1, 0).expect("model 1");
    common.set("Mn", "Acme Solar")?;
    common.set("Md", "PV-10K")?;
    common.set("SN", "A1234")?;
    let mut inverter = Model::blank(103, 0).expect("model 103");
    for (sf, value) in [("W_SF", 0), ("Hz_SF", -2), ("V_SF", -1), ("WH_SF", 0)] {
        inverter.set(sf, value)?;
    }
    inverter.set("W", 7_450)?;
    inverter.set("Hz", 50.01)?;
    inverter.set("PhVphA", 231.4)?;
    inverter.set("WH", 12_345_678)?;
    inverter.set("St", "MPPT")?;
    let device = Image::sunspec(40_000, &[common.words(), inverter.words()]);

    let inventory = device.discover();
    print!("{inventory}");

    let identity = Identity::from_model(&device.model(inventory.find(1).expect("model 1"))?)?;
    println!("\n{identity}\n");

    let inverter = device.model(inventory.find(103).expect("model 103"))?;
    for q in [Quantity::AcPower, Quantity::AcEnergyExported, Quantity::Frequency, Quantity::Voltage] {
        match inverter.quantity(q) {
            Ok(v) => println!("{q:?}: {v} {}", q.unit()),
            Err(e) => println!("{q:?}: {e}"),
        }
    }
    println!("\n{inverter}");
    Ok(())
}
