// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `ToNumber` reads the text once, on `bni`, static `bnc` and
//! `bnc --dynamic-libraries`: a provider written in C answers each native read
//! with how many there were, so a second read of the same text shows.

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use harness::{ScratchDir, build_c_provider, ensure_bn_string_built, three_modes};

/// Read `n` answers `INTEGER n`, `INT64 n`, `FLOAT n` and `NA`, in turn.
const COUNTING_PROVIDER: &str = r#"
static int64_t reads;

static int32_t answer(int64_t *whole, double *out, uint8_t *na) {
    reads += 1;
    *out = 0;
    *na = 1;
    switch (reads % 4) {
    case 1:
    case 2:
        whole[0] = reads % 4;
        whole[1] = reads;
        break;
    case 3:
        *out = (double)reads;
        *na = 0;
        break;
    default:
        break;
    }
    return 0;
}

BN_EXPORT void bn_string_string_destroy(void *value) { (void)value; }

BN_EXPORT int32_t bn_string_string_new(const bn_ctx *ctx, const char *text, uint64_t *out) {
    (void)text;
    *out = ctx->host->arc_register(
        ctx->host_context, "BNString.String", &payload, bn_string_string_destroy);
    return 0;
}

BN_EXPORT int32_t bn_string_native_to_number(
    const bn_ctx *ctx, const char *text, int64_t *whole, int32_t len, int32_t element,
    double *out, uint8_t *na
) {
    (void)text;
    (void)element;
    return len == 2 ? answer(whole, out, na) : refuse(ctx);
}

BN_EXPORT int32_t bn_string_string_native_to_number(
    const bn_ctx *ctx, uint64_t handle, int64_t *whole, int32_t len, int32_t element,
    double *out, uint8_t *na
) {
    (void)handle;
    (void)element;
    return len == 2 ? answer(whole, out, na) : refuse(ctx);
}
"#;

const DESCRIBE: &str = "\
IMPORT BNString AS S

FUNCTION Show(n AS INTEGER OR INT64 OR FLOAT OR NA) AS VOID
    IF n IS INTEGER THEN
        PRINT \"INTEGER\", n
    END IF
    IF n IS INT64 THEN
        PRINT \"INT64\", n
    END IF
    IF n IS FLOAT THEN
        PRINT \"FLOAT\", n
    END IF
    IF n IS NA THEN
        PRINT \"NA\"
    END IF
END FUNCTION

";

fn assert_prints(
    program: &str,
    provider: &(std::path::PathBuf, std::path::PathBuf),
    expected: &str,
) {
    let directory = ScratchDir::new("number-once");
    for (mode, output) in three_modes(&directory, &format!("{DESCRIBE}{program}"), provider) {
        assert!(
            output.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            expected,
            "{mode}"
        );
    }
}

#[test]
fn number_once_each_call_reads_the_text_one_time() {
    let directory = ScratchDir::new("number-counting");
    let provider = build_c_provider(directory.path(), COUNTING_PROVIDER);
    assert_prints(
        "\
FUNCTION Start() AS VOID
    LET text AS S.String = NEW S.String(\"1\")
    FOR i AS INTEGER = 1 TO 4
        Show(S.ToNumber(\"1\"))
    END FOR
    FOR i AS INTEGER = 1 TO 4
        Show(text.ToNumber())
    END FOR
END FUNCTION
",
        &provider,
        "INTEGER 1\nINT64 2\nFLOAT 3.0\nNA\nINTEGER 5\nINT64 6\nFLOAT 7.0\nNA\n",
    );
}

/// The limits of each type, `-0`, and texts that are no number, by the
/// function and by the method, with the real provider.
#[test]
fn number_once_keeps_every_kind_and_its_limits() {
    let mut program = "FUNCTION Start() AS VOID\n".to_owned();
    let mut expected = String::new();
    for (text, shown) in [
        ("0", "INTEGER 0"),
        ("-0", "INTEGER 0"),
        ("2147483647", "INTEGER 2147483647"),
        ("-2147483648", "INTEGER -2147483648"),
        ("2147483648", "INT64 2147483648"),
        ("-2147483649", "INT64 -2147483649"),
        ("9223372036854775807", "INT64 9223372036854775807"),
        ("-9223372036854775808", "INT64 -9223372036854775808"),
        ("9223372036854775808", "NA"),
        ("0.0", "FLOAT 0.0"),
        ("-12.75", "FLOAT -12.75"),
        ("1e309", "NA"),
        ("", "NA"),
        ("NAN", "NA"),
        ("ç", "NA"),
    ] {
        program = format!(
            "{program}    Show(S.ToNumber(\"{text}\"))\n    Show((NEW S.String(\"{text}\")).ToNumber())\n"
        );
        expected = format!("{expected}{shown}\n{shown}\n");
    }
    program.push_str("END FUNCTION\n");
    assert_prints(&program, &ensure_bn_string_built(), &expected);
}
