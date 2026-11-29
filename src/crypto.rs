use crate::error::{PluginError, PluginResult};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Computes a base64-encoded HMAC-SHA256 tag over `data` using `key`.
pub fn compute_hmac_b64(key: &[u8], data: &[u8]) -> PluginResult<String> {
    let mut mac =
        HmacSha256::new_from_slice(key).map_err(|e| PluginError::Config(format!("HMAC key error: {e}")))?;
    mac.update(data);
    Ok(B64.encode(mac.finalize().into_bytes()))
}

/// Verifies a base64-encoded HMAC-SHA256 tag in constant time.
pub fn verify_hmac_b64(key: &[u8], data: &[u8], tag_b64: &str) -> bool {
    let Ok(tag_bytes) = B64.decode(tag_b64.trim()) else {
        return false;
    };
    let Ok(mut mac) = HmacSha256::new_from_slice(key) else {
        return false;
    };
    mac.update(data);
    mac.verify_slice(&tag_bytes).is_ok()
}

/// Verifies a base64-encoded Ed25519 signature against a base64-encoded 32-byte public key.
pub fn verify_ed25519_b64(public_key_b64: &str, message: &[u8], signature_b64: &str) -> PluginResult<()> {
    let pk_bytes = B64
        .decode(public_key_b64.trim())
        .map_err(|e| PluginError::Config(format!("Invalid Ed25519 public key base64: {e}")))?;
    let pk_arr: [u8; 32] = pk_bytes
        .try_into()
        .map_err(|_| PluginError::Config("Ed25519 public key must be 32 bytes".into()))?;
    let verifying_key = VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| PluginError::Config(format!("Invalid Ed25519 public key: {e}")))?;

    let sig_bytes = B64
        .decode(signature_b64.trim())
        .map_err(|_| PluginError::License("Invalid signature encoding".into()))?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| PluginError::License("Invalid Ed25519 signature length".into()))?;
    let signature = Signature::from_bytes(&sig_arr);

    verifying_key
        .verify(message, &signature)
        .map_err(|_| PluginError::License("Cryptographic signature verification failed".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn hmac_roundtrip_and_tamper_detection() {
        let key = b"super-secret-install-key-32bytes";
        let payload = br#"{"allowed":true}"#;
        let tag = compute_hmac_b64(key, payload).unwrap();
        assert!(verify_hmac_b64(key, payload, &tag));
        assert!(!verify_hmac_b64(key, br#"{"allowed":false}"#, &tag));
        assert!(!verify_hmac_b64(key, payload, "invalid-tag"));
    }

    #[test]
    fn ed25519_verification_works() {
        let secret = [7u8; 32];
        let signing_key = SigningKey::from_bytes(&secret);
        let pub_b64 = B64.encode(signing_key.verifying_key().to_bytes());
        let msg = b"app=test&ws=ws-1&key=PRO-123";
        let sig = signing_key.sign(msg);
        let sig_b64 = B64.encode(sig.to_bytes());

        assert!(verify_ed25519_b64(&pub_b64, msg, &sig_b64).is_ok());
        assert!(verify_ed25519_b64(&pub_b64, b"tampered", &sig_b64).is_err());
    }
}
