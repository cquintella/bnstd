// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A host that cannot name the module copy, or tell its end, gives no holder
//! for a lock: the SDK answers so without a call through a missing slot.

use std::mem::offset_of;

use bn_provider_abi::abi_types::{bn_ctx, bn_host_v1};
use bn_provider_abi::host::{at_copy_end, module_copy};
use bn_provider_test::fake_host::{table, with_ctx};

extern "C" fn never(_: u64) {}

#[test]
fn a_host_without_module_copies_names_no_holder() {
    with_ctx(&table(), |ctx| {
        assert_eq!(module_copy(ctx), None);
        assert!(!at_copy_end(ctx, never, 1), "the host refuses the action");
        let named = bn_ctx {
            copy: std::ptr::without_provenance_mut(9),
            ..*ctx
        };
        assert_eq!(module_copy(&named), Some(9));
    });
}

#[test]
fn a_host_table_that_ends_before_the_slot_is_never_called() {
    let mut old = table();
    old.size = u32::try_from(offset_of!(bn_host_v1, copy_at_end)).expect("the table is small");
    with_ctx(&old, |ctx| assert!(!at_copy_end(ctx, never, 1)));
}
