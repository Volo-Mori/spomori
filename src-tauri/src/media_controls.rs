#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod impl_mod {
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use souvlaki::{
        MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
        PlatformConfig,
    };
    use spomori_core::domain::{PlaybackStatus, PlayerCommand, Track};
    use spomori_core::engine::PlaybackEngine;
    use spomori_core::ports::MediaControlsPort;

    pub struct SystemMediaControls {
        controls: Mutex<Option<MediaControls>>,
    }

    impl Default for SystemMediaControls {
        fn default() -> Self {
            Self {
                controls: Mutex::new(None),
            }
        }
    }

    impl SystemMediaControls {
        pub fn attach(&self, hwnd: Option<*mut std::ffi::c_void>, engine: Arc<PlaybackEngine>) {
            let config = PlatformConfig {
                dbus_name: "spomori",
                display_name: "Spomori",
                hwnd,
            };
            match MediaControls::new(config) {
                Ok(mut mc) => {
                    let _ = mc.attach(move |ev: MediaControlEvent| match ev {
                        MediaControlEvent::Play => {
                            let _ = engine.dispatch(PlayerCommand::Play);
                        }
                        MediaControlEvent::Pause => {
                            let _ = engine.dispatch(PlayerCommand::Pause);
                        }
                        MediaControlEvent::Toggle => {
                            let _ = engine.dispatch(PlayerCommand::TogglePlayPause);
                        }
                        MediaControlEvent::Next => {
                            let _ = engine.dispatch(PlayerCommand::Next);
                        }
                        MediaControlEvent::Previous => {
                            let _ = engine.dispatch(PlayerCommand::Previous);
                        }
                        MediaControlEvent::SetPosition(MediaPosition(dur)) => {
                            let _ = engine.dispatch(PlayerCommand::Seek {
                                position_ms: dur.as_millis() as u64,
                            });
                        }
                        MediaControlEvent::SetVolume(vol) => {
                            let _ = engine.dispatch(PlayerCommand::SetVolume {
                                volume: vol as f32,
                            });
                        }
                        _ => {}
                    });
                    *self.controls.lock().unwrap() = Some(mc);
                }
                Err(e) => {
                    tracing::warn!("SMTC / MediaControls init skipped: {e:?}");
                }
            }
        }
    }

    impl MediaControlsPort for SystemMediaControls {
        fn set_metadata(&self, track: &Track, cover_local_path: Option<&Path>) {
            let Ok(mut guard) = self.controls.lock() else {
                return;
            };
            let Some(mc) = guard.as_mut() else {
                return;
            };
            let cover_url = cover_local_path
                .map(|p| format!("file:///{}", p.to_string_lossy().replace('\\', "/")))
                .or_else(|| track.artwork_url.clone());
            let _ = mc.set_metadata(MediaMetadata {
                title: Some(&track.title),
                artist: Some(&track.artists_display),
                album: Some(&track.album_name),
                cover_url: cover_url.as_deref(),
                duration: if track.duration_ms > 0 {
                    Some(Duration::from_millis(track.duration_ms))
                } else {
                    None
                },
            });
        }

        fn set_playback(&self, status: PlaybackStatus, position_ms: u64, _duration_ms: u64) {
            let Ok(mut guard) = self.controls.lock() else {
                return;
            };
            let Some(mc) = guard.as_mut() else {
                return;
            };
            let progress = Some(MediaPosition(Duration::from_millis(position_ms)));
            let pb = match status {
                PlaybackStatus::Playing => MediaPlayback::Playing { progress },
                PlaybackStatus::Paused | PlaybackStatus::Buffering => {
                    MediaPlayback::Paused { progress }
                }
                PlaybackStatus::Stopped => MediaPlayback::Stopped,
            };
            let _ = mc.set_playback(pb);
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
mod impl_mod {
    use std::path::Path;
    use std::sync::Arc;
    use spomori_core::domain::{PlaybackStatus, Track};
    use spomori_core::engine::PlaybackEngine;
    use spomori_core::ports::MediaControlsPort;

    #[derive(Default)]
    pub struct SystemMediaControls;

    impl SystemMediaControls {
        #[allow(dead_code)]
        pub fn attach(&self, _hwnd: Option<*mut std::ffi::c_void>, _engine: Arc<PlaybackEngine>) {}
    }

    impl MediaControlsPort for SystemMediaControls {
        fn set_metadata(&self, _track: &Track, _cover_local_path: Option<&Path>) {}
        fn set_playback(&self, _status: PlaybackStatus, _position_ms: u64, _duration_ms: u64) {}
    }
}

pub use impl_mod::SystemMediaControls;
