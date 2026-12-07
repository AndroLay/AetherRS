// ---------------------------------------------------------------- volume (C 920â€“978)

/// Callback perubahan volume (C `VolCb`, 926â€“940). Refcount dikelola `#[implement]`;
/// C memakai nilai palsu (AddRef 2, Release 1).
#[implement(IAudioEndpointVolumeCallback)]
struct VolCb;

impl IAudioEndpointVolumeCallback_Impl for VolCb_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        if pnotify.is_null() {
            return Ok(());
        }
        // SAFETY: pointer dari audio service; sudah dicek null, dibaca sekali.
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

/// `g_devId` (C 944): id endpoint render default yang terpasang. Kosong = belum terpasang.
pub static DEV_ID: SyncCell<RefCell<String>> = SyncCell::new(RefCell::new(String::new()));

/// `g_volCb` (C 941): objek callback. Objek yang sama dipakai untuk Register dan Unregister.
pub static VOL_CB: SyncCell<RefCell<Option<IAudioEndpointVolumeCallback>>> =
    SyncCell::new(RefCell::new(None));

/// Ambil callback volume; dibuat sekali pada pemanggilan pertama (pengganti `static VolCb g_volCb`).
fn volume_callback() -> IAudioEndpointVolumeCallback {
    let mut slot = VOL_CB.borrow_mut();
    slot.get_or_insert_with(|| VolCb.into()).clone()
}

/// Salin string wide ber-NUL dari memori COM ke `String` (NUL tidak ikut). Pointer null â†’ kosong.
///
/// # Safety
/// `p` harus null atau menunjuk string wide ber-NUL yang valid.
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


/// `VolumeDetach` (C 948â€“952): lepas callback dari endpoint lama, lalu lepas endpoint dan kosongkan id.
/// `VOL` dan `MUTE` tidak diubah, sama seperti C.
pub fn volume_detach() {
    let ep = EP_VOL.borrow_mut().take();
    if let Some(ep) = ep {
        let cb = VOL_CB.borrow().clone();
        if let Some(cb) = cb {
            // SAFETY: `ep` dan `cb` objek COM yang hidup; pemanggilan sinkron.
            let _ = unsafe { ep.UnregisterControlChangeNotify(&cb) };
        }
        // Saat `ep` keluar dari scope = SafeRelease (C 950).
    }
    DEV_ID.borrow_mut().clear();
}

/// `VolumeAttach` (C 954â€“978): pasang endpoint render default, daftarkan callback, baca volume dan mute.
pub fn volume_attach() {
    let existing = DEV_ENUM.borrow().clone();
    let enumerator = match existing {
        Some(e) => e,
        None => {
            // C 956â€“959: gagal membuat enumerator â†’ keluar tanpa mengubah state lain.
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

    // C 961: GetDefaultAudioEndpoint(eRender, eConsole) gagal â†’ lepas dan VOL = -1.
    let dev: IMMDevice = match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) } {
        Ok(d) => d,
        Err(_) => {
            volume_detach();
            VOL.set(-1);
            return;
        }
    };

    // C 962â€“964: GetId; id sama dan endpoint masih terpasang â†’ tidak ada yang diubah.
    // Id null (GetId gagal) diperlakukan sebagai None, bukan string kosong.
    let id: Option<String> = match unsafe { dev.GetId() } {
        Ok(p) if !p.0.is_null() => {
            // SAFETY: GetId mengembalikan string wide ber-NUL dari CoTaskMemAlloc.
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

    // C 965â€“967: VolumeDetach; Copy(g_devId, id, 256).
    volume_detach();
    *DEV_ID.borrow_mut() = copy_wide(id.as_deref().unwrap_or(""), 256);

    // C 968â€“976: Activate; bila sukses, daftarkan callback lalu baca volume dan mute.
    // SAFETY: `dev` adalah IMMDevice yang valid selama fungsi ini berjalan.
    if let Ok(ep) = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_INPROC_SERVER, None) } {
        *EP_VOL.borrow_mut() = Some(ep.clone());
        let cb = volume_callback();
        // C 969: hasil Register diabaikan, seperti C.
        let _ = unsafe { ep.RegisterControlChangeNotify(&cb) };
        // C 970â€“975: nilai default 0 dan FALSE bila pembacaan gagal, seperti C.
        let f = unsafe { ep.GetMasterVolumeLevelScalar() }.unwrap_or(0.0);
        let m = unsafe { ep.GetMute() }.unwrap_or(BOOL(0));
        VOL.set((f * 100.0).round() as i32);
        MUTE.set(m.0 != 0);
    }
    // C 977: dev->Release() terjadi saat `dev` keluar dari scope.
}

// ---------------------------------------------------------------------------
// Jaringan (C 979â€“1064): status LAN dan Wi-Fi lewat official windows 0.61 IpHelper API.
// ---------------------------------------------------------------------------

/// Antrean Wi-Fi: 100 bila ada adaptor Wi-Fi, 0 bila tidak (C: g_wifiQ, 981). Dibaca C2.
pub static WIFI_Q: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
/// Adaptor Wi-Fi aktif dengan gateway (C: g_netWifi, 982). Tidak ada padanan di state.rs; dimiliki C1.
pub static NET_WIFI_OK: SyncCell<Cell<bool>> = SyncCell::new(Cell::new(false));

/// Callback NotifyIpInterfaceChange: kirim WM_NETCHG ke jendela utama (C: NetChanged, 991â€“994).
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

/// Daftarkan notifikasi perubahan IP (C: NetInit, 996â€“999). Hasil tidak diperiksa, seperti C.
pub fn net_init() {
    let mut h = HANDLE(std::ptr::null_mut());
    let _ = unsafe {
        NotifyIpInterfaceChange(AF_UNSPEC, Some(net_changed), None, false, &mut h)
    };
    NET_NOTIFY.set(h);
}

/// Baca adaptor jaringan dan perbarui status (C: NetUpdate, 1001â€“1064). Mengembalikan true bila ada perubahan.
/// ethDesc tidak ikut dibandingkan, sama seperti C.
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
        // Buffer adaptor: Vec<u64> menjamin alignment 8. Gagal alokasi = break, seperti `if (!buf) break;`.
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


