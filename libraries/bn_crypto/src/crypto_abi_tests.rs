use super::{
    BN_CRYPTO_INVALID_ARGUMENT, BN_CRYPTO_INVALID_HANDLE, BN_CRYPTO_OK,
    bn_rt_crypto_bytes_from_hex, bn_rt_crypto_bytes_from_text, bn_rt_crypto_bytes_length,
    bn_rt_crypto_bytes_release, bn_rt_crypto_slice, store,
};

#[test]
fn handles_are_distinct_and_release_once() {
    let first = store(vec![1, 2, 3]);
    let second = store(vec![4, 5]);
    assert_ne!(first, second);
    assert_eq!(bn_rt_crypto_bytes_length(std::ptr::null(), first), 3);
    assert_eq!(bn_rt_crypto_bytes_length(std::ptr::null(), second), 2);
    assert_eq!(
        bn_rt_crypto_bytes_release(std::ptr::null(), first),
        BN_CRYPTO_OK
    );
    assert_eq!(
        bn_rt_crypto_bytes_release(std::ptr::null(), first),
        BN_CRYPTO_INVALID_HANDLE
    );
    assert_eq!(bn_rt_crypto_bytes_length(std::ptr::null(), first), -1);
    assert_eq!(
        bn_rt_crypto_bytes_release(std::ptr::null(), second),
        BN_CRYPTO_OK
    );
}

#[test]
fn crypto_abi_rejects_null_invalid_utf8_and_bva_slice_overflow() {
    let mut out = 0u64;
    assert_eq!(
        bn_rt_crypto_bytes_from_hex(std::ptr::null(), std::ptr::null(), std::ptr::null_mut()),
        BN_CRYPTO_INVALID_ARGUMENT
    );
    let bad_utf8 = [0xFFu8, 0x00u8];
    // Not a BN STRING: no handle, never an empty buffer.
    let empty_h = bn_rt_crypto_bytes_from_text(std::ptr::null(), bad_utf8.as_ptr().cast());
    assert_eq!(empty_h, 0);

    let buf = store(vec![10, 20, 30, 40]);
    for (start, len) in [(-1i64, 2i64), (0, -1), (2, i64::MAX), (i64::MAX, 1), (0, 5)] {
        assert_ne!(
            bn_rt_crypto_slice(std::ptr::null(), buf, start, len, &raw mut out),
            BN_CRYPTO_OK,
            "slice({start}, {len}) must fail"
        );
    }
    assert_eq!(
        bn_rt_crypto_slice(std::ptr::null(), buf, 1, 2, std::ptr::null_mut()),
        BN_CRYPTO_INVALID_ARGUMENT
    );

    assert_eq!(
        bn_rt_crypto_bytes_release(std::ptr::null(), empty_h),
        BN_CRYPTO_OK
    );
    assert_eq!(
        bn_rt_crypto_bytes_release(std::ptr::null(), buf),
        BN_CRYPTO_OK
    );
}

/// The count and the material change together: the key is readable while
/// a holder remains, gone in the release that reaches zero, and a further
/// release is an invalid handle.
#[test]
fn the_last_key_release_removes_the_material_in_the_same_step() {
    let handle = super::store_key(
        crate::crypto::ALG_AES_GCM_256,
        zeroize::Zeroizing::new(vec![7; 32]),
    );
    assert_eq!(
        super::bn_rt_crypto_key_retain(std::ptr::null(), handle),
        BN_CRYPTO_OK
    );
    assert_eq!(
        super::bn_rt_crypto_key_release(std::ptr::null(), handle),
        BN_CRYPTO_OK
    );
    assert!(
        super::get_key_material(std::ptr::null(), handle).is_ok(),
        "one holder remains"
    );
    assert_eq!(
        super::bn_rt_crypto_key_release(std::ptr::null(), handle),
        BN_CRYPTO_OK
    );
    assert_eq!(
        super::get_key_material(std::ptr::null(), handle),
        Err(BN_CRYPTO_INVALID_HANDLE)
    );
    assert_eq!(
        super::bn_rt_crypto_key_release(std::ptr::null(), handle),
        BN_CRYPTO_INVALID_HANDLE
    );
}
