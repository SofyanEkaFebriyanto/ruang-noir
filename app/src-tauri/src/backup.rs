//! Enkripsi backup lokal/cloud (`RNB1\n`) menggunakan Argon2id + AES-256-GCM.
//! Diadaptasi dari `muse-workspace/core/src/backup.rs`.

use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::RngCore;

pub const MIN_PASSPHRASE: usize = 12;

const MAGIC: &[u8; 5] = b"RNB1\n";
const SALT_END: usize = MAGIC.len() + 16;
const NONCE_END: usize = SALT_END + 12;

#[derive(Debug, PartialEq, Eq)]
pub enum BackupError {
    ShortPassphrase,
    BadFormat,
    WrongPassphrase,
}

fn cipher(pass: &str, salt: &[u8]) -> Aes256Gcm {
    let params = Params::new(64 * 1024, 3, 1, Some(32)).expect("parameter Argon2id tetap dan sah");
    let mut key = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(pass.as_bytes(), salt, &mut key)
        .expect("panjang salt dan kunci tetap dan sah");
    Aes256Gcm::new(&key.into())
}

pub fn seal(plain: &[u8], pass: &str) -> Result<Vec<u8>, BackupError> {
    if pass.chars().count() < MIN_PASSPHRASE {
        return Err(BackupError::ShortPassphrase);
    }
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut salt);
    rand::thread_rng().fill_bytes(&mut nonce);

    let sealed = cipher(pass, &salt)
        .encrypt(Nonce::from_slice(&nonce), plain)
        .expect("ukuran payload jauh di bawah batas AES-GCM");
    Ok([MAGIC.as_slice(), &salt, &nonce, &sealed].concat())
}

pub fn open(bytes: &[u8], pass: &str) -> Result<Vec<u8>, BackupError> {
    if !bytes.starts_with(MAGIC) || bytes.len() < NONCE_END {
        return Err(BackupError::BadFormat);
    }
    cipher(pass, &bytes[MAGIC.len()..SALT_END])
        .decrypt(
            Nonce::from_slice(&bytes[SALT_END..NONCE_END]),
            &bytes[NONCE_END..],
        )
        .map_err(|_| BackupError::WrongPassphrase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_open_roundtrip() {
        let data = b"snapshot ruang-noir";
        let pass = "kata-sandi-minimal-12";
        let sealed = seal(data, pass).unwrap();
        assert_eq!(open(&sealed, pass).unwrap(), data);
        assert_eq!(
            open(&sealed, "kata-sandi-salah-12"),
            Err(BackupError::WrongPassphrase)
        );
    }

    #[test]
    fn rejects_short_passphrase() {
        assert_eq!(seal(b"abc", "pendek"), Err(BackupError::ShortPassphrase));
    }
}
