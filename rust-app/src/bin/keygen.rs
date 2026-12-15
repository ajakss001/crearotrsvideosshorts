#[path = "../license.rs"]
mod license;

use std::fs;
use std::path::PathBuf;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use rand::RngCore;

use license::{get_machine_hwid, unix_now_lic, LicensePayload};

fn default_priv_key_path() -> PathBuf {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    home.join(".morozov_studio_private").join("ed25519_private.key")
}

fn print_usage() {
    eprintln!("Morozov Studio Commercial Keygen (Owner Only)");
    eprintln!("Usage:");
    eprintln!("  morozov-keygen hwid");
    eprintln!("  morozov-keygen init [--key <path>]");
    eprintln!("  morozov-keygen issue --hwid <HWID> --holder <NAME> [--tier pro] [--days N | --lifetime] [--key <path>]");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        print_usage();
        std::process::exit(1);
    }

    match args[1].as_str() {
        "hwid" => {
            println!("{}", get_machine_hwid());
        }
        "init" => {
            let mut key_path = default_priv_key_path();
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--key" && i + 1 < args.len() {
                    key_path = PathBuf::from(&args[i + 1]);
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if let Some(parent) = key_path.parent() {
                fs::create_dir_all(parent).expect("Failed to create private key directory");
            }
            let signing_key = if key_path.is_file() {
                let raw = fs::read(&key_path).expect("Failed to read existing private key");
                let arr: [u8; 32] = raw.try_into().expect("Private key must be 32 bytes");
                SigningKey::from_bytes(&arr)
            } else {
                let sk = SigningKey::generate(&mut rand::rngs::OsRng);
                fs::write(&key_path, sk.to_bytes()).expect("Failed to write private key");
                sk
            };
            let pub_bytes = signing_key.verifying_key().to_bytes();
            println!("PRIVATE_KEY_PATH={}", key_path.display());
            println!("PUBLIC_KEY_BYTES={:?}", pub_bytes);
        }
        "issue" => {
            let mut key_path = default_priv_key_path();
            let mut hwid = String::new();
            let mut holder = String::new();
            let mut tier = "Pro".to_string();
            let mut days: Option<u64> = None;

            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--key" if i + 1 < args.len() => {
                        key_path = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--hwid" if i + 1 < args.len() => {
                        hwid = args[i + 1].trim().to_string();
                        i += 2;
                    }
                    "--holder" if i + 1 < args.len() => {
                        holder = args[i + 1].trim().to_string();
                        i += 2;
                    }
                    "--tier" if i + 1 < args.len() => {
                        tier = args[i + 1].trim().to_string();
                        i += 2;
                    }
                    "--days" if i + 1 < args.len() => {
                        days = args[i + 1].parse::<u64>().ok();
                        i += 2;
                    }
                    "--lifetime" => {
                        days = None;
                        i += 1;
                    }
                    _ => i += 1,
                }
            }

            if hwid.is_empty() || holder.is_empty() {
                eprintln!("Error: --hwid and --holder are required");
                print_usage();
                std::process::exit(1);
            }

            let raw = fs::read(&key_path).unwrap_or_else(|e| {
                eprintln!("Cannot read private key {}: {e}", key_path.display());
                std::process::exit(1);
            });
            let arr: [u8; 32] = raw.try_into().expect("Invalid 32-byte private key");
            let sk = SigningKey::from_bytes(&arr);

            let now = unix_now_lic();
            let mut rnd = [0u8; 4];
            rand::rngs::OsRng.fill_bytes(&mut rnd);
            let lid = format!("LIC-{:02X}{:02X}{:02X}{:02X}", rnd[0], rnd[1], rnd[2], rnd[3]);

            let payload = LicensePayload {
                license_id: lid,
                holder,
                hwid,
                tier,
                issued_at: now,
                expires_at: days.map(|d| now + d * 86400),
            };
            let json = serde_json::to_vec(&payload).expect("Failed to serialize license payload");
            let sig = sk.sign(&json);
            let token = format!(
                "MRZ1-{}.{}",
                URL_SAFE_NO_PAD.encode(&json),
                URL_SAFE_NO_PAD.encode(sig.to_bytes())
            );
            println!("{token}");
        }
        _ => {
            print_usage();
            std::process::exit(1);
        }
    }
}
