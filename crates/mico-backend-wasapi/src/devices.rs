//! Reads the active audio endpoints, the defaults, and how many apps record Mico Mic.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_FriendlyName, PKEY_DeviceInterface_FriendlyName,
};
use windows::Win32::Devices::Properties::DEVPKEY_Device_EnumeratorName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole,
    IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, IMMEndpoint,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eAll, eCapture,
    eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{HSTRING, Interface, PCWSTR, implement};

use crate::plan::{Endpoint, Flow, Snapshot};

/// The endpoint enumerator (one per backend thread; COM must be up).
pub fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    // SAFETY: COM is initialised on this thread by the caller.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

#[implement(IMMNotificationClient)]
struct EndpointChanged(Arc<AtomicBool>);

impl EndpointChanged_Impl {
    fn notify(&self) -> windows::core::Result<()> {
        // Windows can call this on a COM worker. Keep it nonblocking and coalesce bursts.
        self.0.store(true, Ordering::Release);
        Ok(())
    }
}

impl IMMNotificationClient_Impl for EndpointChanged_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        self.notify()
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        self.notify()
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        self.notify()
    }
    fn OnDefaultDeviceChanged(
        &self,
        _: EDataFlow,
        _: ERole,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        self.notify()
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        self.notify()
    }
}

pub struct DeviceChanges {
    enumerator: IMMDeviceEnumerator,
    callback: IMMNotificationClient,
    changed: Arc<AtomicBool>,
}

impl DeviceChanges {
    pub fn register(enumerator: &IMMDeviceEnumerator) -> windows::core::Result<Self> {
        let changed = Arc::new(AtomicBool::new(true));
        let callback: IMMNotificationClient = EndpointChanged(changed.clone()).into();
        // SAFETY: we keep the callback alive until it is unregistered on the backend COM thread.
        unsafe { enumerator.RegisterEndpointNotificationCallback(&callback)? };
        Ok(Self {
            enumerator: enumerator.clone(),
            callback,
            changed,
        })
    }

    pub fn refresh(&self) {
        self.changed.store(true, Ordering::Release);
    }

    pub fn take(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }
}

impl Drop for DeviceChanges {
    fn drop(&mut self) {
        // SAFETY: matches register on the backend thread, while the callback is still alive.
        let _ = unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.callback)
        };
    }
}

fn id_of(d: &IMMDevice) -> Option<String> {
    // SAFETY: GetId allocates the string with CoTaskMemAlloc; it is copied, then freed.
    unsafe {
        let p = d.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn property(d: &IMMDevice, key: &PROPERTYKEY) -> String {
    // SAFETY: reading one property of a live device.
    unsafe {
        d.OpenPropertyStore(STGM_READ)
            .and_then(|s| s.GetValue(key))
            .map(|v| v.to_string())
            .unwrap_or_default()
    }
}

fn device_kind(d: &IMMDevice) -> mico_backend::DeviceKind {
    use mico_backend::DeviceKind;
    use windows::Win32::Media::Audio::{
        DigitalAudioDisplayDevice, EndpointFormFactor, Headphones, Headset, Microphone,
        PKEY_AudioEndpoint_FormFactor, Speakers,
    };
    let factor = property(d, &PKEY_AudioEndpoint_FormFactor)
        .parse::<i32>()
        .ok()
        .map(EndpointFormFactor);
    if factor == Some(Headphones) || factor == Some(Headset) {
        DeviceKind::Headphones
    } else if factor == Some(Speakers) {
        DeviceKind::Speakers
    } else if factor == Some(Microphone) {
        DeviceKind::Microphone
    } else if factor == Some(DigitalAudioDisplayDevice) {
        DeviceKind::Display
    } else {
        DeviceKind::Unknown
    }
}

fn endpoint(d: &IMMDevice) -> Option<Endpoint> {
    let flow = match d.cast::<IMMEndpoint>().ok().and_then(|e| {
        // SAFETY: a live endpoint.
        unsafe { e.GetDataFlow() }.ok()
    })? {
        f if f == eCapture => Flow::Capture,
        f if f == eRender => Flow::Render,
        _ => return None,
    };
    let enumerator_key = PROPERTYKEY {
        fmtid: DEVPKEY_Device_EnumeratorName.fmtid,
        pid: DEVPKEY_Device_EnumeratorName.pid,
    };
    Some(Endpoint {
        id: id_of(d)?,
        kind: device_kind(d),
        name: property(d, &PKEY_Device_FriendlyName),
        flow,
        enumerator: property(d, &enumerator_key),
        adapter: property(d, &PKEY_DeviceInterface_FriendlyName),
    })
}

/// Count and label recording sessions from the same WASAPI snapshot.
pub fn recording(e: &IMMDeviceEnumerator, id: &str) -> (u32, Vec<String>) {
    let mut count = 0;
    let mut names = Vec::new();
    // SAFETY: the COM objects belong to the backend thread.
    unsafe {
        let Ok(device) = e.GetDevice(&HSTRING::from(id)) else {
            return (count, names);
        };
        let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return (count, names);
        };
        let Ok(sessions) = manager.GetSessionEnumerator() else {
            return (count, names);
        };
        for i in 0..sessions.GetCount().unwrap_or(0) {
            let Some(s) = sessions
                .GetSession(i)
                .ok()
                .and_then(|s| s.cast::<IAudioSessionControl2>().ok())
            else {
                continue;
            };
            if s.GetState().is_ok_and(|st| st == AudioSessionStateActive)
                && let Ok(pid) = s.GetProcessId()
                && pid != std::process::id()
            {
                count += 1;
                if let Ok(name) = s.GetDisplayName() {
                    let value = name.to_string().unwrap_or_default();
                    // SAFETY: IAudioSessionControl allocates the returned string with CoTaskMem.
                    CoTaskMemFree(Some(name.as_ptr().cast()));
                    if !value.trim().is_empty() {
                        names.push(value);
                        continue;
                    }
                }
                // Most shared-mode audio clients leave the session name blank.
                names.push(
                    crate::apps::exe_path(pid)
                        .and_then(|p| p.file_stem().map(|n| n.to_string_lossy().into_owned()))
                        .unwrap_or_else(|| format!("Process {pid}")),
                );
            }
        }
    }
    names.sort();
    names.dedup();
    (count, names)
}

/// Reads the endpoints now.
pub fn snapshot(e: &IMMDeviceEnumerator) -> Snapshot {
    let mut endpoints = Vec::new();
    // SAFETY: COM calls on live objects; every result is checked.
    unsafe {
        if let Ok(all) = e.EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE) {
            for i in 0..all.GetCount().unwrap_or(0) {
                if let Some(ep) = all.Item(i).ok().as_ref().and_then(endpoint) {
                    endpoints.push(ep);
                }
            }
        }
    }
    let default = |flow| {
        // SAFETY: as above.
        unsafe { e.GetDefaultAudioEndpoint(flow, eConsole) }
            .ok()
            .as_ref()
            .and_then(id_of)
    };
    Snapshot {
        endpoints,
        default_capture: default(eCapture),
        default_render: default(eRender),
        consumers: 0,
    }
}

/// Windows can promote the newly attached USB speaker to the system default.
/// Remember each playback role separately. Never change a capture default.
pub struct PlaybackDefaults {
    roles: Vec<(ERole, String)>,
    until: std::time::Instant,
}

impl PlaybackDefaults {
    pub fn remember(e: &IMMDeviceEnumerator) -> Self {
        use windows::Win32::Media::Audio::{eCommunications, eMultimedia};
        let roles = [eConsole, eMultimedia, eCommunications]
            .into_iter()
            .filter_map(|role| {
                // SAFETY: the backend thread owns the live COM enumerator.
                let device = unsafe { e.GetDefaultAudioEndpoint(eRender, role) }.ok()?;
                let ep = endpoint(&device)?;
                (!ep.is_own()).then_some((role, ep.id))
            })
            .collect();
        Self {
            roles,
            until: std::time::Instant::now() + std::time::Duration::from_secs(20),
        }
    }

    pub fn restore(&mut self, e: &IMMDeviceEnumerator, snapshot: &Snapshot) {
        if std::time::Instant::now() > self.until {
            return;
        }
        let Some(sink) = snapshot.own(Flow::Render) else {
            return;
        };
        self.roles.retain(|(role, previous)| {
            // SAFETY: COM is initialised on this thread.
            let current = unsafe { e.GetDefaultAudioEndpoint(eRender, *role) }
                .ok().as_ref().and_then(id_of);
            if current.as_ref() != Some(&sink.id) {
                // Respect a switch to a different physical output during setup.
                return current.is_none() || current.as_ref() == Some(previous);
            }
            if !snapshot.endpoints.iter().any(|d| d.id == *previous && !d.is_own()) {
                return true;
            }
            match crate::policy::restore_playback(previous, *role) {
                Ok(()) => tracing::info!(role = role.0, device = %previous, "restored playback after USB attachment"),
                Err(error) => tracing::warn!(%error, "cannot restore default playback device"),
            }
            false
        });
    }
}
