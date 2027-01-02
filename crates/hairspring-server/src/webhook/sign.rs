//! HMAC-SHA256 (RFC 2104) of a message, so that its receiver can tell that it came from this server.
use sha2::{Digest, Sha256};

const BLOCK: usize = 64;

fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|b| b ^ 0x36));
    for part in parts {
        inner.update(part);
    }
    let mut outer = Sha256::new();
    outer.update(block.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// The signature of `body` sent at `timestamp`: `v1=` and the HMAC-SHA256, in hex, of the timestamp, a full stop and the body.
/// The time is part of it, so a receiver can refuse a message that someone kept and sent again later.
pub(super) fn signature(secret: &[u8], timestamp: &str, body: &[u8]) -> String {
    let mac = hmac_sha256(secret, &[timestamp.as_bytes(), b".", body]);
    let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
    format!("v1={hex}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(key: &[u8], text: &[u8]) -> String {
        let mac = hmac_sha256(key, &[text]);
        mac.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Cases 1, 2 and 6 of RFC 4231.
    #[test]
    fn it_gives_the_published_values() {
        assert_eq!(
            hex(&[0x0b; 20], b"Hi There"),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hex(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            ),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn it_covers_the_time_and_the_body() {
        let signed = signature(b"secret", "1", b"{}");
        assert!(signed.starts_with("v1=") && signed.len() == 67);
        assert_ne!(signed, signature(b"secret", "2", b"{}"));
        assert_ne!(signed, signature(b"secret", "1", b"{ }"));
        assert_ne!(signed, signature(b"other", "1", b"{}"));
    }
}
