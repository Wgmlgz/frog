use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use flate2::{bufread::GzDecoder, write::GzEncoder, Compression};
use std::{
    borrow::Cow,
    io::{Read, Write},
};

const FORMAT_PREFIX: &str = "frog-config-v";
const FORMAT_VERSION: &str = "1";
const MAX_TOML_BYTES: usize = 16 * 1024 * 1024;
const MAX_PAYLOAD_BYTES: usize = MAX_TOML_BYTES * 2;
const SIZE_ERROR: &str = "Compressed clipboard config exceeds the supported size";

pub(super) fn encode(toml: &str) -> Result<String, String> {
    if toml.len() > MAX_TOML_BYTES {
        return Err(SIZE_ERROR.into());
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(toml.as_bytes())
        .map_err(|e| e.to_string())?;
    let compressed = encoder.finish().map_err(|e| e.to_string())?;
    let payload = URL_SAFE_NO_PAD.encode(compressed);
    Ok(format!("{FORMAT_PREFIX}{FORMAT_VERSION}:{payload}"))
}

pub(super) fn decode(text: &str) -> Result<Cow<'_, str>, String> {
    let envelope = text
        .trim()
        .strip_prefix(FORMAT_PREFIX)
        .and_then(|formatted| formatted.split_once(':'))
        .filter(|(version, _)| !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit()));
    let Some((version, payload)) = envelope else {
        return Ok(Cow::Borrowed(text));
    };
    if version != FORMAT_VERSION {
        return Err("Unsupported Frog clipboard config version".into());
    }
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(SIZE_ERROR.into());
    }
    let compressed = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| "Invalid Base64URL in Frog clipboard config")?;
    let mut decoder = GzDecoder::new(compressed.as_slice());
    let mut decompressed = Vec::new();
    decoder
        .by_ref()
        .take((MAX_TOML_BYTES + 1) as u64)
        .read_to_end(&mut decompressed)
        .map_err(|_| "Invalid gzip data in Frog clipboard config")?;
    if decompressed.len() > MAX_TOML_BYTES {
        return Err(SIZE_ERROR.into());
    }
    if !decoder.into_inner().is_empty() {
        return Err("Unexpected data after gzip member in Frog clipboard config".into());
    }
    String::from_utf8(decompressed)
        .map(Cow::Owned)
        .map_err(|_| "Frog clipboard config must contain UTF-8 TOML".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_utf8_toml_and_accepts_plain_text() {
        let plain =
            "frog-config-version = 'note: legacy'\nversion = 1\ndevices = []\n# Kettle 70 °C\n";
        let encoded = encode(plain).unwrap();
        let payload = encoded.strip_prefix("frog-config-v1:").unwrap();
        assert!(payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        assert_eq!(decode(&format!("\n{encoded}\r\n")).unwrap(), plain);
        assert!(matches!(decode(plain).unwrap(), Cow::Borrowed(value) if value == plain));
    }

    #[test]
    fn rejects_invalid_envelopes() {
        assert!(decode("frog-config-v2:abcd").is_err());
        assert!(decode("frog-config-v1:%%%%").is_err());
        assert!(decode("frog-config-v1:YWJjZA").is_err());

        let encoded = encode("version = 1").unwrap();
        let payload = encoded.strip_prefix("frog-config-v1:").unwrap();
        let mut compressed = URL_SAFE_NO_PAD.decode(payload).unwrap();
        compressed.push(0);
        let trailing = URL_SAFE_NO_PAD.encode(&compressed);
        assert!(decode(&format!("frog-config-v1:{trailing}")).is_err());
        compressed.truncate(compressed.len() - 2);
        let truncated = URL_SAFE_NO_PAD.encode(&compressed);
        assert!(decode(&format!("frog-config-v1:{truncated}")).is_err());
    }

    #[test]
    fn rejects_oversized_decompression() {
        let plain = "x".repeat(MAX_TOML_BYTES + 1);
        assert_eq!(encode(&plain).unwrap_err(), SIZE_ERROR);
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(plain.as_bytes()).unwrap();
        let payload = URL_SAFE_NO_PAD.encode(encoder.finish().unwrap());
        assert_eq!(
            decode(&format!("frog-config-v1:{payload}")).unwrap_err(),
            SIZE_ERROR
        );
    }
}
