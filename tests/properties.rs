//! Hostile input: arbitrary register images never panic, and discovery stays in its budget.
#![allow(clippy::cast_possible_truncation)] // fixture registers are 16-bit by construction

use proptest::prelude::*;
use sunspec_kit::{Count, Discovery, GroupDef, Model, models};

/// Points of the definition when every repeating group is empty.
fn fixed_points(g: &GroupDef) -> usize {
    g.points.len()
        + g.groups
            .iter()
            .map(|c| match c.count {
                Count::Fixed(n) => usize::from(n) * fixed_points(c),
                _ => 0,
            })
            .sum::<usize>()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    /// Any registers under any model id: decoding and reading every point is total.
    #[test]
    fn decoding_never_panics(index in 0..models().len(), len in 0u16..400, body in prop::collection::vec(any::<u16>(), 0..400)) {
        let id = models()[index].id;
        let mut words = vec![id, len];
        words.extend(body);
        if let Ok(model) = Model::new(40_002, words) {
            for p in model.points() {
                let _ = p.value().map(|v| v.to_string());
            }
            let _ = model.to_string();
            let bound = fixed_points(&models()[index].group) + usize::from(model.len());
            prop_assert!(model.points().count() <= bound);
        }
    }

    /// Count points of nested curves set to anything: still bounded by the length.
    #[test]
    fn counts_never_exceed_the_length(ncrv in any::<u16>(), npt in any::<u16>(), extra in 0usize..200) {
        let mut m = Model::blank_with(705, 0, 2).unwrap().words().to_vec();
        m.extend(std::iter::repeat_n(0, extra));
        m[1] = (m.len() - 2) as u16;
        let def = sunspec_kit::model(705).unwrap();
        let offset = |name| def.group.points.iter().take_while(|p| p.name != name).map(|p| usize::from(p.size)).sum::<usize>();
        m[offset("NCrv")] = ncrv;
        m[offset("NPt")] = npt;
        let model = Model::new(0, m).unwrap();
        prop_assert!(model.points().count() <= usize::from(model.len()) + 2);
        for p in model.points() {
            let _ = p.value();
        }
    }

    /// Discovery fed arbitrary answers and refusals ends within its budget.
    #[test]
    fn discovery_is_bounded(answers in prop::collection::vec(prop::option::of(prop::collection::vec(any::<u16>(), 0..6)), 0..200), budget in 0u16..20) {
        let mut d = Discovery::new().with_budget(budget);
        let mut reads = 0usize;
        let mut answers = answers.into_iter();
        while let Some(read) = d.next_read() {
            reads += 1;
            prop_assert!(read.count <= 125);
            match answers.next() {
                Some(Some(mut words)) => {
                    if reads == 1 && words.len() >= 2 {
                        words[0] = 0x5375;
                        words[1] = 0x6E53;
                    }
                    d.feed(&words);
                }
                Some(None) => d.refused(u8::try_from(reads % 12).unwrap()), // codes 0..=11
                None => break,
            }
        }
        prop_assert!(reads <= 3 + usize::from(budget) + 1);
        let _ = d.finish().to_string();
    }
}
