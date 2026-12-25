// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `read_host_text` accepts only what the host vouches for: a pointer the
//! host refuses (`NULL` or one it did not make) and bytes that are not UTF-8
//! are contract failures, never text.

use bn_provider_abi::host::{HostStringFailure, read_host_text};
use bn_provider_test::fake_host::{self, NOT_UTF8_TEXT, VALID_TEXT, host_string, with_ctx};

#[test]
fn only_host_vouched_utf8_is_read_as_text() {
    let host = fake_host::table_with_fixture_strings();
    let foreign = b"not a bn string\0";
    with_ctx(&host, |ctx| {
        assert_eq!(read_host_text(ctx, host_string(&VALID_TEXT), 64), Ok("abc"));
        for (label, text) in [
            ("null", std::ptr::null()),
            ("foreign", foreign.as_ptr().cast()),
            ("not utf-8", host_string(&NOT_UTF8_TEXT)),
        ] {
            assert_eq!(
                read_host_text(ctx, text, 64),
                Err(HostStringFailure::Contract),
                "{label}"
            );
        }
        assert_eq!(
            read_host_text(ctx, host_string(&VALID_TEXT), 2),
            Err(HostStringFailure::TooLarge)
        );
    });
}
