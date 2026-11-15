use bn_interpret_driver::cli::{Protocols, main as bni};
use std::process::ExitCode;

fn main() -> ExitCode {
    bni(
        bn_interpret_driver::BNI_VERSION,
        std::env::args().skip(1).collect(),
        Protocols {
            lsp: bn_lsp::run_stdio,
            dap: bn_dap::run_stdio,
            libraries: bnstandardlibs::register,
            program_entry: bnstandardlibs::program_entry,
        },
    )
}
