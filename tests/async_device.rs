//! The async device: the same loop, awaited; over tokio-modbus against a real TCP server.
#![cfg(feature = "modbus-kit")]

mod sim;

#[allow(dead_code)] // its `main` runs as the example
#[path = "../examples/tokio.rs"]
mod example;

use std::time::Duration;
use sunspec_kit::{AsyncDevice, AsyncTransport, Failure, Image, Model, PowerLimit, Read, StepOutcome};

fn image() -> Image {
    let mut der = Model::blank(704, 0).unwrap();
    der.set("WMaxLimPct_SF", -1).unwrap();
    Image::sunspec(
        40_000,
        &[Model::blank(1, 0).unwrap().words(), Model::blank(213, 0).unwrap().words(), der.words()],
    )
}

/// Waits before each answer, and never answers the `silent`-th write.
struct Slow {
    image: Image,
    writes: usize,
    silent: usize,
}

impl AsyncTransport for Slow {
    type Error = &'static str;

    async fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<&'static str>> {
        tokio::task::yield_now().await;
        self.image.read(Read { address, count }).ok_or(Failure::Refused(2))
    }

    async fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<&'static str>> {
        tokio::task::yield_now().await;
        self.writes += 1;
        if self.writes == self.silent {
            return Err(Failure::Failed("timeout"));
        }
        self.image.write(address, words);
        Ok(())
    }
}

#[tokio::test]
async fn a_control_is_applied_from_a_spawned_task() {
    // `spawn` requires the futures to be `Send`.
    let task = tokio::spawn(async {
        let mut device = AsyncDevice::new(Slow { image: image(), writes: 0, silent: 0 });
        let inventory = device.discover().await.unwrap();
        device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900)).await.unwrap()
    });
    assert!(task.await.unwrap().is_verified());
}

#[tokio::test]
async fn a_timeout_is_indeterminate_and_nothing_is_retried() {
    let mut device = AsyncDevice::new(Slow { image: image(), writes: 0, silent: 2 });
    let inventory = device.discover().await.unwrap();
    let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900)).await.unwrap();
    assert_eq!(
        report.steps,
        [StepOutcome::Acknowledged, StepOutcome::Indeterminate { code: None }, StepOutcome::NotSent]
    );
    assert_eq!(device.transport().writes, 2);
}

#[tokio::test]
async fn tokio_modbus_drives_a_device_over_tcp() {
    let addr = sim::serve(image(), 1);
    let connect = tokio_modbus::client::tcp::connect_slave(addr, tokio_modbus::Slave(1));
    let context = tokio::time::timeout(Duration::from_secs(5), connect).await.unwrap().unwrap();
    let mut device = AsyncDevice::new(example::Client(context));
    let inventory = device.discover().await.unwrap();
    assert_eq!(inventory.models().iter().map(|m| m.id).collect::<Vec<_>>(), [1, 213, 704]);
    assert_eq!(device.read(inventory.find(213).unwrap()).await.unwrap().len(), 124);
    let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900)).await.unwrap();
    assert!(report.is_verified(), "{report}");
}
