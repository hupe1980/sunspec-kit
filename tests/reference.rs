//! Every point of every model agrees with pysunspec2's results on the same register images.
//!
//! The images and pysunspec2's results come from scripts/reference.py (pysunspec2 1.3.7, run
//! with this crate's pinned definitions). Agreement of two decoders is evidence, not proof:
//! tests/decoding.rs holds the boundary cases derived from the specification.
#![allow(clippy::cast_possible_truncation)] // fixture registers are 16-bit by construction

use serde_json::Value as Json;
use std::path::Path;
use sunspec_kit::{Error, Model, PointType, Value};

#[test]
fn every_point_of_every_model_agrees_with_pysunspec2() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reference");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    assert_eq!(files.len(), sunspec_kit::models().len(), "one fixture per model");

    let (mut points, mut divergences) = (0, Vec::new());
    for path in files {
        let fixture: Json = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(fixture["error"], "", "{}: pysunspec2 reported an error", path.display());
        let words: Vec<u16> =
            fixture["words"].as_array().unwrap().iter().map(|w| w.as_u64().unwrap() as u16).collect();
        let address = fixture["address"].as_u64().unwrap() as u16;
        let model = Model::new(address, words).unwrap();
        assert!(model.warnings().is_empty(), "model {}: {:?}", model.id(), model.warnings());
        compare(&model, "", &fixture["values"], &mut points, &mut divergences);
    }
    assert!(
        divergences.is_empty(),
        "{} of {points} points diverge:\n{}",
        divergences.len(),
        divergences.join("\n")
    );
    assert!(points > 3_000, "only {points} points compared");
}

fn compare(model: &Model, prefix: &str, values: &Json, points: &mut usize, out: &mut Vec<String>) {
    for (key, expected) in values.as_object().unwrap() {
        let path = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
        match expected {
            Json::Array(instances) => {
                for (i, inst) in instances.iter().enumerate() {
                    compare(model, &format!("{path}[{i}]"), inst, points, out);
                }
            }
            Json::Object(_) => compare(model, &path, expected, points, out),
            _ => {
                *points += 1;
                if let Some(why) = check(model, &path, expected) {
                    out.push(format!("model {} {path}: {why}", model.id()));
                }
            }
        }
    }
}

fn check(model: &Model, path: &str, expected: &Json) -> Option<String> {
    let point = model.point(path).map_err(|e| e.to_string()).ok()?;
    let ty = point.def().ty;
    let actual = point.value();
    // The first of two reviewed differences: pysunspec2 returns a pad register's 0x8000 as a value;
    // DIM v1.2 §6.4.1 says a pad "always returns 0x8000" and has no meaning, so it is none.
    if ty == PointType::Pad {
        return match (expected.as_u64(), actual) {
            (Some(0x8000), Err(Error::NotImplemented { .. })) => None,
            (e, a) => Some(format!("pad: pysunspec2 {e:?}, we {a:?}")),
        };
    }
    if expected.is_null() {
        return match actual {
            Err(Error::NotImplemented { .. } | Error::NotAccumulated { .. }) => None,
            // The second: pysunspec2 has no value for any accumulator at zero. A mandatory point
            // always has a valid value (DIM v1.2 §4.2.11), so a mandatory total at zero is zero.
            Ok(v)
                if matches!(ty, PointType::Acc16 | PointType::Acc32 | PointType::Acc64)
                    && point.def().mandatory
                    && v.as_f64() == Some(0.0) =>
            {
                None
            }
            other => Some(format!("pysunspec2 has no value, we have {other:?}")),
        };
    }
    let actual = match actual {
        Ok(v) => v,
        Err(e) => return Some(format!("pysunspec2 has {expected}, we refuse: {e}")),
    };
    let ok = match (ty, &actual) {
        (PointType::String, Value::Text(t)) => expected.as_str() == Some(t.to_string_lossy().as_str()),
        (PointType::Float32 | PointType::Float64, Value::Float(f)) => {
            expected.as_str().and_then(|s| s.parse::<f64>().ok()) == Some(*f)
        }
        (_, Value::Number(d)) => match expected {
            Json::String(s) => {
                let e: f64 = s.parse().unwrap();
                let a = d.to_f64();
                (a - e).abs() <= 1e-9 * e.abs().max(1.0)
            }
            Json::Number(n) => d.exponent() == 0 && n.as_i128() == Some(d.mantissa()),
            _ => false,
        },
        (_, Value::Enum(e)) => expected.as_u64() == Some(u64::from(e.value())),
        (_, Value::Bits(b)) => expected.as_u64() == Some(b.value()),
        (_, Value::Raw(r)) => expected.as_u64() == Some(u64::from(*r)),
        (_, Value::Ipv4(a)) => expected.as_u64() == Some(u64::from(u32::from(*a))),
        (_, Value::Eui48(_)) => expected.as_str() == Some(actual.to_string().as_str()),
        (_, Value::Ipv6(a)) => {
            let o = a.octets();
            let s = (0..4)
                .map(|i| o[i * 4..i * 4 + 4].iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().concat())
                .collect::<Vec<_>>()
                .join(":");
            expected.as_str() == Some(s.as_str())
        }
        _ => false,
    };
    (!ok).then(|| format!("pysunspec2 {expected}, we {actual:?}"))
}
