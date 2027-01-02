//! Reading and saving files without changing anything the user didn't change: encodings, line endings,
//! attributes and links are kept. Text inside the editor always uses `\n`.

use std::path::{Path, PathBuf};

use windows::Win32::Globalization::{MultiByteToWideChar, WideCharToMultiByte, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// System code page (CP_ACP), used for files that are not valid UTF-8 or UTF-16.
    Ansi,
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 with BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Ansi => "ANSI",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Eol {
    Crlf,
    Lf,
    Cr,
}

impl Eol {
    pub fn label(self) -> &'static str {
        match self {
            Eol::Crlf => "CRLF",
            Eol::Lf => "LF",
            Eol::Cr => "CR",
        }
    }
}

/// Open a file as text with `\n` line endings.
pub fn read(path: &Path) -> std::io::Result<(String, Encoding, Eol)> {
    let (text, enc, eol) = decode_bytes(&std::fs::read(path)?);
    Ok((text.replace("\r\n", "\n"), enc, eol))
}

/// Save text with `\n` line endings. Returns the encoding used: ANSI becomes UTF-8 when it cannot hold the text.
pub fn write(path: &Path, text: &str, enc: Encoding, eol: Eol) -> std::io::Result<Encoding> {
    let (bytes, used) = encode_text(&text.replace('\n', "\r\n"), enc, eol);
    write_atomic(path, &bytes)?;
    Ok(used)
}

/// Decodes file bytes. Bytes are never replaced silently: anything that is not valid
/// UTF-8 or UTF-16 is read as ANSI, which saves back to the same bytes.
fn decode_bytes(raw: &[u8]) -> (String, Encoding, Eol) {
    let utf16 = |body: &[u8], be: bool| -> Option<String> {
        if body.len() % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16(&units).ok()
    };
    let decoded = if let Some(body) = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        std::str::from_utf8(body).ok().map(|s| (s.to_string(), Encoding::Utf8Bom))
    } else if let Some(body) = raw.strip_prefix(&[0xFF, 0xFE]) {
        utf16(body, false).map(|s| (s, Encoding::Utf16Le))
    } else if let Some(body) = raw.strip_prefix(&[0xFE, 0xFF]) {
        utf16(body, true).map(|s| (s, Encoding::Utf16Be))
    } else {
        std::str::from_utf8(raw).ok().map(|s| (s.to_string(), Encoding::Utf8))
    };
    let (decoded, enc) = decoded.unwrap_or_else(|| (ansi_to_string(raw), Encoding::Ansi));
    // The dominant line ending is kept on save; minority line endings are normalized to it.
    let (mut crlf, mut lf, mut cr) = (0usize, 0usize, 0usize);
    let bytes = decoded.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            if i > 0 && bytes[i - 1] == b'\r' { crlf += 1 } else { lf += 1 }
        } else if b == b'\r' && bytes.get(i + 1) != Some(&b'\n') {
            cr += 1;
        }
    }
    // Ties go to CRLF, the Windows default; files with no line breaks are saved as CRLF.
    let eol = if crlf >= lf && crlf >= cr {
        Eol::Crlf
    } else if lf >= cr {
        Eol::Lf
    } else {
        Eol::Cr
    };
    // Normalize to \r\n for Win32 EDIT.
    let norm = decoded.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n");
    (norm, enc, eol)
}

fn ansi_to_string(raw: &[u8]) -> String {
    if raw.is_empty() {
        return String::new();
    }
    // Each byte yields at most one UTF-16 unit, so a buffer of raw.len() is enough.
    let mut wide = vec![0u16; raw.len()];
    let n = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), raw, Some(&mut wide)) };
    if n <= 0 {
        return String::from_utf8_lossy(raw).into_owned();
    }
    String::from_utf16_lossy(&wide[..n as usize])
}

/// Returns None when a character has no ANSI form, so the caller can keep the text intact.
fn ansi_from_str(text: &str) -> Option<Vec<u8>> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    if wide.is_empty() {
        return Some(Vec::new());
    }
    let mut out = vec![0u8; wide.len() * 2];
    let mut used = windows::core::BOOL(0);
    let n = unsafe {
        WideCharToMultiByte(CP_ACP, 0, &wide, Some(&mut out), windows::core::PCSTR::null(), Some(&mut used as *mut windows::core::BOOL))
    };
    if n <= 0 || used.0 != 0 {
        return None;
    }
    out.truncate(n as usize);
    Some(out)
}

/// Encodes the text for saving and returns the encoding actually used. ANSI falls back to
/// UTF-8 when the text has characters that ANSI cannot hold.
fn encode_text(text_crlf: &str, enc: Encoding, eol: Eol) -> (Vec<u8>, Encoding) {
    let normalized = match eol {
        Eol::Crlf => text_crlf.to_string(),
        Eol::Lf => text_crlf.replace("\r\n", "\n"),
        Eol::Cr => text_crlf.replace("\r\n", "\r"),
    };
    let utf16 = |bom: [u8; 2], be: bool| {
        let mut out = bom.to_vec();
        for u in normalized.encode_utf16() {
            out.extend_from_slice(&if be { u.to_be_bytes() } else { u.to_le_bytes() });
        }
        out
    };
    match enc {
        Encoding::Utf8 => (normalized.clone().into_bytes(), Encoding::Utf8),
        Encoding::Utf8Bom => {
            let mut out = vec![0xEF, 0xBB, 0xBF];
            out.extend_from_slice(normalized.as_bytes());
            (out, Encoding::Utf8Bom)
        }
        Encoding::Utf16Le => (utf16([0xFF, 0xFE], false), Encoding::Utf16Le),
        Encoding::Utf16Be => (utf16([0xFE, 0xFF], true), Encoding::Utf16Be),
        Encoding::Ansi => match ansi_from_str(&normalized) {
            Some(bytes) => (bytes, Encoding::Ansi),
            None => (normalized.clone().into_bytes(), Encoding::Utf8),
        },
    }
}

/// Saves through a temporary file in the same folder and swaps it in with ReplaceFileW, which keeps
/// the target's attributes, ACLs and alternate streams. Symlinks are resolved first so the link keeps
/// pointing at the same file. A file with other hard links is written in place, because a swap would
/// leave the other links on the old content. If the swap is refused (read-only folder, network share)
/// the file is also written in place. The temp file never outlives the call.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let target = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path)?,
        _ => path.to_path_buf(),
    };
    if !target.exists() || hard_link_count(&target) > 1 {
        return std::fs::write(&target, bytes);
    }
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(format!(".tmp-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let tmp = PathBuf::from(tmp);
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        // Only a folder that refuses new files justifies writing in place. On a full disk that would
        // empty the original first and then fail.
        if e.kind() != std::io::ErrorKind::PermissionDenied {
            return Err(e);
        }
        return std::fs::write(&target, bytes);
    }
    let swapped = replace_file(&target, &tmp);
    if let Err(e) = swapped {
        let _ = std::fs::remove_file(&tmp);
        // Never truncate the existing file on ReplaceFileW failure (e.g. lock/AV/disk error):
        // return the error so the user's original document stays intact.
        return Err(e);
    }
    Ok(())
}

fn replace_file(target: &Path, replacement: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(std::iter::once(0)).collect() };
    let t = wide(target);
    let r = wide(replacement);
    unsafe {
        windows::Win32::Storage::FileSystem::ReplaceFileW(
            windows::core::PCWSTR(t.as_ptr()),
            windows::core::PCWSTR(r.as_ptr()),
            windows::core::PCWSTR::null(),
            windows::Win32::Storage::FileSystem::REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    }
    .map_err(std::io::Error::other)
}

/// Number of directory entries pointing at the file; 1 when it cannot be read.
fn hard_link_count(path: &Path) -> u32 {
    use std::os::windows::io::AsRawHandle;
    let Ok(file) = std::fs::File::open(path) else { return 1 };
    let mut info = windows::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION::default();
    let handle = windows::Win32::Foundation::HANDLE(file.as_raw_handle());
    match unsafe { windows::Win32::Storage::FileSystem::GetFileInformationByHandle(handle, &mut info) } {
        Ok(()) => info.nNumberOfLinks,
        Err(_) => 1,
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
