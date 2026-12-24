// ---------------------------------------------------------------- volume

/// Called when the volume changes. `#[implement]` keeps the reference count.
#[implement(IAudioEndpointVolumeCallback)]
struct VolCb;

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
fn volume_callback() -> IAudioEndpointVolumeCallback {
    let mut slot = VOL_CB.borrow_mut();
    slot.get_or_insert_with(|| VolCb.into()).clone()
}

/// Copies a wide string with NUL from COM memory (without the NUL). A null pointer gives an empty string.
/// # Safety `p` has to be null or point to a valid wide string with NUL.
unsafe fn com_wide_string(p: *const u16) -> String {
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

// ---------------------------------------------------------------------------
// Network: the state of LAN and Wi-Fi through the IP Helper API.
// ---------------------------------------------------------------------------

/// Wi-Fi quality: 100 with a Wi-Fi adapter, 0 without one.
pub static WIFI_Q: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// There is an active Wi-Fi adapter with a gateway.
pub static NET_WIFI_OK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// NotifyIpInterfaceChange callback: sends WM_NETCHG to the main window.
unsafe extern "system" fn net_changed(
    _ctx: *const c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    let h = MSG.get();
    if !h.0.is_null() {
        let _ = unsafe { PostMessageW(Some(h), WM_NETCHG, WPARAM(0), LPARAM(0)) };
    }
}

/// Asks for a message when an IP address changes.
pub fn net_init() {
    let mut h = HANDLE(std::ptr::null_mut());
    let _ = unsafe {
        NotifyIpInterfaceChange(AF_UNSPEC, Some(net_changed), None, false, &mut h)
    };
    NET_NOTIFY.set(h);
}

/// Reads the network adapters and updates the state. True when something changed (the cable's description is not
/// compared).
pub fn net_update() -> bool {
    let mut has_eth = false;
    let mut has_wifi = false;
    let mut wifi_name = String::new();
    let mut eth_name = String::new();
    let mut eth_desc = String::new();
    let mut eth_ip = String::new();
    let mut eth_speed: u32 = 0;
    let mut sz: u32 = 16384;
    for _ in 0..2 {
        // Buffer for the adapters: a Vec<u64> gives the 8-byte alignment. Stop when there is no memory.
        let words = (sz as usize).div_ceil(8);
        let mut buf: Vec<u64> = Vec::new();
        if buf.try_reserve_exact(words).is_err() {
            break;
        }
        buf.resize(words, 0);
        let head = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        let flags = GET_ADAPTERS_ADDRESSES_FLAGS(
            GAA_FLAG_INCLUDE_GATEWAYS.0
                | GAA_FLAG_SKIP_ANYCAST.0
                | GAA_FLAG_SKIP_MULTICAST.0
                | GAA_FLAG_SKIP_DNS_SERVER.0,
        );
        let r = unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(head), &mut sz) };
        if r == NO_ERROR.0 {
            let mut a = head;
            while !a.is_null() {
                let ad = unsafe { &*a };
                a = ad.Next;
                if ad.OperStatus != IfOperStatusUp || ad.FirstGatewayAddress.is_null() {
                    continue;
                }
                if ad.IfType == IF_TYPE_ETHERNET_CSMACD {
                    has_eth = true;
                    if eth_name.is_empty() {
                        eth_name = copy_wide(&unsafe { from_pcwstr(ad.FriendlyName.0) }, 64);
                    }
                    if eth_desc.is_empty() {
                        eth_desc = copy_wide(&unsafe { from_pcwstr(ad.Description.0) }, 128);
                    }
                    if eth_speed == 0 && ad.TransmitLinkSpeed > 0 {
                        eth_speed = (ad.TransmitLinkSpeed / 1_000_000) as u32;
                    }
                    if eth_ip.is_empty() {
                        let mut u = ad.FirstUnicastAddress;
                        while !u.is_null() {
                            let ua = unsafe { &*u };
                            u = ua.Next;
                            let sa = ua.Address.lpSockaddr;
                            if !sa.is_null() && unsafe { (*sa).sa_family } == AF_INET {
                                let sin = sa as *const SOCKADDR_IN;
                                let base = unsafe { std::ptr::addr_of!((*sin).sin_addr) }.cast::<u8>();
                                let b = unsafe { std::slice::from_raw_parts(base, 4) };
                                eth_ip = copy_wide(
                                    &format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]),
                                    48,
                                );
                                break;
                            }
                        }
                    }
                } else if ad.IfType == IF_TYPE_IEEE80211 {
                    has_wifi = true;
                    if wifi_name.is_empty() {
                        wifi_name = copy_wide(&unsafe { from_pcwstr(ad.FriendlyName.0) }, 64);
                    }
                }
            }
        }
        if r != ERROR_BUFFER_OVERFLOW.0 {
            break;
        }
    }

    let net = if has_eth && has_wifi {
        NET_BOTH
    } else if has_eth {
        NET_ETH
    } else if has_wifi {
        NET_WIFI
    } else {
        NET_NONE
    };
    let ch = net != NET.get()
        || has_eth != NET_ETH_OK.get()
        || has_wifi != NET_WIFI_OK.get()
        || wifi_name != *SSID.borrow()
        || eth_name != *ETH_NAME.borrow()
        || eth_ip != *ETH_IP.borrow()
        || eth_speed != ETH_SPEED.get();

    NET.set(net);
    NET_ETH_OK.set(has_eth);
    NET_WIFI_OK.set(has_wifi);
    WIFI_Q.set(if has_wifi { 100 } else { 0 });
    *SSID.borrow_mut() = wifi_name;
    *ETH_NAME.borrow_mut() = eth_name;
    *ETH_DESC.borrow_mut() = eth_desc;
    *ETH_IP.borrow_mut() = eth_ip;
    ETH_SPEED.set(eth_speed);
    ch
}


