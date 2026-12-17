// Read the JSON literal in terms.js once. Only the mode varies between requests.
use std::{collections::BTreeMap, sync::OnceLock};

type Names = BTreeMap<String, BTreeMap<String, String>>;

fn names() -> &'static Names {
    static TABLE: OnceLock<Names> = OnceLock::new();
    TABLE.get_or_init(|| {
        let source = include_str!("../../../web/terms.js");
        let (_, table) = source.split_once("const names = ").unwrap();
        // Read one JSON value, leaving the rest of the module alone.
        serde_json::Deserializer::from_str(table).into_iter::<Names>().next().unwrap().expect("JSON table in terms.js")
    })
}

pub fn term(mode: &str, key: &str) -> &'static str {
    &names()[key][if mode == "industry" { "industry" } else { "papillon" }]
}

#[test]
fn both_vocabularies() {
    assert!(names().contains_key("appPlanner") && names().contains_key("assistant"));
    for key in names().keys() {
        assert_ne!(term("papillon", key), term("industry", key));
    }
}
