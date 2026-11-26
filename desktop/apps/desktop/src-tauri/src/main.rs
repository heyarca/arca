#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod links;
mod profile;
mod relay;
mod sign_in;

fn main() {
    let context = tauri::generate_context!();
    let bindings = commands::bindings();
    let builder = tauri::Builder::default()
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(bindings.invoke_handler())
        .setup(move |app| {
            bindings.mount_events(app);
            sign_in::initialize(app.handle())
        });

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
