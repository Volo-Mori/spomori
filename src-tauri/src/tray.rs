#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod impl_mod {
    use std::sync::Arc;

    use spomori_core::domain::PlayerCommand;
    use spomori_core::SpomoriRuntime;
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use tauri::{AppHandle, Manager};

    use crate::webview_mem;

    pub fn setup_tray(app: &AppHandle, runtime: Arc<SpomoriRuntime>) -> tauri::Result<()> {
        let show = MenuItem::with_id(app, "show", "Show Spomori", true, None::<&str>)?;
        let mini = MenuItem::with_id(app, "mini", "Toggle Mini-Player", true, None::<&str>)?;
        let toggle = MenuItem::with_id(app, "toggle", "Play / Pause", true, None::<&str>)?;
        let next = MenuItem::with_id(app, "next", "Next Track", true, None::<&str>)?;
        let prev = MenuItem::with_id(app, "prev", "Previous Track", true, None::<&str>)?;
        let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

        let menu = Menu::with_items(app, &[&show, &mini, &toggle, &next, &prev, &quit])?;
        let rt_menu = runtime.clone();

        let mut builder = TrayIconBuilder::new()
            .menu(&menu)
            .tooltip("Spomori")
            .on_menu_event(move |app, event| match event.id.as_ref() {
                "show" => show_main_window(app),
                "mini" => {
                    let _ = crate::mini_player::toggle_mini_player(app);
                }
                "toggle" => {
                    let _ = rt_menu.engine.dispatch(PlayerCommand::TogglePlayPause);
                }
                "next" => {
                    let _ = rt_menu.engine.dispatch(PlayerCommand::Next);
                }
                "prev" => {
                    let _ = rt_menu.engine.dispatch(PlayerCommand::Previous);
                }
                "quit" => {
                    app.exit(0);
                }
                _ => {}
            })
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    show_main_window(tray.app_handle());
                }
            });

        if let Some(icon) = app.default_window_icon() {
            builder = builder.icon(icon.clone());
        }
        builder.build(app)?;
        Ok(())
    }

    pub fn show_main_window(app: &AppHandle) {
        if let Some(win) = app.get_webview_window("main") {
            webview_mem::set_low_memory_mode(&win, false);
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod impl_mod {
    use std::sync::Arc;
    use spomori_core::SpomoriRuntime;
    use tauri::AppHandle;

    pub fn setup_tray(_app: &AppHandle, _runtime: Arc<SpomoriRuntime>) -> tauri::Result<()> {
        Ok(())
    }

    #[allow(dead_code)]
    pub fn show_main_window(_app: &AppHandle) {}
}

#[allow(unused_imports)]
pub use impl_mod::{setup_tray, show_main_window};
