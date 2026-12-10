//! Active playback devices and Windows' default output. Called on the UI thread after COM initialization.
#![allow(non_snake_case)]
use std::ffi::c_void;
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::{DEVICE_STATE_ACTIVE, Endpoints::IAudioEndpointVolume, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCommunications, eConsole, eMultimedia, eRender},
        System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ},
    },
    core::{GUID, HRESULT, PCWSTR},
};

pub struct Device {
    pub id: String,
    pub name: String,
    pub default: bool,
}

fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn id(device: &IMMDevice) -> windows::core::Result<String> {
    unsafe {
        let ptr = device.GetId()?;
        let value = ptr.to_string();
        CoTaskMemFree(Some(ptr.0.cast()));
        Ok(value?)
    }
}

pub fn devices() -> Vec<Device> {
    unsafe {
        let Ok(en) = enumerator() else { return vec![] };
        let current = en.GetDefaultAudioEndpoint(eRender, eConsole).ok().and_then(|d| id(&d).ok());
        let Ok(list) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return vec![] };
        (0..list.GetCount().unwrap_or(0)).filter_map(|i| {
            let device = list.Item(i).ok()?;
            let id = id(&device).ok()?;
            let name = device.OpenPropertyStore(STGM_READ).ok()
                .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName).ok())
                .map(|v| v.to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| id.clone());
            Some(Device { default: current.as_ref() == Some(&id), id, name })
        }).collect()
    }
}

/// Look up the current default every time: a live old endpoint can remain valid after Windows switches outputs.
pub fn endpoint() -> Option<IAudioEndpointVolume> {
    unsafe { enumerator().ok()?.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.Activate(CLSCTX_ALL, None).ok() }
}

// PolicyConfigClient is the Windows COM API used by default-device switchers. The preceding methods preserve its vtable.
#[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: windows::core::IUnknown {
    fn GetMixFormat(&self, dev: PCWSTR, fmt: *mut *mut c_void) -> HRESULT;
    fn GetDeviceFormat(&self, dev: PCWSTR, default: i32, fmt: *mut *mut c_void) -> HRESULT;
    fn ResetDeviceFormat(&self, dev: PCWSTR) -> HRESULT;
    fn SetDeviceFormat(&self, dev: PCWSTR, a: *mut c_void, b: *mut c_void) -> HRESULT;
    fn GetProcessingPeriod(&self, dev: PCWSTR, default: i32, a: *mut i64, b: *mut i64) -> HRESULT;
    fn SetProcessingPeriod(&self, dev: PCWSTR, a: *mut i64) -> HRESULT;
    fn GetShareMode(&self, dev: PCWSTR, m: *mut c_void) -> HRESULT;
    fn SetShareMode(&self, dev: PCWSTR, m: *mut c_void) -> HRESULT;
    fn GetPropertyValue(&self, dev: PCWSTR, fx: i32, key: *const c_void, v: *mut c_void) -> HRESULT;
    fn SetPropertyValue(&self, dev: PCWSTR, fx: i32, key: *const c_void, v: *mut c_void) -> HRESULT;
    fn SetDefaultEndpoint(&self, dev: PCWSTR, role: i32) -> HRESULT;
    fn SetEndpointVisibility(&self, dev: PCWSTR, visible: i32) -> HRESULT;
}

pub fn set_default(id: &str) -> windows::core::Result<()> {
    unsafe {
        let pc: IPolicyConfig = CoCreateInstance(&GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9), None, CLSCTX_ALL)?;
        let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
        for role in [eConsole, eMultimedia, eCommunications] {
            pc.SetDefaultEndpoint(PCWSTR(id.as_ptr()), role.0).ok()?;
        }
        Ok(())
    }
}
