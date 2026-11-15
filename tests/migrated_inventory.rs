use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

#[test]
fn every_migrated_declaration_retains_its_owner_and_classification() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut actual = BTreeSet::new();
    for entry in fs::read_dir(root.join("modules/bn")).expect("migrated module root") {
        let path = entry.expect("module entry").path();
        if path.extension().is_none_or(|extension| extension != "bn") {
            continue;
        }
        let module = path.file_stem().expect("module name").to_string_lossy();
        for line in fs::read_to_string(&path).expect("module source").lines() {
            let declaration = line.trim();
            if declaration.starts_with("EXPORT ") || declaration.starts_with("PUBLIC ") {
                actual.insert(format!("{module}\t{declaration}"));
            }
        }
    }
    let expected =
        fs::read_to_string(root.join("inventory/migrated-members.tsv")).expect("migrated surface");
    let mut recorded = BTreeSet::new();
    for row in expected.lines().skip(1) {
        let fields: Vec<&str> = row.split('\t').collect();
        assert_eq!(fields.len(), 5, "invalid inventory row: {row}");
        assert_eq!(fields[2], "bnstandardlibs", "missing migration owner");
        assert!(matches!(fields[3], "BN" | "native-current" | "declaration"));
        assert!(!fields[4].is_empty(), "missing implementation rationale");
        recorded.insert(format!("{}\t{}", fields[0], fields[1]));
    }
    assert_eq!(
        actual, recorded,
        "exported surface and migrated inventory differ"
    );
}
