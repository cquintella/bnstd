#![allow(unsafe_code, dead_code)]

use bn_crypto::bn_abi_program_context;

pub fn ctx() -> *const bn_crypto::bn_abi::bn_ctx {
    bn_abi_program_context()
}

pub fn retain_handle(handle: u64) {
    let c = ctx();
    // SAFETY: `c` is valid in tests.
    let host = unsafe { (*c).host };
    // SAFETY: `c` is valid.
    let host_context = unsafe { (*c).host_context };
    // SAFETY: `host` is valid.
    let arc_retain = unsafe { (*host).arc_retain };
    arc_retain(host_context, handle);
}

pub fn release_handle(handle: u64) {
    let c = ctx();
    // SAFETY: `c` is valid in tests.
    let host = unsafe { (*c).host };
    // SAFETY: `c` is valid.
    let host_context = unsafe { (*c).host_context };
    // SAFETY: `host` is valid.
    let arc_release = unsafe { (*host).arc_release };
    arc_release(host_context, handle);
}
