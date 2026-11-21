//! Compose the standard distribution's providers and program context.

use bn_interpret_driver::libraries::Providers;
use std::{path::Path, sync::Arc};

/// Register the native ABI distribution.
pub fn register(providers: &mut Providers) {
    bn_distribution::register(providers);
    providers.register(bn_web::LIBRARY_NAME, Arc::new(web_library));
    providers.register(bn_log::log_library_name(), Arc::new(log_library));
    providers.register(bn_crypto::LIBRARY_NAME, Arc::new(crypto_library));
    providers.register(bn_json::LIBRARY_NAME, Arc::new(json_library));
    providers.register(bn_compress::LIBRARY_NAME, Arc::new(compress_library));
    providers.register(bn_sqlite::LIBRARY_NAME, Arc::new(sqlite_library));
    providers.register(bn_data::LIBRARY_NAME, Arc::new(data_library));
    providers.register(bn_math::LIBRARY_NAME, Arc::new(math_library));
    providers.register(bn_dispatch::LIBRARY_NAME, Arc::new(dispatch_library));
    providers.register(bn_ffi::LIBRARY_NAME, Arc::new(ffi_library));
}

/// The log library, served by the thunks of its descriptor.
fn log_library() -> Box<dyn bn_interp::provider::Provider> {
    native_library(
        bn_log::log_library_name(),
        bn_log::log_binding_path(),
        bn_log::log_binding_text(),
        bn_log::library_thunk,
        bn_log::struct_layout,
    )
}

/// BNData, served by the thunks of its descriptor.
fn data_library() -> Box<dyn bn_interp::provider::Provider> {
    native_library(
        bn_data::LIBRARY_NAME,
        bn_data::BINDING_PATH,
        bn_data::BINDING_TEXT,
        bn_data::thunks::library_thunk,
        bn_data::thunks::struct_layout,
    )
}

/// BNJson, served by the thunks of its descriptor.
fn json_library() -> Box<dyn bn_interp::provider::Provider> {
    native_library(
        bn_json::LIBRARY_NAME,
        bn_json::BINDING_PATH,
        bn_json::BINDING_TEXT,
        bn_json::thunks::library_thunk,
        bn_json::thunks::struct_layout,
    )
}

/// BNCompress, served by the thunks of its descriptor.
fn compress_library() -> Box<dyn bn_interp::provider::Provider> {
    native_library(
        bn_compress::LIBRARY_NAME,
        bn_compress::BINDING_PATH,
        bn_compress::BINDING_TEXT,
        bn_compress::thunks::library_thunk,
        bn_compress::thunks::struct_layout,
    )
}

/// BNMath, served by the thunks of its descriptor.
fn math_library() -> Box<dyn bn_interp::provider::Provider> {
    native_library(
        bn_math::LIBRARY_NAME,
        bn_math::BINDING_PATH,
        bn_math::BINDING_TEXT,
        bn_math::thunks::library_thunk,
        bn_math::thunks::struct_layout,
    )
}

/// BNSqlite, served by the thunks of its descriptor.
fn sqlite_library() -> Box<dyn bn_interp::provider::Provider> {
    native_library(
        bn_sqlite::LIBRARY_NAME,
        bn_sqlite::BINDING_PATH,
        bn_sqlite::BINDING_TEXT,
        bn_sqlite::thunks::library_thunk,
        bn_sqlite::thunks::struct_layout,
    )
}

/// BNDispatch, served by the thunks of its descriptor.
fn dispatch_library() -> Box<dyn bn_interp::provider::Provider> {
    native_library(
        bn_dispatch::LIBRARY_NAME,
        bn_dispatch::BINDING_PATH,
        bn_dispatch::BINDING_TEXT,
        bn_dispatch::thunks::library_thunk,
        bn_dispatch::thunks::struct_layout,
    )
}

/// BNCrypto, served by the thunks of its descriptor.
fn crypto_library() -> Box<dyn bn_interp::provider::Provider> {
    native_library(
        bn_crypto::LIBRARY_NAME,
        bn_crypto::BINDING_PATH,
        bn_crypto::BINDING_TEXT,
        bn_crypto::thunks::library_thunk,
        bn_crypto::thunks::struct_layout,
    )
}

/// BNFfi, served by the thunks of its descriptor.
fn ffi_library() -> Box<dyn bn_interp::provider::Provider> {
    bn_ffi::set_search_paths(bn_interpret_driver::libraries::current_ffi_paths());
    native_library(
        bn_ffi::LIBRARY_NAME,
        bn_ffi::BINDING_PATH,
        bn_ffi::BINDING_TEXT,
        bn_ffi::thunks::library_thunk,
        bn_ffi::thunks::struct_layout,
    )
}

/// BNWeb, served by the thunks of its descriptor.
fn web_library() -> Box<dyn bn_interp::provider::Provider> {
    native_library(
        bn_web::LIBRARY_NAME,
        bn_web::BINDING_PATH,
        bn_web::BINDING_TEXT,
        bn_web::thunks::library_thunk,
        bn_web::thunks::struct_layout,
    )
}

/// A library served by thunks. A descriptor or thunk the host cannot load
/// answers every call with `LIBRARY_PROVIDER_UNAVAILABLE`.
fn native_library(
    name: &'static str,
    path: &'static str,
    descriptor: &'static str,
    thunks: bn_interp::native_provider::ThunkLookup,
    fields: bn_interp::native_provider::FieldLookup,
) -> Box<dyn bn_interp::provider::Provider> {
    let Ok(table) = bn_ir::binding::BindingTable::parse(descriptor) else {
        return Box::new(Unloaded { name });
    };
    match bn_interp::native_provider::NativeProvider::load(name, path, &table, thunks, fields) {
        Ok(provider) => Box::new(provider),
        Err(_) => Box::new(Unloaded { name }),
    }
}

struct Unloaded {
    name: &'static str,
}

impl bn_interp::provider::Provider for Unloaded {
    fn call(
        &mut self,
        _core: &mut dyn bn_interp::provider::CoreContext,
        _member: &str,
        _arguments: Vec<bn_value::Value>,
        span: bn_source::Span,
    ) -> Result<bn_value::Value, bn_diag::Diagnostic> {
        let name = self.name;
        Err(bn_interp::runtime_error(
            bn_diag::DiagId::LIBRARY_PROVIDER_UNAVAILABLE,
            bn_catalog::fill("modules", "msg.provider_unavailable", &[("name", &name)]),
            span,
        ))
    }
}

/// Set the program directory used by the Web trust-root contract.
pub fn program_entry(entry: Option<&Path>) {
    let directory = entry
        .filter(|path| path.is_file())
        .and_then(Path::parent)
        .map_or(bn_web::tls_roots::ProgramDirectory::None, |path| {
            bn_web::tls_roots::ProgramDirectory::Known(path.to_path_buf())
        });
    bn_web::tls_roots::set_program_directory(directory);
}
