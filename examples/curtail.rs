//! Curtail an inverter over Modbus TCP: discover, limit, verify.
//!
//! ```sh
//! cargo run --features modbus-kit --example curtail -- 192.0.2.10:502 1 60
//! ```
//!
//! Arguments: address, unit id, limit in percent. Writes to a real device change what it
//! feeds into the grid: point it at a simulator or a device you are allowed to control.

use sunspec_kit::modbus_kit::TcpClient;
use sunspec_kit::{Device, PowerLimit};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let addr = args.next().unwrap_or_else(|| "127.0.0.1:5020".into());
    let unit: u8 = args.next().map_or(Ok(1), |u| u.parse())?;
    let percent: f64 = args.next().map_or(Ok(100.0), |p| p.parse())?;

    let mut device = Device::new(TcpClient::connect(addr.as_str(), unit)?);
    let inventory = device.discover()?;
    print!("{inventory}");

    // Revert after 15 minutes unless renewed: the device does not stay curtailed if we vanish.
    let report = device.control(&inventory, &PowerLimit::percent(percent).revert_after(900))?;
    println!("{report}");
    Ok(())
}
