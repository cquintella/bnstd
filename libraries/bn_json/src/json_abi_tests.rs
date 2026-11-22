// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::*;
use bn_core_json::{
    JsonFailure, Place, append_value, clone_document, element, get_json, get_string, length,
    move_into, parse_document, set_at, set_value,
};

fn ctx() -> *const bn_abi::bn_ctx {
    bn_rt::bn_abi_program_context()
}

fn release_arc(handle: u64) {
    assert_eq!(bn_rt::arc_abi::bn_rt_arc_release(handle, 0, 0), 0);
}

#[test]
fn object_round_trips_and_fails_closed() {
    let handle = bn_rt_json_object(ctx());
    let doc = resolve_json(ctx(), handle).expect("live");
    assert_eq!(
        set_value(doc, "name", serde_json::Value::from("pardal")),
        Ok(())
    );
    assert_eq!(get_string(doc, "name").as_deref(), Ok("pardal"));
    assert_eq!(
        get_string(doc, "absent"),
        Err(JsonFailure::Missing("absent".into()))
    );
    release_arc(handle);
    assert!(resolve_json(ctx(), handle).is_err());
    assert_eq!(
        bn_rt::arc_abi::bn_rt_arc_release(handle, 0, 0),
        -1,
        "double release is an invariant failure"
    );
}

#[test]
fn nesting_moves_the_child_and_cannot_build_a_cycle() {
    let parent = bn_rt_json_object(ctx());
    let child = bn_rt_json_object(ctx());
    let parent_doc = resolve_json(ctx(), parent).expect("parent");
    let child_doc = resolve_json(ctx(), child).expect("child");
    assert_eq!(
        set_value(child_doc, "k", serde_json::Value::from("v")),
        Ok(())
    );
    assert_eq!(move_into(parent_doc, "nest", child_doc), Ok(()));
    assert!(child_doc.clone_value().is_err());
    assert_eq!(
        move_into(parent_doc, "again", child_doc),
        Err(JsonFailure::InvalidHandle)
    );
    let copy_doc = get_json(parent_doc, "nest").expect("nested clone");
    assert_eq!(get_string(&copy_doc, "k").as_deref(), Ok("v"));
    assert!(parent_doc.clone_value().is_ok());

    let solo = bn_rt_json_object(ctx());
    let solo_doc = resolve_json(ctx(), solo).expect("solo");
    assert_eq!(
        move_into(solo_doc, "self", solo_doc),
        Err(JsonFailure::SelfMove)
    );

    let original = bn_rt_json_array(ctx());
    let duplicate = register_json(
        ctx(),
        clone_document(resolve_json(ctx(), original).expect("original")).expect("clone"),
    );
    assert_ne!(original, duplicate);
    release_arc(original);
    assert!(resolve_json(ctx(), duplicate).is_ok());

    release_arc(parent);
    release_arc(child);
    release_arc(solo);
    release_arc(duplicate);
}

#[test]
fn reads_tell_missing_from_wrong_kind_and_out_of_range() {
    let object_doc = parse_document(r#"{"n":1,"items":["a"]}"#).expect("parse");
    assert_eq!(
        get_string(&object_doc, "n"),
        Err(JsonFailure::WrongKind {
            place: Place::Key("n".into()),
            expected: "STRING",
            found: "number",
        })
    );
    let items_doc = get_json(&object_doc, "items").expect("items");
    assert_eq!(
        element(&items_doc, 3, "STRING", |value| value
            .as_str()
            .map(str::to_owned)),
        Err(JsonFailure::OutOfRange {
            index: 3,
            length: 1
        })
    );
    assert_eq!(
        set_at(&items_doc, -1, serde_json::Value::Null).map_err(|f| f.code()),
        Err(4)
    );
    assert_eq!(
        append_value(&object_doc, serde_json::Value::Null),
        Err(JsonFailure::NotContainer {
            expected: "array",
            found: "object"
        })
    );
    assert!(matches!(
        length(&get_json(&object_doc, "n").expect("scalar")),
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
    release_arc(handle);
}

#[test]
fn the_documents_of_a_task_copy_end_with_it() {
    let program = bn_rt_json_object(ctx());
    let task = bn_rt::arc_abi::run_in_fresh_core(|| {
        assert!(
            resolve_json(ctx(), program).is_err(),
            "the task's copy has no program document"
        );
        let task = bn_rt_json_object(ctx());
        assert!(resolve_json(ctx(), task).is_ok());
        release_arc(task);
        task
    });
    assert!(
        resolve_json(ctx(), program).is_ok(),
        "the program keeps its document"
    );
    assert_ne!(task, program, "handles are unique in the process");
    assert!(
        resolve_json(ctx(), task).is_err(),
        "the task's document ended with it"
    );
    release_arc(program);
}
