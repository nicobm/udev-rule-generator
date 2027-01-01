#![forbid(unsafe_code)]

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().map(String::as_str) == Some("--helper") {
        std::process::exit(udev_rule_generator_core::privileged::helper_main(
            &arguments[1..],
        ));
    }
    if arguments.first().map(String::as_str) == Some("--helper-write-sysfs") {
        std::process::exit(
            udev_rule_generator_core::privileged::helper_write_sysfs_main(&arguments[1..]),
        );
    }
    std::process::exit(match udev_rule_generator_gui::run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("error: {message}");
            1
        }
    });
}
