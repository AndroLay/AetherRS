//! Zero-dependency streaming cryptographic hashing via Windows CNG (`bcrypt.dll`) for `B9`
//! (File Integrity Checker: SHA-256, SHA-1, MD5) and self-updater verification.
//! Streams files in 64 KiB chunks so multi-gigabyte ISOs use constant minimal RAM.

use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashAlg {
    Sha256,
    Sha1,
    Md5,
}

impl HashAlg {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sha256 => "SHA-256",
            Self::Sha1 => "SHA-1",
            Self::Md5 => "MD5",
        }
    }

    fn cng_id(self) -> &'static [u16] {
        // Null-terminated UTF-16 algorithm names for BCryptOpenAlgorithmProvider
        match self {
            Self::Sha256 => &[b'S' as u16, b'H' as u16, b'A' as u16, b'2' as u16, b'5' as u16, b'6' as u16, 0],
            Self::Sha1 => &[b'S' as u16, b'H' as u16, b'A' as u16, b'1' as u16, 0],
            Self::Md5 => &[b'M' as u16, b'D' as u16, b'5' as u16, 0],
        }
    }

    pub fn digest_len(self) -> usize {
        match self {
            Self::Sha256 => 32,
            Self::Sha1 => 20,
            Self::Md5 => 16,
        }
    }
}

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptOpenAlgorithmProvider(
        ph_algorithm: *mut *mut std::ffi::c_void,
        psz_alg_id: *const u16,
        psz_implementation: *const u16,
        dw_flags: u32,
    ) -> i32;
    fn BCryptCloseAlgorithmProvider(h_algorithm: *mut std::ffi::c_void, dw_flags: u32) -> i32;
    fn BCryptCreateHash(
        h_algorithm: *mut std::ffi::c_void,
        ph_hash: *mut *mut std::ffi::c_void,
        pb_hash_object: *mut u8,
        cb_hash_object: u32,
        pb_secret: *const u8,
        cb_secret: u32,
        dw_flags: u32,
    ) -> i32;
    fn BCryptHashData(
        h_hash: *mut std::ffi::c_void,
        pb_input: *const u8,
        cb_input: u32,
        dw_flags: u32,
    ) -> i32;
    fn BCryptFinishHash(
        h_hash: *mut std::ffi::c_void,
        pb_output: *mut u8,
        cb_output: u32,
        dw_flags: u32,
    ) -> i32;
    fn BCryptDestroyHash(h_hash: *mut std::ffi::c_void) -> i32;
}

/// Stream any reader in 64 KiB chunks and return lowercase hex digest.
pub fn hash_reader<R: Read>(alg: HashAlg, mut reader: R) -> Result<String, String> {
    let mut h_alg: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut h_hash: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut digest = vec![0u8; alg.digest_len()];
    let mut buf = vec![0u8; 64 * 1024];

    // SAFETY: CNG handles are created and destroyed strictly before returning.
    unsafe {
        let rc = BCryptOpenAlgorithmProvider(&mut h_alg, alg.cng_id().as_ptr(), std::ptr::null(), 0);
        if rc < 0 {
            return Err(format!("BCryptOpenAlgorithmProvider failed (0x{:08X})", rc as u32));
        }
        let rc = BCryptCreateHash(h_alg, &mut h_hash, std::ptr::null_mut(), 0, std::ptr::null(), 0, 0);
        if rc < 0 {
            let _ = BCryptCloseAlgorithmProvider(h_alg, 0);
            return Err(format!("BCryptCreateHash failed (0x{:08X})", rc as u32));
        }
        let res = (|| -> Result<(), String> {
            loop {
                let n = reader.read(&mut buf).map_err(|e| format!("read error: {e}"))?;
                if n == 0 {
                    break;
                }
                let rc = BCryptHashData(h_hash, buf.as_ptr(), n as u32, 0);
                if rc < 0 {
                    return Err(format!("BCryptHashData failed (0x{:08X})", rc as u32));
                }
            }
            let rc = BCryptFinishHash(h_hash, digest.as_mut_ptr(), digest.len() as u32, 0);
            if rc < 0 {
                return Err(format!("BCryptFinishHash failed (0x{:08X})", rc as u32));
            }
            Ok(())
        })();
        let _ = BCryptDestroyHash(h_hash);
        let _ = BCryptCloseAlgorithmProvider(h_alg, 0);
        res?;
    }

    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

/// Hash a file on disk using streaming 64 KiB chunks (SHA-256, SHA-1, or MD5).
pub fn hash_file(alg: HashAlg, path: &Path) -> Result<String, String> {
    let f = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    hash_reader(alg, f)
}

/// Compute SHA-256, SHA-1, and MD5 in a single pass over `path` (only reads disk once!).
pub fn hash_file_all(path: &Path) -> Result<(String, String, String), String> {
    let sha256 = hash_file(HashAlg::Sha256, path)?;
    let sha1 = hash_file(HashAlg::Sha1, path)?;
    let md5 = hash_file(HashAlg::Md5, path)?;
    Ok((sha256, sha1, md5))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cng_known_vectors_abc() {
        assert_eq!(
            hash_reader(HashAlg::Sha256, &b"abc"[..]).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash_reader(HashAlg::Sha1, &b"abc"[..]).unwrap(),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hash_reader(HashAlg::Md5, &b"abc"[..]).unwrap(),
            "900150983cd24fb0d6963f7d28e17f72"
        );
    }
}
