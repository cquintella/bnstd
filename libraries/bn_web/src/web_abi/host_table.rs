//! The host table a server keeps for its worker threads.

use bn_provider_abi::abi_types::{ABI_VERSION, bn_ctx, bn_host_v1};

use super::with_ctx;

/// Process-lifetime host table pointer saved when `ctx.host_context` is null
/// (`bnc` static/dynamic mode), so HTTP worker threads can register `Request`
/// and `Response` in `bnc`'s thread-local ARC core.
#[derive(Clone, Copy)]
pub(crate) struct SendHostTable(pub(crate) *const bn_host_v1);

// SAFETY: `bnc`'s static `bn_host_v1` table has `'static` lifetime and
// thread-safe function pointers when `host_context` is null.
unsafe impl Send for SendHostTable {}
// SAFETY: same as `Send`.
unsafe impl Sync for SendHostTable {}

impl SendHostTable {
    pub(crate) fn make_ctx(self) -> bn_ctx {
        bn_ctx {
            abi_version: ABI_VERSION,
            size: u32::try_from(std::mem::size_of::<bn_ctx>()).unwrap_or(0),
            host: self.0,
            host_context: std::ptr::null_mut(),
            copy: std::ptr::null_mut(),
            report: std::ptr::null_mut(),
        }
    }
}

pub(crate) fn capture_static_host_table(ctx: *const bn_ctx) -> Option<SendHostTable> {
    with_ctx(ctx, |c| {
        let c = c?;
        if c.host_context.is_null() && !c.host.is_null() {
            Some(SendHostTable(c.host))
        } else {
            None
        }
    })
}
