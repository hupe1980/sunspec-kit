//! Discovery against simulated register maps: the well-formed chain and every way a device
//! can end it, badly or not.

use sunspec_kit::{Discovery, End, Image, Model, Read};

fn model(id: u16) -> Vec<u16> {
    Model::blank(id, 0).unwrap().words().to_vec()
}

/// Drive discovery against an image; returns the inventory and how many reads it took.
fn run(image: &Image, discovery: Discovery) -> (sunspec_kit::Inventory, usize) {
    let mut d = discovery;
    let mut reads = 0;
    while let Some(read) = d.next_read() {
        reads += 1;
        assert!(read.count <= 125);
        match image.read(read) {
            Some(w) => d.feed(&w),
            None => d.refused(2),
        }
    }
    (d.finish(), reads)
}

#[test]
fn a_well_formed_chain_is_walked_to_its_end_model() {
    let image = Image::sunspec(40_000, &[&model(1), &model(103), &model(160), &model(701)]);
    let (inv, _) = run(&image, Discovery::new());
    assert_eq!(inv.end(), End::Marker);
    assert!(inv.is_complete());
    assert_eq!(inv.base(), Some(40_000));
    let ids: Vec<_> = inv.models().iter().map(|m| (m.id, m.address, m.len)).collect();
    assert_eq!(ids[0], (1, 40_002, 66));
    assert_eq!(ids[1].0, 103);
    assert_eq!(ids[1].1, 40_002 + 68);
    assert_eq!(ids.iter().map(|m| m.0).collect::<Vec<_>>(), [1, 103, 160, 701]);
    assert!(inv.models().iter().all(|m| m.def.is_some()));
}

#[test]
fn every_base_address_is_probed() {
    for base in [40_000, 50_000, 0] {
        let (inv, _) = run(&Image::sunspec(base, &[&model(1)]), Discovery::new());
        assert_eq!(inv.base(), Some(base));
        assert_eq!(inv.end(), End::Marker);
    }
}

#[test]
fn noise_at_the_first_base_is_not_a_marker() {
    let image = Image::sunspec(0, &[&model(1)]).with(40_000, &[0x1234, 0x5678, 1, 66]);
    let (inv, _) = run(&image, Discovery::new());
    assert_eq!(inv.base(), Some(0));
}

#[test]
fn a_device_without_the_marker_is_not_sunspec() {
    let (inv, reads) = run(&Image::new().with(40_000, &[1, 2, 3, 4]), Discovery::new());
    assert_eq!(inv.end(), End::NotSunSpec);
    assert_eq!(inv.models().len(), 0);
    assert_eq!(reads, 3);
}

#[test]
fn a_refusal_after_the_last_model_completes_the_chain() {
    // The marker and model 1, no end model: the next read is refused.
    let image = Image::new().with(40_000, &[0x5375, 0x6E53]).with(40_002, &model(1));
    let (inv, _) = run(&image, Discovery::new());
    assert_eq!(inv.end(), End::Refused { address: 40_070 });
    assert!(inv.is_complete());
    assert_eq!(inv.models().len(), 1);
}

#[test]
fn unknown_models_are_kept_and_skipped() {
    let unknown = [64_999u16, 3, 1, 2, 3];
    let image = Image::sunspec(40_000, &[&model(1), &unknown, &model(103)]);
    let (inv, _) = run(&image, Discovery::new());
    assert!(inv.is_complete());
    let m = &inv.models()[1];
    assert_eq!((m.id, m.len, m.def), (64_999, 3, None));
    assert_eq!(inv.models()[2].id, 103);
}

#[test]
fn duplicate_models_are_kept_in_order() {
    let image = Image::sunspec(40_000, &[&model(1), &model(203), &model(203)]);
    let (inv, _) = run(&image, Discovery::new());
    let meters: Vec<_> = inv.find_all(203).map(|m| m.address).collect();
    assert_eq!(meters.len(), 2);
    assert!(meters[0] < meters[1]);
    assert_eq!(inv.first_of(&[213, 203]).unwrap().address, meters[0]);
}

#[test]
fn a_zero_length_header_ends_discovery_incomplete() {
    let image = Image::new().with(40_000, &[0x5375, 0x6E53]).with(40_002, &model(1)).with(40_070, &[103, 0]);
    let (inv, _) = run(&image, Discovery::new());
    assert_eq!(inv.end(), End::ZeroLength { address: 40_070, id: 103 });
    assert!(!inv.is_complete());
    assert_eq!(inv.models().len(), 1);
}

#[test]
fn an_id_zero_header_is_unterminated() {
    let image = Image::new().with(40_000, &[0x5375, 0x6E53]).with(40_002, &model(1)).with(40_070, &[0, 0]);
    let (inv, _) = run(&image, Discovery::new());
    assert_eq!(inv.end(), End::Unterminated { address: 40_070 });
    assert!(!inv.is_complete());
}

#[test]
fn a_length_past_the_address_space_overflows() {
    let image = Image::new().with(40_000, &[0x5375, 0x6E53]).with(40_002, &[1, 65_000]);
    let (inv, reads) = run(&image, Discovery::new());
    assert_eq!(inv.end(), End::Overflow { address: 40_002 });
    assert_eq!(inv.models().len(), 0);
    assert_eq!(reads, 1);
}

#[test]
fn an_endless_chain_stops_at_the_budget() {
    // Every header answers model 1 with length 1, for ever.
    let mut d = Discovery::new().with_budget(8);
    let mut reads = 0;
    while let Some(read) = d.next_read() {
        reads += 1;
        assert!(reads < 100, "discovery does not stop");
        match read {
            Read { address: 40_000, .. } => d.feed(&[0x5375, 0x6E53, 1, 1]),
            _ => d.feed(&[1, 1]),
        }
    }
    let inv = d.finish();
    assert_eq!(inv.end(), End::Budget);
    assert_eq!(inv.models().len(), 8);
    assert!(reads <= 3 + 8 + 1);
}

#[test]
fn zero_length_answers_for_ever_stay_within_the_budget() {
    let mut d = Discovery::new();
    let mut reads = 0;
    while let Some(_read) = d.next_read() {
        reads += 1;
        if reads == 1 {
            d.feed(&[0x5375, 0x6E53, 1, 0]);
        } else {
            d.feed(&[1, 0]);
        }
    }
    assert_eq!(d.finish().end(), End::ZeroLength { address: 40_002, id: 1 });
    assert_eq!(reads, 1);
}

#[test]
fn a_short_answer_is_incomplete() {
    let mut d = Discovery::new();
    d.feed(&[0x5375, 0x6E53]);
    assert_eq!(d.next_read(), Some(Read { address: 40_002, count: 2 }));
    d.feed(&[1]);
    assert_eq!(d.finish().end(), End::ShortAnswer { address: 40_002 });
}

#[test]
fn stopping_early_is_incomplete() {
    assert_eq!(Discovery::new().finish().end(), End::Stopped);
}

#[test]
fn found_models_are_read_in_chunks_and_decoded() {
    let image = Image::sunspec(40_000, &[&model(1), &model(160)]);
    let (inv, _) = run(&image, Discovery::new());
    let found = inv.find(1).unwrap();
    let mut words = Vec::new();
    while let Some(read) = found.next_read(&words, 30) {
        assert!((1..=30).contains(&read.count));
        words.extend(image.read(read).unwrap());
    }
    assert_eq!(words.len(), 68);
    assert_eq!(found.decode(words).unwrap().id(), 1);
}

#[test]
fn a_changed_map_is_detected_on_decode() {
    let image = Image::sunspec(40_000, &[&model(1)]);
    let (inv, _) = run(&image, Discovery::new());
    let mut words = model(1);
    words[1] = 65;
    assert!(inv.find(1).unwrap().decode(words).is_err());
}

#[test]
fn the_inventory_displays() {
    let (inv, _) = run(&Image::sunspec(40_000, &[&model(1), &model(103)]), Discovery::new());
    let text = inv.to_string();
    assert!(text.contains("SunSpec at 40000"));
    assert!(text.contains("inverter_three_phase"));
}

#[test]
fn only_illegal_data_address_ends_the_chain() {
    let mut d = Discovery::new();
    d.feed(&[0x5375, 0x6E53, 1, 66]);
    assert_eq!(d.next_read(), Some(Read { address: 40_070, count: 2 }));
    d.refused(6); // busy: the chain may go on
    let inv = d.finish();
    assert_eq!(inv.end(), End::Exception { address: 40_070, code: 6 });
    assert!(!inv.is_complete());
    assert_eq!(inv.models().len(), 1);
    assert!(inv.to_string().contains("exception 06"), "{inv}");
}

#[test]
fn a_probe_refused_with_any_code_moves_to_the_next_base() {
    let mut d = Discovery::new();
    d.refused(4);
    assert_eq!(d.next_read(), Some(Read { address: 50_000, count: 4 }));
}

#[test]
fn probes_refused_with_another_code_report_it_instead_of_not_sunspec() {
    let mut d = Discovery::new();
    d.refused(1); // 40000: a Secure SunSpec role may not read here
    d.refused(2); // 50000: not mapped
    d.feed(&[0, 0, 0, 0]); // 0: no marker
    let inv = d.finish();
    assert_eq!(inv.end(), End::Exception { address: 40_000, code: 1 });
    assert!(!inv.is_complete());
    let shown = inv.to_string();
    assert!(shown.contains("exception 01 (illegal function") && shown.contains("role"), "{shown}");
}

#[test]
fn probes_refused_with_illegal_data_address_are_not_sunspec() {
    let mut d = Discovery::new();
    for _ in 0..3 {
        d.refused(2);
    }
    assert_eq!(d.finish().end(), End::NotSunSpec);
}

#[test]
fn a_header_refused_with_exception_01_is_incomplete() {
    let mut d = Discovery::new();
    d.feed(&[0x5375, 0x6E53, 1, 66]);
    d.refused(1);
    let inv = d.finish();
    assert_eq!(inv.end(), End::Exception { address: 40_070, code: 1 });
    assert!(!inv.is_complete());
}

/// Every model with 1, 4 and 9 instances of its groups, read in requests of several sizes: no
/// request boundary lies inside a number, an address or a `sync` group.
#[test]
fn no_read_cuts_a_value_in_two() {
    use sunspec_kit::PointType;
    let mut chunked = 0;
    for def in sunspec_kit::models() {
        for repeats in [1, 4, 9] {
            let model = Model::blank_with(def.id, 40_002, repeats).unwrap();
            let image = Image::sunspec(40_000, &[model.words()]);
            let inventory = image.discover();
            let found = inventory.models()[0];
            for max in [8, 50, 125] {
                let (mut words, mut ends) = (Vec::new(), Vec::new());
                while let Some(read) = found.next_read(&words, max) {
                    assert!((1..=max).contains(&read.count), "model {}", def.id);
                    words.extend(image.read(read).unwrap());
                    ends.push(read.address + read.count);
                }
                assert_eq!(words, model.words(), "model {}", def.id);
                chunked += usize::from(ends.len() > 1);
                for p in model.points().filter(|p| p.def().ty != PointType::String) {
                    let inside = p.address() + 1..p.address() + p.def().size;
                    assert!(!ends.iter().any(|e| inside.contains(e)), "model {} {}", def.id, p.path());
                    let group = p.group().unwrap();
                    if group.def().sync {
                        let inside = group.address() + 1..group.address() + 2;
                        assert!(!ends.iter().any(|e| inside.contains(e)), "model {} {}", def.id, p.path());
                    }
                }
            }
        }
    }
    assert!(chunked > 200, "{chunked}");
}

#[test]
fn a_map_at_another_base_is_found_when_named() {
    let mut device = sunspec_kit::Device::new(Image::sunspec(40_001, &[&model(1)]));
    assert_eq!(device.discover().unwrap().end(), End::NotSunSpec);
    let inventory = device.discover_at(40_001).unwrap();
    assert_eq!((inventory.base(), inventory.end()), (Some(40_001), End::Marker));
    assert_eq!(device.discover_at(30_000).unwrap().end(), End::NotSunSpec);

    let mut edge = Discovery::at(u16::MAX);
    edge.feed(&[0x5375, 0x6e53]);
    assert_eq!(edge.finish().end(), End::Overflow { address: u16::MAX });
}
