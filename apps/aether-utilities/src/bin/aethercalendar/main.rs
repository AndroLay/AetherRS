#![windows_subsystem = "windows"]

fn main() {
    aether_utilities::crash::install_crash_hook("aethercalendar");
    aether_utilities::text_edit::install();
    aether_utilities::lang::start();
    std::process::exit(aether_utilities::calendar::run());
}
