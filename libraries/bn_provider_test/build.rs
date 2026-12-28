// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Emits `every_native_member!`: the list of the native members of every
//! binding, each with its symbol and what its arguments are, for the tests
//! that call them all. A new member enters the list with its binding.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a build script fails fast on a binding it cannot list"
)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

use bn_ir::binding::{AbiType, MemberBinding, NativeBinding, Receiver};
use bn_thunk_build::{FieldType, ModuleSource};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let modules = manifest.join("../../modules/bn");
    println!("cargo:rerun-if-changed={}", modules.display());
    let mut bindings: Vec<PathBuf> = fs::read_dir(&modules)
        .expect("read modules/bn")
        .map(|entry| entry.expect("read an entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "binding")
        })
        .collect();
    bindings.sort();
    let mut code = String::from(
        "/// A `Vec` of every native member of every binding.\n\
         #[macro_export]\nmacro_rules! every_native_member {\n    () => {\n        vec![\n",
    );
    for binding in &bindings {
        library_members(binding, &mut code);
    }
    code.push_str("        ]\n    };\n}\n");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("every_native_member.rs"), code).expect("write the member list");
}

fn library_members(binding: &Path, code: &mut String) {
    let source = binding.with_extension("bn");
    let library = binding
        .file_stem()
        .expect("a library name")
        .to_string_lossy()
        .into_owned();
    let table = bn_thunk_build::read_resolved_table(binding, &source).expect("resolve a binding");
    let checks = bn_thunk_build::provider_signature_checks(binding, &source, "bn_ctx", "")
        .expect("render the signatures");
    let signatures: BTreeMap<&str, &str> = checks
        .lines()
        .filter_map(|line| line.strip_suffix(';')?.rsplit_once(" = ::"))
        .map(|(signature, symbol)| (symbol, signature))
        .collect();
    let module = bn_thunk_build::read_module(&source).expect("parse module declarations");
    for (name, member) in &table.members {
        let MemberBinding::Native(native) = member else {
            continue;
        };
        let signature = signatures
            .get(native.symbol.as_str())
            .expect("a signature for every native member");
        let declaration = module.signature(name).expect("a native declaration");
        let result = name
            .strip_suffix(".CONSTRUCTOR")
            .unwrap_or(&declaration.result);
        let class = result.rsplit('.').next().unwrap_or_default();
        let arguments = arguments(
            name,
            native,
            &declaration.parameters,
            &module,
            class,
            signature,
        );
        let holes = vec!["_"; arguments.len() + 1].join(", ");
        writeln!(
            code,
            "            $crate::hostile::Member::new({library:?}, {name:?}, &[{}], {{\n                \
             let call: unsafe extern \"C\" fn({holes}) -> _ = ::{}::{};\n                call\n            }}),",
            arguments.join(", "),
            table.archive,
            native.symbol,
        )
        .expect("write to a String");
    }
}

/// What each C argument after the context is.
fn arguments(
    name: &str,
    native: &NativeBinding,
    types: &[String],
    module: &ModuleSource,
    result: &str,
    signature: &str,
) -> Vec<String> {
    let kind = |word: &str| format!("$crate::hostile::Kind::{word}");
    let handle = |class: &str| format!("$crate::hostile::Kind::Handle({class:?})");
    let mut found = Vec::new();
    if native.receiver == Receiver::Instance {
        found.push(handle(name.split('.').next().expect("a class")));
    }
    for (at, parameter) in native.parameters.iter().enumerate() {
        let declared = types.get(at).map_or("", String::as_str);
        match parameter {
            AbiType::Int32 | AbiType::Boolean => found.push(kind("Int32")),
            AbiType::Int64 => found.push(kind("Int64")),
            AbiType::Float64 => found.push(kind("Float")),
            AbiType::String | AbiType::Address => {
                let optional = declared.ends_with("OR NULL");
                found.push(kind(if optional { "OptionalText" } else { "Text" }));
            }
            AbiType::Handle => {
                let class = declared.split(" OR ").next().unwrap_or_default();
                found.push(handle(class.rsplit('.').next().unwrap_or_default()));
            }
            AbiType::Endpoint | AbiType::Cidr => {
                found.extend([kind("Address"), kind("Int32")]);
            }
            AbiType::Callback => {
                for part in ["Callback", "Pointer", "CallbackDrop", "Pointer", "Count"] {
                    found.push(kind(part));
                }
            }
            AbiType::Vector | AbiType::Region => {
                let element = declared
                    .trim_start_matches("POINTER TO ")
                    .split('[')
                    .next()
                    .unwrap_or_default();
                found.push(format!("$crate::hostile::Kind::Elements({element:?})"));
                found.extend([kind("Length"), kind("ElementCode")]);
            }
            AbiType::Struct => {
                let name = declared.rsplit('.').next().unwrap_or_default();
                let definition = module.struct_def(name).expect("a STRUCT of the module");
                found.extend(definition.fields.iter().map(|field| {
                    kind(match field.kind {
                        FieldType::String => "Text",
                        FieldType::Int64 => "Int64",
                    })
                }));
            }
            AbiType::Bytes => {
                panic!("{name}: say here what the arguments of this parameter are")
            }
        }
    }
    // The rest are the out-slots, which only the C signature shows.
    let (parameters, _) = signature
        .split_once("fn(")
        .and_then(|(_, rest)| rest.rsplit_once(')'))
        .expect("a parameter list");
    let slots = parameters.split(", ").skip(1 + found.len());
    found.extend(slots.map(|slot| {
        if slot == "*mut u64" {
            return format!("$crate::hostile::Kind::OutHandle({result:?})");
        }
        kind(match slot {
            "*mut *mut ::std::ffi::c_char" => "OutText",
            "*mut u8" => "OutFlag",
            "*mut i32" | "*mut i64" | "*mut f64" => "OutValue",
            other => panic!("{name}: say here what the out-slot {other} is"),
        })
    }));
    found
}
