//! Interactive REPL composed with the standard library distribution.

fn main() -> std::process::ExitCode {
    bn_interpret_driver::libraries::compose(bnstandardlibs::register);
    bn_interpret_driver::libraries::configure_program_hook(bnstandardlibs::program_entry);
    bnr::cli::main(
        bn_interpret_driver::BNR_VERSION,
        std::env::args().skip(1).collect(),
    )
}
