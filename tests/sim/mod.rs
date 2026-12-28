//! An [`Image`] served over Modbus TCP by modbus-kit, as a SunSpec device: writes to registers it
//! lacks, or that no writable point covers, are refused with exception 02.

use modbus_kit::server::Handler;
use modbus_kit::{Exception, Span, TcpServer, UnitId, pdu::Words};
use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use sunspec_kit::{Image, Read};

struct Sim {
    image: Image,
    unit: u8,
    writable: BTreeSet<u16>,
}

impl Handler for Sim {
    fn read_holding_registers(&mut self, unit: UnitId, span: Span, out: &mut [u16]) -> Result<(), Exception> {
        if u8::from(unit) != self.unit {
            return Err(Exception::GatewayTargetDeviceFailedToRespond);
        }
        let read = Read { address: span.address(), count: span.count() };
        out.copy_from_slice(&self.image.read(read).ok_or(Exception::IllegalDataAddress)?);
        Ok(())
    }

    fn write_registers(&mut self, unit: UnitId, address: u16, values: Words<'_>) -> Result<(), Exception> {
        if u8::from(unit) != self.unit {
            return Err(Exception::GatewayTargetDeviceFailedToRespond);
        }
        let words: Vec<u16> = values.iter().collect();
        if !(address..=u16::MAX).zip(&words).all(|(a, _)| self.writable.contains(&a)) {
            return Err(Exception::IllegalDataAddress);
        }
        self.image.write(address, &words);
        Ok(())
    }
}

/// Serve `image` as `unit` on a free loopback port until the test ends.
pub fn serve(image: Image, unit: u8) -> SocketAddr {
    let mut writable = BTreeSet::new();
    for found in image.discover().models() {
        for p in image.model(found).unwrap().points().filter(|p| p.def().writable) {
            writable.extend(p.address()..p.address() + p.def().size);
        }
    }
    let server = TcpServer::bind("127.0.0.1:0").unwrap();
    let addr = server.local_addr().unwrap();
    let sim = Arc::new(Mutex::new(Sim { image, unit, writable }));
    std::thread::spawn(move || server.serve(&sim));
    addr
}
