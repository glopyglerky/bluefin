//! A bounded request to an already signed-in account owner. BR2 contains an
//! offer capability for a separate approval-return listener. Its holder can
//! offer their authorized account; the request alone does not identify an
//! intended NAS or authorize one. Enrollment still proves the key over PQ TLS.
use crate::{
    ConnectInvite, Error, InviteIntent, Result,
    capsule::{base32_decode, base32_encode},
};
use sha2::{Digest, Sha256};

pub const SERVICE: &str = "bluefin/device-approval-request/1";
pub const MAX_LIFETIME_MS: u64 = crate::MAX_CONNECT_WINDOW_SECONDS * 1_000;
/// Request presentation can tolerate a slightly ahead receiving-device clock.
/// This never extends the separately server-timed approval invitation.
pub const MAX_CLOCK_SKEW_MS: u64 = 30_000;
pub const MAX_REQUEST_CODE_BYTES: usize = 2048;
/// A separate return transport; it never carries an account session.
pub const RETURN_SERVICE: &str = "bluefin/device-approval-return/1";
/// Presentation protocol for requests with an automatic return route.
pub const AUTOMATIC_SERVICE: &str = "bluefin/device-approval-request/2";
const LEGACY_MAX_CODE_BYTES: usize = 512;
const MAX_BINARY: usize = 1024;
const MAGIC: &[u8; 4] = b"BR\x01\0";
const RETURN_MAGIC: &[u8; 4] = b"BR\x02\0";
const CHECK_DOMAIN: &[u8] = b"bluefin/device-request/checksum/v1\0";
const MAX_LABEL_BYTES: usize = 128;
const FIXED_BYTES: usize = 4 + 8 + 8 + 32 + 1 + 8;

/// A receiving installation's key fingerprint and optional single-purpose return route.
/// The return route can receive a receiver-bound approval; it grants no NAS account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceApprovalRequest {
    pub issued_at_unix_ms: u64,
    pub expires_at_unix_ms: u64,
    pub recipient_fingerprint: [u8; 32],
    pub device_label: String,
    /// Single-purpose return capability; account and peer services are rejected.
    pub return_invitation: Option<Box<ConnectInvite>>,
}

impl DeviceApprovalRequest {
    pub fn new(fingerprint: [u8; 32], label: String, now_unix_ms: u64) -> Result<Self> {
        Self::new_with_lifetime(
            fingerprint,
            label,
            now_unix_ms,
            crate::DEFAULT_CONNECT_WINDOW_SECONDS,
        )
    }

    pub fn new_with_lifetime(
        fingerprint: [u8; 32],
        label: String,
        now_unix_ms: u64,
        lifetime_seconds: u64,
    ) -> Result<Self> {
        let lifetime_ms = lifetime_seconds
            .checked_mul(1_000)
            .ok_or(Error::InvalidFields)?;
        let value = Self {
            issued_at_unix_ms: now_unix_ms,
            expires_at_unix_ms: now_unix_ms
                .checked_add(lifetime_ms)
                .ok_or(Error::InvalidFields)?,
            recipient_fingerprint: fingerprint,
            device_label: label,
            return_invitation: None,
        };
        value.validate()?;
        Ok(value)
    }

    /// Bind an existing request to its private, separately keyed return listener.
    pub fn with_return(mut self, invitation: ConnectInvite) -> Result<Self> {
        self.return_invitation = Some(Box::new(invitation));
        self.validate()?;
        Ok(self)
    }

    /// Exact presentation service for this version of the request.
    pub fn service(&self) -> &'static str {
        if self.return_invitation.is_some() {
            AUTOMATIC_SERVICE
        } else {
            SERVICE
        }
    }

    /// Hash the canonical grouped request text, independent of input spelling.
    pub fn request_hash(&self) -> Result<[u8; 32]> {
        Ok(Sha256::digest(self.to_code()?.as_bytes()).into())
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
        if let Some(invite) = &self.return_invitation {
            invite.require_service(RETURN_SERVICE)?;
            if invite.intent != InviteIntent::Login
                || invite.account_hint.is_some()
                || invite.authority_id != invite.endpoint_id
                || invite.authority_generation != 1
                || invite.expires_at_unix_ms != self.expires_at_unix_ms
            {
                return Err(Error::InvalidFields);
            }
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
        bytes.extend_from_slice(if self.return_invitation.is_some() {
            RETURN_MAGIC
        } else {
            MAGIC
        });
        bytes.extend_from_slice(&self.issued_at_unix_ms.to_be_bytes());
        bytes.extend_from_slice(&self.expires_at_unix_ms.to_be_bytes());
        bytes.extend_from_slice(&self.recipient_fingerprint);
        bytes.push(self.device_label.len() as u8);
        bytes.extend_from_slice(self.device_label.as_bytes());
        if let Some(invite) = &self.return_invitation {
            let encoded = invite.to_bytes()?;
            bytes.extend_from_slice(&(encoded.len() as u16).to_be_bytes());
            bytes.extend_from_slice(&encoded);
        }
        if bytes.len() + 8 > MAX_BINARY {
            return Err(Error::TooLarge);
        }
        bytes.extend_from_slice(&checksum(&bytes));
        Ok(bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < FIXED_BYTES || bytes.len() > MAX_BINARY {
            return Err(Error::InvalidCode);
        }
        let automatic = match &bytes[..4] {
            value if value == MAGIC => false,
            value if value == RETURN_MAGIC => true,
            _ => return Err(Error::UnsupportedVersion),
        };
        let label_len = usize::from(bytes[52]);
        let label_end = 53 + label_len;
        let payload_end = bytes.len() - 8;
        if label_len > MAX_LABEL_BYTES
            || label_end > payload_end
            || checksum(&bytes[..payload_end]) != bytes[payload_end..]
        {
            return Err(Error::InvalidCode);
        }
        let return_invitation = if automatic {
            let length_end = label_end + 2;
            if length_end > payload_end {
                return Err(Error::InvalidCode);
            }
            let length = usize::from(u16::from_be_bytes(
                bytes[label_end..length_end]
                    .try_into()
                    .map_err(|_| Error::InvalidCode)?,
            ));
            if length_end + length != payload_end {
                return Err(Error::InvalidCode);
            }
            Some(Box::new(ConnectInvite::from_bytes(
                &bytes[length_end..payload_end],
            )?))
        } else {
            if label_end != payload_end {
                return Err(Error::InvalidCode);
            }
            None
        };
        let value = Self {
            issued_at_unix_ms: u64::from_be_bytes(
                bytes[4..12].try_into().map_err(|_| Error::InvalidCode)?,
            ),
            expires_at_unix_ms: u64::from_be_bytes(
                bytes[12..20].try_into().map_err(|_| Error::InvalidCode)?,
            ),
            recipient_fingerprint: bytes[20..52].try_into().map_err(|_| Error::InvalidCode)?,
            device_label: std::str::from_utf8(&bytes[53..label_end])
                .map_err(|_| Error::InvalidCode)?
                .to_owned(),
            return_invitation,
        };
        value.validate()?;
        Ok(value)
    }

    /// Grouped Crockford base32 with a checksum for input mistakes, not a signature.
    pub fn to_code(&self) -> Result<String> {
        let raw = base32_encode(&self.to_bytes()?);
        let mut code = String::from(if self.return_invitation.is_some() {
            "BR2-"
        } else {
            "BR1-"
        });
        for (index, ch) in raw.chars().enumerate() {
            if index > 0 && index % 5 == 0 {
                code.push('-');
            }
            code.push(ch);
        }
        Ok(code)
    }

    pub fn parse(input: &str) -> Result<Self> {
        let original_len = input.len();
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
        let (body, automatic) = if let Some(body) = compact.strip_prefix("BR1") {
            if original_len > LEGACY_MAX_CODE_BYTES {
                return Err(Error::TooLarge);
            }
            (body, false)
        } else {
            (
                compact
                    .strip_prefix("BR2")
                    .ok_or(Error::UnsupportedVersion)?,
                true,
            )
        };
        let request = Self::from_bytes(&base32_decode(body)?)?;
        if request.return_invitation.is_some() != automatic {
            return Err(Error::InvalidCode);
        }
        Ok(request)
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
        value.expires_at_unix_ms = value.issued_at_unix_ms + MAX_LIFETIME_MS + 1;
        assert!(value.to_code().is_err());
        assert!(DeviceApprovalRequest::new([1; 32], "Phone".into(), u64::MAX).is_err());
    }
    #[test]
    fn selectable_lifetimes_round_trip_and_respect_the_exact_deadline() {
        let issued_at = 1_000_000;
        for seconds in [300, 900, 1_800, 3_600, 7_200] {
            let request = DeviceApprovalRequest::new_with_lifetime(
                [7; 32],
                "Living Room TV".into(),
                issued_at,
                seconds,
            )
            .unwrap();
            let code = request.to_code().unwrap();
            let deadline = issued_at + seconds * 1_000;
            assert_eq!(request.expires_at_unix_ms, deadline);
            assert_eq!(
                DeviceApprovalRequest::parse_at(&code, deadline - 1).unwrap(),
                request
            );
            assert!(matches!(
                DeviceApprovalRequest::parse_at(&code, deadline),
                Err(Error::Expired)
            ));
        }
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

    fn automatic_request() -> DeviceApprovalRequest {
        let request = request();
        let route = ConnectInvite {
            authority_id: [1; 32],
            authority_generation: 1,
            authority_epoch: [2; 32],
            endpoint_id: [1; 32],
            server_certificate_sha256: [3; 32],
            invitation_id: [4; 32],
            secret: [5; 32],
            expires_at_unix_ms: request.expires_at_unix_ms,
            service: RETURN_SERVICE.into(),
            intent: InviteIntent::Login,
            account_hint: None,
            relay_urls: Vec::new(),
            direct_addresses: vec![([127, 0, 0, 1], 1234).into()],
        };
        request.with_return(route).unwrap()
    }
    #[test]
    fn automatic_request_roundtrips_only_its_bounded_separate_return_service() {
        let request = automatic_request();
        let code = request.to_code().unwrap();
        assert!(code.starts_with("BR2-"));
        assert!(code.len() <= MAX_REQUEST_CODE_BYTES);
        assert_eq!(
            DeviceApprovalRequest::parse_at(&code, 1_000_000).unwrap(),
            request
        );
        assert_eq!(
            DeviceApprovalRequest::parse(&format!("bluefin://connect/{}", code.to_lowercase()))
                .unwrap(),
            request
        );
        assert_eq!(request.service(), AUTOMATIC_SERVICE);
        assert!(DeviceApprovalRequest::parse(&code.replacen("BR2", "BR1", 1)).is_err());
        assert!(ConnectInvite::parse(&code).is_err());
        for wrong in ["service", "intent", "account", "expiry", "endpoint"] {
            let mut changed = request.clone();
            let route = changed.return_invitation.as_mut().unwrap();
            match wrong {
                "service" => route.service = "bluefin/device-link/2".into(),
                "intent" => route.intent = InviteIntent::Signup,
                "account" => route.account_hint = Some([6; 32]),
                "expiry" => route.expires_at_unix_ms += 1,
                _ => route.authority_id = [7; 32],
            }
            assert!(changed.to_code().is_err(), "{wrong}");
        }
    }
    #[test]
    fn automatic_request_hash_is_exact_canonical_text_and_all_bytes_are_checked() {
        let request = automatic_request();
        let code = request.to_code().unwrap();
        assert_eq!(
            request.request_hash().unwrap(),
            <[u8; 32]>::from(Sha256::digest(code.as_bytes()))
        );
        let bytes = request.to_bytes().unwrap();
        for index in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[index] ^= 1;
            assert!(
                DeviceApprovalRequest::from_bytes(&changed).is_err(),
                "byte {index}"
            );
        }
        let compact = code.replace('-', "").to_lowercase();
        assert_eq!(
            DeviceApprovalRequest::parse(&compact)
                .unwrap()
                .request_hash()
                .unwrap(),
            request.request_hash().unwrap()
        );
    }
}
