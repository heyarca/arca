#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

fn main() {
    tauri::Builder::default()
        .invoke_handler(commands::bindings().invoke_handler())
        .run(tauri::generate_context!())
        .expect("The desktop application failed to run");
}
