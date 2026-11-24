// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(clippy::missing_errors_doc)] // Every failure is a `JsonFailure`.
#![allow(clippy::must_use_candidate)] // Callers check the handle or the bool.

//! The `BNJson` document payload. One representation serves both backends:
//! `bn_json`'s exports call this Rust API through core ARC handles.
//!
//! Bounds are enforced where they are breached. A `set` that would push a
//! document past the depth limit fails at that call rather than leaving a
//! document that only `stringify` will later refuse.

use std::sync::{Mutex, PoisonError};

use crate::error::{JsonFailure, Place, kind_of};
use crate::parse::{MAX_DEPTH, parse, stringify};

type Outcome<T> = Result<T, JsonFailure>;

/// One `BNJson.Json` document stored as an ARC object payload.
/// `None` means the document was moved into a parent via `SetJson`/`AppendJson`.
#[derive(Debug)]
pub struct JsonDocument(Mutex<Option<serde_json::Value>>);

impl JsonDocument {
    #[must_use]
    pub const fn new(value: serde_json::Value) -> Self {
        Self(Mutex::new(Some(value)))
    }

    fn with_value<T>(
        &self,
        operation: impl FnOnce(&serde_json::Value) -> Outcome<T>,
    ) -> Outcome<T> {
        let guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let value = guard.as_ref().ok_or(JsonFailure::InvalidHandle)?;
        operation(value)
    }

    fn with_value_mut<T>(
        &self,
        operation: impl FnOnce(&mut serde_json::Value) -> Outcome<T>,
    ) -> Outcome<T> {
        let mut guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let value = guard.as_mut().ok_or(JsonFailure::InvalidHandle)?;
        operation(value)
    }

    /// A clone of the document's JSON value, or `InvalidHandle` if moved.
    pub fn clone_value(&self) -> Outcome<serde_json::Value> {
        self.with_value(|value| Ok(value.clone()))
    }

    fn clear(&self) {
        let mut guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = None;
    }
}

/// Depth of `value`, counting the value itself as one level.
fn depth_of(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Object(entries) => 1 + entries.values().map(depth_of).max().unwrap_or(0),
        serde_json::Value::Array(items) => 1 + items.iter().map(depth_of).max().unwrap_or(0),
        _ => 1,
    }
}

/// `Parse`: a new document from `text` under the 0.3 bounds.
pub fn parse_document(text: &str) -> Outcome<JsonDocument> {
    parse(text)
        .map(JsonDocument::new)
        .map_err(JsonFailure::Parse)
}

/// `Stringify`: the document as JSON text.
pub fn stringify_document(doc: &JsonDocument) -> Outcome<String> {
    doc.with_value(|value| stringify(value).map_err(JsonFailure::Stringify))
}

/// A JSON number of `value`; JSON has no NaN or infinity.
pub fn number(value: f64) -> Outcome<serde_json::Value> {
    serde_json::Number::from_f64(value)
        .map(serde_json::Value::Number)
        .ok_or(JsonFailure::NonFinite)
}

/// Writes a member of an object, failing closed on a non-object target and
/// on a write that would breach the depth bound.
pub fn set_value(doc: &JsonDocument, key: &str, value: serde_json::Value) -> Outcome<()> {
    doc.with_value_mut(|target| {
        let found = kind_of(target);
        let object = target.as_object_mut().ok_or(JsonFailure::NotContainer {
            expected: "object",
            found,
        })?;
        let previous = object.insert(key.to_owned(), value);
        if depth_of(target) > MAX_DEPTH {
            if let Some(object) = target.as_object_mut() {
                match previous {
                    Some(previous) => object.insert(key.to_owned(), previous),
                    None => object.remove(key),
                };
            }
            return Err(JsonFailure::Depth);
        }
        Ok(())
    })
}

/// Reads the member under `key` and projects it with `project`; `expected`
/// names the type for a member of another kind. Never a default value.
pub fn get_value<T>(
    doc: &JsonDocument,
    key: &str,
    expected: &'static str,
    project: impl Fn(&serde_json::Value) -> Option<T>,
) -> Outcome<T> {
    doc.with_value(|target| {
        let value = target
            .get(key)
            .ok_or_else(|| JsonFailure::Missing(key.to_owned()))?;
        project(value).ok_or_else(|| JsonFailure::WrongKind {
            place: Place::Key(key.to_owned()),
            expected,
            found: kind_of(value),
        })
    })
}

/// Reads a STRING member.
pub fn get_string(doc: &JsonDocument, key: &str) -> Outcome<String> {
    get_value(doc, key, "STRING", |value| {
        value.as_str().map(str::to_owned)
    })
}

/// The kind of a document: `object`, `array`, `string`, `number`, `boolean` or
/// `null`. Queryable directly rather than guessed from `stringify` output.
#[must_use]
pub fn kind(doc: &JsonDocument) -> Option<&'static str> {
    doc.with_value(|value| Ok(kind_of(value))).ok()
}

/// Whether `key` is present, regardless of the value's kind.
#[must_use]
pub fn has(doc: &JsonDocument, key: &str) -> bool {
    doc.with_value(|value| Ok(value.get(key).is_some()))
        .unwrap_or(false)
}

/// Member count for an object, element count for an array; a scalar has no
/// length.
pub fn length(doc: &JsonDocument) -> Outcome<i64> {
    doc.with_value(|value| {
        let count = match value {
            serde_json::Value::Object(entries) => entries.len(),
            serde_json::Value::Array(items) => items.len(),
            other => {
                return Err(JsonFailure::NotContainer {
                    expected: "object or array",
                    found: kind_of(other),
                });
            }
        };
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
    })
}

/// Appends `value` to an array, failing closed on a non-array target and on an
/// append that would breach the depth bound.
pub fn append_value(doc: &JsonDocument, value: serde_json::Value) -> Outcome<()> {
    doc.with_value_mut(|target| {
        let found = kind_of(target);
        let items = target.as_array_mut().ok_or(JsonFailure::NotContainer {
            expected: "array",
            found,
        })?;
        items.push(value);
        if depth_of(target) > MAX_DEPTH {
            if let Some(items) = target.as_array_mut() {
                items.pop();
            }
            return Err(JsonFailure::Depth);
        }
        Ok(())
    })
}

/// The position of `index` in an array of `items`, or why there is none.
fn position(items: &[serde_json::Value], index: i64) -> Outcome<usize> {
    usize::try_from(index)
        .ok()
        .filter(|position| *position < items.len())
        .ok_or(JsonFailure::OutOfRange {
            index,
            length: items.len(),
        })
}

/// Reads element `index` and projects it; `expected` names the type for an
/// element of another kind.
pub fn element<T>(
    doc: &JsonDocument,
    index: i64,
    expected: &'static str,
    project: impl Fn(&serde_json::Value) -> Option<T>,
) -> Outcome<T> {
    doc.with_value(|target| {
        let items = target.as_array().ok_or(JsonFailure::NotContainer {
            expected: "array",
            found: kind_of(target),
        })?;
        let value = &items[position(items, index)?];
        project(value).ok_or(JsonFailure::WrongKind {
            place: Place::Index(index),
            expected,
            found: kind_of(value),
        })
    })
}

/// Writes element `index` of an array. The depth bound is checked at the
/// write, same as [`set_value`].
pub fn set_at(doc: &JsonDocument, index: i64, value: serde_json::Value) -> Outcome<()> {
    doc.with_value_mut(|target| {
        let found = kind_of(target);
        let items = target.as_array_mut().ok_or(JsonFailure::NotContainer {
            expected: "array",
            found,
        })?;
        let slot = position(items, index)?;
        let previous = std::mem::replace(&mut items[slot], value);
        if depth_of(target) > MAX_DEPTH {
            if let Some(items) = target.as_array_mut() {
                items[slot] = previous;
            }
            return Err(JsonFailure::Depth);
        }
        Ok(())
    })
}

/// Duplicates a document into a new payload.
pub fn clone_document(doc: &JsonDocument) -> Outcome<JsonDocument> {
    doc.clone_value().map(JsonDocument::new)
}

/// Moves `child` into a parent with `write`, consuming the child's value on
/// success: a value lives in exactly one place, so there is no aliasing, no
/// cycle can be built, and the depth check sees an inert child.
fn move_child(
    parent: &JsonDocument,
    child: &JsonDocument,
    write: impl FnOnce(serde_json::Value) -> Outcome<()>,
) -> Outcome<()> {
    if std::ptr::eq(parent, child) {
        return Err(JsonFailure::SelfMove);
    }
    let value = child.clone_value()?;
    write(value)?;
    child.clear();
    Ok(())
}

/// `SetJson`: moves `child` into `parent` under `key`.
pub fn move_into(parent: &JsonDocument, key: &str, child: &JsonDocument) -> Outcome<()> {
    move_child(parent, child, |value| set_value(parent, key, value))
}

/// `SetJsonAt`: moves `child` into `parent` at array `index`.
pub fn move_into_at(parent: &JsonDocument, index: i64, child: &JsonDocument) -> Outcome<()> {
    move_child(parent, child, |value| set_at(parent, index, value))
}

/// `AppendJson`: appends `child` onto an array.
pub fn append_moved(parent: &JsonDocument, child: &JsonDocument) -> Outcome<()> {
    move_child(parent, child, |value| append_value(parent, value))
}

/// A fresh document from the member under `key`.
pub fn get_json(doc: &JsonDocument, key: &str) -> Outcome<JsonDocument> {
    get_value(doc, key, "Json", |value| Some(value.clone())).map(JsonDocument::new)
}

/// A fresh document from array element `index`.
pub fn get_json_at(doc: &JsonDocument, index: i64) -> Outcome<JsonDocument> {
    element(doc, index, "Json", |value| Some(value.clone())).map(JsonDocument::new)
}

/// A new, empty object.
#[must_use]
pub fn object() -> JsonDocument {
    JsonDocument::new(serde_json::Value::Object(serde_json::Map::new()))
}

/// A new, empty array.
#[must_use]
pub fn array() -> JsonDocument {
    JsonDocument::new(serde_json::Value::Array(Vec::new()))
}
