//! Compose the standard distribution's providers.
//!
//! The standard libraries are isolated providers: `bni` loads their shared
//! objects from its native home, as `bnc --dynamic-libraries` executables do,
//! and nothing links them into the interpreter.

use bn_interpret_driver::libraries::Providers;

/// Registers the native libraries linked into the interpreter.
pub fn register(providers: &mut Providers) {
    bn_distribution::register(providers);
}
