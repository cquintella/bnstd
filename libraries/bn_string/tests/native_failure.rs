// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `CharAt` and `Next` never turn a failure into a value (`bnstring.md`), on
//! `bni`, static `bnc` and `bnc --dynamic-libraries`.
//!
//! No program makes the host refuse one character, so the failure comes from a
//! provider written in C: it has the interface of `bn_string`, serves the
//! module as it is, and stops where the real one stops when the host refuses.
//! That the real provider stops there, and keeps its cursor, is tested beside
//! its exports.

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use std::process::Output;

use harness::{
    ScratchDir, assert_three_way_parity, build_c_provider, ensure_bn_string_built, three_modes,
};

/// A `String` of one character and a `Tokenizer` and a `Chunker` with a part
/// left, whose
/// text the host refuses to hold.
const REFUSING_PROVIDER: &str = r#"
BN_EXPORT void bn_string_string_destroy(void *value) { (void)value; }
BN_EXPORT void bn_string_tokenizer_destroy(void *value) { (void)value; }
BN_EXPORT void bn_string_chunker_destroy(void *value) { (void)value; }

BN_EXPORT int32_t bn_string_string_new(const bn_ctx *ctx, const char *text, uint64_t *out) {
    (void)text;
    *out = ctx->host->arc_register(
        ctx->host_context, "BNString.String", &payload, bn_string_string_destroy);
    return 0;
}

BN_EXPORT int32_t bn_string_tokenizer_new(
    const bn_ctx *ctx, const char *text, const char *sep, uint64_t *out
) {
    (void)text;
    (void)sep;
    *out = ctx->host->arc_register(
        ctx->host_context, "BNString.Tokenizer", &payload, bn_string_tokenizer_destroy);
    return 0;
}

BN_EXPORT int32_t bn_string_string_len(const bn_ctx *ctx, uint64_t handle, int64_t *out) {
    (void)ctx;
    (void)handle;
    *out = 1;
    return 0;
}

BN_EXPORT int32_t bn_string_tokenizer_native_has_next(
    const bn_ctx *ctx, uint64_t handle, int32_t *out
) {
    (void)ctx;
    (void)handle;
    *out = 1;
    return 0;
}

BN_EXPORT int32_t bn_string_chunker_new(
    const bn_ctx *ctx, const char *text, int32_t size, int32_t overlap, uint64_t *out
) {
    (void)text;
    (void)size;
    (void)overlap;
    *out = ctx->host->arc_register(
        ctx->host_context, "BNString.Chunker", &payload, bn_string_chunker_destroy);
    return 0;
}

BN_EXPORT int32_t bn_string_chunker_native_has_next(
    const bn_ctx *ctx, uint64_t handle, int32_t *out
) {
    (void)ctx;
    (void)handle;
    *out = 1;
    return 0;
}
"#;

/// Every mode prints `before`, then stops with `diagnostic` at the call of the
/// program, naming each of `facts`.
fn assert_stops(outputs: &[(&str, Output)], case: &str, diagnostic: &str, facts: &[&str]) {
    for (mode, output) in outputs {
        let report = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{case}, {mode}: {report}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            "before\n",
            "{case}, {mode}"
        );
        assert!(
            report.starts_with(&format!("error[{diagnostic}]")),
            "{case}, {mode}: {report}"
        );
        for fact in facts.iter().chain(&["main.bn:6:"]) {
            assert!(
                report.contains(fact),
                "{case}, {mode}, no {fact:?}: {report}"
            );
        }
    }
}

fn program(object: &str, call: &str) -> String {
    format!(
        "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET value AS {object}
    PRINT \"before\"
    PRINT {call}
    PRINT \"after\"
END FUNCTION
"
    )
}

#[test]
fn native_failure_stops_char_at_and_next() {
    for (object, call, member) in [
        (
            "S.String = NEW S.String(\"a\")",
            "value.CharAt(0)",
            "BNString.String.CharAt",
        ),
        (
            "S.Tokenizer = NEW S.Tokenizer(\"a\", \",\")",
            "value.Next()",
            "BNString.Tokenizer.Next",
        ),
    ] {
        let directory = ScratchDir::new("native-failure");
        let provider = build_c_provider(directory.path(), REFUSING_PROVIDER);
        let outputs = three_modes(&directory, &program(object, call), &provider);
        assert_stops(&outputs, call, "ALLOCATION_TOO_LARGE", &[member]);
    }
}

/// `Next` of a `Chunker`, whose `New` may give `NULL`, in line 6 as the others.
#[test]
fn native_failure_stops_the_next_of_a_chunker() {
    let program = "\
IMPORT BNString AS S
FUNCTION Start() AS VOID
    LET value AS S.Chunker OR NULL = S.Chunker.New(\"a\", 1, 0)
    PRINT \"before\"
    IF value IS S.Chunker THEN
        PRINT value.Next()
    END IF
    PRINT \"after\"
END FUNCTION
";
    let directory = ScratchDir::new("native-failure-chunker");
    let provider = build_c_provider(directory.path(), REFUSING_PROVIDER);
    let outputs = three_modes(&directory, program, &provider);
    let member = "BNString.Chunker.Next";
    assert_stops(&outputs, member, "ALLOCATION_TOO_LARGE", &[member]);
}

#[test]
fn native_failure_char_at_outside_the_text_names_the_index_and_the_length() {
    let provider = ensure_bn_string_built();
    for (text, index, length) in [
        ("ação", "-1", 4),
        ("ação", "4", 4),
        ("ação", "2147483647", 4),
        ("ação", "-2147483647", 4),
        ("", "0", 0),
        ("", "-1", 0),
    ] {
        let directory = ScratchDir::new("char-at-outside");
        let call = format!("value.CharAt({index})");
        let program = program(&format!("S.String = NEW S.String(\"{text}\")"), &call);
        let outputs = three_modes(&directory, &program, &provider);
        assert_stops(
            &outputs,
            &format!("{text:?}, {call}"),
            "INDEX_OUT_OF_BOUNDS",
            &[&format!("Index {index} "), &format!("bound: {length})")],
        );
    }
}

/// The end is `EOF`, an empty field is `""`, and `CharAt` is a `STRING`.
#[test]
fn native_failure_leaves_the_end_and_the_empty_field_apart() {
    let program = "\
IMPORT BNString AS S

FUNCTION Fields(tokens AS S.Tokenizer) AS VOID
    LET open AS BOOLEAN = TRUE
    WHILE open
        LET field AS STRING OR EOF = tokens.Next()
        IF field IS STRING THEN
            PRINT \"[\" + field + \"]\"
        ELSE
            open = FALSE
        END IF
    END WHILE
    PRINT \"end\", tokens.Next() IS EOF
END FUNCTION

FUNCTION Start() AS VOID
    LET tokens AS S.Tokenizer = NEW S.Tokenizer(\",a,,ç,\", \",\")
    Fields(tokens)
    tokens.Reset()
    Fields(tokens)
    Fields(NEW S.Tokenizer(\"\", \",\"))
    Fields(NEW S.Tokenizer(\"a\", \"\"))
    LET text AS S.String = NEW S.String(\"ação\")
    LET second AS STRING = text.CharAt(1)
    PRINT text.CharAt(0) + second + text.CharAt(3)
END FUNCTION
";
    let fields = "[]\n[a]\n[]\n[ç]\n[]\nend TRUE\n";
    assert_three_way_parity(
        "end-and-empty-field",
        program,
        &format!("{fields}{fields}[]\nend TRUE\nend TRUE\naço\n"),
    );
}
