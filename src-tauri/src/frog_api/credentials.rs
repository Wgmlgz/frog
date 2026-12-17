use crate::config;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use subtle::ConstantTimeEq;
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
pub(super) struct Credentials {
    pub id: Uuid,
    owner_key: [u8; 32],
    #[serde(default)]
    api_token: Option<[u8; 32]>,
}

pub(super) fn random_key() -> Result<[u8; 32], String> {
    let mut key = [0; 32];
    getrandom::fill(&mut key).map_err(|error| error.to_string())?;
    Ok(key)
}

pub(super) fn decode_key(value: &str) -> Option<[u8; 32]> {
    let mut key = [0; 32];
    hex::decode_to_slice(value, &mut key).ok()?;
    Some(key)
}

impl Credentials {
    pub fn read(path: &Path) -> Result<Self, String> {
        let source = fs::read(path).map_err(|error| error.to_string())?;
        serde_json::from_slice(&source).map_err(|error| error.to_string())
    }

    pub fn initialize(path: &Path) -> Result<Self, String> {
        let _guard = config::lock(path)?;
        Self::initialize_locked(path)
    }

    fn initialize_locked(path: &Path) -> Result<Self, String> {
        match fs::read(path) {
            Ok(source) => {
                let mut value: Self =
                    serde_json::from_slice(&source).map_err(|error| error.to_string())?;
                if value.api_token.is_none() {
                    value.api_token = Some(random_key()?);
                    value.save(path)?;
                }
                return Ok(value);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.to_string()),
        }
        let value = Self {
            id: Uuid::new_v4(),
            owner_key: random_key()?,
            api_token: Some(random_key()?),
        };
        match value.temp_file(path)?.persist_noclobber(path) {
            Ok(_) => Ok(value),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Self::read(path),
            Err(error) => Err(error.to_string()),
        }
    }

    fn temp_file(&self, path: &Path) -> Result<tempfile::NamedTempFile, String> {
        let directory = path.parent().ok_or("Missing Frog API settings directory")?;
        let mut file =
            tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
        serde_json::to_writer(file.as_file_mut(), self).map_err(|error| error.to_string())?;
        file.flush().map_err(|error| error.to_string())?;
        Ok(file)
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        self.temp_file(path)?
            .persist(path)
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn proof(&self, nonce: &[u8; 32]) -> [u8; 32] {
        // Hash fixed-size values for a loopback-only challenge without sending the owner key.
        let mut hash = Sha256::new();
        hash.update(b"Frog API owner v1");
        hash.update(nonce);
        hash.update(self.owner_key);
        hash.finalize().into()
    }

    pub fn relay_key(&self) -> libp2p::identity::Keypair {
        let mut hash = Sha256::new();
        hash.update(b"Frog libp2p identity v1");
        hash.update(self.owner_key);
        let bytes: [u8; 32] = hash.finalize().into();
        libp2p::identity::Keypair::ed25519_from_bytes(bytes).expect("32-byte Ed25519 seed")
    }

    pub fn authorize(&self, header: &str) -> bool {
        let Some(key) = header.strip_prefix("Bearer ").and_then(decode_key) else {
            return false;
        };
        self.api_token
            .is_some_and(|token| bool::from(token.ct_eq(&key)))
    }

    pub fn token(&self) -> Result<String, String> {
        self.api_token
            .map(hex::encode)
            .ok_or_else(|| "Frog API token is still initializing".into())
    }

    pub fn rotate(path: &Path) -> Result<(), String> {
        let _guard = config::lock(path)?;
        let mut credentials = Self::initialize_locked(path)?;
        credentials.api_token = Some(random_key()?);
        credentials.save(path)
    }
}
