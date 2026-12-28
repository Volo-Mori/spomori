use tauri::WebviewWindow;

/// Trims Edge WebView2 renderer RAM when minimized to system tray via
/// `ICoreWebView2_19::SetMemoryUsageTargetLevel(LOW)` and restores `NORMAL` on show.
pub fn set_low_memory_mode(window: &WebviewWindow, low: bool) {
    #[cfg(target_os = "windows")]
    {
        let _ = window.with_webview(move |platform_wv| unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
            };
            use windows_core::Interface;

            if let Ok(core) = platform_wv.controller().CoreWebView2() {
                if let Ok(wv19) = core.cast::<ICoreWebView2_19>() {
                    let level = if low {
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                    } else {
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                    };
                    let _ = wv19.SetMemoryUsageTargetLevel(level);
                }
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, low);
    }
}
