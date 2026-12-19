#![forbid(unsafe_code)]

fn main() {
    std::process::exit(match udev_rule_generator_gui::run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("error: {message}");
            1
        }
    });
}
