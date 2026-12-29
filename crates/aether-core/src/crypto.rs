//! Native Windows CNG (`bcrypt.dll`) ECDSA P-256 + SHA-256 signing & verification (0 external crates).
//!
//! Supports dual-key rotation (`k1` active release/catalog key + `k2` offline backup key),
//! anti-downgrade `published_at` monotonic checks, and native CNG key generation without OpenSSL.

use std::ffi::c_void;

use crate::base64;

/// Magic header for `BCRYPT_ECCPUBLIC_BLOB` (`ECDSA_P256`): `'ECS1'` (`0x31534345`).
const BCRYPT_ECDSA_PUBLIC_P256_MAGIC: u32 = 0x3153_4345;
/// Magic header for `BCRYPT_ECCPRIVATE_BLOB` (`ECDSA_P256`): `'ECS2'` (`0x32534345`).
const BCRYPT_ECDSA_PRIVATE_P256_MAGIC: u32 = 0x3253_4345;

/// UTF-16 NUL-terminated CNG algorithm/blob identifiers.
const ALG_ECDSA_P256: &[u16] = &[
    b'E' as u16, b'C' as u16, b'D' as u16, b'S' as u16, b'A' as u16, b'_' as u16,
    b'P' as u16, b'2' as u16, b'5' as u16, b'6' as u16, 0,
];
const ALG_SHA256: &[u16] = &[b'S' as u16, b'H' as u16, b'A' as u16, b'2' as u16, b'5' as u16, b'6' as u16, 0];
const BLOB_ECCPUBLIC: &[u16] = &[
    b'E' as u16, b'C' as u16, b'C' as u16, b'P' as u16, b'U' as u16, b'B' as u16, b'L' as u16,
    b'I' as u16, b'C' as u16, b'B' as u16, b'L' as u16, b'O' as u16, b'B' as u16, 0,
];
const BLOB_ECCPRIVATE: &[u16] = &[
    b'E' as u16, b'C' as u16, b'C' as u16, b'P' as u16, b'R' as u16, b'I' as u16, b'V' as u16,
    b'A' as u16, b'T' as u16, b'E' as u16, b'B' as u16, b'L' as u16, b'O' as u16, b'B' as u16, 0,
];

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptOpenAlgorithmProvider(
        ph_alg: *mut *mut c_void,
        psz_alg_id: *const u16,
        psz_impl: *const u16,
        dw_flags: u32,
    ) -> i32;
    fn BCryptCloseAlgorithmProvider(h_alg: *mut c_void, dw_flags: u32) -> i32;
    fn BCryptCreateHash(
        h_alg: *mut c_void,
        ph_hash: *mut *mut c_void,
        pb_hash_obj: *mut u8,
        cb_hash_obj: u32,
        pb_secret: *const u8,
        cb_secret: u32,
        dw_flags: u32,
    ) -> i32;
    fn BCryptHashData(h_hash: *mut c_void, pb_input: *const u8, cb_input: u32, dw_flags: u32) -> i32;
    fn BCryptFinishHash(h_hash: *mut c_void, pb_output: *mut u8, cb_output: u32, dw_flags: u32) -> i32;
    fn BCryptDestroyHash(h_hash: *mut c_void) -> i32;

    fn BCryptGenerateKeyPair(h_alg: *mut c_void, ph_key: *mut *mut c_void, dw_length: u32, dw_flags: u32) -> i32;
    fn BCryptFinalizeKeyPair(h_key: *mut c_void, dw_flags: u32) -> i32;
    fn BCryptDestroyKey(h_key: *mut c_void) -> i32;
    fn BCryptExportKey(
        h_key: *mut c_void,
        h_export_key: *mut c_void,
        psz_blob_type: *const u16,
        pb_output: *mut u8,
        cb_output: u32,
        pcb_result: *mut u32,
        dw_flags: u32,
    ) -> i32;
    fn BCryptImportKeyPair(
        h_alg: *mut c_void,
        h_import_key: *mut c_void,
        psz_blob_type: *const u16,
        ph_key: *mut *mut c_void,
        pb_input: *const u8,
        cb_input: u32,
        dw_flags: u32,
    ) -> i32;
    fn BCryptSignHash(
        h_key: *mut c_void,
        p_padding_info: *const c_void,
        pb_input: *const u8,
        cb_input: u32,
        pb_output: *mut u8,
        cb_output: u32,
        pcb_result: *mut u32,
        dw_flags: u32,
    ) -> i32;
    fn BCryptVerifySignature(
        h_key: *mut c_void,
        p_padding_info: *const c_void,
        pb_hash: *const u8,
        cb_hash: u32,
        pb_signature: *const u8,
        cb_signature: u32,
        dw_flags: u32,
    ) -> i32;
}

struct AlgHandle(*mut c_void);
impl AlgHandle {
    fn open(id: &[u16]) -> Result<Self, String> {
        let mut h = std::ptr::null_mut();
        // SAFETY: `id` is NUL-terminated UTF-16.
        let rc = unsafe { BCryptOpenAlgorithmProvider(&mut h, id.as_ptr(), std::ptr::null(), 0) };
        if rc < 0 {
            return Err(format!("BCryptOpenAlgorithmProvider failed (0x{:08X})", rc as u32));
        }
        Ok(Self(h))
    }
}
impl Drop for AlgHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: owned CNG algorithm handle.
            let _ = unsafe { BCryptCloseAlgorithmProvider(self.0, 0) };
        }
    }
}

struct KeyHandle(*mut c_void);
impl Drop for KeyHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: owned CNG key handle.
            let _ = unsafe { BCryptDestroyKey(self.0) };
        }
    }
}

/// Embedded public key slot for dual-key rotation (`k1` active GitHub Actions key, `k2` offline backup).
#[derive(Clone, Copy, Debug)]
pub struct TrustedKey {
    pub key_id: &'static str,
    /// 64-byte raw P-256 public point `X || Y` encoded as 128 hex chars (empty when compiled without release pubkey).
    pub pub_xy_hex: &'static str,
}

/// Dual P-256 public keys. Release CI may override via `AETHER_PUBKEY_K1_HEX` / `AETHER_PUBKEY_K2_HEX` at build time.
pub const TRUSTED_KEYS: &[TrustedKey] = &[
    TrustedKey {
        key_id: "k1",
        pub_xy_hex: match option_env!("AETHER_PUBKEY_K1_HEX") {
            Some(v) => v,
            None => "",
        },
    },
    TrustedKey {
        key_id: "k2",
        pub_xy_hex: match option_env!("AETHER_PUBKEY_K2_HEX") {
            Some(v) => v,
            None => "",
        },
    },
];

/// Returns true if at least one embedded production public key (`k1` or `k2`) is configured.
pub fn has_embedded_keys() -> bool {
    TRUSTED_KEYS.iter().any(|k| decode_hex_64(k.pub_xy_hex).is_ok())
}

/// Compute raw 32-byte SHA-256 digest via Windows CNG.
pub fn sha256_bytes(data: &[u8]) -> Result<[u8; 32], String> {
    let alg = AlgHandle::open(ALG_SHA256)?;
    let mut h_hash = std::ptr::null_mut();
    let mut digest = [0u8; 32];
    // SAFETY: CNG hash lifecycle strictly bounded in this function.
    unsafe {
        let rc = BCryptCreateHash(alg.0, &mut h_hash, std::ptr::null_mut(), 0, std::ptr::null(), 0, 0);
        if rc < 0 {
            return Err(format!("BCryptCreateHash failed (0x{:08X})", rc as u32));
        }
        let res = (|| -> Result<(), String> {
            let rc = BCryptHashData(h_hash, data.as_ptr(), data.len() as u32, 0);
            if rc < 0 {
                return Err(format!("BCryptHashData failed (0x{:08X})", rc as u32));
            }
            let rc = BCryptFinishHash(h_hash, digest.as_mut_ptr(), 32, 0);
            if rc < 0 {
                return Err(format!("BCryptFinishHash failed (0x{:08X})", rc as u32));
            }
            Ok(())
        })();
        let _ = BCryptDestroyHash(h_hash);
        res?;
    }
    Ok(digest)
}

pub fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn decode_hex_64(hex: &str) -> Result<[u8; 64], String> {
    let h = hex.trim();
    if h.len() != 128 {
        return Err(format!("expected 128 hex chars for P-256 pubkey, got {}", h.len()));
    }
    let mut out = [0u8; 64];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&h[i * 2..i * 2 + 2], 16)
            .map_err(|_| "invalid hex in P-256 public key".to_string())?;
    }
    Ok(out)
}

/// Generated native Windows CNG ECDSA P-256 keypair (zero OpenSSL).
#[derive(Clone, Debug)]
pub struct GeneratedKeyPair {
    /// 64-byte public point `X || Y` as 128 lowercase hex characters (safe to embed in `TRUSTED_KEYS`).
    pub pub_xy_hex: String,
    /// Full `BCRYPT_ECCPRIVATE_BLOB` (104 bytes) encoded as Base64 (store ONLY in GitHub Secret / offline vault).
    pub priv_blob_b64: String,
}

/// Generate a fresh ECDSA P-256 keypair using Windows CNG (`BCryptGenerateKeyPair`).
pub fn generate_p256_keypair() -> Result<GeneratedKeyPair, String> {
    let alg = AlgHandle::open(ALG_ECDSA_P256)?;
    let mut raw_key = std::ptr::null_mut();
    // SAFETY: CNG keypair generation and export with queried buffer sizes.
    unsafe {
        let rc = BCryptGenerateKeyPair(alg.0, &mut raw_key, 256, 0);
        if rc < 0 {
            return Err(format!("BCryptGenerateKeyPair failed (0x{:08X})", rc as u32));
        }
        let key = KeyHandle(raw_key);
        let rc = BCryptFinalizeKeyPair(key.0, 0);
        if rc < 0 {
            return Err(format!("BCryptFinalizeKeyPair failed (0x{:08X})", rc as u32));
        }
        let mut pub_len = 0u32;
        let rc = BCryptExportKey(key.0, std::ptr::null_mut(), BLOB_ECCPUBLIC.as_ptr(), std::ptr::null_mut(), 0, &mut pub_len, 0);
        if rc < 0 || pub_len != 72 {
            return Err(format!("BCryptExportKey(pub size) failed (0x{:08X}, len={pub_len})", rc as u32));
        }
        let mut pub_blob = vec![0u8; pub_len as usize];
        let rc = BCryptExportKey(key.0, std::ptr::null_mut(), BLOB_ECCPUBLIC.as_ptr(), pub_blob.as_mut_ptr(), pub_len, &mut pub_len, 0);
        if rc < 0 {
            return Err(format!("BCryptExportKey(pub) failed (0x{:08X})", rc as u32));
        }
        let mut priv_len = 0u32;
        let rc = BCryptExportKey(key.0, std::ptr::null_mut(), BLOB_ECCPRIVATE.as_ptr(), std::ptr::null_mut(), 0, &mut priv_len, 0);
        if rc < 0 || priv_len != 104 {
            return Err(format!("BCryptExportKey(priv size) failed (0x{:08X}, len={priv_len})", rc as u32));
        }
        let mut priv_blob = vec![0u8; priv_len as usize];
        let rc = BCryptExportKey(key.0, std::ptr::null_mut(), BLOB_ECCPRIVATE.as_ptr(), priv_blob.as_mut_ptr(), priv_len, &mut priv_len, 0);
        if rc < 0 {
            return Err(format!("BCryptExportKey(priv) failed (0x{:08X})", rc as u32));
        }
        Ok(GeneratedKeyPair {
            pub_xy_hex: encode_hex(&pub_blob[8..72]),
            priv_blob_b64: base64::encode(&priv_blob),
        })
    }
}

/// Sign `payload` (SHA-256 + ECDSA P-256) with an exported `BCRYPT_ECCPRIVATE_BLOB` (104 bytes).
/// Returns raw 64-byte `(r || s)` signature.
pub fn sign_p256_sha256(priv_blob: &[u8], payload: &[u8]) -> Result<Vec<u8>, String> {
    if priv_blob.len() != 104 {
        return Err(format!("invalid P-256 private blob length {} (expected 104)", priv_blob.len()));
    }
    let magic = u32::from_le_bytes(priv_blob[0..4].try_into().unwrap());
    let cb_key = u32::from_le_bytes(priv_blob[4..8].try_into().unwrap());
    if magic != BCRYPT_ECDSA_PRIVATE_P256_MAGIC || cb_key != 32 {
        return Err("invalid BCRYPT_ECCPRIVATE_BLOB header for ECDSA_P256".into());
    }
    let digest = sha256_bytes(payload)?;
    let alg = AlgHandle::open(ALG_ECDSA_P256)?;
    let mut raw_key = std::ptr::null_mut();
    // SAFETY: validated 104-byte ECCPRIVATEBLOB imported strictly for this signing call.
    unsafe {
        let rc = BCryptImportKeyPair(
            alg.0,
            std::ptr::null_mut(),
            BLOB_ECCPRIVATE.as_ptr(),
            &mut raw_key,
            priv_blob.as_ptr(),
            priv_blob.len() as u32,
            0,
        );
        if rc < 0 {
            return Err(format!("BCryptImportKeyPair(priv) failed (0x{:08X})", rc as u32));
        }
        let key = KeyHandle(raw_key);
        let mut sig = vec![0u8; 64];
        let mut got = 0u32;
        let rc = BCryptSignHash(
            key.0,
            std::ptr::null(),
            digest.as_ptr(),
            digest.len() as u32,
            sig.as_mut_ptr(),
            sig.len() as u32,
            &mut got,
            0,
        );
        if rc < 0 || got != 64 {
            return Err(format!("BCryptSignHash failed (0x{:08X}, len={got})", rc as u32));
        }
        Ok(sig)
    }
}

/// Verify an ECDSA P-256 + SHA-256 signature (`r || s`, 64 bytes) against raw 64-byte `X || Y` pubkey.
pub fn verify_p256_sha256(pub_xy_64: &[u8; 64], payload: &[u8], sig_rs_64: &[u8]) -> Result<(), String> {
    if sig_rs_64.len() != 64 {
        return Err(format!("invalid ECDSA P-256 signature length {} (expected 64)", sig_rs_64.len()));
    }
    let digest = sha256_bytes(payload)?;
    let mut blob = [0u8; 72];
    blob[0..4].copy_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob[4..8].copy_from_slice(&32u32.to_le_bytes());
    blob[8..72].copy_from_slice(pub_xy_64);

    let alg = AlgHandle::open(ALG_ECDSA_P256)?;
    let mut raw_key = std::ptr::null_mut();
    // SAFETY: valid 72-byte BCRYPT_ECCPUBLIC_BLOB for ECDSA_P256.
    unsafe {
        let rc = BCryptImportKeyPair(
            alg.0,
            std::ptr::null_mut(),
            BLOB_ECCPUBLIC.as_ptr(),
            &mut raw_key,
            blob.as_ptr(),
            blob.len() as u32,
            0,
        );
        if rc < 0 {
            return Err(format!("BCryptImportKeyPair(pub) failed (0x{:08X})", rc as u32));
        }
        let key = KeyHandle(raw_key);
        let rc = BCryptVerifySignature(
            key.0,
            std::ptr::null(),
            digest.as_ptr(),
            digest.len() as u32,
            sig_rs_64.as_ptr(),
            sig_rs_64.len() as u32,
            0,
        );
        if rc != 0 {
            return Err(format!("ECDSA P-256 signature verification failed (0x{:08X})", rc as u32));
        }
        Ok(())
    }
}

/// Parsed detached signature envelope (`.sig` text file).
///
/// Format:
/// ```text
/// key_id=k1
/// published_at=1767000000
/// sig=<base64 64-byte r||s>
/// ```
/// The signed message is `"{key_id}\n{published_at}\n" || payload`, binding key ID and timestamp
/// cryptographically to prevent rollback/replay/key-substitution attacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SigEnvelope {
    pub key_id: String,
    pub published_at: u64,
    pub sig_b64: String,
}

impl SigEnvelope {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut key_id = String::new();
        let mut published_at = None;
        let mut sig_b64 = String::new();
        for line in raw.lines() {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = t.split_once('=') {
                match k.trim() {
                    "key_id" => key_id = v.trim().to_string(),
                    "published_at" => {
                        published_at = v.trim().parse::<u64>().ok();
                    }
                    "sig" => sig_b64 = v.trim().to_string(),
                    _ => {}
                }
            }
        }
        if key_id.is_empty() || sig_b64.is_empty() {
            return Err("incomplete signature envelope (missing key_id or sig)".into());
        }
        let published_at = published_at.ok_or_else(|| "invalid or missing published_at in signature".to_string())?;
        Ok(Self { key_id, published_at, sig_b64 })
    }

    pub fn format(&self) -> String {
        format!("key_id={}\npublished_at={}\nsig={}\n", self.key_id, self.published_at, self.sig_b64)
    }
}

/// Build the canonical domain-separated bytes signed for an envelope.
pub fn envelope_signing_bytes(key_id: &str, published_at: u64, payload: &[u8]) -> Vec<u8> {
    let hdr = format!("AETHERRS-SIG-V1\n{key_id}\n{published_at}\n");
    let mut out = Vec::with_capacity(hdr.len() + payload.len());
    out.extend_from_slice(hdr.as_bytes());
    out.extend_from_slice(payload);
    out
}

/// Create a signed `SigEnvelope` for `payload` using a Base64-encoded `BCRYPT_ECCPRIVATE_BLOB`.
pub fn sign_envelope(
    key_id: &str,
    published_at: u64,
    priv_blob_b64: &str,
    payload: &[u8],
) -> Result<SigEnvelope, String> {
    let priv_blob = base64::decode(priv_blob_b64)?;
    let msg = envelope_signing_bytes(key_id, published_at, payload);
    let sig = sign_p256_sha256(&priv_blob, &msg)?;
    Ok(SigEnvelope {
        key_id: key_id.to_string(),
        published_at,
        sig_b64: base64::encode(&sig),
    })
}

/// Verify a `SigEnvelope` against `TRUSTED_KEYS` (and optional caller-supplied keys for tests/dev),
/// enforcing anti-downgrade (`env.published_at >= min_published_at`).
pub fn verify_envelope(
    env: &SigEnvelope,
    payload: &[u8],
    min_published_at: u64,
    extra_keys: &[(&str, [u8; 64])],
) -> Result<(), String> {
    if env.published_at < min_published_at {
        return Err(format!(
            "rejected downgrade: published_at {} is older than minimum {}",
            env.published_at, min_published_at
        ));
    }
    let pub_xy = extra_keys
        .iter()
        .find(|(id, _)| *id == env.key_id)
        .map(|(_, k)| *k)
        .or_else(|| {
            TRUSTED_KEYS
                .iter()
                .find(|k| k.key_id == env.key_id)
                .and_then(|k| decode_hex_64(k.pub_xy_hex).ok())
        })
        .ok_or_else(|| format!("unknown or unconfigured signing key_id '{}'", env.key_id))?;
    let sig = base64::decode(&env.sig_b64)?;
    let msg = envelope_signing_bytes(&env.key_id, env.published_at, payload);
    verify_p256_sha256(&pub_xy, &msg, &sig)
}
