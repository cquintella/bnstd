// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Regression tests for `ABI-ARC-1` (`B376`): `BNCrypto`, `BNSqlite`, and
//! `BNData` share `bn_provider_abi::arc` lifecycle mechanics while preserving
//! local class identities, error catalogs, and ARC handle cleanup in all three
//! execution modes (`bni`, static `bnc`, and `bnc --dynamic-libraries`).

use std::ffi::c_void;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bn_provider_abi::{define_arc_class, define_immutable_arc_class};
use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const COMBINED: Provider = Provider::new("bn_sqlite").with_companions(&["bn_data", "bn_crypto"]);

struct TrackedDrop(Arc<AtomicUsize>);

impl Drop for TrackedDrop {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

define_arc_class!(
    MutableTracked(TrackedDrop),
    c"BNProviderTest.MutableTracked",
    bn_provider_test_mutable_tracked_destroy
);

define_immutable_arc_class!(
    ImmutableTracked(TrackedDrop),
    c"BNProviderTest.ImmutableTracked",
    bn_provider_test_immutable_tracked_destroy
);

#[test]
fn shared_arc_destructors_destroy_exactly_once_per_final_release() {
    let mutable_drops = Arc::new(AtomicUsize::new(0));
    bn_provider_test_mutable_tracked_destroy(std::ptr::null_mut());
    assert_eq!(mutable_drops.load(Ordering::SeqCst), 0);

    let tracked_mut = MutableTracked(TrackedDrop(Arc::clone(&mutable_drops)));
    let _ = &tracked_mut.0;
    let raw = Box::into_raw(Box::new(Mutex::new(tracked_mut))).cast::<c_void>();
    bn_provider_test_mutable_tracked_destroy(raw);
    assert_eq!(mutable_drops.load(Ordering::SeqCst), 1);

    let immutable_drops = Arc::new(AtomicUsize::new(0));
    bn_provider_test_immutable_tracked_destroy(std::ptr::null_mut());
    assert_eq!(immutable_drops.load(Ordering::SeqCst), 0);

    let tracked_imm = ImmutableTracked(TrackedDrop(Arc::clone(&immutable_drops)));
    let _ = &tracked_imm.0;
    let raw_imm = Box::into_raw(Box::new(tracked_imm)).cast::<c_void>();
    bn_provider_test_immutable_tracked_destroy(raw_imm);
    assert_eq!(immutable_drops.load(Ordering::SeqCst), 1);
}

const PROGRAM: &str = r#"IMPORT BNCrypto AS Crypto
IMPORT BNSqlite AS Sqlite
IMPORT BNData AS Data

FUNCTION ExerciseCycle(i AS INTEGER) AS STRING
    LET bytes AS Crypto.Bytes = Crypto.FromText("item-" + STR(i))
    LET aliasBytes AS Crypto.Bytes = bytes
    LET digest AS Crypto.Bytes = Crypto.Hash(aliasBytes)
    LET b64 AS STRING = Crypto.ToBase64(digest)

    LET db AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF db IS Error THEN
        RETURN "db-err"
    END IF
    LET aliasDb AS Sqlite.Connection = db
    LET c1 AS VOID OR Error = aliasDb.Exec("CREATE TABLE t(k INTEGER, h TEXT)")
    IF c1 IS Error THEN
        RETURN "ddl-err"
    END IF
    LET stmt AS Sqlite.Statement OR Error = aliasDb.Prepare("INSERT INTO t VALUES (?1, ?2)")
    IF stmt IS Error THEN
        RETURN "prep-err"
    END IF
    LET b1 AS VOID OR Error = stmt.BindInteger(1, i)
    LET b2 AS VOID OR Error = stmt.BindString(2, b64)
    LET ex AS VOID OR Error = stmt.Exec()
    IF b1 IS Error OR b2 IS Error OR ex IS Error THEN
        RETURN "exec-err"
    END IF
    LET df AS Data.DataFrame OR Error = aliasDb.Query("SELECT k FROM t")
    IF df IS Error THEN
        RETURN "query-err"
    END IF
    LET aliasDf AS Data.DataFrame = df
    LET selfJoin AS Data.DataFrame OR Error = aliasDf.Join(aliasDf, "k", "k")
    IF selfJoin IS Error THEN
        RETURN "join-err"
    END IF
    LET closed AS VOID OR Error = aliasDb.Close()
    IF closed IS Error THEN
        RETURN "close-err"
    END IF
    RETURN STR(selfJoin.RowCount()) + ":" + STR(LEN(b64))
END FUNCTION

FUNCTION Start() AS VOID
    LET last AS STRING = ""
    FOR i AS INTEGER = 0 TO 25
        last = ExerciseCycle(i)
    END FOR
    PRINT "cycle", last

    // Verify each provider still emits its own local error catalog codes.
    LET badHex AS Crypto.Bytes OR Error = Crypto.FromHex("zz")
    IF badHex IS Error THEN
        PRINT "crypto_err", badHex.Code = Crypto.INVALID_ARGUMENT
    END IF
    LET badSql AS Sqlite.Connection OR Error = Sqlite.OpenExisting("does_not_exist.db")
    IF badSql IS Error THEN
        PRINT "sqlite_err", badSql.Code = Sqlite.FILE_NOT_FOUND
    END IF
    LET emptyDf AS Data.DataFrame = NEW Data.DataFrame()
    LET badCol AS STRING OR Error = emptyDf.ColumnName(9)
    IF badCol IS Error THEN
        PRINT "data_err", badCol.Code = Data.OUT_OF_RANGE
    END IF
END FUNCTION
"#;

#[test]
fn providers_share_arc_lifecycle_with_local_errors_across_three_modes() {
    let label = "provider-arc-reuse";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    assert!(fs::write(&main, PROGRAM).is_ok(), "write main.bn");
    assert_outputs(
        label,
        COMBINED.run_three_modes_in(&dir, label, &main),
        concat!(
            "cycle 1:44\n",
            "crypto_err TRUE\n",
            "sqlite_err TRUE\n",
            "data_err TRUE\n",
        ),
    );
}
