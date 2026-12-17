// Read the JSON literal in terms.js once. Only the mode varies between requests.
use std::{collections::BTreeMap, sync::OnceLock};

pub fn term(mode: &str, key: &str) -> &'static str {
    type Names = BTreeMap<String, BTreeMap<String, String>>;
    static TABLE: OnceLock<Names> = OnceLock::new();
    let names = TABLE.get_or_init(|| {
        let source = include_str!("../../../web/terms.js");
        let (_, table) = source.split_once("const names = ").unwrap();
        // Read one JSON value, leaving the rest of the module alone.
        serde_json::Deserializer::from_str(table).into_iter::<Names>().next().unwrap().expect("JSON table in terms.js")
    });
    &names[key][if mode == "industry" { "industry" } else { "papillon" }]
}

#[test]
fn both_vocabularies() {
    for key in ["designer", "processhq", "artificer", "familiar", "casesetup", "aiSkill"] {
        assert_ne!(term("papillon", key), term("industry", key));
    }
}
