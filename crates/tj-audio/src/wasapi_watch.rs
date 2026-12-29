//! Windows WASAPI default render endpoint watcher via COM `IMMNotificationClient`.
//!
//! Runs in a dedicated MTA thread and strictly does non-blocking `try_send` inside COM callbacks
//! to avoid RPC deadlocks. Non-Windows targets compile to a harmless no-op.

/// Signal emitted whenever Windows default render endpoint or any render endpoint changes.
#[derive(Debug, Clone)]
pub enum DeviceEvent {
    DefaultChanged { device_id: String },
    RenderEndpointChanged { device_id: String },
}

#[cfg(windows)]
mod imp {
    use std::sync::Mutex;
    use std::thread::{self, JoinHandle};

    use crossbeam_channel::{bounded, Sender};
    use windows::core::{implement, Result as WinResult, PCWSTR};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
        IMMNotificationClient_Impl, MMDeviceEnumerator, DEVICE_STATE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };

    use super::DeviceEvent;

    fn pcwstr_to_string(id: &PCWSTR) -> Option<String> {
        if id.is_null() {
            return None;
        }
        // SAFETY: Caller guarantees a non-null `PCWSTR` points to a valid null-terminated
        // UTF-16 string for the duration of the COM callback.
        unsafe { id.to_string().ok() }
    }

    unsafe fn query_default_render_id(enumerator: &IMMDeviceEnumerator) -> Option<String> {
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()?;
        let id = device.GetId().ok()?;
        if id.is_null() {
            return None;
        }
        let result = id.to_string().ok();
        CoTaskMemFree(Some(id.0.cast()));
        result
    }

    #[implement(IMMNotificationClient)]
    struct NotificationClient {
        tx: Sender<DeviceEvent>,
        default_render_id: Mutex<Option<String>>,
    }

    impl IMMNotificationClient_Impl for NotificationClient_Impl {
        fn OnDeviceStateChanged(
            &self,
            pwstrdeviceid: &PCWSTR,
            _dwnewstate: DEVICE_STATE,
        ) -> WinResult<()> {
            let Some(id) = pcwstr_to_string(pwstrdeviceid) else {
                return Ok(());
            };
            let matches_default = self
                .default_render_id
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_deref()
                == Some(id.as_str());
            let ev = if matches_default {
                DeviceEvent::DefaultChanged { device_id: id }
            } else {
                // Non-default endpoint transitions (e.g. VB-CABLE enable/disable) let T3 recover
                // virtual-mic broadcast without disrupting local speaker playback.
                DeviceEvent::RenderEndpointChanged { device_id: id }
            };
            let _ = self.tx.try_send(ev);
            Ok(())
        }

        fn OnDeviceAdded(&self, pwstrdeviceid: &PCWSTR) -> WinResult<()> {
            if let Some(id) = pcwstr_to_string(pwstrdeviceid) {
                let _ = self
                    .tx
                    .try_send(DeviceEvent::RenderEndpointChanged { device_id: id });
            }
            Ok(())
        }

        fn OnDeviceRemoved(&self, pwstrdeviceid: &PCWSTR) -> WinResult<()> {
            let Some(id) = pcwstr_to_string(pwstrdeviceid) else {
                return Ok(());
            };
            let removed_default = {
                let mut cur = self
                    .default_render_id
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if cur.as_deref() == Some(id.as_str()) {
                    *cur = None;
                    true
                } else {
                    false
                }
            };
            let ev = if removed_default {
                DeviceEvent::DefaultChanged { device_id: id }
            } else {
                DeviceEvent::RenderEndpointChanged { device_id: id }
            };
            let _ = self.tx.try_send(ev);
            Ok(())
        }

        fn OnDefaultDeviceChanged(
            &self,
            flow: EDataFlow,
            role: ERole,
            pwstrdefaultdeviceid: &PCWSTR,
        ) -> WinResult<()> {
            if flow != eRender || role != eConsole {
                return Ok(());
            }
            let new_id = pcwstr_to_string(pwstrdefaultdeviceid);
            let changed = {
                let mut cur = self
                    .default_render_id
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if *cur != new_id {
                    *cur = new_id.clone();
                    true
                } else {
                    false
                }
            };
            if changed {
                let _ = self.tx.try_send(DeviceEvent::DefaultChanged {
                    device_id: new_id.unwrap_or_default(),
                });
            }
            Ok(())
        }

        fn OnPropertyValueChanged(
            &self,
            _pwstrdeviceid: &PCWSTR,
            _key: &PROPERTYKEY,
        ) -> WinResult<()> {
            Ok(())
        }
    }

    pub struct WasapiWatcher {
        stop_tx: Option<Sender<()>>,
        thread: Option<JoinHandle<()>>,
    }

    impl WasapiWatcher {
        pub fn start(event_tx: Sender<DeviceEvent>) -> Option<Self> {
            let (stop_tx, stop_rx) = bounded::<()>(1);
            let thread = thread::Builder::new()
                .name("tj-wasapi-watch".to_string())
                .spawn(move || {
                    // SAFETY: Dedicated watcher thread initializes COM as MTA, registers our
                    // non-blocking notification client, waits for shutdown, then unregisters
                    // before calling `CoUninitialize`.
                    unsafe {
                        let com_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
                        if com_hr.is_err() {
                            tracing::warn!(?com_hr, "CoInitializeEx(MTA) failed; WASAPI hot-watch disabled");
                            return;
                        }

                        let enumerator: WinResult<IMMDeviceEnumerator> =
                            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL);
                        match enumerator {
                            Ok(enumerator) => {
                                let initial_id = query_default_render_id(&enumerator);
                                let client: IMMNotificationClient = NotificationClient {
                                    tx: event_tx,
                                    default_render_id: Mutex::new(initial_id),
                                }
                                .into();
                                if let Err(err) =
                                    enumerator.RegisterEndpointNotificationCallback(&client)
                                {
                                    tracing::warn!(%err, "RegisterEndpointNotificationCallback failed");
                                } else {
                                    tracing::debug!("WASAPI IMMNotificationClient registered");
                                    let _ = stop_rx.recv();
                                    let _ =
                                        enumerator.UnregisterEndpointNotificationCallback(&client);
                                    tracing::debug!("WASAPI IMMNotificationClient unregistered");
                                }
                            }
                            Err(err) => {
                                tracing::warn!(%err, "failed to create MMDeviceEnumerator");
                            }
                        }

                        CoUninitialize();
                    }
                })
                .ok()?;

            Some(Self {
                stop_tx: Some(stop_tx),
                thread: Some(thread),
            })
        }

        pub fn stop(&mut self) {
            if let Some(tx) = self.stop_tx.take() {
                let _ = tx.try_send(());
            }
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }

    impl Drop for WasapiWatcher {
        fn drop(&mut self) {
            self.stop();
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use crossbeam_channel::Sender;

    use super::DeviceEvent;

    pub struct WasapiWatcher;

    impl WasapiWatcher {
        pub fn start(_event_tx: Sender<DeviceEvent>) -> Option<Self> {
            None
        }

        pub fn stop(&mut self) {}
    }
}

pub use imp::WasapiWatcher;
