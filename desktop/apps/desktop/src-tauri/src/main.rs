#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

fn main() {
    let context = tauri::generate_context!();
    let builder = tauri::Builder::default().invoke_handler(commands::bindings().invoke_handler());

    #[cfg(feature = "e2e")]
    let builder = {
        assert_eq!(context.config().identifier, "com.thezone.arca.desktop.e2e");
        let port = std::env::var("TAURI_WEBDRIVER_PORT")
            .ok()
            .and_then(|value| value.parse::<std::num::NonZeroU16>().ok())
            .expect("Launch the instrumented build using the WebdriverIO service");
        builder
            .plugin(tauri_plugin_wdio::init())
            .plugin(tauri_plugin_wdio_webdriver::init_with_port(port.get()))
    };

    builder
        .run(context)
        .expect("The desktop application failed to run");
}
