use std::fmt::Write as _;

use anyhow::{Context, Result, anyhow, bail};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use chacha20poly1305::{
    Key, XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::model::VaultData;

pub const MIN_PASSWORD_LEN: usize = 12;
pub const BACKUP_CODE_COUNT: usize = 10;
const MAGIC: &str = "racktui-vault";
const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wrap {
    pub nonce: String,
    pub ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupWrap {
    pub id: u32,
    pub nonce: String,
    pub ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub magic: String,
    pub version: u32,
    pub kind: String,
    pub salt: String,
    pub password_wrap: Wrap,
    pub backup_wraps: Vec<BackupWrap>,
    pub data_nonce: String,
    pub data_ciphertext: String,
}

/// 32-byte vault key, mlocked and zeroized on drop.
pub struct VaultKey {
    bytes: Box<[u8; 32]>,
}

impl VaultKey {
    fn new(mut bytes: [u8; 32]) -> Result<Self> {
        let mut boxed = Box::new(bytes);
        bytes.zeroize();
        // SAFETY: pointer is valid for the lifetime of the boxed array.
        if unsafe { libc::mlock(boxed.as_ptr() as *const libc::c_void, 32) } != 0 {
            let err = std::io::Error::last_os_error();
            boxed.zeroize();
            bail!("failed to lock vault key memory with mlock: {err}");
        }
        Ok(Self { bytes: boxed })
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.bytes
    }
}

impl Drop for VaultKey {
    fn drop(&mut self) {
        self.bytes.zeroize();
        // SAFETY: pointer was mlocked in `new` and is still valid here.
        unsafe {
            libc::munlock(self.bytes.as_ptr() as *const libc::c_void, 32);
        }
    }
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    rand::fill(&mut out);
    out
}

fn derive_kek(password: &str, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
    let params = Params::new(19_456, 2, 1, Some(32)).map_err(|e| anyhow!(e.to_string()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|e| anyhow!("kdf: {e}"))?;
    Ok(key)
}

fn aead_encrypt(key: &[u8; 32], nonce: &[u8; 24], plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    let cipher = XChaCha20Poly1305::new(&Key::from(*key));
    cipher
        .encrypt(
            &XNonce::from(*nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| anyhow!("encryption failed"))
}

fn aead_decrypt(key: &[u8; 32], nonce: &[u8], ciphertext: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    if nonce.len() != 24 {
        bail!("invalid nonce");
    }
    let cipher = XChaCha20Poly1305::new(&Key::from(*key));
    let nonce_arr: [u8; 24] = nonce.try_into().map_err(|_| anyhow!("invalid nonce"))?;
    cipher
        .decrypt(
            &XNonce::from(nonce_arr),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| anyhow!("decryption failed"))
}

fn wrap_dek(dek: &[u8; 32], kek: &[u8; 32], aad: &[u8]) -> Result<Wrap> {
    let nonce = random_bytes::<24>();
    let ct = aead_encrypt(kek, &nonce, dek, aad)?;
    Ok(Wrap {
        nonce: B64.encode(nonce),
        ciphertext: B64.encode(ct),
    })
}

fn unwrap_dek(wrap: &Wrap, kek: &[u8; 32], aad: &[u8]) -> Result<[u8; 32]> {
    let nonce = B64.decode(&wrap.nonce).context("nonce base64")?;
    let ct = B64.decode(&wrap.ciphertext).context("ciphertext base64")?;
    let plain = Zeroizing::new(aead_decrypt(kek, &nonce, &ct, aad)?);
    plain
        .as_slice()
        .try_into()
        .map_err(|_| anyhow!("invalid key length"))
}

const KEY_AAD: &[u8] = b"racktui-key-wrap-v1";

fn backup_aad(id: u32) -> Vec<u8> {
    let mut aad = b"racktui-backup-wrap-v1".to_vec();
    aad.extend_from_slice(&id.to_le_bytes());
    aad
}

fn backup_derived_key(code: &str) -> Result<[u8; 32]> {
    let mut bytes = decode_backup_code(code)?;
    let mut hasher = Sha256::new();
    hasher.update(b"racktui-backup-code-v1");
    hasher.update(&bytes);
    bytes.zeroize();
    Ok(hasher.finalize().into())
}

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

pub fn encode_backup_code(raw: &[u8; 16]) -> String {
    let mut chars = String::with_capacity(26);
    let mut acc: u128 = u128::from_be_bytes(*raw);
    // 26 base32 digits; left-pad to 130 bits with zero.
    let mut digits = [0u8; 26];
    for i in (0..26).rev() {
        digits[i] = CROCKFORD[(acc & 31) as usize];
        acc >>= 5;
    }
    acc.zeroize();
    let _ = write!(chars, "{}", String::from_utf8_lossy(&digits));
    digits.zeroize();
    chars
}

pub fn format_backup_code(code: &str) -> String {
    let mut c = code.replace('-', "").to_uppercase();
    let formatted = c
        .as_bytes()
        .chunks(4)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("-");
    c.zeroize();
    formatted
}

fn decode_backup_code(code: &str) -> Result<Vec<u8>> {
    let clean: Zeroizing<Vec<char>> = Zeroizing::new(
        code.chars()
            .filter(|c| *c != '-' && !c.is_whitespace())
            .map(|c| {
                let u = c.to_ascii_uppercase();
                match u {
                    'O' => '0',
                    'I' | 'L' => '1',
                    c => c,
                }
            })
            .collect(),
    );
    if clean.len() != 26 {
        bail!("backup code must have 26 characters");
    }
    let mut acc: u128 = 0;
    for (i, c) in clean.iter().enumerate() {
        let v = CROCKFORD
            .iter()
            .position(|x| *x == c.to_ascii_uppercase() as u8)
            .ok_or_else(|| anyhow!("invalid backup code character"))? as u128;
        // 26 base32 digits encode 130 bits; top 2 bits are zero padding.
        if i == 0 && v > 7 {
            bail!("invalid backup code");
        }
        acc = (acc << 5) | v;
    }
    let bytes = acc.to_be_bytes().to_vec();
    acc.zeroize();
    Ok(bytes)
}

pub const GENERATED_PASSWORD_LEN: usize = 20;

const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
const DIGITS: &[u8] = b"23456789";
const SYMBOLS: &[u8] = b"!@#$%^&*-_=+";

fn random_index(len: usize) -> usize {
    let limit = 256 - (256 % len);
    loop {
        let b = random_bytes::<1>()[0] as usize;
        if b < limit {
            return b % len;
        }
    }
}

pub fn generate_master_password() -> String {
    let mut chars: Vec<u8> = vec![
        UPPER[random_index(UPPER.len())],
        LOWER[random_index(LOWER.len())],
        DIGITS[random_index(DIGITS.len())],
        SYMBOLS[random_index(SYMBOLS.len())],
    ];
    let all: [&[u8]; 4] = [UPPER, LOWER, DIGITS, SYMBOLS];
    while chars.len() < GENERATED_PASSWORD_LEN {
        let set = all[random_index(all.len())];
        chars.push(set[random_index(set.len())]);
    }
    for i in (1..chars.len()).rev() {
        let j = random_index(i + 1);
        chars.swap(i, j);
    }
    String::from_utf8(chars).expect("generated password must be ASCII")
}

pub fn generate_backup_codes() -> Vec<String> {
    (0..BACKUP_CODE_COUNT)
        .map(|_| {
            let mut raw = random_bytes::<16>();
            let code = encode_backup_code(&raw);
            raw.zeroize();
            code
        })
        .collect()
}

fn seal(
    data: &VaultData,
    password: &str,
    kind: &str,
    with_backup_codes: bool,
) -> Result<(Envelope, VaultKey, Vec<String>)> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        bail!("password must be at least {MIN_PASSWORD_LEN} characters");
    }
    let plain = Zeroizing::new(serde_json::to_vec(data)?);
    let dek = Zeroizing::new(random_bytes::<32>());
    let salt = random_bytes::<16>();
    let kek = derive_kek(password, &salt)?;
    let password_wrap = wrap_dek(&dek, &kek, KEY_AAD)?;

    let mut generated_codes = Vec::new();
    let mut backup_wraps = Vec::new();
    if with_backup_codes {
        for (i, code) in generate_backup_codes().into_iter().enumerate() {
            let code = Zeroizing::new(code);
            let id = i as u32;
            let bk = Zeroizing::new(backup_derived_key(code.as_str())?);
            let nonce = random_bytes::<24>();
            let ct = aead_encrypt(&bk, &nonce, &*dek, &backup_aad(id))?;
            backup_wraps.push(BackupWrap {
                id,
                nonce: B64.encode(nonce),
                ciphertext: B64.encode(ct),
            });
            generated_codes.push(code);
        }
    }

    let data_nonce = random_bytes::<24>();
    let data_ct = aead_encrypt(&dek, &data_nonce, &plain, b"racktui-data-v1")?;
    let key = VaultKey::new(*dek)?;
    let codes = generated_codes
        .iter()
        .map(|code| format_backup_code(code.as_str()))
        .collect::<Vec<_>>();
    let env = Envelope {
        magic: MAGIC.into(),
        version: VERSION,
        kind: kind.into(),
        salt: B64.encode(salt),
        password_wrap,
        backup_wraps,
        data_nonce: B64.encode(data_nonce),
        data_ciphertext: B64.encode(data_ct),
    };
    Ok((env, key, codes))
}

pub fn create_vault(data: &VaultData, password: &str) -> Result<(Envelope, VaultKey, Vec<String>)> {
    seal(data, password, "vault", true)
}

pub fn create_export(data: &VaultData, passphrase: &str) -> Result<Envelope> {
    let (env, _key, _codes) = seal(data, passphrase, "export", false)?;
    Ok(env)
}

impl Envelope {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let env: Envelope = serde_json::from_slice(bytes).context("invalid vault format")?;
        if env.magic != MAGIC {
            bail!("not a racktui vault");
        }
        if env.version != VERSION {
            bail!("unsupported vault version {}", env.version);
        }
        if env.backup_wraps.len() > BACKUP_CODE_COUNT {
            bail!("too many backup wraps");
        }
        for (i, wrap) in env.backup_wraps.iter().enumerate() {
            if wrap.id as usize >= BACKUP_CODE_COUNT
                || env.backup_wraps[..i].iter().any(|prev| prev.id == wrap.id)
            {
                bail!("invalid backup wrap id {}", wrap.id);
            }
        }
        Ok(env)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }

    fn decrypt_data(&self, dek: &[u8; 32]) -> Result<VaultData> {
        let nonce = B64.decode(&self.data_nonce)?;
        let ct = B64.decode(&self.data_ciphertext)?;
        let plain = Zeroizing::new(aead_decrypt(dek, &nonce, &ct, b"racktui-data-v1")?);
        serde_json::from_slice(&plain).context("corrupt vault data")
    }

    pub fn unlock_password(&self, password: &str) -> Result<(VaultKey, VaultData)> {
        let salt = B64.decode(&self.salt)?;
        let kek = derive_kek(password, &salt)?;
        let dek = Zeroizing::new(
            unwrap_dek(&self.password_wrap, &kek, KEY_AAD)
                .map_err(|_| anyhow!("wrong password"))?,
        );
        let data = self.decrypt_data(&dek)?;
        Ok((VaultKey::new(*dek)?, data))
    }

    pub fn unlock_backup_code(&self, code: &str) -> Result<(VaultKey, VaultData, usize)> {
        let bk = Zeroizing::new(backup_derived_key(code)?);
        let mut found = None;
        for (idx, wrap) in self.backup_wraps.iter().enumerate() {
            let nonce = match B64.decode(&wrap.nonce) {
                Ok(n) => n,
                Err(_) => continue,
            };
            let ct = match B64.decode(&wrap.ciphertext) {
                Ok(c) => c,
                Err(_) => continue,
            };
            let aad = backup_aad(wrap.id);
            if let Ok(plain) = aead_decrypt(&bk, &nonce, &ct, &aad) {
                let plain = Zeroizing::new(plain);
                if let Ok(dek) = <[u8; 32]>::try_from(plain.as_slice()) {
                    found = Some((idx, Zeroizing::new(dek)));
                    break;
                }
            }
        }
        let (idx, dek) = found.ok_or_else(|| anyhow!("invalid backup code"))?;
        let data = self.decrypt_data(&dek)?;
        Ok((VaultKey::new(*dek)?, data, idx))
    }

    /// Re-encrypt data under a brand new vault key and new backup codes.
    pub fn reencrypt(
        &self,
        data: &VaultData,
        new_password: &str,
    ) -> Result<(Envelope, VaultKey, Vec<String>)> {
        seal(data, new_password, "vault", true)
    }

    /// Persist changed data while keeping the current key and wraps.
    pub fn with_data(&self, data: &VaultData, key: &VaultKey) -> Result<Envelope> {
        let plain = Zeroizing::new(serde_json::to_vec(data)?);
        let nonce = random_bytes::<24>();
        let ct = aead_encrypt(key.as_bytes(), &nonce, &plain, b"racktui-data-v1")?;
        let mut out = self.clone();
        out.data_nonce = B64.encode(nonce);
        out.data_ciphertext = B64.encode(ct);
        Ok(out)
    }
}
