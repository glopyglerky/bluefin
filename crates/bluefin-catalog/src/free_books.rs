//! Complete, fixed-provenance public-domain text editions.
//! A URL or publisher response alone cannot authorize another or partial book.
use crate::free_libraries::{self as catalog, Plan, Request, Result};
use alloc::{format, string::String, vec::Vec};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2_010::{Digest, Sha256};

pub const MAX_TEXT_BYTES: usize = 1024 * 1024;
const REVIEWED: &str = include_str!("free_libraries/data/gutenberg-reviewed.json");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewedBooks {
    schema: u32,
    country: String,
    books: Vec<ReviewedBook>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewedBook {
    source_id: String,
    item_id: String,
    text_url: String,
    mime_type: String,
    observed_bytes: usize,
    observed_sha256: String,
    complete_utf8: bool,
    start_and_end_book_identity_verified: bool,
}

/// Only prepare can construct a production selection.
#[derive(Clone, Debug)]
pub struct Selection {
    plan: Plan,
    byte_count: usize,
    content_sha256: String,
    book_number: String,
}
impl Selection {
    pub fn url(&self) -> &str {
        &self.plan.stream_url
    }
    pub fn source_id(&self) -> &str {
        &self.plan.source_id
    }
    pub fn item_id(&self) -> &str {
        &self.plan.item_id
    }
    pub fn byte_count(&self) -> usize {
        self.byte_count
    }
    /// A fixed read operation, never a fetch-any-URL grant.
    pub fn descriptor(&self) -> Value {
        json!({"schema":1,"sourceId":self.source_id(),"itemId":self.item_id(),
            "mimeType":"text/plain","maxBytes":MAX_TEXT_BYTES,
            "byteCount":self.byte_count,"contentSha256":self.content_sha256})
    }
    /// Preserve every reviewed byte, including attribution, publisher markers,
    /// prefatory material and all supplied chapters.
    pub fn complete(&self, bytes: &[u8], mime_type: &str) -> Result<Value> {
        if !mime_type
            .split(';')
            .next()
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("text/plain"))
            || bytes.len() != self.byte_count
            || bytes.len() > MAX_TEXT_BYTES
        {
            return Err("The source did not return the complete reviewed text edition");
        }
        let digest = format!("{:x}", Sha256::digest(bytes));
        if digest != self.content_sha256 {
            return Err("This text edition changed; its source needs a new review");
        }
        let text =
            core::str::from_utf8(bytes).map_err(|_| "This text edition is not complete UTF-8")?;
        let start = format!(
            "*** START OF THE PROJECT GUTENBERG EBOOK {} ***",
            self.book_number
        );
        let end = format!(
            "*** END OF THE PROJECT GUTENBERG EBOOK {} ***",
            self.book_number
        );
        let Some(start_at) = text.find(&start) else {
            return Err("The text is missing its reviewed book identity");
        };
        let Some(end_at) = text.rfind(&end) else {
            return Err("The text is missing its complete-book ending");
        };
        if end_at <= start_at + start.len() {
            return Err("The source returned an incomplete book");
        }
        Ok(
            json!({"schema":1,"sourceId":self.source_id(),"itemId":self.item_id(),
            "mimeType":"text/plain","byteCount":bytes.len(),"contentSha256":digest,
            "item":self.plan.item,"text":text}),
        )
    }
}

pub fn prepare(input: &Value) -> Result<Selection> {
    let fields = input.as_object().ok_or("Choose a reviewed book")?;
    if input["operation"] != "freeLibraryReadText"
        || fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "operation"
                    | "sourceId"
                    | "itemId"
                    | "country"
                    | "enabled"
                    | "freeLibrariesEnabled"
            )
        })
    {
        return Err("Book reads accept only a reviewed identity and current library choices");
    }
    let mut plan_input = input.clone();
    plan_input["operation"] = json!("freeLibraryPlan");
    plan_input["action"] = json!("read");
    let request = Request::parse(&plan_input)?;
    let source = request.source()?;
    if source != "gutenberg" {
        return Err("This source has no reviewed full-text edition");
    }
    let item_id = request.item_id.as_deref().ok_or("Choose a reviewed book")?;
    let record = catalog::reviewed_records(source)?
        .into_iter()
        .find(|record| record.item.id == item_id)
        .ok_or("This book has not been reviewed")?;
    let plan = catalog::playback_plan(&request, &record)?;
    if plan.item.kind != "book" || plan.mime_type.as_deref() != Some("text/plain") {
        return Err("This selection has no reviewed plain-text edition");
    }
    let reviewed: ReviewedBooks =
        serde_json::from_str(REVIEWED).map_err(|_| "The reviewed book registry is unavailable")?;
    if reviewed.schema != 1 || reviewed.country != "US" {
        return Err("The reviewed book registry is unavailable");
    }
    let expected = reviewed
        .books
        .into_iter()
        .find(|book| book.source_id == source && book.item_id == item_id)
        .ok_or("This text edition has not been reviewed")?;
    if expected.text_url != plan.stream_url
        || expected.mime_type != "text/plain"
        || expected.observed_bytes == 0
        || expected.observed_bytes > MAX_TEXT_BYTES
        || expected.observed_sha256.len() != 64
        || !expected
            .observed_sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || !expected.complete_utf8
        || !expected.start_and_end_book_identity_verified
    {
        return Err("The reviewed text provenance is incomplete");
    }
    let book_number = item_id
        .strip_prefix("book-")
        .ok_or("Invalid reviewed book identity")?;
    if book_number.is_empty() || !book_number.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Invalid reviewed book identity");
    }
    Ok(Selection {
        plan,
        byte_count: expected.observed_bytes,
        content_sha256: expected.observed_sha256,
        book_number: book_number.into(),
    })
}

/// Revalidate the current selection and derive all displayed metadata from the
/// reviewed catalog, including after an anonymous HTTP read.
pub fn complete_response(input: &Value, response: &Value) -> Result<Value> {
    let selection = prepare(input)?;
    let text = response["text"]
        .as_str()
        .ok_or("The complete book text is missing")?;
    let mime_type = response["mimeType"]
        .as_str()
        .ok_or("The book media type is missing")?;
    let verified = selection.complete(text.as_bytes(), mime_type)?;
    if verified != *response {
        return Err("The book response does not match the reviewed selection");
    }
    Ok(verified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    fn input(id: &str) -> Value {
        json!({"operation":"freeLibraryReadText","sourceId":"gutenberg","itemId":id,
            "country":"US","enabled":true,"freeLibrariesEnabled":true})
    }
    fn synthetic() -> (Selection, Vec<u8>) {
        // Completion fixture only. Production prepare remains bound to the
        // independently reviewed real editions in the checked-in registry.
        let bytes = b"*** START OF THE PROJECT GUTENBERG EBOOK 11 ***\nSynthetic complete test chapter.\n*** END OF THE PROJECT GUTENBERG EBOOK 11 ***".to_vec();
        let mut selection = prepare(&input("book-11")).unwrap();
        selection.byte_count = bytes.len();
        selection.content_sha256 = format!("{:x}", Sha256::digest(&bytes));
        (selection, bytes)
    }
    #[test]
    fn only_exact_reviewed_editions_have_text_selections() {
        for (id, count) in [("book-11", 151_191), ("book-1342", 738_046)] {
            let selection = prepare(&input(id)).unwrap();
            assert_eq!(selection.byte_count(), count);
            assert!(
                selection
                    .url()
                    .starts_with("https://mirrors.xmission.com/gutenberg/")
            );
            assert_eq!(selection.descriptor()["maxBytes"], MAX_TEXT_BYTES);
        }
        for id in [
            "directory",
            "book-12",
            "book-011",
            "https://example.test/book",
        ] {
            assert!(prepare(&input(id)).is_err());
        }
    }
    #[test]
    fn text_selection_rechecks_switches_country_and_forbids_transport_inputs() {
        for field in ["enabled", "freeLibrariesEnabled"] {
            let mut value = input("book-11");
            value[field] = json!(false);
            assert!(prepare(&value).is_err());
        }
        for country in ["unselected", "GB", "CA"] {
            let mut value = input("book-11");
            value["country"] = json!(country);
            assert!(prepare(&value).is_err());
        }
        for field in [
            "url",
            "streamUrl",
            "source",
            "headers",
            "authorization",
            "token",
            "cursor",
            "action",
            "relayAllowlist",
            "clientPlatform",
        ] {
            let mut value = input("book-11");
            value[field] = json!("synthetic");
            assert!(prepare(&value).is_err(), "{field}");
        }
        let mut value = input("book-11");
        value["sourceId"] = json!("librivox");
        assert!(prepare(&value).is_err());
    }
    #[test]
    fn completion_preserves_all_text_and_rejects_changed_partial_or_other_mime_bytes() {
        let (selection, bytes) = synthetic();
        let complete = selection
            .complete(&bytes, "text/plain; charset=utf-8")
            .unwrap();
        assert_eq!(complete["text"], core::str::from_utf8(&bytes).unwrap());
        assert_eq!(complete["itemId"], "book-11");
        assert!(
            selection
                .complete(&bytes[..bytes.len() - 1], "text/plain")
                .is_err()
        );
        let mut changed = bytes.clone();
        changed[60] ^= 1;
        assert!(selection.complete(&changed, "text/plain").is_err());
        assert!(selection.complete(&bytes, "text/html").is_err());
        assert!(
            selection
                .complete(&vec![b'x'; MAX_TEXT_BYTES + 1], "text/plain")
                .is_err()
        );
    }
    #[test]
    fn valid_digest_does_not_make_invalid_utf8_or_another_book_complete() {
        let (mut selection, bytes) = synthetic();
        let mut invalid = bytes.clone();
        invalid[60] = 255;
        selection.content_sha256 = format!("{:x}", Sha256::digest(&invalid));
        assert!(selection.complete(&invalid, "text/plain").is_err());
        let wrong = core::str::from_utf8(&bytes)
            .unwrap()
            .replace("EBOOK 11", "EBOOK 12");
        selection.content_sha256 = format!("{:x}", Sha256::digest(wrong.as_bytes()));
        assert!(selection.complete(wrong.as_bytes(), "text/plain").is_err());
        let truncated = "*** START OF THE PROJECT GUTENBERG EBOOK 11 ***\n";
        selection.byte_count = truncated.len();
        selection.content_sha256 = format!("{:x}", Sha256::digest(truncated.as_bytes()));
        assert!(
            selection
                .complete(truncated.as_bytes(), "text/plain")
                .is_err()
        );
    }
    #[test]
    fn network_completion_never_accepts_a_synthetic_or_substituted_book() {
        let (selection, bytes) = synthetic();
        let mut response = selection.complete(&bytes, "text/plain").unwrap();
        assert!(complete_response(&input("book-11"), &response).is_err());
        response["itemId"] = json!("book-1342");
        response["text"] = json!("partial");
        assert!(complete_response(&input("book-1342"), &response).is_err());
    }
}
