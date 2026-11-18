//! Compose the standard distribution's providers and program context.

use bn_interpret_driver::libraries::Providers;
use std::{path::Path, sync::Arc};

/// Register the native ABI distribution and Web provider.
pub fn register(providers: &mut Providers) {
    bn_distribution::register(providers);
    providers.register(
        bn_lib_web::NAME,
        Arc::new(|| Box::new(bn_lib_web::WebProvider::default())),
    );
    providers.register(bn_log::log_library_name(), Arc::new(log_library));
    providers.register(
        bn_lib_crypto::NAME,
        Arc::new(|| Box::new(bn_lib_crypto::CryptoProvider::default())),
    );
    providers.register(
        bn_lib_json::NAME,
        Arc::new(|| Box::new(bn_lib_json::JsonProvider)),
    );
    providers.register(
        bn_lib_compress::NAME,
        Arc::new(|| Box::new(bn_lib_compress::CompressProvider::default())),
    );
    providers.register(
        bn_lib_sqlite::NAME,
        Arc::new(|| Box::new(bn_lib_sqlite::SqliteProvider::default())),
    );
    providers.register(
        bn_lib_data::NAME,
        Arc::new(|| Box::new(bn_lib_data::DataProvider::default())),
    );
    providers.register(
        bn_lib_math::NAME,
        Arc::new(|| Box::new(bn_lib_math::MathProvider)),
    );
    providers.register(
        bn_lib_dispatch::NAME,
        Arc::new(|| Box::new(bn_lib_dispatch::DispatchProvider)),
    );
    providers.register(
        bn_lib_ffi::NAME,
        Arc::new(|| {
            Box::new(bn_lib_ffi::FfiProvider::new(
                bn_interpret_driver::libraries::current_ffi_paths(),
            ))
        }),
    );
}

/// The log library, served by the thunks of its descriptor. A descriptor the
/// host cannot load answers every call with `LIBRARY_PROVIDER_UNAVAILABLE`.
fn log_library() -> Box<dyn bn_interp::provider::Provider> {
    let Ok(table) = bn_ir::binding::BindingTable::parse(bn_log::log_binding_text()) else {
        return Box::new(Unloaded);
    };
    match bn_interp::native_provider::NativeProvider::load(
        bn_log::log_library_name(),
        bn_log::log_binding_path(),
        &table,
        bn_log::library_thunk,
        bn_log::struct_layout,
    ) {
        Ok(provider) => Box::new(provider),
        Err(_) => Box::new(Unloaded),
    }
}

struct Unloaded;

impl bn_interp::provider::Provider for Unloaded {
    fn call(
        &mut self,
        _core: &mut dyn bn_interp::provider::CoreContext,
        _member: &str,
        _arguments: Vec<bn_value::Value>,
        span: bn_source::Span,
    ) -> Result<bn_value::Value, bn_diag::Diagnostic> {
        let name = bn_log::log_library_name();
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
        .map_or(bn_lib_web::ProgramDirectory::None, |path| {
            bn_lib_web::ProgramDirectory::Known(path.to_path_buf())
        });
    bn_lib_web::set_program_directory(directory);
}
