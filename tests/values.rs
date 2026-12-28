//! Exact decimals: equality, order, hash and conversion.

use proptest::prelude::*;
use std::cmp::Ordering;
use std::hash::{BuildHasher, RandomState};
use sunspec_kit::{Decimal, Error, Model, Quantity};

#[test]
fn equal_numbers_are_equal_whatever_the_scale_factor() {
    let state = RandomState::new();
    for (a, b) in [((2310, -1), (231, 0)), ((0, 5), (0, -3)), ((-100, 0), (-1, 2))] {
        let (a, b) = (Decimal::new(a.0, a.1), Decimal::new(b.0, b.1));
        assert_eq!(a, b);
        assert_eq!(state.hash_one(a), state.hash_one(b));
        assert_eq!(a.cmp(&b), Ordering::Equal);
    }
}

#[test]
fn order_holds_beyond_the_range_of_an_i128() {
    let sorted = [
        Decimal::new(i128::MIN, 127),
        Decimal::new(-1, 127),
        Decimal::new(i128::MIN, 0),
        Decimal::new(-1, -128),
        Decimal::new(0, 127),
        Decimal::new(1, -128),
        Decimal::new(1, 0),
        Decimal::new(i128::MAX, 0),
        Decimal::new(1, 127),
        Decimal::new(i128::MAX, 127),
    ];
    for (i, a) in sorted.iter().enumerate() {
        for (j, b) in sorted.iter().enumerate() {
            assert_eq!(a.cmp(b), i.cmp(&j), "{i} {j}");
        }
    }
}

#[test]
fn a_battery_s_dc_side_is_not_an_ac_quantity() {
    let mut battery = Model::blank(802, 0).unwrap();
    battery.set("W_SF", 0).unwrap();
    battery.set("W", 1000).unwrap();
    assert!(matches!(battery.quantity(Quantity::AcPower), Err(Error::Path { .. })));
    assert!(matches!(battery.quantity(Quantity::AcCurrent), Err(Error::Path { .. })));
}

#[test]
fn a_group_s_registers_exclude_its_nested_groups() {
    let m = Model::blank(704, 0).unwrap();
    let own: usize = m.root().unwrap().points().map(|p| usize::from(p.def().size)).sum();
    assert_eq!(m.root().unwrap().raw().unwrap().len(), own);
    assert!(own < m.words().len());
}

proptest! {
    #[test]
    fn a_float_survives_the_trip_through_a_decimal(v in -1e30f64..1e30) {
        if let Some(d) = Decimal::from_f64(v) {
            prop_assert_eq!(d.to_string().parse::<f64>().unwrap().to_bits(), v.to_bits());
        }
    }

    #[test]
    fn order_agrees_with_integers(a in -1_000_000i64..1_000_000, b in -1_000_000i64..1_000_000, ea in 0i8..6, eb in 0i8..6) {
        let exact = |m: i64, e: i8| i128::from(m) * 10i128.pow(u32::from(e.unsigned_abs()));
        prop_assert_eq!(
            Decimal::new(a.into(), ea).cmp(&Decimal::new(b.into(), eb)),
            exact(a, ea).cmp(&exact(b, eb))
        );
    }
}
