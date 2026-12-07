fn main() {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    // Igual que `gui/main.py`: el binario de la GUI puede actuar como CLI.
    if arguments.iter().any(|argument| argument == "--cli") {
        arguments.retain(|argument| argument != "--cli");
        udev_rule_generator_core::set_gui_launcher(udev_rule_generator_gui::run);
        std::process::exit(udev_rule_generator_core::cli::main(Some(arguments)));
    }
    std::process::exit(match udev_rule_generator_gui::run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("error: {message}");
            1
        }
    });
}
