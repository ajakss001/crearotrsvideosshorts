#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use ed25519_dalek::{Signature, VerifyingKey};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// Real Ed25519 Public Verifying Key (owner private signing key lives outside the repo)
pub const PUBLIC_KEY_BYTES: [u8; 32] = [181, 83, 255, 246, 251, 190, 150, 207, 22, 229, 103, 237, 19, 40, 98, 45, 169, 205, 224, 23, 79, 120, 150, 215, 208, 65, 194, 33, 14, 131, 19, 189];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LicensePayload {
    pub license_id: String,
    pub holder: String,
    pub hwid: String,
    pub tier: String,
    pub issued_at: u64,
    pub expires_at: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct LicenseState {
    pub hwid: String,
    pub active: Option<LicensePayload>,
}

impl LicenseState {
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }
}

pub fn unix_now_lic() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn query_reg_value(key: &str, value_name: &str) -> String {
    let mut cmd = Command::new("reg.exe");
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000);
    }
    cmd.args(["query", key, "/v", value_name])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(out) = cmd.output() else {
        return String::new();
    };
    if !out.status.success() {
        return String::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.contains(value_name) {
            if let Some((_, val)) = trimmed.split_once("REG_SZ") {
                return val.trim().to_string();
            }
        }
    }
    String::new()
}

pub fn get_machine_hwid() -> String {
    let guid = query_reg_value(r"HKLM\SOFTWARE\Microsoft\Cryptography", "MachineGuid");
    let cpu = query_reg_value(
        r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    );
    let board = query_reg_value(r"HKLM\HARDWARE\DESCRIPTION\System\BIOS", "BaseBoardProduct");
    let host = std::env::var("COMPUTERNAME").unwrap_or_default();

    let mut hasher = Sha256::new();
    hasher.update(b"morozov-studio-hwid-v1:");
    hasher.update(guid.as_bytes());
    hasher.update(b"|");
    hasher.update(cpu.as_bytes());
    hasher.update(b"|");
    hasher.update(board.as_bytes());
    if guid.is_empty() {
        hasher.update(b"|");
        hasher.update(host.as_bytes());
    }
    let digest = hasher.finalize();
    format!(
        "MRZ-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    )
}

pub fn verify_license_key_with_pubkey(
    key_str: &str,
    expected_hwid: &str,
    pubkey_bytes: &[u8; 32],
) -> Result<LicensePayload, String> {
    let clean = key_str.trim();
    let body = clean
        .strip_prefix("MRZ1-")
        .ok_or_else(|| "Неверный формат ключа (ожидается MRZ1-...)".to_string())?;
    let (payload_b64, sig_b64) = body
        .split_once('.')
        .ok_or_else(|| "Повреждённая структура ключа".to_string())?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64.trim())
        .map_err(|_| "Ошибка декодирования данных ключа".to_string())?;
    let sig_bytes = URL_SAFE_NO_PAD
        .decode(sig_b64.trim())
        .map_err(|_| "Ошибка декодирования подписи ключа".to_string())?;

    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| "Некорректная длина криптоподписи Ed25519".to_string())?;
    let sig = Signature::from_bytes(&sig_arr);
    let vk = VerifyingKey::from_bytes(pubkey_bytes)
        .map_err(|_| "Неверный публичный ключ проверки".to_string())?;

    vk.verify_strict(&payload_bytes, &sig)
        .map_err(|_| "Подпись ключа недействительна (ключ подделан или повреждён)".to_string())?;

    let payload: LicensePayload = serde_json::from_slice(&payload_bytes)
        .map_err(|_| "Ошибка чтения метаданных лицензии".to_string())?;

    if !payload.hwid.eq_ignore_ascii_case(expected_hwid.trim()) {
        return Err(format!(
            "Этот ключ привязан к другому ПК ({})",
            payload.hwid
        ));
    }

    if let Some(exp) = payload.expires_at {
        if exp < unix_now_lic() {
            return Err("Срок действия лицензии истёк".to_string());
        }
    }

    Ok(payload)
}

pub fn verify_license_key(key_str: &str, expected_hwid: &str) -> Result<LicensePayload, String> {
    verify_license_key_with_pubkey(key_str, expected_hwid, &PUBLIC_KEY_BYTES)
}

fn derive_aead_key(hwid: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(hwid.trim().as_bytes());
    hasher.update(b":morozov-aead-v1");
    hasher.finalize().into()
}

pub fn license_data_dir() -> PathBuf {
    let base = dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("MorozovStudio");
    let _ = fs::create_dir_all(&base);
    base
}

pub fn save_encrypted_license_in(dir: &Path, key_str: &str, hwid: &str) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("Ошибка создания папки лицензии: {e}"))?;
    let aead_key = derive_aead_key(hwid);
    let cipher = XChaCha20Poly1305::new((&aead_key).into());

    let mut nonce_bytes = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = XNonce::from_slice(&nonce_bytes);

    let ct = cipher
        .encrypt(nonce, key_str.trim().as_bytes())
        .map_err(|_| "Ошибка шифрования лицензии".to_string())?;

    let mut out = Vec::with_capacity(24 + ct.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);

    let target = dir.join("license.dat");
    let tmp = dir.join("license.dat.tmp");
    fs::write(&tmp, &out).map_err(|e| format!("Ошибка записи license.dat: {e}"))?;
    if fs::rename(&tmp, &target).is_err() {
        let _ = fs::remove_file(&target);
        fs::rename(&tmp, &target).map_err(|e| format!("Ошибка сохранения license.dat: {e}"))?;
    }
    Ok(())
}

pub fn load_encrypted_license_in(
    dir: &Path,
    hwid: &str,
    pubkey_bytes: &[u8; 32],
) -> Result<LicensePayload, String> {
    let path = dir.join("license.dat");
    let raw = fs::read(path).map_err(|_| "Лицензия не найдена".to_string())?;
    if raw.len() <= 24 {
        return Err("Повреждённый файл license.dat".to_string());
    }
    let aead_key = derive_aead_key(hwid);
    let cipher = XChaCha20Poly1305::new((&aead_key).into());
    let nonce = XNonce::from_slice(&raw[..24]);
    let pt = cipher
        .decrypt(nonce, &raw[24..])
        .map_err(|_| "Файл лицензии привязан к другому устройству или повреждён".to_string())?;
    let key_str = String::from_utf8(pt).map_err(|_| "Неверная кодировка лицензии".to_string())?;
    verify_license_key_with_pubkey(&key_str, hwid, pubkey_bytes)
}

pub fn save_and_verify_license(key_str: &str, hwid: &str) -> Result<LicensePayload, String> {
    let payload = verify_license_key(key_str, hwid)?;
    save_encrypted_license_in(&license_data_dir(), key_str, hwid)?;
    Ok(payload)
}

pub fn load_current_license() -> LicenseState {
    let hwid = get_machine_hwid();
    let active = load_encrypted_license_in(&license_data_dir(), &hwid, &PUBLIC_KEY_BYTES).ok();
    LicenseState { hwid, active }
}
