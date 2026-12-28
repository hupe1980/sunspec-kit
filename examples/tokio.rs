//! Read and curtail an inverter from async code, with tokio-modbus as the client.
//!
//! ```sh
//! cargo run --example tokio -- 192.0.2.10:502 1 60
//! ```
//!
//! Arguments: address, unit id, limit in percent. Writes to a real device change what it feeds
//! into the grid: point it at a simulator or a device you are allowed to control.

use std::time::Duration;
use sunspec_kit::{AsyncDevice, AsyncTransport, Failure, PowerLimit};
use tokio_modbus::client::{Context, Reader, Writer};
use tokio_modbus::{Slave, client::tcp};

/// tokio-modbus as a transport. The timeout belongs here, around one request: around a whole
/// control it could cancel a write and lose track of what was sent.
pub struct Client(pub Context);

const TIMEOUT: Duration = Duration::from_secs(3);

/// An exception is the device's answer; anything else leaves the outcome unknown.
fn settle<T>(
    answer: Result<tokio_modbus::Result<T>, tokio::time::error::Elapsed>,
) -> Result<T, Failure<std::io::Error>> {
    match answer {
        Ok(Ok(Ok(value))) => Ok(value),
        Ok(Ok(Err(exception))) => Err(Failure::Refused(exception.into())),
        Ok(Err(e)) => Err(Failure::Failed(std::io::Error::other(e))),
        Err(elapsed) => Err(Failure::Failed(elapsed.into())),
    }
}

impl AsyncTransport for Client {
    type Error = std::io::Error;

    async fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<Self::Error>> {
        settle(tokio::time::timeout(TIMEOUT, self.0.read_holding_registers(address, count)).await)
    }

    async fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<Self::Error>> {
        settle(tokio::time::timeout(TIMEOUT, self.0.write_multiple_registers(address, words)).await)
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let addr = args.next().unwrap_or_else(|| "127.0.0.1:5020".into()).parse()?;
    let unit: u8 = args.next().map_or(Ok(1), |u| u.parse())?;
    let percent: f64 = args.next().map_or(Ok(100.0), |p| p.parse())?;

    let mut device = AsyncDevice::new(Client(tcp::connect_slave(addr, Slave(unit)).await?));
    let inventory = device.discover().await?;
    print!("{inventory}");
    let report = device.control(&inventory, &PowerLimit::percent(percent).revert_after(900)).await?;
    println!("{report}");
    Ok(())
}
