//! Ed25519 manifest signing and verification.
//!
//! Signatures cover a *canonical* serialization of the manifest's unsigned
//! fields (see [`Manifest::signing_bytes`]), never the raw `plugin.json` bytes.
//! That means whitespace, key order and the `signature` object itself can
//! change without invalidating a signature, while any change to the signed
//! fields does. The canonical payload is the JSON object
//! `{"id":...,"name":...,"version":...,"description":...,"entry":...,"capabilities":[...]}`
//! with object keys in that fixed order and capabilities sorted and
//! de-duplicated.
//!
//! Only Ed25519 (`ed25519-dalek`, pure Rust) is supported. A signature is only
//! accepted when its `key_id` names a key in the host's [`TrustedKeys`] store;
//! signing keys themselves never enter this crate's runtime path.

use std::collections::BTreeMap;

use ed25519_dalek::{Signature as DalekSignature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::error::PluginError;
use crate::manifest::{Manifest, SIGNATURE_ALGORITHM};

/// Maximum accepted signature key id length.
const MAX_KEY_ID_LEN: usize = 64;

/// The `signature` object of a plugin manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Signature {
    /// Signature algorithm. Must be `"ed25519"`.
    pub algorithm: String,
    /// Identifier of the trusted key that produced the signature.
    pub key_id: String,
    /// Hex-encoded 64-byte Ed25519 signature (128 hex characters).
    pub signature: String,
}

/// Host trust store mapping key ids to Ed25519 public keys.
#[derive(Debug, Clone, Default)]
pub struct TrustedKeys {
    keys: BTreeMap<String, VerifyingKey>,
}

impl TrustedKeys {
    /// Create an empty trust store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert an Ed25519 verifying key under `key_id`.
    ///
    /// Key ids must be 1-64 characters of ASCII letters, digits, `.`, `_` or
    /// `-`, start with an alphanumeric character and contain no `..`.
    pub fn insert(
        &mut self,
        key_id: impl Into<String>,
        key: VerifyingKey,
    ) -> Result<(), PluginError> {
        let key_id = key_id.into();
        validate_key_id(&key_id)?;
        self.keys.insert(key_id, key);
        Ok(())
    }

    /// Insert a verifying key given as 32 raw bytes.
    pub fn insert_bytes(
        &mut self,
        key_id: impl Into<String>,
        key: &[u8; 32],
    ) -> Result<(), PluginError> {
        let key = VerifyingKey::from_bytes(key).map_err(|err| {
            PluginError::InvalidConfig(format!("invalid Ed25519 verifying key: {err}"))
        })?;
        self.insert(key_id, key)
    }

    /// Insert a verifying key given as lowercase/uppercase hex (64 hex chars).
    pub fn insert_hex(
        &mut self,
        key_id: impl Into<String>,
        key_hex: &str,
    ) -> Result<(), PluginError> {
        let bytes = hex::decode(key_hex.trim()).map_err(|err| {
            PluginError::InvalidConfig(format!("trusted key is not valid hex: {err}"))
        })?;
        if bytes.len() != 32 {
            return Err(PluginError::InvalidConfig(format!(
                "trusted Ed25519 key must be 32 bytes, got {} bytes",
                bytes.len()
            )));
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        self.insert_bytes(key_id, &key)
    }

    /// Remove a trusted key.
    pub fn remove(&mut self, key_id: &str) -> Option<VerifyingKey> {
        self.keys.remove(key_id)
    }

    /// Look up a trusted key.
    pub fn get(&self, key_id: &str) -> Option<&VerifyingKey> {
        self.keys.get(key_id)
    }

    /// Number of trusted keys.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// True when no keys are trusted.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Iterate over the trusted key ids in sorted order.
    pub fn key_ids(&self) -> impl Iterator<Item = &str> {
        self.keys.keys().map(String::as_str)
    }
}

fn validate_key_id(key_id: &str) -> Result<(), PluginError> {
    let valid = !key_id.is_empty()
        && key_id.len() <= MAX_KEY_ID_LEN
        && !key_id.contains("..")
        && key_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && key_id
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric());
    if valid {
        Ok(())
    } else {
        Err(PluginError::InvalidManifest {
            field: "signature.key_id",
            reason: format!(
                "`{key_id}` must be 1-{MAX_KEY_ID_LEN} ASCII alphanumerics, `.`, `_` or `-`, start with an alphanumeric and contain no `..`"
            ),
        })
    }
}

/// Sign `manifest` with `signing_key`, storing the result in
/// `manifest.signature`.
///
/// Signing uses the canonical payload from [`Manifest::signing_bytes`]; the
/// manifest is validated first. This helper exists for tests and tooling; a
/// production build pipeline is expected to keep the signing key outside the
/// application that loads plugins.
pub fn sign_manifest(
    manifest: &mut Manifest,
    key_id: &str,
    signing_key: &SigningKey,
) -> Result<(), PluginError> {
    validate_key_id(key_id)?;
    manifest.validate()?;
    let payload = manifest.signing_bytes();
    let signature: DalekSignature = signing_key.sign(&payload);
    manifest.signature = Some(Signature {
        algorithm: SIGNATURE_ALGORITHM.to_owned(),
        key_id: key_id.to_owned(),
        signature: hex::encode(signature.to_bytes()),
    });
    Ok(())
}

/// Verify the manifest's signature against `trusted_keys`.
///
/// The check is fail-closed:
/// - an unsigned manifest yields [`PluginError::MissingSignature`];
/// - any algorithm other than `ed25519` is rejected, even if a trusted key
///   exists for the same `key_id`;
/// - a `key_id` that is not in the trust store is rejected;
/// - malformed hex/length or a cryptographic mismatch is rejected.
pub fn verify_manifest_signature(
    manifest: &Manifest,
    trusted_keys: &TrustedKeys,
) -> Result<(), PluginError> {
    let Some(signature) = &manifest.signature else {
        return Err(PluginError::MissingSignature(manifest.id.clone()));
    };
    if signature.algorithm != SIGNATURE_ALGORITHM {
        return Err(PluginError::UnsupportedSignatureAlgorithm(
            signature.algorithm.clone(),
        ));
    }
    let key = trusted_keys
        .get(&signature.key_id)
        .ok_or_else(|| PluginError::UnknownSigningKey(signature.key_id.clone()))?;
    let raw = hex::decode(signature.signature.trim()).map_err(|err| {
        PluginError::MalformedSignature(format!("signature is not valid hex: {err}"))
    })?;
    let raw: [u8; 64] = raw.try_into().map_err(|v: Vec<u8>| {
        PluginError::MalformedSignature(format!(
            "Ed25519 signature must be 64 bytes, got {} bytes",
            v.len()
        ))
    })?;
    let signature = DalekSignature::from_bytes(&raw);
    key.verify(&manifest.signing_bytes(), &signature)
        .map_err(|_| PluginError::InvalidSignature(manifest.id.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_id_validation() {
        assert!(validate_key_id("release-2026.1").is_ok());
        assert!(validate_key_id("").is_err());
        assert!(validate_key_id("-leading-dash").is_err());
        assert!(validate_key_id("a..b").is_err());
        assert!(validate_key_id("has space").is_err());
        assert!(validate_key_id(&"a".repeat(65)).is_err());
    }
}
