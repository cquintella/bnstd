//! The distribution owns the original Web catalog and embeds every message.

use std::{fs, path::Path};

#[test]
fn web_catalog_moves_without_changing_any_message() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = library.join("../basicnext");
    let original = include_str!("fixtures/web_catalog_original.txt");
    let moved = fs::read_to_string(library.join("libraries/bn_core_web/catalog/web.txt"))
        .expect("Web catalog belongs to its library");
    assert_eq!(moved, original);
    assert!(!core.join("share/bn/catalog/web.txt").exists());
    for (key, value) in bn_catalog::parse(original) {
        assert_eq!(bn_core_web::catalog::text(key), value, "{key}");
    }
}
