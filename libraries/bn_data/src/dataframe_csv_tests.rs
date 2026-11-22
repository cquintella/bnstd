use super::*;
use bn_core_data::frame_from_csv_rows;
use bn_rt::file_abi::{bn_rt_file_close, bn_rt_file_open};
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
fn headerless_and_empty_csv_preserve_existing_labels_and_dimensions() {
    let frame = frame_from_csv_rows(vec![vec!["é".into(), String::new()]], false, |s| s).unwrap();
    assert_eq!(frame.columns[0].name, "Column1");
    assert_eq!(frame.columns[0].values, ["é"]);
    assert_eq!(frame.columns[1].name, "Column2");
    assert_eq!(frame.columns[1].values, [""]);
    for header in [true, false] {
        assert!(
            frame_from_csv_rows(Vec::new(), header, |s| s)
                .unwrap()
                .columns
                .is_empty()
        );
    }
}

#[test]
#[allow(clippy::borrow_as_ptr)]
fn csv_rejects_ragged_rows_and_duplicate_headers() {
    for (index, (content, expected)) in [
        ("a,b\n1\n", BN_DATAFRAME_INVALID_FORMAT),
        ("a,b\n1,2,3\n", BN_DATAFRAME_INVALID_FORMAT),
        ("a,a\n1,2\n", BN_DATAFRAME_DUPLICATE_COLUMN),
    ]
    .iter()
    .enumerate()
    {
        let path = std::env::temp_dir().join(format!("bn-csv-{}-{index}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        let name = c_string_from_bytes(path.to_str().unwrap().as_bytes());
        let mut file = 0;
        assert_eq!(bn_rt_file_open(name, 0, &mut file), 0);
        let mut frame = 0;
        let sep = c_string_from_bytes(b",");
        let status = bn_rt_dataframe_read_csv(ctx(), file, 1, sep, &mut frame);
        bn_rt_str_release(sep);
        assert_eq!(bn_rt_file_close(file), 0);
        std::fs::remove_file(path).unwrap();
        assert_eq!(status, *expected, "{content}");
        assert_eq!(frame, 0);
    }
}

#[test]
fn copy_integer_rejects_64bit_overflow_with_invalid_format() {
    let frame = bn_rt_dataframe_new(ctx());
    assert_ne!(frame, 0);
    let col_name = c_string_from_bytes(b"big");
    let values = [3_000_000_000_i64];
    assert_eq!(
        bn_rt_dataframe_add_integer(ctx(), frame, col_name, values.as_ptr().cast(), 1, 4),
        BN_DATAFRAME_OK
    );
    let mut target = [0_i32; 1];
    assert_eq!(
        super::bn_rt_dataframe_copy_integer(
            ctx(),
            frame,
            col_name,
            target.as_mut_ptr().cast(),
            1,
            4
        ),
        super::BN_DATAFRAME_INVALID_FORMAT
    );
    assert_eq!(target[0], 0);
    assert_eq!(bn_rt_str_release(col_name), 0);
    release_frame(frame);
}
