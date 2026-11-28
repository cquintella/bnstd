use super::{
    BN_DATAFRAME_CONTRACT_ERROR, BN_DATAFRAME_INVALID_HANDLE, BN_DATAFRAME_OK, BNDataFrameHandle,
    bn_rt_dataframe_add_integer, bn_rt_dataframe_append_columns, bn_rt_dataframe_append_rows,
    bn_rt_dataframe_column_count, bn_rt_dataframe_copy_integer, bn_rt_dataframe_new,
    bn_rt_dataframe_row_count, bn_rt_dataframe_select,
};
use bn_rt::string::{bn_rt_str_release, c_string_from_bytes};

/// The context a compiled program passes.
fn ctx() -> *const bn_abi::bn_ctx {
    bn_rt::bn_abi_program_context()
}

fn release_frame(handle: BNDataFrameHandle) {
    let context = ctx();
    // SAFETY: `context` is the program context returned by `bn_abi_program_context`.
    let host = unsafe { (*context).host };
    // SAFETY: `context` is valid.
    let host_context = unsafe { (*context).host_context };
    // SAFETY: `host` is valid.
    let arc_release = unsafe { (*host).arc_release };
    arc_release(host_context, handle);
}

#[test]
fn structural_abi_copies_and_invalidates_released_handles() {
    let first = bn_rt_dataframe_new(ctx());
    assert_ne!(first, 0);
    let name = c_string_from_bytes(b"id");
    let values = [1_i64, 2_i64];
    assert_eq!(
        bn_rt_dataframe_add_integer(ctx(), first, name, values.as_ptr().cast(), 2, 4),
        BN_DATAFRAME_OK
    );
    assert_eq!(bn_rt_str_release(name), 0);

    let mut second = 0;
    assert_eq!(
        bn_rt_dataframe_append_rows(ctx(), first, first, &raw mut second),
        BN_DATAFRAME_OK
    );
    let mut selected = 0;
    let rows = [1_u32];
    let columns = [0_u32];
    assert_eq!(
        bn_rt_dataframe_select(
            ctx(),
            second,
            rows.as_ptr().cast(),
            1,
            7,
            columns.as_ptr().cast(),
            1,
            7,
            &raw mut selected,
        ),
        BN_DATAFRAME_OK
    );
    let mut appended = 0;
    assert_eq!(
        bn_rt_dataframe_append_columns(ctx(), first, selected, &raw mut appended),
        BN_DATAFRAME_CONTRACT_ERROR
    );

    release_frame(first);
    assert_eq!(
        bn_rt_dataframe_append_rows(ctx(), first, second, &raw mut appended),
        BN_DATAFRAME_INVALID_HANDLE
    );
    release_frame(second);
    release_frame(selected);
}

#[test]
fn empty_frame_counts_are_exported_and_released_handles_are_rejected() {
    let frame = bn_rt_dataframe_new(ctx());
    assert_ne!(frame, 0);
    assert_eq!(bn_rt_dataframe_row_count(ctx(), frame), 0);
    assert_eq!(bn_rt_dataframe_column_count(ctx(), frame), 0);
    release_frame(frame);
    assert_eq!(bn_rt_dataframe_row_count(ctx(), frame), 0);
    assert_eq!(bn_rt_dataframe_column_count(ctx(), frame), 0);
}

#[test]
fn unknown_handle_is_rejected_safely() {
    assert_eq!(bn_rt_dataframe_row_count(ctx(), 999_999), 0);
    assert_eq!(bn_rt_dataframe_column_count(ctx(), 999_999), 0);
    let mut out = 0;
    assert_eq!(
        bn_rt_dataframe_append_rows(ctx(), 999_999, 999_999, &raw mut out),
        BN_DATAFRAME_INVALID_HANDLE
    );
}

/// A value copied into an element code too narrow for it is an Error, not a
/// silent truncation; the values that fit are copied exactly.
#[test]
fn copy_integer_refuses_a_value_outside_the_element_range() {
    let frame = bn_rt_dataframe_new(ctx());
    let name = c_string_from_bytes(b"n");
    let values = [7_i64, 300_i64];
    assert_eq!(
        bn_rt_dataframe_add_integer(ctx(), frame, name, values.as_ptr().cast(), 2, 4),
        BN_DATAFRAME_OK
    );
    // Code 0 is BYTE: 300 does not fit.
    let mut bytes = [0_u8; 2];
    assert_ne!(
        bn_rt_dataframe_copy_integer(ctx(), frame, name, bytes.as_mut_ptr(), 2, 0),
        BN_DATAFRAME_OK
    );
    // Code 3 is INT32 (the INTEGER[] the surface passes): both fit.
    let mut ints = [0_i32; 2];
    assert_eq!(
        bn_rt_dataframe_copy_integer(ctx(), frame, name, ints.as_mut_ptr().cast(), 2, 3),
        BN_DATAFRAME_OK
    );
    assert_eq!(ints, [7, 300]);
    assert_eq!(bn_rt_str_release(name), 0);
    release_frame(frame);
}
