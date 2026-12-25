// Ronin Pocket desktop entry point. Release builds use the GUI subsystem so no console opens; the
// phone builds enter through `ronin_pocket_lib::run` (the mobile entry point).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    ronin_pocket_lib::run();
}
