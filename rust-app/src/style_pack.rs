use std::fs;
use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::models::{
    AudioSettings, CropSettings, EffectsSettings, SilenceSettings, SubtitleStyle, TrailerSettings,
};

const PACK_MAGIC: &str = "MRZPK1";
const PACK_DOMAIN_TAG: &[u8] = b"MorozovStudio::EncryptedStylePack::v3::AEADKey";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StylePackMetadata {
    pub name: String,
    pub author: String,
    pub description: String,
    pub created_unix: u64,
    pub app_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StylePackPayload {
    pub crop: CropSettings,
    pub effects: EffectsSettings,
    pub audio: AudioSettings,
    pub silence: SilenceSettings,
    pub trailer: TrailerSettings,
    pub subtitles: SubtitleStyle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StylePackFile {
    pub magic: String,
    pub meta: StylePackMetadata,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
    pub sha256: String,
}

fn pack_cipher_key() -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(PACK_DOMAIN_TAG);
    h.finalize().into()
}

fn compute_integrity_sha(magic: &str, nonce_b64: &str, ciphertext_b64: &str) -> String {
    let mut h = Sha256::new();
    h.update(magic.as_bytes());
    h.update(b"|");
    h.update(nonce_b64.as_bytes());
    h.update(b"|");
    h.update(ciphertext_b64.as_bytes());
    let digest = h.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn export_style_pack(
    path: &Path,
    meta: StylePackMetadata,
    payload: &StylePackPayload,
) -> Result<(), String> {
    let raw_json =
        serde_json::to_vec(payload).map_err(|e| format!("Ошибка сериализации пакета: {e}"))?;
    let cipher = XChaCha20Poly1305::new(&pack_cipher_key().into());
    let mut nonce = [0_u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut nonce);

    let ciphertext = cipher
        .encrypt(XNonce::from_slice(&nonce), raw_json.as_slice())
        .map_err(|_| "Ошибка AEAD шифрования .mrzpack".to_string())?;

    let nonce_b64 = STANDARD.encode(nonce);
    let ciphertext_b64 = STANDARD.encode(ciphertext);
    let sha256 = compute_integrity_sha(PACK_MAGIC, &nonce_b64, &ciphertext_b64);

    let file_obj = StylePackFile {
        magic: PACK_MAGIC.to_string(),
        meta,
        nonce_b64,
        ciphertext_b64,
        sha256,
    };
    let out_bytes = serde_json::to_vec_pretty(&file_obj)
        .map_err(|e| format!("Ошибка записи .mrzpack JSON: {e}"))?;
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(path, out_bytes).map_err(|e| format!("Не удалось сохранить .mrzpack: {e}"))
}

pub fn import_style_pack(path: &Path) -> Result<(StylePackMetadata, StylePackPayload), String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Не удалось прочитать файл стиля: {e}"))?;
    let pkg: StylePackFile = serde_json::from_str(&raw)
        .map_err(|e| format!("Неверный формат .mrzpack файла: {e}"))?;
    if pkg.magic != PACK_MAGIC {
        return Err("Неподдерживаемая версия или заголовок .mrzpack".to_string());
    }
    let expected_sha = compute_integrity_sha(&pkg.magic, &pkg.nonce_b64, &pkg.ciphertext_b64);
    if !pkg.sha256.eq_ignore_ascii_case(&expected_sha) {
        return Err("Нарушена целостность файла .mrzpack (SHA-256 не совпадает)".to_string());
    }

    let nonce_bytes = STANDARD
        .decode(pkg.nonce_b64.trim())
        .map_err(|_| "Повреждён nonce в .mrzpack".to_string())?;
    let nonce: [u8; 24] = nonce_bytes
        .try_into()
        .map_err(|_| "Неверная длина nonce в .mrzpack".to_string())?;
    let ct = STANDARD
        .decode(pkg.ciphertext_b64.trim())
        .map_err(|_| "Повреждённый контейнер .mrzpack".to_string())?;

    let cipher = XChaCha20Poly1305::new(&pack_cipher_key().into());
    let pt = cipher
        .decrypt(XNonce::from_slice(&nonce), ct.as_slice())
        .map_err(|_| "Ошибка расшифровки .mrzpack (файл повреждён или изменён)".to_string())?;
    let payload: StylePackPayload = serde_json::from_slice(&pt)
        .map_err(|e| format!("Ошибка декодирования настроек стиля: {e}"))?;
    Ok((pkg.meta, payload))
}
