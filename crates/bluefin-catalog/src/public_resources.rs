//! Portable selection and response validation for complete public documents and images.
//! Every resource is re-resolved from a permitted catalog item; callers never supply an asset URL.
use crate::{
    external_sources,
    free_libraries::{self, Item, Result},
};
use alloc::{
    format,
    string::{String, ToString},
};
use base64_022::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2_010::{Digest, Sha256};

pub const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_BINARY_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 12 * 1024 * 1024;
const MAX_ITEM_BYTES: usize = 64 * 1024;
const MIME_TYPES: [&str; 4] = ["text/plain", "application/pdf", "image/png", "image/jpeg"];

#[derive(Clone)]
pub struct Request {
    plan: Value,
    source_id: String,
    item_id: String,
    action: String,
    country: Option<String>,
}
impl Request {
    pub fn parse(input: &Value) -> Result<Self> {
        if serde_json::to_vec(input)
            .map_err(|_| "Invalid resource request")?
            .len()
            > 16 * 1024
        {
            return Err("Public resource request limit");
        }
        let fields = input.as_object().ok_or("Choose an exact public resource")?;
        let external = match input["operation"].as_str() {
            Some("freeLibraryResource") => false,
            Some("externalSourceResource") => true,
            _ => return Err("Choose a public resource operation"),
        };
        if fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "operation"
                    | "sourceId"
                    | "itemId"
                    | "country"
                    | "enabled"
                    | "freeLibrariesEnabled"
                    | "action"
            ) && !(external && matches!(key.as_str(), "source" | "cursor"))
        }) {
            return Err("Public resources do not accept credentials, media URLs or extra fields");
        }
        let action = input["action"]
            .as_str()
            .filter(|s| matches!(*s, "read" | "download"))
            .ok_or("Choose a permitted document or image action")?
            .to_string();
        let mut plan = input.clone();
        plan["operation"] = if external {
            "externalSourcePlan"
        } else {
            "freeLibraryPlan"
        }
        .into();
        let country = if external {
            external_sources::Request::parse(&plan)?.country
        } else {
            free_libraries::Request::parse(&plan)?.country
        };
        Ok(Self {
            source_id: input["sourceId"].as_str().ok_or("Choose a source")?.into(),
            item_id: input["itemId"].as_str().ok_or("Choose an item")?.into(),
            action,
            country,
            plan,
        })
    }
    pub fn plan_input(&self) -> &Value {
        &self.plan
    }
    pub fn external(&self) -> bool {
        self.plan["operation"] == "externalSourcePlan"
    }
    pub fn descriptor(&self) -> Value {
        json!({"schema":1,"sourceId":self.source_id,"itemId":self.item_id,
            "maxTextBytes":MAX_TEXT_BYTES,"maxBinaryBytes":MAX_BINARY_BYTES,
            "maxResponseBytes":MAX_RESPONSE_BYTES,"mimeTypes":MIME_TYPES})
    }
    fn item(&self, value: &Value, mime: &str) -> Result<Item> {
        if serde_json::to_vec(value)
            .map_err(|_| "Invalid resource item")?
            .len()
            > MAX_ITEM_BYTES
        {
            return Err("Public resource metadata limit");
        }
        let item: Item =
            serde_json::from_value(value.clone()).map_err(|_| "Invalid resource item")?;
        if item.source_id != self.source_id
            || item.id != self.item_id
            || item.has_children
            || !item.permitted_actions.contains(&self.action)
            || (!item.allowed_countries.is_empty()
                && !self
                    .country
                    .as_ref()
                    .is_some_and(|country| item.allowed_countries.contains(country)))
            || !MIME_TYPES.contains(&mime)
            || (matches!(mime, "text/plain" | "application/pdf") && item.kind != "book")
            || (mime.starts_with("image/") && (item.kind != "image" || self.action != "download"))
        {
            return Err("The selected resource is not permitted under the current source settings");
        }
        Ok(item)
    }
}
pub fn prepare(input: &Value) -> Result<Value> {
    Ok(Request::parse(input)?.descriptor())
}

pub struct Selection {
    request: Request,
    item: Value,
    url: String,
    mime: String,
}
impl Selection {
    pub fn from_plan(request: Request, plan: &Value) -> Result<Self> {
        if plan["schema"] != 1
            || plan["sourceId"] != request.source_id
            || plan["itemId"] != request.item_id
        {
            return Err("The publisher returned a different resource");
        }
        let mime = plan["mimeType"]
            .as_str()
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        request.item(&plan["item"], &mime)?;
        let raw = plan["streamUrl"]
            .as_str()
            .ok_or("The selected resource has no file")?;
        let url = external_sources::public_url(raw)?;
        if url.query_pairs().any(|(key, _)| {
            matches!(
                key.to_ascii_lowercase().as_str(),
                "token"
                    | "access_token"
                    | "auth"
                    | "authorization"
                    | "api_key"
                    | "apikey"
                    | "key"
                    | "password"
                    | "passwd"
                    | "signature"
                    | "sig"
                    | "hdnea"
                    | "hdnts"
            )
        }) {
            return Err("Public resources do not accept credential-bearing files");
        }
        Ok(Self {
            request,
            item: plan["item"].clone(),
            url: url.to_string(),
            mime,
        })
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn mime(&self) -> &str {
        &self.mime
    }
    pub fn max_bytes(&self) -> usize {
        if self.mime == "text/plain" {
            MAX_TEXT_BYTES
        } else {
            MAX_BINARY_BYTES
        }
    }
    pub fn complete(&self, bytes: &[u8], supplied_mime: &str) -> Result<Value> {
        if supplied_mime != self.mime {
            return Err("The resource media type changed");
        }
        check_bytes(bytes, &self.mime)?;
        let mut value = json!({"schema":1,"sourceId":self.request.source_id,"itemId":self.request.item_id,
            "mimeType":self.mime,"byteCount":bytes.len(),"contentSha256":digest(bytes),"item":self.item});
        if self.mime == "text/plain" {
            value["text"] = core::str::from_utf8(bytes)
                .map_err(|_| "This text edition is not UTF-8")?
                .into();
        } else {
            value["base64"] = STANDARD.encode(bytes).into();
        }
        Ok(value)
    }
}
fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Response {
    schema: u8,
    source_id: String,
    item_id: String,
    mime_type: String,
    byte_count: usize,
    content_sha256: String,
    item: Value,
    text: Option<String>,
    base64: Option<String>,
}
/// Recheck selection, rights, byte count, type and integrity after the anonymous host reply.
pub fn complete_response(input: &Value, response: &Value) -> Result<Value> {
    let request = Request::parse(input)?;
    if serde_json::to_vec(response)
        .map_err(|_| "Invalid resource response")?
        .len()
        > MAX_RESPONSE_BYTES
    {
        return Err("Public resource response limit");
    }
    let value: Response =
        serde_json::from_value(response.clone()).map_err(|_| "Invalid resource response")?;
    if value.schema != 1 || value.source_id != request.source_id || value.item_id != request.item_id
    {
        return Err("The resource belongs to a different selection");
    }
    request.item(&value.item, &value.mime_type)?;
    let bytes = match (&value.text, &value.base64, value.mime_type.as_str()) {
        (Some(text), None, "text/plain") if text.len() <= MAX_TEXT_BYTES => {
            text.as_bytes().to_vec()
        }
        (None, Some(encoded), mime)
            if mime != "text/plain" && encoded.len() <= MAX_BINARY_BYTES.div_ceil(3) * 4 =>
        {
            STANDARD
                .decode(encoded)
                .map_err(|_| "Invalid public resource encoding")?
        }
        _ => return Err("The public resource has an invalid representation"),
    };
    check_bytes(&bytes, &value.mime_type)?;
    if value.byte_count != bytes.len() || value.content_sha256 != digest(&bytes) {
        return Err("The complete resource integrity check failed");
    }
    Ok(response.clone())
}
fn dimensions(width: u32, height: u32) -> Result<()> {
    if width == 0
        || height == 0
        || width > 16384
        || height > 16384
        || u64::from(width) * u64::from(height) > 40_000_000
    {
        return Err("The image dimensions exceed the viewer limit");
    }
    Ok(())
}
fn jpeg_dimensions(bytes: &[u8]) -> Result<()> {
    if !bytes.starts_with(&[0xff, 0xd8]) || !bytes.ends_with(&[0xff, 0xd9]) {
        return Err("The publisher did not return a complete JPEG image");
    }
    let mut offset = 2;
    for _ in 0..1024 {
        if offset >= bytes.len().min(256 * 1024) || bytes[offset] != 0xff {
            break;
        }
        while offset < bytes.len() && bytes[offset] == 0xff {
            offset += 1;
        }
        let marker = *bytes.get(offset).ok_or("Invalid JPEG image")?;
        offset += 1;
        if matches!(marker, 0xd8 | 0xd9 | 0xda | 0x00) {
            break;
        }
        if matches!(marker, 0x01 | 0xd0..=0xd7) {
            continue;
        }
        let length = bytes.get(offset..offset + 2).ok_or("Invalid JPEG image")?;
        let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
        if length < 2
            || offset
                .checked_add(length)
                .is_none_or(|end| end > bytes.len())
        {
            break;
        }
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            let frame = bytes
                .get(offset + 2..offset + 7)
                .ok_or("Invalid JPEG dimensions")?;
            return dimensions(
                u32::from(u16::from_be_bytes([frame[3], frame[4]])),
                u32::from(u16::from_be_bytes([frame[1], frame[2]])),
            );
        }
        offset += length;
    }
    Err("The image has no supported bounded JPEG dimensions")
}
fn check_bytes(bytes: &[u8], mime: &str) -> Result<()> {
    let limit = if mime == "text/plain" {
        MAX_TEXT_BYTES
    } else {
        MAX_BINARY_BYTES
    };
    if bytes.is_empty() || bytes.len() > limit {
        return Err("The complete resource exceeds the reader limit");
    }
    match mime {
        "text/plain" => {
            let text = core::str::from_utf8(bytes).map_err(|_| "This text edition is not UTF-8")?;
            if text
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t' | '\u{000c}'))
            {
                return Err("The publisher did not return supported plain text");
            }
        }
        "application/pdf" => {
            if !bytes.starts_with(b"%PDF-")
                || !bytes[bytes.len().saturating_sub(1024)..]
                    .windows(5)
                    .any(|w| w == b"%%EOF")
            {
                return Err("The publisher did not return a complete PDF document");
            }
        }
        "image/png" => {
            if bytes.len() < 33
                || !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                || bytes[8..16] != *b"\0\0\0\rIHDR"
                || !bytes.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
            {
                return Err("The publisher did not return a complete PNG image");
            }
            dimensions(
                u32::from_be_bytes(bytes[16..20].try_into().map_err(|_| "Invalid PNG width")?),
                u32::from_be_bytes(bytes[20..24].try_into().map_err(|_| "Invalid PNG height")?),
            )?;
        }
        "image/jpeg" => jpeg_dimensions(bytes)?,
        _ => return Err("This resource format needs its original publisher or a system reader"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input() -> Value {
        json!({"operation":"freeLibraryResource","sourceId":"gutenberg","itemId":"ebook-11",
        "country":"US","enabled":true,"freeLibrariesEnabled":true,"action":"read"})
    }
    fn plan() -> Value {
        json!({"schema":1,"sourceId":"gutenberg","itemId":"ebook-11",
        "mimeType":"text/plain","streamUrl":"https://gutenberg.pglaf.org/cache/epub/11/pg11.txt",
        "item":{"sourceId":"gutenberg","id":"ebook-11","title":"Book","kind":"book","creator":"Author",
        "description":"","durationSeconds":null,"artwork":null,"sourceUrl":"https://www.gutenberg.org/ebooks/11",
        "license":{"name":"Public domain","url":"https://www.gutenberg.org/policy/license.html","label":"US"},
        "attribution":"Author","allowedCountries":["US"],"permittedActions":["read","download","openSource"],"hasChildren":false}})
    }
    #[test]
    fn resource_selection_rejects_credentials_urls_disabled_sources_and_media_actions() {
        assert!(prepare(&input()).is_ok());
        for (field, value) in [
            ("url", json!("https://example.org/file")),
            ("token", json!("secret")),
            ("enabled", json!(false)),
            ("freeLibrariesEnabled", json!(false)),
            ("country", json!("CA")),
            ("action", json!("play")),
            ("clientPlatform", json!("browser")),
        ] {
            let mut request = input();
            request[field] = value;
            assert!(prepare(&request).is_err(), "{field}");
        }
    }
    #[test]
    fn resource_country_normalization_matches_catalog_plans_and_complete_responses() {
        for country in ["US", "us", "Us", "uS"] {
            let mut request = input();
            request["country"] = country.into();
            let selected =
                Selection::from_plan(Request::parse(&request).unwrap(), &plan()).unwrap();
            let response = selected.complete(b"Complete book", "text/plain").unwrap();
            assert_eq!(complete_response(&request, &response).unwrap(), response);
        }
    }
    #[test]
    fn resource_plan_binds_identity_permission_kind_and_current_country() {
        assert!(Selection::from_plan(Request::parse(&input()).unwrap(), &plan()).is_ok());
        for (pointer, value) in [
            ("/itemId", json!("ebook-1342")),
            ("/item/id", json!("ebook-1342")),
            ("/item/kind", json!("movie")),
            ("/item/permittedActions", json!(["openSource"])),
            ("/item/allowedCountries", json!(["GB"])),
            ("/mimeType", json!("text/html")),
            (
                "/streamUrl",
                json!("https://example.org/book?access_token=private"),
            ),
            ("/streamUrl", json!("https://127.0.0.1/book")),
        ] {
            let mut selected = plan();
            *selected.pointer_mut(pointer).unwrap() = value;
            assert!(
                Selection::from_plan(Request::parse(&input()).unwrap(), &selected).is_err(),
                "{pointer}"
            );
        }
    }
    #[test]
    fn complete_text_preserves_unicode_and_rejects_truncation_substitution_and_extra_fields() {
        let selected = Selection::from_plan(Request::parse(&input()).unwrap(), &plan()).unwrap();
        let response = selected
            .complete("Complete café 海 book\n".as_bytes(), "text/plain")
            .unwrap();
        assert_eq!(complete_response(&input(), &response).unwrap(), response);
        for (field, value) in [
            ("text", json!("truncated")),
            ("itemId", json!("ebook-1342")),
            ("contentSha256", json!("0".repeat(64))),
            ("url", json!("https://example.org/")),
        ] {
            let mut altered = response.clone();
            altered[field] = value;
            assert!(complete_response(&input(), &altered).is_err(), "{field}");
        }
        assert!(selected.complete(b"text\0binary", "text/plain").is_err());
        assert!(selected.complete(b"text", "text/html").is_err());
    }
    #[test]
    fn resources_reject_incomplete_pdf_images_and_unbounded_pixels() {
        assert!(check_bytes(b"%PDF-1.7\nfixture\n%%EOF\n", "application/pdf").is_ok());
        assert!(check_bytes(b"%PDF-1.7\ntruncated", "application/pdf").is_err());
        assert!(check_bytes(b"<html>not an image</html>", "image/png").is_err());
        assert!(dimensions(4000, 5000).is_ok());
        assert!(dimensions(16000, 16000).is_err());
        assert!(dimensions(0, 10).is_err());
        assert!(check_bytes(&[0xff, 0xd8, 0xff, 0xd9], "image/jpeg").is_err());
    }
    #[test]
    fn external_resource_retains_exact_descriptor_cursor_and_rejects_media_url_fields() {
        let inspected =
            external_sources::inspect(&json!({"operation":"externalSourceInspect","country":"US",
            "source":{"kind":"opds","url":"https://example.org/catalog.xml"}}))
            .unwrap();
        let input = json!({"operation":"externalSourceResource","source":inspected["descriptor"],
            "sourceId":inspected["source"]["id"],"itemId":format!("entry-{}","a".repeat(32)),
            "country":"us","enabled":true,"freeLibrariesEnabled":true,"action":"read"});
        assert!(prepare(&input).is_ok());
        let mut selected_plan = plan();
        selected_plan["sourceId"] = input["sourceId"].clone();
        selected_plan["itemId"] = input["itemId"].clone();
        selected_plan["item"]["sourceId"] = input["sourceId"].clone();
        selected_plan["item"]["id"] = input["itemId"].clone();
        let selected =
            Selection::from_plan(Request::parse(&input).unwrap(), &selected_plan).unwrap();
        let response = selected.complete(b"Complete book", "text/plain").unwrap();
        assert_eq!(complete_response(&input, &response).unwrap(), response);
        let mut changed = input;
        changed["streamUrl"] = "https://example.org/arbitrary".into();
        assert!(prepare(&changed).is_err());
    }
}
