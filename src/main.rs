use bn_interpret_driver::cli::{Protocols, main as bni};
use std::process::ExitCode;

fn main() -> ExitCode {
    bni(
        concat!("bni ", env!("CARGO_PKG_VERSION")),
        std::env::args().skip(1).collect(),
        Protocols {
            lsp: bn_lsp::run_stdio,
            dap: bn_dap::run_stdio,
            libraries: bn_distribution::register,
        },
    )
}
