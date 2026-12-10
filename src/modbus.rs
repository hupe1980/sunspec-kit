//! [`Transport`] for modbus-kit's blocking clients: every `TcpClient`, plain or over TLS, and
//! every unit of any client (a TCP gateway's units, an RTU bus's devices).

use crate::transport::{Failure, Transport};
use alloc::vec::Vec;
use core::any::Any;
use modbus_kit::blocking::{Link, UnitScope};
use modbus_kit::{Error, TcpClient};
use std::io::{Read, Write};

/// A Modbus exception is the device's answer: a refusal. Anything else (a timeout, a lost
/// connection, a garbled frame) leaves the outcome unknown.
fn failure(e: Error) -> Failure<Error> {
    match e.exception() {
        Some(x) => Failure::Refused(x.code()),
        None => Failure::Failed(e),
    }
}

/// The client's default unit, over a plain or a TLS stream.
impl<S: Read + Write + Any> Transport for TcpClient<S> {
    type Error = Error;

    fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<Error>> {
        self.read_holding_registers(address, count).map(|r| r.to_vec()).map_err(failure)
    }

    fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<Error>> {
        self.write_multiple_registers(address, words).map_err(failure)
    }
}

/// One unit of any client: a gateway's unit over TCP or TLS, a device on an RTU bus.
impl<L: Link> Transport for UnitScope<'_, L> {
    type Error = Error;

    fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<Error>> {
        self.read_holding_registers(address, count).map(|r| r.to_vec()).map_err(failure)
    }

    fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<Error>> {
        self.write_multiple_registers(address, words).map_err(failure)
    }
}
