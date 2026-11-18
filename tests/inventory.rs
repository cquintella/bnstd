use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// The inventory is a statement of the exported surface before migration.
/// A declaration added, removed or changed must receive an explicit migration
/// classification; a library cannot silently disappear from the move plan.
#[test]
fn every_public_declaration_has_a_migration_owner() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = root.parent().expect("workspace parent").join("basicnext");
    let mut actual = BTreeSet::new();
    for entry in fs::read_dir(core.join("modules/bn")).expect("module root") {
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
    let inventory =
        fs::read_to_string(root.join("inventory/members.tsv")).expect("migration member inventory");
    let mut recorded = BTreeSet::new();
    for row in inventory.lines().skip(1) {
        let fields: Vec<&str> = row.split('\t').collect();
        assert_eq!(fields.len(), 5, "invalid inventory row: {row}");
        assert_eq!(fields[2], "bnstandardlibs", "missing migration owner");
        assert!(matches!(fields[3], "BN" | "native-current" | "declaration"));
        assert!(!fields[4].is_empty(), "missing implementation rationale");
        recorded.insert(format!("{}\t{}", fields[0], fields[1]));
    }
    if actual.is_empty() {
        assert!(
            recorded.is_empty(),
            "all core modules migrated, but members.tsv still contains entries: {:?}",
            recorded
        );
        return;
    }
    assert_eq!(
        actual, recorded,
        "exported surface and migration inventory differ"
    );
}
