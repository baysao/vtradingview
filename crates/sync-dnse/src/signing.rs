//! DNSE REST request signing, ported from the reference `dnse.rs` `sign()` (AC-2).
//! HMAC-SHA256 over `(request-target): get {path}\ndate: {date}\nnonce: {nonce}`, base64,
//! then `+`, `/`, `=` percent-escaped.

use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use sha2::Sha256;

/// The `version` header DNSE expects.
pub const API_VERSION: &str = "2026-07-23";

/// Escapes the base64 characters that are not safe in the header value.
pub fn escape(b64: &str) -> String {
    b64.replace('+', "%2B").replace('/', "%2F").replace('=', "%3D")
}

/// The signature for one GET request. `date` is RFC 1123 UTC, `nonce` is hex.
pub fn sign(secret: &str, path: &str, date: &str, nonce: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(format!("(request-target): get {path}\ndate: {date}\nnonce: {nonce}").as_bytes());
    escape(&STANDARD.encode(mac.finalize().into_bytes()))
}

/// The `x-signature` header value.
pub fn signature_header(key: &str, signature: &str, nonce: &str) -> String {
    format!(
        "Signature keyId=\"{key}\",algorithm=\"hmac-sha256\",headers=\"(request-target) date\",signature=\"{signature}\",nonce=\"{nonce}\""
    )
}

/// A fresh 16-byte hex nonce from the OS RNG.
pub fn new_nonce() -> Result<String, getrandom::Error> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random)?;
    Ok(hex::encode(random))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected value computed independently with Python hmac/hashlib for the same inputs.
    #[test]
    fn signature_matches_the_reference_algorithm() {
        let sig = sign(
            "secret",
            "/price/ohlc",
            "Wed, 02 Dec 2026 10:00:00 +0000",
            "abc123",
        );
        assert_eq!(sig, "EXjuwGU4Gp1wdJ6B8lBWR6VuRdiKbNE0WZoZ17DHyKw%3D");
    }

    #[test]
    fn escape_replaces_only_the_three_unsafe_characters() {
        assert_eq!(escape("a+b/c="), "a%2Bb%2Fc%3D");
    }

    #[test]
    fn signature_header_names_the_signed_headers() {
        let h = signature_header("K", "S", "N");
        assert!(h.contains("headers=\"(request-target) date\""));
        assert!(h.contains("keyId=\"K\""));
    }

    #[test]
    fn nonces_are_hex_and_distinct() {
        let a = new_nonce().unwrap();
        let b = new_nonce().unwrap();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
