//! Title relevance for source-backed search. Equal scores preserve the source ordering.
use alloc::{string::String, vec::Vec};

/// A user query normalized once per search, with punctuation separating words.
pub struct TitleQuery {
    phrase: String,
}

fn normalized(value: &str) -> String {
    value
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl TitleQuery {
    pub fn new(query: &str) -> Self {
        Self {
            phrase: normalized(query),
        }
    }

    /// Exact title, leading phrase, full phrase, and all words in any order.
    pub fn score(&self, title: &str) -> u8 {
        if self.phrase.is_empty() {
            return 0;
        }
        let title = normalized(title);
        if title == self.phrase {
            4
        } else if title.starts_with(&self.phrase) {
            3
        } else if title.contains(&self.phrase) {
            2
        } else if self
            .phrase
            .split_whitespace()
            .all(|term| title.split_whitespace().any(|word| word == term))
        {
            1
        } else {
            0
        }
    }
}
