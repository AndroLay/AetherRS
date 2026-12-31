//! The volume of the PC: reading it, and hearing about changes.

use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::implement;
use crate::ids::WM_VOLCHG;
use crate::paths::{co_free, copy_wide};
use crate::prelude::*;
use crate::win::MSG;

/// Called when the volume changes. `#[implement]` keeps the reference count.
#[implement(IAudioEndpointVolumeCallback)]
pub(super) struct VolCb;

impl IAudioEndpointVolumeCallback_Impl for VolCb_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        if pnotify.is_null() {
            return Ok(());
        }
        // SAFETY: a pointer from the audio service; checked for null and read once.
        let (muted, vol) = unsafe { ((*pnotify).bMuted.0 != 0, (*pnotify).fMasterVolume) };
        let msg = MSG.get();
        if !msg.0.is_null() {
            // C 937: PostMessageW(g_msg, WM_VOLCHG, muted ? 1 : 0, lroundf(fMasterVolume * 100.0f))
            let _ = unsafe {
                PostMessageW(
                    Some(msg),
                    WM_VOLCHG,
                    WPARAM(usize::from(muted)),
                    LPARAM((vol * 100.0).round() as isize),
                )
            };
        }
        Ok(())
    }
}

/// The id of the default playback device in use. Empty = none yet.
pub static DEV_ID: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));

/// The callback object. The same one is used for Register and Unregister.
pub static VOL_CB: SyncCell<RefCell<Option<IAudioEndpointVolumeCallback>>> =
    SyncCell::new(RefCell::new(None));

/// The volume callback; made on the first call.
pub(super) fn volume_callback() -> IAudioEndpointVolumeCallback {
    let mut slot = VOL_CB.borrow_mut();
    slot.get_or_insert_with(|| VolCb.into()).clone()
}

/// Copies a wide string with NUL from COM memory (without the NUL). A null pointer gives an empty string.
/// # Safety `p` has to be null or point to a valid wide string with NUL.
pub(super) unsafe fn com_wide_string(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut units: Vec<u16> = Vec::new();
    let mut i = 0usize;
    while *p.add(i) != 0 {
        units.push(*p.add(i));
        i += 1;
    }
    String::from_utf16_lossy(&units)
}

/// takes the callback off the old device, releases it and clears the id. `VOL` and `MUTE` stay as they are.
pub fn volume_detach() {
    let ep = EP_VOL.borrow_mut().take();
    if let Some(ep) = ep {
        let cb = VOL_CB.borrow().clone();
        if let Some(cb) = cb {
            // SAFETY: `ep` and `cb` are live COM objects; the call is synchronous.
            let _ = unsafe { ep.UnregisterControlChangeNotify(&cb) };
        }
        // `ep` is released when it goes out of scope.
    }
    DEV_ID.borrow_mut().clear();
}

/// connects to the default playback device, registers the callback, reads volume and mute.
pub fn volume_attach() {
    let existing = DEV_ENUM.borrow().clone();
    let enumerator = match existing {
        Some(e) => e,
        None => {
            // no enumerator: leave without changing anything.
            let created: windows::core::Result<IMMDeviceEnumerator> = unsafe {
                CoCreateInstance(&MMDeviceEnumerator, None::<&IUnknown>, CLSCTX_INPROC_SERVER)
            };
            match created {
                Ok(e) => {
                    *DEV_ENUM.borrow_mut() = Some(e.clone());
                    e
                }
                Err(_) => return,
            }
        }
    };

    // no default device: release the old one and set VOL to -1.
    let dev: IMMDevice = match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) } {
        Ok(d) => d,
        Err(_) => {
            volume_detach();
            VOL.set(-1);
            return;
        }
    };

    // same id and still connected: nothing changes. A null id counts as None, not as an empty string.
    let id: Option<String> = match unsafe { dev.GetId() } {
        Ok(p) if !p.0.is_null() => {
            // SAFETY: GetId gives a wide string with NUL from CoTaskMemAlloc.
            let s = unsafe { com_wide_string(p.0) };
            co_free(p.0);
            Some(s)
        }
        _ => None,
    };
    if let Some(idv) = id.as_deref() {
        if EP_VOL.borrow().is_some() && DEV_ID.borrow().as_str() == idv {
            return;
        }
    }

    // C 965–967: VolumeDetach; Copy(g_devId, id, 256).
    volume_detach();
    *DEV_ID.borrow_mut() = copy_wide(id.as_deref().unwrap_or(""), 256);

    // Activate; on success register the callback, then read volume and mute. SAFETY: `dev` is an IMMDevice that is
    // valid while this function runs.
    if let Ok(ep) = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_INPROC_SERVER, None) } {
        *EP_VOL.borrow_mut() = Some(ep.clone());
        let cb = volume_callback();
        // the result of Register is not needed.
        let _ = unsafe { ep.RegisterControlChangeNotify(&cb) };
        // 0 and FALSE when reading fails.
        let f = unsafe { ep.GetMasterVolumeLevelScalar() }.unwrap_or(0.0);
        let m = unsafe { ep.GetMute() }.unwrap_or(BOOL(0));
        VOL.set((f * 100.0).round() as i32);
        MUTE.set(m.0 != 0);
    }
    // `dev` is released when it goes out of scope.
}

/// Volume glyph for muted and percentage.
pub fn vol_glyph() -> u16 {
    let v = VOL.get();
    if v < 0 || MUTE.get() {
        return 0xE74F;
    }
    if v == 0 {
        return 0xE992;
    }
    if v < 34 {
        0xE993
    } else if v < 67 {
        0xE994
    } else {
        0xE995
    }
}

pub static DEV_ENUM: SyncCell<RefCell<Option<IMMDeviceEnumerator>>> = SyncCell::new(RefCell::new(None));
/// Sets the volume (0..100); raising it from 0 ends the muting. False = there is no device to ask.
pub fn set_level(v: i32) -> bool {
    // A copy, so that nothing is borrowed during the call, which tells us about the change.
    let ep = EP_VOL.borrow().clone();
    let Some(ep) = ep else { return false };
    let v = v.clamp(0, 100);
    // SAFETY: a COM object owned here; no event context.
    let _ = unsafe { ep.SetMasterVolumeLevelScalar(v as f32 / 100.0, std::ptr::null()) };
    VOL.set(v);
    if MUTE.get() && v > 0 {
        // SAFETY: as above.
        let _ = unsafe { ep.SetMute(false, std::ptr::null()) };
        MUTE.set(false);
    }
    true
}

pub static EP_VOL: SyncCell<RefCell<Option<IAudioEndpointVolume>>> = SyncCell::new(RefCell::new(None));
pub static VOL: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(-1));
pub static MUTE: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));
