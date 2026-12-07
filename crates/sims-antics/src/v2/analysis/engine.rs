//! The values and names the built-in `std::flags` and `std::engine` types declare.

use crate::v2::ast::V2Item;
use std::collections::BTreeMap;

/// The types `std::flags` and `std::engine` declare: (module, type) -> each value or bit
/// and its name.
pub type StdEngineTypes = BTreeMap<(&'static str, String), Vec<(i64, String)>>;

/// [`StdEngineTypes`], read from the `std` sources.
pub fn std_engine_types() -> &'static StdEngineTypes {
    static TYPES: std::sync::OnceLock<StdEngineTypes> = std::sync::OnceLock::new();
    TYPES.get_or_init(|| {
        let mut out = BTreeMap::new();
        for (module, src) in [
            ("flags", include_str!("../std/flags.antics")),
            ("engine", include_str!("../std/engine.antics")),
        ] {
            let Ok(file) = crate::v2::parser::parse_v2_std_file(src) else {
                continue;
            };
            for item in file.items {
                let (name, values) = match item {
                    V2Item::Bitflags(b) => (
                        b.name,
                        b.flags
                            .into_iter()
                            .map(|f| (i64::from(f.bit), f.name))
                            .collect(),
                    ),
                    V2Item::Enum(e) => (
                        e.name,
                        e.variants
                            .into_iter()
                            .map(|v| (i64::from(v.value), v.name))
                            .collect(),
                    ),
                    _ => continue,
                };
                out.insert((module, name), values);
            }
        }
        out
    })
}

/// The name `std::<module>::<ty>` gives `value` (a bit number for a bitflags type).
pub fn std_engine_name(module: &'static str, ty: &str, value: i64) -> Option<&'static str> {
    std_engine_types()
        .get(&(module, ty.to_owned()))?
        .iter()
        .find(|(v, _)| *v == value)
        .map(|(_, n)| n.as_str())
}

/// The value `std::<module>::<ty>::<name>` stands for (a bit number for a bitflags type).
pub fn std_engine_value(module: &'static str, ty: &str, name: &str) -> Option<i64> {
    std_engine_types()
        .get(&(module, ty.to_owned()))?
        .iter()
        .find(|(_, n)| n == name)
        .map(|(v, _)| *v)
}
