#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::{Manager, RunEvent};

mod browser;
mod chat;
mod commands;
mod harness;
mod instance;
mod links;
mod memory;
mod navigation;
mod profile;
mod recording;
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
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(invoke)
        .setup(move |app| {
            let Some(lock) = instance::InstanceLock::try_acquire(&app.path().app_data_dir()?)?
            else {
                eprintln!("{}", instance::duplicate_launch_message());
                app.handle().exit(0);
                return Ok(());
            };
            app.manage(lock);
            bindings.mount_events(app);
            sign_in::initialize(app.handle())?;
            memory::initialize(app.handle())?;
            recording::initialize(app.handle())?;
            chat::initialize(app.handle())?;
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

    // One exit coordinator: the first user exit defers the exit, drains
    // recording on a background task within its budget, and requests the
    // final exit from that task. Later user exits are prevented without
    // spawning a second exiting task.
    let exiting = std::sync::atomic::AtomicBool::new(false);
    builder
        .build(context)
        .expect("The desktop application failed to build")
        .run(move |app, event| {
            if let RunEvent::ExitRequested { code, api, .. } = event
                && code.is_none()
            {
                api.prevent_exit();
                if exiting
                    .compare_exchange(
                        false,
                        true,
                        std::sync::atomic::Ordering::SeqCst,
                        std::sync::atomic::Ordering::SeqCst,
                    )
                    .is_err()
                {
                    return;
                }
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Some(service) =
                        app.try_state::<std::sync::Arc<recording::RecordingService>>()
                    {
                        recording::shutdown_bounded(
                            std::sync::Arc::clone(&*service),
                            recording::SHUTDOWN_BUDGET,
                        )
                        .await;
                    }
                    app.exit(0);
                });
            }
        });
}
