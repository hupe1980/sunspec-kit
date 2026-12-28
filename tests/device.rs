//! The device loop over a scripted transport: no retries, indeterminate outcomes, chunking.

use std::collections::VecDeque;
use sunspec_kit::{Control, Device, Failure, Image, Model, PowerLimit, StepOutcome, Transport, Verification};

/// An image behind a transport that fails the n-th write and records every request.
struct Scripted {
    image: Image,
    fail_write: Option<(usize, Failure<&'static str>)>,
    writes: Vec<(u16, Vec<u16>)>,
    reads: Vec<(u16, u16)>,
    read_failures: VecDeque<Failure<&'static str>>,
    refuse_at: Option<(u16, u8)>,
}

impl Scripted {
    fn new(image: Image) -> Self {
        Self {
            image,
            fail_write: None,
            writes: Vec::new(),
            reads: Vec::new(),
            read_failures: VecDeque::new(),
            refuse_at: None,
        }
    }
}

impl Transport for Scripted {
    type Error = &'static str;

    fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<&'static str>> {
        self.reads.push((address, count));
        if let Some(f) = self.read_failures.pop_front() {
            return Err(f);
        }
        if let Some((at, code)) = self.refuse_at {
            if at == address {
                return Err(Failure::Refused(code));
            }
        }
        self.image.read(sunspec_kit::Read { address, count }).ok_or(Failure::Refused(2))
    }

    fn write(&mut self, address: u16, words: &[u16]) -> Result<(), Failure<&'static str>> {
        self.writes.push((address, words.to_vec()));
        if let Some((n, f)) = &self.fail_write {
            if *n == self.writes.len() {
                return Err(f.clone());
            }
        }
        self.image.write(address, words);
        Ok(())
    }
}

fn device() -> Image {
    let mut der = Model::blank(704, 40_002).unwrap();
    der.set("WMaxLimPct_SF", -2).unwrap();
    let mut common = Model::blank(1, 0).unwrap();
    common.set("Mn", "Acme").unwrap();
    Image::sunspec(40_000, &[common.words(), der.words()])
}

#[test]
fn a_control_is_applied_in_order_and_verified() {
    let mut device = Device::new(Scripted::new(device()));
    let inventory = device.discover().unwrap();
    let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900)).unwrap();
    assert!(report.is_verified(), "{report:?}");
    assert_eq!(report.steps, [StepOutcome::Acknowledged; 3]);
    let writes = &device.transport().writes;
    assert_eq!(writes.len(), 3);
    assert_eq!(writes[0].1, [6000]);
    assert_eq!(writes[2].1, [1]);
}

#[test]
fn a_timeout_is_indeterminate_and_stops_the_plan_without_retry() {
    let mut t = Scripted::new(device());
    t.fail_write = Some((2, Failure::Failed("timeout")));
    let mut device = Device::new(t);
    let inventory = device.discover().unwrap();
    let report = device.control(&inventory, &PowerLimit::percent(60.0).revert_after(900)).unwrap();
    assert_eq!(
        report.steps,
        [StepOutcome::Acknowledged, StepOutcome::Indeterminate { code: None }, StepOutcome::NotSent]
    );
    assert!(report.is_indeterminate());
    assert!(!report.is_verified());
    assert!(report.verification.is_none());
    assert_eq!(device.transport().writes.len(), 2, "exactly two writes: no retry, nothing after");
}

#[test]
fn a_refusal_is_reported_and_stops_the_plan() {
    let mut t = Scripted::new(device());
    t.fail_write = Some((1, Failure::Refused(3)));
    let mut device = Device::new(t);
    let inventory = device.discover().unwrap();
    let report = device.control(&inventory, &PowerLimit::percent(60.0)).unwrap();
    assert_eq!(report.steps, [StepOutcome::Refused(3), StepOutcome::NotSent]);
    assert!(!report.is_indeterminate());
    assert_eq!(device.transport().writes.len(), 1);
}

#[test]
fn long_models_are_read_in_bounded_chunks() {
    let mut device = Device::new(Scripted::new(device())).with_max_read(16);
    let inventory = device.discover().unwrap();
    device.transport().reads.clear();
    let model = device.read(inventory.find(704).unwrap()).unwrap();
    assert_eq!(model.id(), 704);
    let reads = &device.transport().reads;
    assert!(reads.len() > 1);
    assert!(reads.iter().all(|(_, n)| *n <= 16));
}

#[test]
fn a_transport_failure_stops_discovery() {
    let mut t = Scripted::new(device());
    t.read_failures.push_back(Failure::Failed("down"));
    let mut device = Device::new(t);
    assert!(matches!(device.discover(), Err(sunspec_kit::DeviceError::Transport("down"))));
}

#[test]
fn a_device_without_the_control_model_is_unsupported() {
    let mut device =
        Device::new(Scripted::new(Image::sunspec(40_000, &[Model::blank(1, 0).unwrap().words()])));
    let inventory = device.discover().unwrap();
    assert!(matches!(
        device.control(&inventory, &PowerLimit::percent(1.0)),
        Err(sunspec_kit::DeviceError::Sunspec(sunspec_kit::Error::Unsupported { .. }))
    ));
    assert_eq!(device.transport().writes.len(), 0);
}

#[test]
fn a_model_replaced_after_planning_is_reported_as_the_wrong_model() {
    let mut device = Device::new(Scripted::new(device()));
    let inventory = device.discover().unwrap();
    let found = inventory.find(704).unwrap();
    let plan = PowerLimit::percent(60.0).plan(&device.read(found).unwrap()).unwrap();
    // The device reorganised its map: another model now sits where 704 was.
    device.transport().image.write(found.address, &[702, found.len]);
    let report = device.apply(&plan);
    assert_eq!(report.steps, [StepOutcome::Acknowledged; 2]);
    assert!(
        matches!(report.verification, Some(Verification::WrongModel { expected: (704, _), found: (702, _) })),
        "{report:?}"
    );
    assert!(!report.is_verified());
}

#[test]
fn a_busy_device_during_discovery_is_incomplete() {
    let mut t = Scripted::new(device());
    // The probe at 40000 answers; the header after model 1 is refused as busy.
    t.refuse_at = Some((40_070, 6));
    let mut device = Device::new(t);
    let inventory = device.discover().unwrap();
    assert_eq!(inventory.end(), sunspec_kit::End::Exception { address: 40_070, code: 6 });
    assert!(!inventory.is_complete());
}

#[test]
fn a_write_refused_with_exception_01_names_the_role_meaning() {
    let mut t = Scripted::new(device());
    t.fail_write = Some((1, Failure::Refused(1)));
    let mut device = Device::new(t);
    let inventory = device.discover().unwrap();
    let report = device.control(&inventory, &PowerLimit::percent(60.0)).unwrap();
    assert_eq!(report.steps, [StepOutcome::Refused(1), StepOutcome::NotSent]);
    assert!(!report.is_verified());
    let shown = report.to_string();
    assert!(shown.contains("step 1: refused, exception 01 (illegal function"), "{shown}");
    assert!(shown.contains("not permitted for the client's role"), "{shown}");
    assert!(shown.contains("step 2: not sent"), "{shown}");
}

#[test]
fn only_an_exception_that_rules_the_write_out_is_a_refusal() {
    for code in 0..=u8::MAX {
        let mut t = Scripted::new(device());
        t.fail_write = Some((1, Failure::Refused(code)));
        let mut device = Device::new(t);
        let inventory = device.discover().unwrap();
        let report = device.control(&inventory, &PowerLimit::percent(60.0)).unwrap();
        // 04 failed while performing it, 05 still processing it, 0B no response through a gateway.
        let refused = matches!(code, 0x01 | 0x02 | 0x03 | 0x06 | 0x0A);
        let expected = if refused {
            StepOutcome::Refused(code)
        } else {
            StepOutcome::Indeterminate { code: Some(code) }
        };
        assert_eq!(report.steps, [expected, StepOutcome::NotSent], "{code:#04x}");
        assert_eq!(report.is_indeterminate(), !refused);
        assert_eq!(device.transport().writes.len(), 1);
    }
}

#[test]
fn a_report_s_plan_settles_an_indeterminate_write() {
    let mut t = Scripted::new(device());
    t.fail_write = Some((2, Failure::Refused(0x0B)));
    let mut device = Device::new(t);
    let inventory = device.discover().unwrap();
    let report = device.control(&inventory, &PowerLimit::percent(60.0)).unwrap();
    assert!(report.is_indeterminate());
    assert!(!device.verify(&report.plan).unwrap().is_verified(), "the enable did not arrive");
    // It arrived late.
    let enable = &report.plan.steps()[1];
    device.transport().image.write(enable.address(), enable.words());
    assert!(device.verify(&report.plan).unwrap().is_verified());
}

/// Answers every read with `extra` registers more (or fewer) than asked.
struct Miscounting(Image, i32);

impl Transport for Miscounting {
    type Error = &'static str;

    fn read(&mut self, address: u16, count: u16) -> Result<Vec<u16>, Failure<&'static str>> {
        let mut words = self.0.read(sunspec_kit::Read { address, count }).ok_or(Failure::Refused(2))?;
        if count > 4 {
            words.resize(usize::try_from(i32::from(count) + self.1).unwrap(), 0);
        }
        Ok(words)
    }

    fn write(&mut self, _: u16, _: &[u16]) -> Result<(), Failure<&'static str>> {
        unreachable!()
    }
}

#[test]
fn an_answer_of_another_length_is_an_error_not_shifted_values() {
    for extra in [-1, 1] {
        let mut device = Device::new(Miscounting(device(), extra)).with_max_read(16);
        let inventory = device.discover().unwrap();
        assert!(matches!(
            device.read(inventory.find(1).unwrap()),
            Err(sunspec_kit::DeviceError::Sunspec(sunspec_kit::Error::Length { model: 1, .. }))
        ));
    }
}
