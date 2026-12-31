//! The names of the printers, for the panel.



#[repr(C)]
struct PrinterInfo4W {
    p_printer_name: *const u16,
    p_server_name: *const u16,
    attributes: u32,
}

#[link(name = "winspool")]
extern "system" {
    fn EnumPrintersW(
        flags: u32,
        name: *const u16,
        level: u32,
        p_printer_enum: *mut u8,
        cb_buf: u32,
        pcb_needed: *mut u32,
        pc_returned: *mut u32,
    ) -> i32;
}

pub fn list_printers() -> Vec<String> {
    let flags = 0x0000_0002 | 0x0000_0004; // PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS
    let mut needed: u32 = 0;
    let mut returned: u32 = 0;
    unsafe {
        EnumPrintersW(flags, std::ptr::null(), 4, std::ptr::null_mut(), 0, &mut needed, &mut returned);
    }
    if needed == 0 || needed > 262_144 {
        return Vec::new();
    }
    let mut buf = vec![0u8; needed as usize];
    let ok = unsafe {
        EnumPrintersW(flags, std::ptr::null(), 4, buf.as_mut_ptr(), needed, &mut needed, &mut returned)
    };
    if ok == 0 || returned == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let ptr = buf.as_ptr() as *const PrinterInfo4W;
    for i in 0..(returned as usize).min(16) {
        // SAFETY: Windows wrote `returned` entries at the start of `buf`.
        let info = unsafe { &*ptr.add(i) };
        if !info.p_printer_name.is_null() {
            let mut len = 0usize;
            // SAFETY: a wide text inside the same buffer.
            unsafe {
                while len < 128 && *info.p_printer_name.add(len) != 0 {
                    len += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(info.p_printer_name, len));
                if !s.is_empty() {
                    out.push(s);
                }
            }
        }
    }
    out
}
