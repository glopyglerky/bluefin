//! Native bounded presentation of a complete, verified public text book.
use crate::protocol::Result;
use eframe::egui;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{ops::Range, sync::Arc};
const MAX_TEXT: usize = 1024 * 1024;
const PAGE_CHARS: usize = 4096;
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
    text: String,
}
pub struct Book {
    pub item: Value,
    text: Arc<str>,
    pages: Vec<Range<usize>>,
    page: usize,
    query: String,
    search_feedback: String,
}
impl Book {
    pub fn decode(value: Value, source: &str, item: &str) -> Result<Self> {
        let value: Response =
            serde_json::from_value(value).map_err(|_| "The book response is invalid.")?;
        if value.schema != 1
            || value.source_id != source
            || value.item_id != item
            || source != "gutenberg"
            || !matches!(item, "book-11" | "book-1342")
            || value.mime_type != "text/plain"
            || value.byte_count == 0
            || value.byte_count > MAX_TEXT
            || value.text.len() != value.byte_count
            || value.text.contains('\0')
            || value.item["sourceId"] != source
            || value.item["id"] != item
            || value.item["kind"] != "book"
            || value.item["hasChildren"] != false
            || !value.item["permittedActions"]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|v| v == "read"))
        {
            return Err("The selected book changed or its complete text is unavailable.".into());
        }
        let digest = Sha256::digest(value.text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        if value.content_sha256 != digest {
            return Err("The complete book integrity check failed.".into());
        }
        let pages = page_ranges(&value.text);
        Ok(Self {
            item: value.item,
            text: value.text.into(),
            pages,
            page: 0,
            query: String::new(),
            search_feedback: String::new(),
        })
    }
    fn current(&self) -> &str {
        &self.text[self.pages[self.page].clone()]
    }
    /// Return true only after an explicit Close, leaving the catalog selection intact.
    pub fn show(&mut self, ui: &mut egui::Ui) -> bool {
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            close = ui.button("Close book").clicked();
            ui.heading(self.item["title"].as_str().unwrap_or("Book"));
        });
        ui.label(self.item["creator"].as_str().unwrap_or(""));
        ui.small(self.item["attribution"].as_str().unwrap_or(""));
        ui.small(self.item["license"]["label"].as_str().unwrap_or(""));
        for (label, url) in [
            ("Original source", self.item["sourceUrl"].as_str()),
            (
                "License and use terms",
                self.item["license"]["url"].as_str(),
            ),
        ] {
            if let Some(url) =
                url.filter(|url| bluefin_catalog::external_sources::public_url(url).is_ok())
            {
                ui.hyperlink_to(label, url);
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.page > 0, egui::Button::new("Previous page"))
                .clicked()
            {
                self.page -= 1;
            }
            ui.label(format!("Page {} of {}", self.page + 1, self.pages.len()));
            if ui
                .add_enabled(
                    self.page + 1 < self.pages.len(),
                    egui::Button::new("Next page"),
                )
                .clicked()
            {
                self.page += 1;
            }
            if ui.button("Copy this page").clicked() {
                ui.ctx().copy_text(self.current().to_owned());
            }
        });
        ui.horizontal_wrapped(|ui| {
            let mut target = self.page + 1;
            if ui
                .add(
                    egui::DragValue::new(&mut target)
                        .range(1..=self.pages.len())
                        .prefix("Page "),
                )
                .changed()
            {
                self.page = target.saturating_sub(1).min(self.pages.len() - 1);
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .char_limit(128)
                    .hint_text("Find in the complete book"),
            );
            if ui
                .add_enabled(
                    !self.query.trim().is_empty(),
                    egui::Button::new("Find next"),
                )
                .clicked()
            {
                self.find_next();
            }
        });
        if !self.search_feedback.is_empty() {
            ui.small(&self.search_feedback);
        }
        let height = (ui.ctx().content_rect().height() - 280.0).max(160.0);
        egui::ScrollArea::vertical()
            .id_salt((
                "complete-public-book",
                self.item["id"].as_str().unwrap_or(""),
                self.page,
            ))
            .max_height(height)
            .show(ui, |ui| {
                ui.add(egui::Label::new(self.current()).wrap().selectable(true));
            });
        close
    }
    fn find_next(&mut self) {
        let query = self.query.trim().to_lowercase();
        if query.is_empty() {
            return;
        }
        let lowered = self.text.to_lowercase();
        let start = self.text[..self.pages[self.page].end].to_lowercase().len();
        let found = lowered
            .match_indices(&query)
            .find(|(offset, _)| *offset >= start)
            .or_else(|| lowered.match_indices(&query).next());
        if let Some((offset, _)) = found {
            let mut lower_offset = 0;
            let mut original = 0;
            for (index, value) in self.text.char_indices() {
                let next = lower_offset + value.to_lowercase().map(char::len_utf8).sum::<usize>();
                if offset < next {
                    original = index;
                    break;
                }
                lower_offset = next;
            }
            if let Some(page) = self
                .pages
                .iter()
                .position(|range| range.contains(&original))
            {
                self.page = page;
                self.search_feedback = format!("Found on page {}.", page + 1);
                return;
            }
        }
        self.search_feedback = "No matching text in this book.".into();
    }
}
fn page_ranges(text: &str) -> Vec<Range<usize>> {
    let mut pages = Vec::new();
    let mut start = 0;
    let mut chars = 0;
    for (index, value) in text.char_indices() {
        chars += 1;
        if chars >= PAGE_CHARS || chars >= PAGE_CHARS * 3 / 4 && value == '\n' {
            let end = index + value.len_utf8();
            pages.push(start..end);
            start = end;
            chars = 0;
        }
    }
    if start < text.len() {
        pages.push(start..text.len());
    }
    if pages.is_empty() {
        pages.push(0..0);
    }
    pages
}

/// Complete text and decoded images share the canonical resource response boundary.
pub enum Reader {
    Book(Book),
    Image(Picture),
}
impl Reader {
    pub fn decode(input: &Value, value: Value) -> Result<Self> {
        let value = bluefin_catalog::public_resources::complete_response(input, &value)
            .map_err(str::to_owned)?;
        match value["mimeType"].as_str() {
            Some("text/plain") => {
                let text = value["text"]
                    .as_str()
                    .ok_or("The complete text is unavailable.")?
                    .to_owned();
                let pages = page_ranges(&text);
                Ok(Self::Book(Book {
                    item: value["item"].clone(),
                    text: text.into(),
                    pages,
                    page: 0,
                    query: String::new(),
                    search_feedback: String::new(),
                }))
            }
            Some("image/png" | "image/jpeg") => Picture::decode_verified(value).map(Self::Image),
            _ => Err("This document opens in your system reader.".into()),
        }
    }
    pub fn item(&self) -> &Value {
        match self {
            Self::Book(book) => &book.item,
            Self::Image(image) => &image.item,
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui) -> bool {
        match self {
            Self::Book(book) => book.show(ui),
            Self::Image(image) => image.show(ui),
        }
    }
}
pub struct Picture {
    item: Value,
    pixels: Option<egui::ColorImage>,
    texture: Option<egui::TextureHandle>,
    dimensions: [u32; 2],
    zoom: f32,
}
impl Picture {
    fn decode_verified(value: Value) -> Result<Self> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let bytes = STANDARD
            .decode(
                value["base64"]
                    .as_str()
                    .ok_or("The complete image is unavailable.")?,
            )
            .map_err(|_| "The image encoding is invalid.")?;
        let expected = match value["mimeType"].as_str() {
            Some("image/png") => image::ImageFormat::Png,
            Some("image/jpeg") => image::ImageFormat::Jpeg,
            _ => return Err("This image format opens at its original publisher.".into()),
        };
        let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| "The image format is unavailable.")?;
        if decoder.format() != Some(expected) {
            return Err("The selected image format changed.".into());
        }
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(192 * 1024 * 1024);
        decoder.limits(limits);
        let decoded = decoder
            .decode()
            .map_err(|_| "The complete image could not be decoded within the viewer limits.")?;
        let dimensions = [decoded.width(), decoded.height()];
        if dimensions.contains(&0)
            || u64::from(dimensions[0]) * u64::from(dimensions[1]) > 40_000_000
        {
            return Err("The image dimensions exceed the viewer limit.".into());
        }
        let display = if dimensions[0] > 2048 || dimensions[1] > 2048 {
            decoded.thumbnail(2048, 2048)
        } else {
            decoded
        };
        let rgba = display.into_rgba8();
        let pixels = egui::ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            rgba.as_raw(),
        );
        Ok(Self {
            item: value["item"].clone(),
            pixels: Some(pixels),
            texture: None,
            dimensions,
            zoom: 1.0,
        })
    }
    fn show(&mut self, ui: &mut egui::Ui) -> bool {
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            close = ui.button("Close image").clicked();
            ui.heading(self.item["title"].as_str().unwrap_or("Image"));
        });
        ui.label(self.item["creator"].as_str().unwrap_or(""));
        ui.small(self.item["attribution"].as_str().unwrap_or(""));
        ui.small(self.item["license"]["label"].as_str().unwrap_or(""));
        for (label, url) in [
            ("Original source", self.item["sourceUrl"].as_str()),
            (
                "License and use terms",
                self.item["license"]["url"].as_str(),
            ),
        ] {
            if let Some(url) =
                url.filter(|url| bluefin_catalog::external_sources::public_url(url).is_ok())
            {
                ui.hyperlink_to(label, url);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} × {} pixels",
                self.dimensions[0], self.dimensions[1]
            ));
            ui.add(egui::Slider::new(&mut self.zoom, 0.5..=4.0).text("Zoom"));
            if ui.button("Fit image").clicked() {
                self.zoom = 1.0;
            }
        });
        if self.texture.is_none()
            && let Some(pixels) = self.pixels.take()
        {
            self.texture = Some(ui.ctx().load_texture(
                format!(
                    "public-image-{}-{}",
                    self.item["sourceId"].as_str().unwrap_or(""),
                    self.item["id"].as_str().unwrap_or("")
                ),
                pixels,
                egui::TextureOptions::LINEAR,
            ));
        }
        if let Some(texture) = &self.texture {
            let natural = texture.size_vec2();
            let available = egui::vec2(
                ui.available_width().max(1.0),
                (ui.ctx().content_rect().height() - 290.0).max(120.0),
            );
            let fit = (available.x / natural.x)
                .min(available.y / natural.y)
                .min(1.0);
            let size = natural * fit * self.zoom;
            egui::ScrollArea::both()
                .id_salt((
                    "complete-public-image",
                    self.item["sourceId"].as_str().unwrap_or(""),
                    self.item["id"].as_str().unwrap_or(""),
                ))
                .max_height(available.y)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.painter().image(
                        texture.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                });
        }
        close
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    pub(crate) fn response(text: &str) -> Value {
        let digest = Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        json!({"schema":1,"sourceId":"gutenberg","itemId":"book-11","mimeType":"text/plain", "byteCount":text.len(),"contentSha256":digest,
            "item":{"sourceId":"gutenberg","id":"book-11","kind":"book","hasChildren":false,"title":"Fixture book","permittedActions":["read"]},"text":text})
    }
    #[test]
    fn complete_book_pages_preserve_every_unicode_byte_and_have_bounded_layout() {
        let text = "A paragraph with café and 海.\r\n\n".repeat(1500);
        let book = Book::decode(response(&text), "gutenberg", "book-11").unwrap();
        assert!(book.pages.len() > 3);
        assert_eq!(
            book.pages
                .iter()
                .map(|range| &book.text[range.clone()])
                .collect::<String>(),
            text
        );
        assert!(
            book.pages
                .iter()
                .all(|range| book.text[range.clone()].chars().count() <= PAGE_CHARS)
        );
    }
    #[test]
    fn mismatched_or_truncated_book_responses_never_render() {
        let response = response("complete fixture text");
        assert!(Book::decode(response.clone(), "gutenberg", "book-1342").is_err());
        let mut altered = response.clone();
        altered["text"] = "short".into();
        assert!(Book::decode(altered, "gutenberg", "book-11").is_err());
        let mut altered = response.clone();
        altered["contentSha256"] = "0".repeat(64).into();
        assert!(Book::decode(altered, "gutenberg", "book-11").is_err());
        let mut altered = response;
        altered["token"] = "unrelated".into();
        assert!(Book::decode(altered, "gutenberg", "book-11").is_err());
    }
    #[test]
    fn full_book_search_reaches_later_pages_and_wraps_without_reloading() {
        let text = format!(
            "First page needle\n{}Last page target",
            "ordinary text\n".repeat(1000)
        );
        let mut book = Book::decode(response(&text), "gutenberg", "book-11").unwrap();
        book.query = "LAST PAGE TARGET".into();
        book.find_next();
        assert_eq!(book.page, book.pages.len() - 1);
        book.query = "first page needle".into();
        book.find_next();
        assert_eq!(book.page, 0);
        book.query = "absent phrase".into();
        book.find_next();
        assert_eq!(book.search_feedback, "No matching text in this book.");
    }
    #[test]
    fn book_search_matches_across_display_page_boundaries() {
        let text = format!(
            "{}boundary-crossing-phrase{}",
            "x".repeat(PAGE_CHARS - 5),
            "y".repeat(PAGE_CHARS)
        );
        let mut book = Book::decode(response(&text), "gutenberg", "book-11").unwrap();
        book.page = 1;
        book.query = "boundary-crossing-phrase".into();
        book.find_next();
        assert_eq!(book.page, 0);
        assert_eq!(book.search_feedback, "Found on page 1.");
    }

    pub(crate) fn resource_fixture(text: &str) -> (Value, Value) {
        let input = json!({"operation":"freeLibraryResource","sourceId":"gutenberg","itemId":"ebook-42",
            "country":"US","enabled":true,"freeLibrariesEnabled":true,"action":"read"});
        let item = json!({"sourceId":"gutenberg","id":"ebook-42","title":"Complete fixture book",
            "kind":"book","creator":"Fixture author","description":"","durationSeconds":null,
            "artwork":null,"sourceUrl":"https://www.gutenberg.org/ebooks/42",
            "license":{"name":"Public domain","url":"https://www.gutenberg.org/policy/license.html","label":"US"},
            "attribution":"Fixture author","allowedCountries":["US"],
            "permittedActions":["read","download","openSource"],"hasChildren":false});
        let plan = json!({"schema":1,"sourceId":"gutenberg","itemId":"ebook-42","item":item,
            "mimeType":"text/plain","streamUrl":"https://gutenberg.pglaf.org/cache/epub/42/pg42.txt"});
        let selection = bluefin_catalog::public_resources::Selection::from_plan(
            bluefin_catalog::public_resources::Request::parse(&input).unwrap(),
            &plan,
        )
        .unwrap();
        (
            input,
            selection.complete(text.as_bytes(), "text/plain").unwrap(),
        )
    }
    #[test]
    fn dynamic_complete_book_reads_beyond_old_sample_limit_without_losing_unicode() {
        let text = "Complete chapter café 海.\n".repeat(50000);
        assert!(text.len() > MAX_TEXT);
        let (input, response) = resource_fixture(&text);
        let Reader::Book(book) = Reader::decode(&input, response).unwrap() else {
            panic!("Expected the complete native text reader")
        };
        assert_eq!(book.item["id"], "ebook-42");
        assert_eq!(book.text.as_ref(), text);
        assert_eq!(
            book.pages
                .iter()
                .map(|p| &book.text[p.clone()])
                .collect::<String>(),
            text
        );
        assert!(
            book.pages
                .iter()
                .all(|p| book.text[p.clone()].chars().count() <= PAGE_CHARS)
        );
    }
    #[test]
    fn dynamic_resource_reader_rejects_wrong_source_country_action_and_truncated_text() {
        let (input, response) = resource_fixture("A complete fixture edition");
        for (field, replacement) in [
            ("sourceId", json!("librivox")),
            ("country", json!("GB")),
            ("enabled", json!(false)),
            ("action", json!("play")),
            ("url", json!("https://example.org/unselected")),
        ] {
            let mut request = input.clone();
            request[field] = replacement;
            assert!(
                Reader::decode(&request, response.clone()).is_err(),
                "{field}"
            );
        }
        let mut truncated = response;
        truncated["text"] = json!("A complete");
        assert!(Reader::decode(&input, truncated).is_err());
    }
    #[test]
    fn canonical_public_image_is_decoded_and_keeps_attribution_without_a_gpu() {
        let inspected = bluefin_catalog::external_sources::inspect(
            &json!({"operation":"externalSourceInspect","country":"US",
                "source":{"kind":"opds","url":"https://example.org/catalog.xml"}}),
        )
        .unwrap();
        let source = inspected["source"]["id"].as_str().unwrap();
        let id = format!("entry-{}", "a".repeat(32));
        let input = json!({"operation":"externalSourceResource","source":inspected["descriptor"],
            "sourceId":source,"itemId":id,"country":"US",
            "enabled":true,"freeLibrariesEnabled":true,"action":"download"});
        let item = json!({"sourceId":source,"id":id,"title":"Public fixture image","kind":"image",
            "creator":"Fixture artist","description":"","durationSeconds":null,"artwork":null,
            "sourceUrl":"https://example.org/art","license":{"name":"CC0","url":"https://creativecommons.org/publicdomain/zero/1.0/","label":"CC0"},
            "attribution":"Fixture artist","allowedCountries":[],
            "permittedActions":["download","openSource"],"hasChildren":false});
        let plan = json!({"schema":1,"sourceId":source,"itemId":id,"item":item,
            "mimeType":"image/png","streamUrl":"https://example.org/art.png"});
        let mut encoded = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(2, 3)
            .write_to(&mut encoded, image::ImageFormat::Png)
            .unwrap();
        let selected = bluefin_catalog::public_resources::Selection::from_plan(
            bluefin_catalog::public_resources::Request::parse(&input).unwrap(),
            &plan,
        )
        .unwrap();
        let response = selected.complete(encoded.get_ref(), "image/png").unwrap();
        let Reader::Image(image) = Reader::decode(&input, response).unwrap() else {
            panic!("Expected the native image viewer")
        };
        assert_eq!(image.dimensions, [2, 3]);
        assert_eq!(image.item["attribution"], "Fixture artist");
        assert_eq!(image.pixels.unwrap().size, [2, 3]);
        assert!(image.texture.is_none());
    }
}
