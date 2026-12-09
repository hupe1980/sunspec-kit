//! Generates `src/generated.rs` from the vendored SunSpec model definitions and fails when the
//! committed file differs. `SUNSPEC_BLESS=1 cargo test --test generate` rewrites it.
//!
//! Validation follows the SunSpec Device Information Model Specification v1.2 (SunSpec
//! Alliance, 2024): §4.1 (ID and L first, model ids), §4.2 (point attributes, scale factors of
//! type `sunssf`, count points in the top-level group before the group), §5 (JSON encoding).

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

/// The pinned revision of <https://github.com/sunspec/models>.
const COMMIT: &str = "90b4a331dcca1d6eac69c1bead952fddcc5852e0";
const DATE: &str = "2026-08-20";

#[test]
fn generated_tables_match_the_pinned_definitions() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = root.join("definitions/json");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("definitions/json")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();

    let mut hash = Sha256::new();
    let mut models = BTreeMap::new();
    for path in &files {
        let bytes = std::fs::read(path).unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        hash.update(name.as_bytes());
        hash.update([0]);
        hash.update(&bytes);
        let Some(id) = name.strip_prefix("model_").and_then(|n| n.strip_suffix(".json")) else {
            continue;
        };
        let id: u16 = id.parse().unwrap_or_else(|_| panic!("{name}: file name"));
        let json: Value = serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let model = Model::parse(&json, name);
        assert_eq!(model.id, id, "{name}: id differs from the file name");
        assert!(models.insert(id, model).is_none());
    }
    let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().concat();

    let code = render(&models, &digest);
    let target = root.join("src/generated.rs");
    if std::env::var_os("SUNSPEC_BLESS").is_some() {
        std::fs::write(&target, &code).unwrap();
        return;
    }
    let current = std::fs::read_to_string(&target).unwrap_or_default();
    if current != code {
        // Name the input behind the first difference: the model whose tables it is in, or
        // the digest when an input changed without changing the tables (a description, say).
        let digest_line = |l: &str| l.starts_with("// SHA-256");
        let line = current
            .lines()
            .zip(code.lines())
            .position(|(a, b)| a != b && !(digest_line(a) && digest_line(b)))
            .or_else(|| {
                let (a, b) = (current.lines().count(), code.lines().count());
                (a != b).then_some(a.min(b))
            });
        let source = line
            .and_then(|line| code.lines().take(line + 1).filter_map(|l| l.strip_prefix("def(")).last())
            .and_then(|l| l.split(',').next())
            .map_or_else(
                || String::from("an input that changes no table (only the definitions' SHA-256 differs)"),
                |id| format!("definitions/json/model_{id}.json"),
            );
        panic!(
            "src/generated.rs differs from a fresh generation (line {}), from {source}; \
             review the change and run SUNSPEC_BLESS=1 cargo test --test generate",
            line.map_or(5, |l| l + 1)
        );
    }
}

struct Model {
    id: u16,
    label: String,
    group: Group,
}

struct Group {
    name: String,
    label: String,
    sync: bool,
    count: Count,
    points: Vec<Point>,
    groups: Vec<Group>,
}

enum Count {
    Fixed(u16),
    Fill,
    Point(String),
}

struct Point {
    name: String,
    label: String,
    ty: String,
    size: u16,
    sf: Option<Sf>,
    units: Option<String>,
    flags: Vec<&'static str>,
    symbols: Vec<(String, u32)>,
}

enum Sf {
    Point(String),
    Fixed(i8),
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

impl Model {
    fn parse(json: &Value, file: &str) -> Self {
        let id = json["id"].as_u64().unwrap_or_else(|| panic!("{file}: id"));
        assert!((1..=65_534).contains(&id), "{file}: model id {id} out of 1..=65534");
        let g = &json["group"];
        let group = Group::parse(g, file);
        assert!(group.count_is_one(), "{file}: the top-level group repeats");
        let names: Vec<_> = group.points.iter().take(2).map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["ID", "L"], "{file}: ID and L must be the first two points (DIM §4.1.1)");
        let label = text(json, "label").or_else(|| text(g, "label")).unwrap_or_default();
        let model = Self { id: u16::try_from(id).unwrap(), label, group };
        model.check(file);
        model
    }

    /// Scale-factor and count references resolve; fill groups have a fixed size.
    fn check(&self, file: &str) {
        let top = &self.group;
        for (i, g) in top.groups.iter().enumerate() {
            match &g.count {
                Count::Point(name) => {
                    let p = top.points.iter().find(|p| &p.name == name);
                    let p =
                        p.unwrap_or_else(|| panic!("{file}: count point {name} not in the top-level group"));
                    assert!(matches!(p.ty.as_str(), "count" | "uint16"), "{file}: count point {name}");
                }
                Count::Fill => {
                    assert_eq!(i + 1, top.groups.len(), "{file}: fill group {} is not last", g.name);
                }
                Count::Fixed(_) => {}
            }
            g.check_nested(file, top);
        }
        check_scales(file, &[top]);
    }
}

fn check_scales(file: &str, scope: &[&Group]) {
    let g = scope[scope.len() - 1];
    for p in &g.points {
        if let Some(Sf::Point(name)) = &p.sf {
            let found = scope.iter().rev().find_map(|s| s.points.iter().find(|q| &q.name == name));
            let found = found
                .unwrap_or_else(|| panic!("{file}: {}.{}: scale factor {name} not in scope", g.name, p.name));
            assert_eq!(
                found.ty, "sunssf",
                "{file}: {}.{}: scale factor {name} is not a sunssf",
                g.name, p.name
            );
        }
    }
    for child in &g.groups {
        let mut inner = scope.to_vec();
        inner.push(child);
        check_scales(file, &inner);
    }
}

impl Group {
    fn parse(g: &Value, file: &str) -> Self {
        let name = text(g, "name").unwrap_or_else(|| panic!("{file}: group without a name"));
        let sync = match g["type"].as_str() {
            Some("group") => false,
            Some("sync") => true,
            other => panic!("{file}: {name}: group type {other:?}"),
        };
        let count = match g.get("count") {
            None => Count::Fixed(1),
            Some(Value::Number(n)) if n.as_u64() == Some(0) => Count::Fill,
            Some(Value::Number(n)) => Count::Fixed(u16::try_from(n.as_u64().unwrap()).unwrap()),
            Some(Value::String(s)) => Count::Point(s.clone()),
            Some(other) => panic!("{file}: {name}: count {other}"),
        };
        let empty = Vec::new();
        let points: Vec<Point> = g
            .get("points")
            .and_then(Value::as_array)
            .unwrap_or(&empty)
            .iter()
            .map(|p| Point::parse(p, file, &name))
            .collect();
        let groups: Vec<Group> = g
            .get("groups")
            .and_then(Value::as_array)
            .unwrap_or(&empty)
            .iter()
            .map(|c| Group::parse(c, file))
            .collect();
        for (i, p) in points.iter().enumerate() {
            assert!(!points[..i].iter().any(|q| q.name == p.name), "{file}: {name}.{} twice", p.name);
        }
        Self { label: text(g, "label").unwrap_or_default(), name, sync, count, points, groups }
    }

    fn count_is_one(&self) -> bool {
        matches!(self.count, Count::Fixed(1))
    }

    /// A nested group's count points live in the top-level group (DIM §4.2.6); a fill group
    /// is only ever top-level and holds no variable-size group.
    fn check_nested(&self, file: &str, top: &Group) {
        for g in &self.groups {
            match &g.count {
                Count::Point(name) => assert!(
                    top.points.iter().any(|p| &p.name == name),
                    "{file}: {}: count point {name} not in the top-level group",
                    g.name
                ),
                Count::Fill => panic!("{file}: nested fill group {}", g.name),
                Count::Fixed(_) => {}
            }
            g.check_nested(file, top);
        }
        if matches!(self.count, Count::Fill) {
            assert!(
                self.groups.iter().all(|g| matches!(g.count, Count::Fixed(_))),
                "{file}: fill group {} has variable size",
                self.name
            );
        }
    }
}

impl Point {
    fn parse(p: &Value, file: &str, group: &str) -> Self {
        let name = text(p, "name").unwrap_or_else(|| panic!("{file}: {group}: point without a name"));
        let at = format!("{file}: {group}.{name}");
        let ty = text(p, "type").unwrap_or_else(|| panic!("{at}: type"));
        let size = u16::try_from(p["size"].as_u64().unwrap_or_else(|| panic!("{at}: size"))).unwrap();
        let expected = match ty.as_str() {
            "int16" | "uint16" | "count" | "acc16" | "enum16" | "bitfield16" | "pad" | "sunssf" | "raw16" => {
                Some(1)
            }
            "int32" | "uint32" | "acc32" | "enum32" | "bitfield32" | "ipaddr" | "float32" => Some(2),
            "int64" | "uint64" | "acc64" | "bitfield64" | "float64" | "eui48" => Some(4),
            "ipv6addr" => Some(8),
            "string" => None,
            other => panic!("{at}: unknown type {other}"),
        };
        if let Some(n) = expected {
            assert_eq!(size, n, "{at}: {ty} has size {size}, not {n}");
        }
        assert!(size > 0, "{at}: size 0");
        let sf = match p.get("sf") {
            None => None,
            Some(Value::String(s)) => Some(Sf::Point(s.clone())),
            Some(Value::Number(n)) => {
                let v = n.as_i64().unwrap_or_else(|| panic!("{at}: sf {n}"));
                assert!((-10..=10).contains(&v), "{at}: fixed scale {v} out of -10..=10");
                Some(Sf::Fixed(i8::try_from(v).unwrap()))
            }
            Some(other) => panic!("{at}: sf {other}"),
        };
        if sf.is_some() {
            assert!(
                matches!(
                    ty.as_str(),
                    "int16"
                        | "uint16"
                        | "count"
                        | "acc16"
                        | "int32"
                        | "uint32"
                        | "acc32"
                        | "int64"
                        | "uint64"
                        | "acc64"
                ),
                "{at}: a scale factor on {ty}"
            );
        }
        let mut flags = Vec::new();
        match p.get("access").and_then(Value::as_str).unwrap_or("R") {
            "R" => {}
            "RW" => flags.push("RW"),
            other => panic!("{at}: access {other}"),
        }
        match p.get("mandatory").and_then(Value::as_str).unwrap_or("O") {
            "O" => {}
            "M" => flags.push("M"),
            other => panic!("{at}: mandatory {other}"),
        }
        match p.get("static").and_then(Value::as_str).unwrap_or("D") {
            "D" => {}
            "S" => flags.push("S"),
            other => panic!("{at}: static {other}"),
        }
        let empty = Vec::new();
        let symbols = p
            .get("symbols")
            .and_then(Value::as_array)
            .unwrap_or(&empty)
            .iter()
            .map(|s| {
                let v = s["value"].as_u64().unwrap_or_else(|| panic!("{at}: symbol value"));
                (text(s, "name").unwrap_or_else(|| panic!("{at}: symbol name")), u32::try_from(v).unwrap())
            })
            .collect();
        Self {
            label: text(p, "label").unwrap_or_default(),
            units: text(p, "units"),
            name,
            ty,
            size,
            sf,
            flags,
            symbols,
        }
    }
}

fn variant(ty: &str) -> &'static str {
    match ty {
        "int16" => "Int16",
        "uint16" => "Uint16",
        "count" => "Count",
        "acc16" => "Acc16",
        "enum16" => "Enum16",
        "bitfield16" => "Bitfield16",
        "pad" => "Pad",
        "sunssf" => "Sunssf",
        "raw16" => "Raw16",
        "int32" => "Int32",
        "uint32" => "Uint32",
        "acc32" => "Acc32",
        "enum32" => "Enum32",
        "bitfield32" => "Bitfield32",
        "ipaddr" => "Ipaddr",
        "int64" => "Int64",
        "uint64" => "Uint64",
        "acc64" => "Acc64",
        "bitfield64" => "Bitfield64",
        "float32" => "Float32",
        "float64" => "Float64",
        "string" => "String",
        "ipv6addr" => "Ipv6addr",
        "eui48" => "Eui48",
        other => panic!("type {other}"),
    }
}

fn render(models: &BTreeMap<u16, Model>, digest: &str) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "// @generated by tests/generate.rs — do not edit.\n\
         //\n\
         // Converted from the SunSpec Alliance model definitions,\n\
         // https://github.com/sunspec/models at {COMMIT} ({DATE}).\n\
         // SHA-256 of definitions/json: {digest}\n\
         //\n\
         // Copyright SunSpec Alliance. Licensed under the Apache License, Version 2.0\n\
         // (LICENSE-APACHE). Modified: the JSON definitions are converted to Rust tables;\n\
         // descriptions are omitted.\n\
         \n\
         use crate::def::{{Count::*, M, ModelDef, PointType::*, RW, S, Scale, def, group, point, symbol}};\n\
         \n\
         pub(crate) const REVISION: &str = \"sunspec/models@{} ({DATE})\";\n\
         \n\
         #[rustfmt::skip]\n\
         pub(crate) static MODELS: [ModelDef; {}] = [\n",
        &COMMIT[..8],
        models.len()
    );
    for m in models.values() {
        let _ = writeln!(out, "def({}, {:?},", m.id, m.label);
        render_group(&mut out, &m.group, 1);
        out.push_str("),\n");
    }
    out.push_str("];\n");
    out
}

fn render_group(out: &mut String, g: &Group, depth: usize) {
    let pad = "  ".repeat(depth);
    let count = match &g.count {
        Count::Fixed(n) => format!("Fixed({n})"),
        Count::Fill => "Fill".to_owned(),
        Count::Point(p) => format!("Point({p:?})"),
    };
    let _ = writeln!(out, "{pad}group({:?}, {:?}, {}, {count}, &[", g.name, g.label, g.sync);
    for p in &g.points {
        let sf = match &p.sf {
            None => "None".to_owned(),
            Some(Sf::Point(s)) => format!("Some(Scale::Point({s:?}))"),
            Some(Sf::Fixed(v)) => format!("Some(Scale::Fixed({v}))"),
        };
        let units = p.units.as_ref().map_or("None".to_owned(), |u| format!("Some({u:?})"));
        let flags = if p.flags.is_empty() { "0".to_owned() } else { p.flags.join(" | ") };
        let symbols: Vec<String> = p.symbols.iter().map(|(n, v)| format!("symbol({n:?}, {v})")).collect();
        let _ = writeln!(
            out,
            "{pad}  point({:?}, {:?}, {}, {}, {sf}, {units}, {flags}, &[{}]),",
            p.name,
            p.label,
            variant(&p.ty),
            p.size,
            symbols.join(", ")
        );
    }
    let _ = writeln!(out, "{pad}], &[");
    for c in &g.groups {
        render_group(out, c, depth + 1);
        out.push_str(",\n");
    }
    let _ = write!(out, "{pad}])");
}
