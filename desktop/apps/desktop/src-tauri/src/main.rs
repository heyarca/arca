#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::Manager;

mod browser;
mod commands;
mod instance;
mod links;
mod navigation;
mod profile;
mod relay;
#[cfg(feature = "e2e")]
mod security;
mod sign_in;

fn main() {
    #[cfg(not(feature = "e2e"))]
    let context = tauri::generate_context!();
    #[cfg(feature = "e2e")]
    let mut context = tauri::generate_context!();
    let bindings = commands::bindings();
    let invoke = bindings.invoke_handler();
    #[cfg(feature = "e2e")]
    let invoke = security::wrap(invoke);
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(main) = app.get_webview_window("main") {
                let _ = main.set_focus();
            }
        }))
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(invoke)
        .setup(move |app| {
            app.manage(instance::InstanceLock::acquire(
                &app.path().app_data_dir()?,
            )?);
            bindings.mount_events(app);
            sign_in::initialize(app.handle())?;
            navigation::create_main_window(app.handle())?;
            Ok(())
        });

    #[cfg(feature = "e2e")]
    let builder = {
        assert_eq!(context.config().identifier, "com.thezone.arca.desktop.e2e");
        let port = std::env::var("TAURI_WEBDRIVER_PORT")
            .ok()
            .and_then(|value| value.parse::<std::num::NonZeroU16>().ok())
            .expect("Launch the instrumented build using the WebdriverIO service");
        let observer = security::Observer::for_main(&mut context)
            .expect("Could not inspect the packaged authority");
        builder
            .manage(observer)
            .plugin(tauri_plugin_wdio::init())
            .plugin(tauri_plugin_wdio_webdriver::init_with_port(port.get()))
    };

    builder
        .run(context)
        .expect("The desktop application failed to run");
}
