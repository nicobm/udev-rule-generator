use udev_rule_generator_core::cli;

fn main() {
    udev_rule_generator_core::set_gui_launcher(udev_rule_generator_gui::run);
    std::process::exit(cli::main(None));
}
