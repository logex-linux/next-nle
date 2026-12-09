use nle_core::schema::{contract, Contract};
use serde_json::Value;
#[test]
fn every_approved_schema_fixture_is_checked() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/contracts/fixtures");
    let mut counts = (0, 0, 0);
    for item in std::fs::read_dir(root).unwrap() {
        let path = item.unwrap().path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap();
        let kind = if name.starts_with("project") {
            Contract::Project
        } else if name.starts_with("command") {
            Contract::Command
        } else if name.starts_with("rpc") {
            Contract::Rpc
        } else if name.starts_with("shot") {
            Contract::Shot
        } else {
            Contract::Audit
        };
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let valid = name.contains(".valid.");
        assert_eq!(contract(kind).validate(&value).is_ok(), valid, "{name}");
        if !valid {
            counts.2 += 1;
        } else if name.contains("-v11.") {
            counts.1 += 1;
        } else {
            counts.0 += 1;
        }
    }
    assert_eq!(
        counts,
        (9, 3, 3),
        "nine v1 positives, three C-approved v1.1 positives, three rejection fixtures"
    );
}
