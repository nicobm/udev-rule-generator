#![forbid(unsafe_code)]

use udev_rule_generator_core::{cli, privileged};

mod install;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().map(String::as_str) == Some("install") {
        if let Err(error) = install::install_user() {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
        return;
    }
    // Modo interno: el mismo binario hace las operaciones privilegiadas.
    if arguments.first().map(String::as_str) == Some("--helper") {
        std::process::exit(privileged::helper_main(&arguments[1..]));
    }
    std::process::exit(cli::main(Some(arguments)));
}
