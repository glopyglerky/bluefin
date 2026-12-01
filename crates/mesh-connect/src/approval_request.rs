//! A bounded request to an already signed-in account owner. This is public,
//! untrusted presentation data, never an invitation or proof of authority.
//! The issuer must confirm the request; enrollment proves the key over PQ TLS.
use crate::{
    ConnectInvite, Error, Result,
    capsule::{base32_decode, base32_encode},
};
use sha2::{Digest, Sha256};

pub const SERVICE: &str = "bluefin/device-approval-request/1";
pub const MAX_LIFETIME_MS: u64 = 300_000;
/// Request presentation can tolerate a slightly ahead receiving-device clock.
/// This never extends the separately server-timed approval invitation.
pub const MAX_CLOCK_SKEW_MS: u64 = 30_000;
pub const MAX_REQUEST_CODE_BYTES: usize = 512;
const MAGIC: &[u8; 4] = b"BR\x01\0";
const CHECK_DOMAIN: &[u8] = b"bluefin/device-request/checksum/v1\0";
const MAX_LABEL_BYTES: usize = 128;
const FIXED_BYTES: usize = 4 + 8 + 8 + 32 + 1 + 8;

/// A receiving installation's public key fingerprint and display name only.
/// No account, server address, relay or bearer capability can enter this type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceApprovalRequest {
    pub issued_at_unix_ms: u64,
    pub expires_at_unix_ms: u64,
    pub recipient_fingerprint: [u8; 32],
    pub device_label: String,
}

impl DeviceApprovalRequest {
    pub fn new(fingerprint: [u8; 32], label: String, now_unix_ms: u64) -> Result<Self> {
        let value = Self {
            issued_at_unix_ms: now_unix_ms,
            expires_at_unix_ms: now_unix_ms
                .checked_add(MAX_LIFETIME_MS)
                .ok_or(Error::InvalidFields)?,
            recipient_fingerprint: fingerprint,
            device_label: label,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn validate(&self) -> Result<()> {
        let lifetime = self
            .expires_at_unix_ms
            .checked_sub(self.issued_at_unix_ms)
            .ok_or(Error::InvalidFields)?;
        if self.issued_at_unix_ms == 0 || lifetime == 0 || lifetime > MAX_LIFETIME_MS
            || self.recipient_fingerprint == [0; 32]
            || self.device_label.is_empty() || self.device_label.len() > MAX_LABEL_BYTES
            || self.device_label.trim() != self.device_label
            || self.device_label.chars().any(|c| c.is_control()
                || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        {
            return Err(Error::InvalidFields);
        }
        Ok(())
    }

    pub fn validate_at(&self, now_unix_ms: u64) -> Result<()> {
        self.validate()?;
        if self.expires_at_unix_ms <= now_unix_ms {
            return Err(Error::Expired);
        }
        if self.issued_at_unix_ms > now_unix_ms.saturating_add(MAX_CLOCK_SKEW_MS) {
            return Err(Error::InvalidFields);
        }
        Ok(())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut bytes = Vec::with_capacity(FIXED_BYTES + self.device_label.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.issued_at_unix_ms.to_be_bytes());
        bytes.extend_from_slice(&self.expires_at_unix_ms.to_be_bytes());
        bytes.extend_from_slice(&self.recipient_fingerprint);
        bytes.push(self.device_label.len() as u8);
        bytes.extend_from_slice(self.device_label.as_bytes());
        bytes.extend_from_slice(&checksum(&bytes));
        Ok(bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < FIXED_BYTES || bytes.len() > FIXED_BYTES + MAX_LABEL_BYTES {
            return Err(Error::InvalidCode);
        }
        if &bytes[..4] != MAGIC {
            return Err(Error::UnsupportedVersion);
        }
        let label_len = usize::from(bytes[52]);
        if bytes.len() != FIXED_BYTES + label_len
            || checksum(&bytes[..bytes.len() - 8]) != bytes[bytes.len() - 8..]
        {
            return Err(Error::InvalidCode);
        }
        let value = Self {
            issued_at_unix_ms: u64::from_be_bytes(
                bytes[4..12].try_into().map_err(|_| Error::InvalidCode)?,
            ),
            expires_at_unix_ms: u64::from_be_bytes(
                bytes[12..20].try_into().map_err(|_| Error::InvalidCode)?,
            ),
            recipient_fingerprint: bytes[20..52].try_into().map_err(|_| Error::InvalidCode)?,
            device_label: std::str::from_utf8(&bytes[53..53 + label_len])
                .map_err(|_| Error::InvalidCode)?
                .to_owned(),
        };
        value.validate()?;
        Ok(value)
    }

    /// Grouped Crockford base32 with a checksum for input mistakes, not a signature.
    pub fn to_code(&self) -> Result<String> {
        let raw = base32_encode(&self.to_bytes()?);
        let mut code = String::from("BR1-");
        for (index, ch) in raw.chars().enumerate() {
            if index > 0 && index % 5 == 0 {
                code.push('-');
            }
            code.push(ch);
        }
        Ok(code)
    }

    pub fn parse(input: &str) -> Result<Self> {
        if input.len() > MAX_REQUEST_CODE_BYTES {
            return Err(Error::TooLarge);
        }
        let input = input.trim_ascii();
        let payload = input.strip_prefix("bluefin://connect/").unwrap_or(input);
        if !payload.is_ascii() {
            return Err(Error::InvalidCode);
        }
        let compact: String = payload
            .chars()
            .filter(|c| *c != '-' && !c.is_ascii_whitespace())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let body = compact
            .strip_prefix("BR1")
            .ok_or(Error::UnsupportedVersion)?;
        Self::from_bytes(&base32_decode(body)?)
    }

    pub fn parse_at(input: &str, now_unix_ms: u64) -> Result<Self> {
        let value = Self::parse(input)?;
        value.validate_at(now_unix_ms)?;
        Ok(value)
    }

    pub(crate) fn looks_like(input: &str) -> bool {
        let input = input.trim_ascii();
        let payload = input.strip_prefix("bluefin://connect/").unwrap_or(input);
        payload
            .get(..2)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("BR"))
            && payload.as_bytes().get(2).is_some_and(u8::is_ascii_digit)
    }
}

fn checksum(bytes: &[u8]) -> [u8; 8] {
    let mut hash = Sha256::new();
    hash.update(CHECK_DOMAIN);
    hash.update(bytes);
    hash.finalize()[..8]
        .try_into()
        .expect("fixed digest prefix")
}

/// One parser for camera, uploaded image, pasted code and native URL dispatch.
/// Callers must distinguish a request preview from an authority-issued invitation.
#[derive(Clone, PartialEq, Eq)]
pub enum ConnectCode {
    Invitation(Box<ConnectInvite>),
    DeviceRequest(DeviceApprovalRequest),
}
impl ConnectCode {
    pub fn parse(input: &str) -> Result<Self> {
        if DeviceApprovalRequest::looks_like(input) {
            DeviceApprovalRequest::parse(input).map(Self::DeviceRequest)
        } else {
            ConnectInvite::parse(input).map(|invite| Self::Invitation(Box::new(invite)))
        }
    }
    pub fn parse_at(input: &str, now_unix_ms: u64) -> Result<Self> {
        let value = Self::parse(input)?;
        value.validate_at(now_unix_ms)?;
        Ok(value)
    }
    pub fn validate_at(&self, now_unix_ms: u64) -> Result<()> {
        match self {
            Self::Invitation(invite) => invite.validate_at(now_unix_ms),
            Self::DeviceRequest(request) => request.validate_at(now_unix_ms),
        }
    }
    pub fn to_code(&self) -> Result<String> {
        match self {
            Self::Invitation(invite) => invite.to_code(),
            Self::DeviceRequest(request) => request.to_code(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> DeviceApprovalRequest {
        DeviceApprovalRequest::new([7; 32], "Living Room TV".into(), 1_000_000).unwrap()
    }
    #[test]
    fn request_roundtrip_is_canonical_and_never_an_invitation() {
        let request = request();
        let code = request.to_code().unwrap();
        assert!(code.len() < MAX_REQUEST_CODE_BYTES);
        assert_eq!(
            DeviceApprovalRequest::parse_at(&code, 1_000_000).unwrap(),
            request
        );
        assert_eq!(
            DeviceApprovalRequest::parse(&format!("bluefin://connect/{}", code.to_lowercase()))
                .unwrap(),
            request
        );
        assert_eq!(
            DeviceApprovalRequest::parse(&code.replace('-', ""))
                .unwrap()
                .to_code()
                .unwrap(),
            code
        );
        assert!(ConnectInvite::parse(&code).is_err());
        assert!(matches!(
            ConnectCode::parse(&code).unwrap(),
            ConnectCode::DeviceRequest(_)
        ));
    }
    #[test]
    fn request_rejects_expiry_future_issue_and_extended_lifetime() {
        let mut value = request();
        assert!(
            value
                .validate_at(value.issued_at_unix_ms - MAX_CLOCK_SKEW_MS)
                .is_ok()
        );
        assert!(
            value
                .validate_at(value.issued_at_unix_ms - MAX_CLOCK_SKEW_MS - 1)
                .is_err()
        );
        assert!(value.validate_at(value.expires_at_unix_ms - 1).is_ok());
        assert!(matches!(
            value.validate_at(value.expires_at_unix_ms),
            Err(Error::Expired)
        ));
        value.expires_at_unix_ms += 1;
        assert!(value.to_code().is_err());
        assert!(DeviceApprovalRequest::new([1; 32], "Phone".into(), u64::MAX).is_err());
    }
    #[test]
    fn request_rejects_unbounded_ambiguous_or_controlled_labels() {
        for label in [
            "",
            " Phone",
            "Phone ",
            "Phone\nTV",
            "Phone\0",
            "Phone\u{202e}TV",
            "Phone\u{2028}TV",
        ] {
            assert!(DeviceApprovalRequest::new([7; 32], label.into(), 100).is_err());
        }
        assert!(DeviceApprovalRequest::new([7; 32], "é".repeat(65), 100).is_err());
        assert!(DeviceApprovalRequest::new([0; 32], "Phone".into(), 100).is_err());
        assert!(
            DeviceApprovalRequest::new([7; 32], "é".repeat(64), 100)
                .unwrap()
                .to_code()
                .unwrap()
                .len()
                <= MAX_REQUEST_CODE_BYTES
        );
    }
    #[test]
    fn request_rejects_changed_bytes_and_noncanonical_payloads() {
        let bytes = request().to_bytes().unwrap();
        for at in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[at] ^= 1;
            assert!(
                DeviceApprovalRequest::from_bytes(&changed).is_err(),
                "byte {at}"
            );
        }
        for value in [
            "https://example.invalid/#request=anything",
            "bluefin://connect/BR2-00000",
            "BR1-OIL",
            "{}",
        ] {
            assert!(DeviceApprovalRequest::parse(value).is_err());
        }
        let code = request().to_code().unwrap();
        assert!(DeviceApprovalRequest::parse(&(code.clone() + "0")).is_err());
        assert!(
            DeviceApprovalRequest::parse(&(" ".repeat(MAX_REQUEST_CODE_BYTES) + &code)).is_err()
        );
    }
}
