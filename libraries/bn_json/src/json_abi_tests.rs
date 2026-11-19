// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::*;
use bn_core_json::{
    JsonFailure, Place, append_value, clone_document, document, element, get_json, get_string,
    kind, length, move_into, parse_document, release, set_at, set_value, store,
};

/// The context a compiled program passes.
fn ctx() -> *const bn_abi::bn_ctx {
    bn_rt::bn_abi_program_context()
}

#[test]
fn object_round_trips_and_fails_closed() {
    let handle = bn_rt_json_object(ctx());
    assert_eq!(
        set_value(handle, "name", serde_json::Value::from("pardal")),
        Ok(())
    );
    assert_eq!(get_string(handle, "name").as_deref(), Ok("pardal"));
    // A missing key is an error, never an empty string.
    assert_eq!(
        get_string(handle, "absent"),
        Err(JsonFailure::Missing("absent".into()))
    );
    assert!(release(handle));
    // Released once, gone for good.
    assert!(!release(handle));
    assert_eq!(get_string(handle, "name"), Err(JsonFailure::InvalidHandle));
}

#[test]
fn nesting_moves_the_child_and_cannot_build_a_cycle() {
    let parent = bn_rt_json_object(ctx());
    let child = bn_rt_json_object(ctx());
    assert_eq!(set_value(child, "k", serde_json::Value::from("v")), Ok(()));
    assert_eq!(move_into(parent, "nest", child), Ok(()));
    // The child handle is consumed: a value lives in exactly one place.
    assert!(document(child).is_none());
    assert_eq!(
        move_into(parent, "again", child),
        Err(JsonFailure::InvalidHandle)
    );
    let copy = get_json(parent, "nest").expect("nested clone");
    assert_eq!(get_string(copy, "k").as_deref(), Ok("v"));
    assert!(document(parent).is_some());
    // The shortest possible cycle is refused outright.
    let solo = bn_rt_json_object(ctx());
    assert_eq!(move_into(solo, "self", solo), Err(JsonFailure::SelfMove));
    // Clone is the explicit way to duplicate, and the copy is independent.
    let original = bn_rt_json_array(ctx());
    let duplicate = clone_document(original).expect("clone");
    assert_ne!(original, duplicate);
    assert!(release(original));
    assert!(document(duplicate).is_some());
}

#[test]
fn reads_tell_missing_from_wrong_kind_and_out_of_range() {
    let object = parse_document(r#"{"n":1,"items":["a"]}"#).expect("parse");
    assert_eq!(
        get_string(object, "n"),
        Err(JsonFailure::WrongKind {
            place: Place::Key("n".into()),
            expected: "STRING",
            found: "number",
        })
    );
    let items = get_json(object, "items").expect("items");
    assert_eq!(
        element(items, 3, "STRING", |value| value
            .as_str()
            .map(str::to_owned)),
        Err(JsonFailure::OutOfRange {
            index: 3,
            length: 1
        })
    );
    assert_eq!(
        set_at(items, -1, serde_json::Value::Null).map_err(|f| f.code()),
        Err(4)
    );
    assert_eq!(
        append_value(object, serde_json::Value::Null),
        Err(JsonFailure::NotContainer {
            expected: "array",
            found: "object"
        })
    );
    assert!(matches!(
        length(get_json(object, "n").expect("scalar")),
        Err(JsonFailure::NotContainer {
            found: "number",
            ..
        })
    ));
    assert!(matches!(
        parse_document("{oops"),
        Err(JsonFailure::Parse(_))
    ));
}

#[test]
fn abi_records_the_failure_for_the_emitted_code() {
    let handle = bn_rt_json_object(ctx());
    let key = crate::string::c_string_from_bytes(b"pi");
    assert_ne!(
        bn_rt_json_set_float(ctx(), handle, key, f64::NAN),
        BN_JSON_OK
    );
    // Emitted code adopts the call's report before it reads the Error.
    bn_rt::bn_abi_adopt_report(ctx());
    let record = crate::error_abi::bn_rt_error_take(1, std::ptr::null());
    assert_eq!(
        crate::error_abi::bn_rt_error_code(record),
        i64::from(bn_core_json::codes::INVALID_ARGUMENT)
    );
    assert_eq!(bn_rt_json_set_float(ctx(), handle, key, 3.5), BN_JSON_OK);
    let mut value = 0.0;
    let rc = bn_rt_json_get_float(ctx(), handle, key, &raw mut value);
    assert_eq!(rc, BN_JSON_OK);
    assert!((value - 3.5).abs() < f64::EPSILON);
    let absent = crate::string::c_string_from_bytes(b"absent");
    let mut dummy = 0;
    let rc = bn_rt_json_get_integer(ctx(), handle, absent, &raw mut dummy);
    assert_eq!(rc, BN_JSON_FAILED);
    bn_rt::bn_abi_adopt_report(ctx());
    let record = crate::error_abi::bn_rt_error_take(1, std::ptr::null());
    assert_eq!(
        crate::error_abi::bn_rt_error_code(record),
        i64::from(bn_core_json::codes::NOT_FOUND)
    );
    crate::string::bn_rt_str_release(key);
    crate::string::bn_rt_str_release(absent);
    assert!(release(handle));
}

/// A document belongs to the module copy that made it: a
/// task's copy starts with none of the program's, and its own are freed
/// when the task ends.
#[test]
fn the_documents_of_a_task_copy_end_with_it() {
    let program = store(serde_json::Value::from(1));
    let task = bn_core_copy::run(|| {
        assert_eq!(
            kind(program),
            None,
            "the task's copy has no program document"
        );
        let task = store(serde_json::Value::from(2));
        assert!(kind(task).is_some());
        task
    });
    assert!(kind(program).is_some(), "the program keeps its document");
    assert_ne!(task, program, "handles are unique in the process");
    assert_eq!(kind(task), None, "the task's document ended with it");
}
