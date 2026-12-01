//! Reviewed display text. The model selects entries; it never writes help or rating rules.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
/// Reviewed display text selected by identity, never authored by the model.
pub struct ReferenceEntry {
    /// Stable identifier of the reviewed entry.
    pub id: String,
    /// Reviewed display heading.
    pub title: String,
    /// Reviewed explanatory paragraphs in display order.
    pub paragraphs: Vec<String>,
    /// Optional source link retained outside the model context.
    pub source_link: Option<String>,
}
fn entry(id: &str, title: &str, text: &[&str]) -> ReferenceEntry {
    ReferenceEntry {
        id: id.into(),
        title: title.into(),
        paragraphs: text.iter().map(|value| (*value).into()).collect(),
        source_link: None,
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
/// The caller-selected glossary for a supplied content rating.
pub enum RatingSystem {
    /// No rating system has been identified.
    Unspecified,
    /// The United States film-rating glossary.
    UsFilm,
    /// The United States television-rating glossary.
    UsTelevision,
}

pub(crate) fn rating(value: &str, system: RatingSystem) -> Vec<ReferenceEntry> {
    let common = "The library's supplied rating stays unchanged. This explanation does not decide what this account may watch.";
    let (label, meaning, link) = match system {
        RatingSystem::UsFilm => {
            let meaning = match value.trim().to_ascii_uppercase().as_str() {
                "G" => "In the U.S. film system, G is the general-audience category.",
                "PG" => {
                    "In the U.S. film system, PG asks parents to consider whether some content suits their children."
                }
                "PG-13" => {
                    "In the U.S. film system, PG-13 calls for particular caution about content for children younger than thirteen."
                }
                "R" => {
                    "In U.S. theatrical use, R requires viewers younger than seventeen to be accompanied by a parent or adult guardian."
                }
                "NC-17" => {
                    "In U.S. theatrical use, NC-17 excludes viewers aged seventeen or younger."
                }
                _ => {
                    "This supplied value has no entry in the selected U.S. film glossary. Check the provider's own rating system."
                }
            };
            (
                "U.S. film rating glossary",
                meaning,
                Some("https://www.filmratings.com/ratings-guide/"),
            )
        }
        RatingSystem::UsTelevision => {
            let meaning = match value.trim().to_ascii_uppercase().as_str() {
                "TV-Y" => "The U.S. television TV-Y category is designed for young children.",
                "TV-Y7" => {
                    "The U.S. television TV-Y7 category targets children aged seven and older."
                }
                "TV-Y7-FV" => {
                    "TV-Y7-FV adds a fantasy-violence designation to the U.S. TV-Y7 category."
                }
                "TV-G" => "The U.S. television TV-G category is intended for a general audience.",
                "TV-PG" => {
                    "The U.S. television TV-PG category asks parents to consider content that may not suit younger children."
                }
                "TV-14" => {
                    "The U.S. television TV-14 category calls for particular caution about content for children younger than fourteen."
                }
                "TV-MA" => {
                    "The U.S. television TV-MA category is intended for adults and may not suit viewers younger than seventeen."
                }
                _ => {
                    "This supplied value has no entry in the selected U.S. television glossary. Check the provider's own rating system."
                }
            };
            (
                "U.S. television rating glossary",
                meaning,
                Some("https://www.tvguidelines.org/resources/TheRatings.pdf"),
            )
        }
        RatingSystem::Unspecified => (
            "Supplied content rating",
            "The metadata does not identify a rating system here. Choose a named glossary only if it matches the provider's system.",
            None,
        ),
    };
    let mut result = entry("supplied_rating", label, &[meaning, common]);
    result.source_link = link.map(String::from);
    vec![result]
}

pub(crate) fn genre(value: &str) -> Vec<ReferenceEntry> {
    let definition = match value.trim().to_lowercase().as_str() {
        "action" => {
            "Action stories emphasize physical conflict, chases or other fast-moving events."
        }
        "adventure" => "Adventure stories follow exploration, journeys or difficult quests.",
        "animation" => {
            "Animation describes the way images are created; an animated title can also belong to other genres."
        }
        "comedy" => "Comedy uses situations, characters or language to create humor.",
        "documentary" => {
            "Documentaries present accounts of real subjects. The genre label alone does not verify every claim."
        }
        "drama" => "Drama emphasizes characters, relationships and conflict.",
        "fantasy" => "Fantasy uses imagined worlds or elements beyond ordinary reality.",
        "horror" => "Horror aims to create fear, dread or unease.",
        "mystery" => "Mystery centers on a question or event that characters try to explain.",
        "romance" => "Romance places a romantic relationship near the center of the story.",
        "science fiction" | "sci-fi" | "science-fiction" => {
            "Science fiction explores imagined science, technology or their effects."
        }
        "thriller" => "Thrillers emphasize suspense, danger or uncertainty.",
        "western" => "Westerns use the settings and conventions associated with frontier stories.",
        "musical" => "Musicals use songs as part of their storytelling or presentation.",
        "music" => "The music label identifies content centered on music or performance.",
        "family" => {
            "Family is a catalog category. It is not a substitute for a supplied content rating or account restrictions."
        }
        "history" | "historical" => {
            "Historical works draw on a past period. The genre label does not establish factual accuracy."
        }
        "crime" => {
            "Crime stories focus on criminal activity, its investigation or its consequences."
        }
        _ => {
            "This provider genre has no entry in Bluefin's current glossary. Its supplied spelling is preserved."
        }
    };
    vec![entry("genre", "Genre glossary", &[definition])]
}

pub(crate) fn help() -> Vec<ReferenceEntry> {
    vec![
        entry(
            "search",
            "Search your library",
            &[
                "Search can show connected library results and public catalog results.",
                "Choose Your library to limit the search to your connected library. Public catalog listings do not prove that your account can play a title.",
            ],
        ),
        entry(
            "filters",
            "Refine loaded results",
            &[
                "Use the search refinements to choose the available genre, year, collection or watch-status filters.",
                "Local assistance only receives the bounded titles shown in its current selection. Its time filter applies to that selection, not the entire server library.",
            ],
        ),
        entry(
            "playback",
            "Start or resume playback",
            &[
                "Open an authorized library title and use Play or Resume.",
                "A description or recommendation cannot authorize playback. A title must still resolve through the current account.",
            ],
        ),
        entry(
            "tracks",
            "Audio and subtitles",
            &[
                "Video options lists the audio and subtitle choices supplied for the current media source.",
                "Choose a track with the normal controls. Available choices can change when the source changes.",
            ],
        ),
        entry(
            "downloads",
            "Offline downloads",
            &[
                "A completed, verified download can play from this device while its file remains available.",
                "An in-progress, failed or cancelled attempt is not a verified offline copy. Use the normal download controls to manage it.",
            ],
        ),
        entry(
            "rooms",
            "Watch together",
            &[
                "Use Watch together to create or join a room. The room's ordinary controls coordinate supported playback.",
                "A local shortlist does not join a room, invite another account or start a title.",
            ],
        ),
        entry(
            "access",
            "Library access",
            &[
                "Your connected account determines which library items you may open.",
                "Assistance does not change account restrictions, grant access, or approve a connection.",
            ],
        ),
        entry(
            "local_assistance",
            "Assistance on this device",
            &[
                "Each action uses only its supplied metadata or approved help text.",
                "Cancel stops delivery of a result. A model call may remain busy until the system framework returns.",
            ],
        ),
    ]
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
/// Type of an existing media-source track.
pub enum TrackKind {
    /// An audio track.
    Audio,
    /// A subtitle track.
    Subtitle,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
/// Known format label for a supplied audio or subtitle track.
pub enum TrackCodec {
    /// Advanced Audio Coding.
    Aac,
    /// Dolby Digital audio.
    Ac3,
    /// Enhanced Dolby Digital audio.
    Eac3,
    /// Dolby TrueHD audio.
    Truehd,
    /// Free Lossless Audio Codec.
    Flac,
    /// Apple Lossless Audio Codec.
    Alac,
    /// Opus audio.
    Opus,
    /// A DTS audio-format family label.
    Dts,
    /// MPEG audio layer III.
    Mp3,
    /// Pulse-code-modulated audio.
    Pcm,
    /// Advanced SubStation Alpha styled subtitles.
    Ass,
    /// SubRip timed-text subtitles.
    Srt,
    /// WebVTT timed-text subtitles.
    Webvtt,
    /// Presentation Graphic Stream image subtitles.
    Pgs,
    /// DVD image subtitles.
    Dvdsub,
    /// A supplied format outside the reviewed codec glossary.
    Other,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Identity and non-sensitive labels for an existing media-source track.
pub struct TrackInput {
    /// Whether this is an audio or subtitle track.
    pub kind: TrackKind,
    /// Existing track index supplied by the media source.
    pub index: u16,
    /// Supplied display label.
    pub label: String,
    /// Optional supplied language label.
    pub language: Option<String>,
    /// Supplied codec category.
    pub codec: TrackCodec,
}
pub(crate) fn track(value: &TrackInput) -> ReferenceEntry {
    let text = match value.codec {
        TrackCodec::Aac
        | TrackCodec::Ac3
        | TrackCodec::Eac3
        | TrackCodec::Opus
        | TrackCodec::Mp3 => {
            "This listed audio format uses compression that can discard some source detail."
        }
        TrackCodec::Flac | TrackCodec::Alac | TrackCodec::Truehd => {
            "This listed audio format can preserve source samples without lossy compression. The complete playback route still determines the output."
        }
        TrackCodec::Pcm => {
            "PCM describes sampled audio. The output route and chosen format still affect what the device plays."
        }
        TrackCodec::Dts => {
            "DTS identifies an audio format family. This label alone does not establish the exact profile or output capability."
        }
        TrackCodec::Ass => {
            "ASS subtitles can include styled text. The player or server may need to render that styling."
        }
        TrackCodec::Srt | TrackCodec::Webvtt => "This subtitle format supplies timed text.",
        TrackCodec::Pgs | TrackCodec::Dvdsub => {
            "This subtitle format uses images. It may need server rendering on some playback routes."
        }
        TrackCodec::Other => {
            "Bluefin has no format explanation for this supplied track. Its label does not prove device compatibility."
        }
    };
    let kind = match value.kind {
        TrackKind::Audio => "Audio",
        TrackKind::Subtitle => "Subtitles",
    };
    let mut result = entry(
        &format!("track_{}_{}", kind.to_lowercase(), value.index),
        &format!("{kind}: {}", value.label),
        &[
            text,
            "Use the existing track controls to make a selection. This explanation does not change playback.",
        ],
    );
    if let Some(language) = &value.language {
        result
            .paragraphs
            .insert(0, format!("The supplied language label is {language}."));
    }
    result
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
/// Media category observed in the current detail snapshot.
pub enum CapabilityMediaKind {
    /// A movie item.
    Movie,
    /// An episode item.
    Episode,
    /// An audio item.
    Audio,
    /// A folder or collection rather than an individual playable item.
    Container,
    /// An item outside the recognized playable categories.
    Other,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
/// Video codec category observed in supplied source metadata.
pub enum VideoCodec {
    /// H.264 video.
    H264,
    /// High Efficiency Video Coding.
    Hevc,
    /// AV1 video.
    Av1,
    /// An identified format outside the reviewed codec categories.
    Other,
    /// No codec has been identified.
    Unknown,
}
/// A device's explicit hardware-decoder observation, serialized as the existing boolean.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(from = "bool", into = "bool")]
pub enum HardwareDecode {
    /// The device reported hardware decoding for this codec.
    Reported,
    /// Hardware decoding was not reported; this does not prove playback is impossible.
    NotReported,
}

impl From<bool> for HardwareDecode {
    fn from(reported: bool) -> Self {
        if reported {
            Self::Reported
        } else {
            Self::NotReported
        }
    }
}

impl From<HardwareDecode> for bool {
    fn from(observation: HardwareDecode) -> Self {
        observation == HardwareDecode::Reported
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Bounded media and device observations, not a playback authorization.
pub struct CapabilityInput {
    /// Observed category of the selected item.
    pub media_kind: CapabilityMediaKind,
    /// Whether the supplied detail snapshot contains media sources.
    pub has_sources: bool,
    /// Observed video codec category.
    pub codec: VideoCodec,
    /// Whether the device reported hardware HEVC decoding.
    pub hevc_hardware: HardwareDecode,
    /// Whether the device reported hardware AV1 decoding.
    pub av1_hardware: HardwareDecode,
    /// Whether the device reported HDR playback eligibility.
    pub hdr_eligible: bool,
    /// Whether the source metadata identifies HDR content.
    pub hdr_source: bool,
}
pub(crate) fn capability(value: &CapabilityInput) -> Vec<ReferenceEntry> {
    let mut entries = Vec::new();
    if value.media_kind == CapabilityMediaKind::Container {
        entries.push(entry("container", "Open a playable entry",
            &["This entry is a collection or folder. Open it and choose an individual playable title."]));
    } else if value.media_kind == CapabilityMediaKind::Other {
        entries.push(entry("media_kind", "Media type not identified",
            &["This entry does not identify a supported movie, episode or audio type in the supplied snapshot."]));
    }
    if !value.has_sources {
        entries.push(entry("sources", "No media source in this snapshot",
            &["The supplied detail snapshot contains no media sources. This alone does not identify the cause or prove that the server cannot provide one."]));
    }
    match value.codec {
        VideoCodec::Hevc if value.hevc_hardware == HardwareDecode::NotReported => entries.push(entry("hevc", "HEVC hardware decoding",
            &["This device did not report HEVC hardware decoding in the supplied capability observation.",
              "The server may offer another format. This observation alone does not diagnose a playback failure."])),
        VideoCodec::Av1 if value.av1_hardware == HardwareDecode::NotReported => entries.push(entry("av1", "AV1 hardware decoding",
            &["This device did not report AV1 hardware decoding in the supplied capability observation.",
              "The server may offer another format. This observation alone does not diagnose a playback failure."])),
        VideoCodec::Unknown | VideoCodec::Other => entries.push(entry("codec", "Format not established",
            &["The supplied metadata does not identify a video format covered by this explanation. No decoder failure is inferred."])),
        _ => {}
    }
    if value.hdr_source && !value.hdr_eligible {
        entries.push(entry("hdr", "HDR output observation",
            &["The source metadata identifies HDR, while the supplied device observation does not report HDR playback eligibility.",
              "Use the ordinary quality controls to request a supported alternative."]));
    }
    if entries.is_empty() {
        entries.push(entry("capabilities", "Playback still requires a supported source",
            &["The supplied observations do not identify a specific incompatibility.",
              "A supported codec name does not prove that every profile, container or output route will work."]));
    }
    entries
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
/// Existing accessibility control for which reviewed guidance is available.
pub enum AccessibilitySetting {
    /// Caption and subtitle controls.
    Captions,
    /// System text-size controls.
    TextSize,
    /// System motion-reduction controls.
    ReduceMotion,
    /// System contrast and transparency controls.
    Contrast,
    /// System screen-reader controls.
    ScreenReader,
    /// Existing audio-description track controls.
    AudioDescription,
}
pub(crate) fn accessibility(value: AccessibilitySetting) -> Vec<ReferenceEntry> {
    let result = match value {
        AccessibilitySetting::Captions => entry(
            "captions",
            "Captions and subtitles",
            &[
                "Open Video options to see the subtitle tracks supplied for this media source.",
                "Use your device's accessibility settings for system caption appearance. A subtitle track must still be available for the title.",
            ],
        ),
        AccessibilitySetting::TextSize => entry(
            "text_size",
            "Text size",
            &[
                "Use the device's text-size and accessibility settings to change supported text sizes.",
                "Bluefin uses system text styles. This explanation does not change the setting.",
            ],
        ),
        AccessibilitySetting::ReduceMotion => entry(
            "reduce_motion",
            "Reduce motion",
            &[
                "Use the device's Reduce Motion setting if you prefer fewer interface animations.",
                "Bluefin reads the system preference in its interface styling. This does not change motion inside a video.",
            ],
        ),
        AccessibilitySetting::Contrast => entry(
            "contrast",
            "Contrast and transparency",
            &[
                "Use the device's accessibility display settings to adjust supported contrast and transparency options.",
                "Changing interface appearance does not change the video's recorded content.",
            ],
        ),
        AccessibilitySetting::ScreenReader => entry(
            "screen_reader",
            "Screen reader",
            &[
                "Use the device's screen-reader controls to navigate labeled buttons and content.",
                "Playback, chapter and track actions still require your normal selection.",
            ],
        ),
        AccessibilitySetting::AudioDescription => entry(
            "audio_description",
            "Audio description",
            &[
                "Look for an audio-description track in the audio choices supplied for the title.",
                "A label or a device setting cannot create an audio-description track that the source does not provide.",
            ],
        ),
    };
    vec![result]
}
