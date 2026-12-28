pub const MINI_PLAYER_LABEL: &str = "mini-player";

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod impl_mod {
    use super::MINI_PLAYER_LABEL;
    use tauri::window::Color;
    use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

    /// Toggles the floating frameless always-on-top Mini-Player / Live Lyric Pill.
    /// Destroys the WebView completely when closed so it costs 0 MB RAM when off.
    pub fn toggle_mini_player(app: &AppHandle) -> Result<bool, String> {
        if let Some(existing) = app.get_webview_window(MINI_PLAYER_LABEL) {
            let _ = existing.destroy();
            return Ok(false);
        }

        let url = WebviewUrl::App("index.html".into());
        let _win = WebviewWindowBuilder::new(app, MINI_PLAYER_LABEL, url)
            .title("Spomori Mini")
            .inner_size(368.0, 108.0)
            .background_color(Color(18, 18, 22, 255))
            .initialization_script("window.__SPOMORI_WINDOW__ = 'mini';")
            .decorations(false)
            .always_on_top(true)
            .resizable(false)
            .skip_taskbar(true)
            .center()
            .build()
            .map_err(|e| format!("failed to open mini-player: {e}"))?;

        Ok(true)
    }

    pub fn close_mini_player(app: &AppHandle) {
        if let Some(existing) = app.get_webview_window(MINI_PLAYER_LABEL) {
            let _ = existing.destroy();
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod impl_mod {
    use tauri::AppHandle;

    pub fn toggle_mini_player(_app: &AppHandle) -> Result<bool, String> {
        Ok(false)
    }

    pub fn close_mini_player(_app: &AppHandle) {}
}

pub use impl_mod::{close_mini_player, toggle_mini_player};
