use udev_rule_generator_core::{cli, privileged};

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    // Modo interno: el mismo binario hace las operaciones privilegiadas.
    if arguments.first().map(String::as_str) == Some("--helper") {
        std::process::exit(privileged::helper_main(&arguments[1..]));
    }
    std::process::exit(cli::main(Some(arguments)));
}
