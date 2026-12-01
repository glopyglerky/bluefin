# Apple local assistance

Implementation map, 2026-11-29. The twenty-five outcomes below have typed inputs and native UI paths. Model availability, supported system language services, supplied metadata, and explicit transcript rights remain runtime prerequisites. Source implementation and authored tests are separate from qualification: release evidence must name the tested commit, the matching Rust core, target, and executed test result.

## User-visible behavior

Search and detail assistance can use the public catalog without a library sign-in. Public source identity is hashed into a local item identifier; provider URLs, transport credentials, and synthetic library playback are not introduced. Public suggestions reopen the existing public title/provider chooser. Private library results continue through normal library navigation and account authorization.

Every model request starts with an explicit action. Suggestions, filters, chapter navigation, and transcript navigation require a separate user action to apply them. Nothing in the assistance path signs in, approves membership, starts playback, changes a track, modifies metadata, fetches an extra catalog, or changes a device setting.

Descriptions support exact highlights, a clearly labeled simpler reading version, system translation, and read-aloud. Translation and read-aloud are outside the Foundation Models availability gate. Speech input also has its own capability and permission checks; recognized words are reviewed and explicitly applied before they become a query.

## Twenty-five outcomes

“FM” below means the guarded on-device Foundation Models provider. The normal search, detail, playback, download, and settings controls remain available when an assistance prerequisite is absent.

| # | Outcome and UI | Real input and implementation | Prerequisite or fallback |
| --- | --- | --- | --- |
| 1 | Select relevant titles: Search → Find relevant titles | `AssistanceInput::Catalog`; query plus up to twelve loaded candidates; Rust resolves at most five chosen slots to existing IDs | FM and loaded authorized public or private results; ordinary search remains |
| 2 | Highlight a description: detail → Highlight this description | `Summary`; exact supplied description; Rust returns up to three original sentences | FM and readable description; original description stays visible |
| 3 | Explain playback status: player status action | `Playback`; one enumerated state and predefined redacted source sentences | Existing signed-in playback surface; this is a state explanation, not a diagnosis from logs |
| 4 | Compare two descriptions: Search → Explore these results | `GroundedInput::Compare`; two chosen loaded records and cited excerpts | Two distinct descriptions and FM; no outside facts |
| 5 | Explain a match: Explore this title → Why it fits | `Match`; explicit query and this title's description | FM and description; output is source evidence rather than an unsupported recommendation narrative |
| 6 | Suggest mood labels: Explore this title → Mood | `Mood`; finite reviewed vocabulary plus source citations | FM and description; labels are temporary and do not edit server metadata |
| 7 | Explain genre: Explore this title → genre action | `Genre`; actual supplied genre and maintained glossary entries | Recognized glossary entry and FM; unknown terms return no supported result |
| 8 | Explain a content rating: Explore this title → Content rating | `Rating`; supplied rating, explicitly selected rating system, curated reference | Recognized rating/system and FM; account restrictions remain authoritative |
| 9 | Apply viewing-time preferences: Explore these results → Time to watch | `Duration`; integer amount/unit/relation; Rust checks ticks against known runtimes | FM, a valid duration, and loaded results; explicit Apply filters only this window, keeping unknown runtimes distinct |
| 10 | Simpler description: detail → Use simpler language | `TextInput::Simplify`; separate `text_transform` schema, bounded generated text, and exact original source citations | FM and a bounded description; generated reading aid is labeled and shown beside its sources |
| 11 | Explain track choices: selected source → Understand audio and subtitles | `Tracks`; approved audio/subtitle labels, actual stream indices, format enums, curated reference | Supplied tracks and FM; ordinary track controls perform any change |
| 12 | Find library help: Settings → local help | `Help`; explicit question selects reviewed help entries | FM; fixed help references cannot become an executable action |
| 13 | Explain offline availability: Downloads → status explanation | `Download`; typed cache state without paths or URLs | Existing account-owned download; regular status stays visible |
| 14 | Explain download progress: same download action | `Download`; deterministic bounded progress percentage and state | Existing download observation; no model arithmetic, retry, or storage permission |
| 15 | Explain unsupported media: Explore this title → Playback support | `Capability`; approved item/source/device capability enums and curated reference | Actual metadata and FM; missing information stays unknown, raw scanner errors are excluded |
| 16 | Group a result page: Explore these results → Group by mood | `Group`; loaded slots and fixed group vocabulary | FM and up to twelve loaded records; no extra retrieval |
| 17 | Temporary shared shortlist: Explore these results → Choose something together | `Shortlist`; up to four preferences supplied for this request and loaded records | FM and explicit preferences; no other person's profile or private history is inferred |
| 18 | Highlight chapter notes: title/player → Explore chapters | `Chapters` in highlights mode; known ordinal/start identity and explicitly authorized in-memory notes | Actual chapters, supplied notes, rights confirmation, FM; no invented chapter descriptions |
| 19 | Translate metadata: description → Translate | `LocalAssistanceTranslation`; exact bounded source, selected target, system Translation session | Supported OS/language service; independent of FM, with a fixed unavailable state elsewhere |
| 20 | Recap transcript excerpt: title/player → Transcript | `TextInput::Transcript` in recap mode; explicit SRT/WebVTT file or pasted text, selected cue window, permission confirmation | Authorized supplied timed text and FM; no transcript discovery, media download, or automatic transcription |
| 21 | Highlight played dialogue: current player → Transcript → Highlight played dialogue | Same transcript contract in watched mode; only complete cues inside real observed playback intervals enter model context; output is exact source text | Current owned player and authorized cues; a saved/seeked position is insufficient, and seeking/source change clears the history |
| 22 | Find a described chapter: Explore chapters → find mode | `Chapters` in find mode; explicit question, authorized notes, known chapter identity | FM and supplied chapter notes; Go to chapter separately checks identity before normal seeking |
| 23 | Speak a preference: Search or grounded query microphone | `LocalAssistanceSpeechInput`; on-device Speech recognition, editable review, explicit Use words | Microphone/speech permission and recognizer support for on-device operation; typing remains available |
| 24 | Read explanations aloud: description, accepted result, or translation → Read aloud | `LocalAssistanceReadAloud`; exact bounded displayed text and native speech synthesis | Available local voice; independent of FM, with stop/cancel on source or lifecycle changes |
| 25 | Explain accessibility settings: Settings → local accessibility help | `Accessibility`; query selects approved setting help and instructions | FM; the user changes settings through existing controls |

The additional music query interpreter is a separate `MusicIntent` action. It receives the user's query, proposes typed local filters, and does not receive provider catalog content, listening history, account authority, or playback commands.

## Source and authority boundaries

The safe Rust crate `crates/local-assist` owns strict decoding, input limits, temporary slots, approved references, ticket lifetimes, and result validation. It forbids unsafe code. Swift calls its existing JSON bridge; the surrounding bridge, operating system frameworks, and transitive dependencies are outside the crate's safe-Rust claim.

Selection actions return slots or sentence indices. Rust reconstructs the corresponding original catalog records, excerpts, references, or deterministic filter values. Unknown fields, duplicate or unknown IDs, invalid indices, mixed output forms, stale tickets, repeated completions, and expired requests are rejected.

Simplification and transcript recap deliberately use a different contract. Generated prose is limited to 1,024 UTF-8 bytes, requires one to six ordered known source citations, and is labeled in the UI. Those checks prove source identity and output shape; they do not prove semantic entailment or factual accuracy of a paraphrase. The exact source excerpts stay visible for review. Watched-dialogue highlights remain extractive and cannot return generated dialogue.

Provider identifiers, external URLs, account objects, private logs, mesh invitations, credentials, and transport fields are absent from model input. Additional text checks reject recognizable credential/network markers. They are defense in depth, not a universal detector. Descriptions and supplied notes must still come from an authorized source.

Every prepared request and accepted result carries on-device, no-tools, no-training, and ephemeral provenance. Results are for user-facing assistance; the Rust purpose gate rejects model training or improvement. Bluefin does not store prompt transcripts or model outputs in this path and does not switch to a remote provider or Private Cloud Compute.

## Transcript and playback contract

`LocalTranscript` reads only an explicitly selected security-scoped local file or text pasted by the user. The reader accepts a bounded SRT/WebVTT subset: chronological cue starts, valid start/end timestamps, optional cue identifiers, and visible text. It permits overlapping cues, discards style/identifier metadata, and normalizes visible line text. It does not execute markup, follow references, discover subtitle files, or transcribe audio.

The UI binds the transcript to the current item, selected source, and account generation. Changing those inputs or leaving the screen clears supplied text and authorization. A selected window contains at most twelve cues in the UI; Rust accepts at most twenty-four cues, 2,800 combined text bytes, and twenty-four source sentences. A long file is not silently sent to the model. The user chooses a smaller excerpt when needed.

`LocalWatchedPlayback` belongs to `PlaybackController`. It samples the current native item only while ready, started, playing, and outside initial/room seeks. Evidence requires positive media advancement consistent with monotonic elapsed time and playback rate. A single observed position adds no range. Pausing or buffering breaks the sampling baseline. Source/item/account/occurrence changes, explicit seeks, native time-jump notifications, backward time, or discontinuous advancement clear the ranges and change the eligibility revision.

For a watched request, Rust admits a cue only when one retained interval covers the complete cue. Partial cues and disjoint intervals do not qualify. The request freezes its eligible ranges at the explicit button press; subsequent ordinary forward playback does not invalidate useful output, but a changed eligibility revision cancels and hides it. This restriction limits excerpts to observed playback; it is not a general spoiler-free guarantee.

Returned timestamps are original input values held by Rust. Go to this line checks the same item/source/account and exact cue identity before calling the existing player seek callback. Model output never supplies a new timestamp or URL.

Format references: [W3C WebVTT](https://www.w3.org/TR/webvtt1/) and [Library of Congress SubRip description](https://loc.gov/preservation/digital/formats/fdd/fdd000569.shtml).

## Execution and cancellation limits

| Boundary | Current limit |
| --- | --- |
| Catalog window | 12 distinct loaded records |
| User query | 512 UTF-8 bytes |
| Title / compact catalog description | 200 / 320 UTF-8 bytes |
| Full description or transcript window | 2,800 UTF-8 bytes |
| Source sentences | 24; at most 800 bytes each |
| Instructions plus serialized prompt | 8,192 UTF-8 bytes |
| Requested generated response | 192 tokens for selection, 256 for music intent or text transforms |
| Accepted serialized output | 2,048 bytes |
| Generated paraphrase/recap | 1,024 bytes with 1–6 ordered citations |
| Logical deadline / pending Rust tickets | 20 seconds / 4 |
| Real in-flight Foundation Models calls | 1 globally in the app |
| Imported transcript / parsed cues | 32 KiB / 200 cues |
| Retained observed playback intervals | 128, in memory |
| System translation or read-aloud source | 8 KiB |
| Speech capture / applied words | 30 seconds / 512 bytes |

Each model request uses a fresh session with the default guardrails and greedy sampling. This is repeatable only relative to the same actual model/input state; it is not a correctness guarantee. Account changes, source changes, view disappearance, backgrounding, timeout, and explicit cancellation fence late delivery.

The global permit remains held until the real awaited framework call returns. A cancellation request does not falsely claim that operating system inference has already stopped, and repeated requests cannot accumulate abandoned calls. Ordinary application controls remain usable.

## Independent native language services

Speech input checks on-device support before asking for permission and again before starting capture. It sets `requiresOnDeviceRecognition`. Unavailable support, denied permission, cancellation, or a changed session cannot fall back to network recognition. Captured words are reviewed and applied explicitly; speech does not automatically execute a search or playback action.

Read-aloud uses native speech synthesis over the exact displayed source/result and can be stopped. It is available independently of Foundation Models, including the supported tvOS synthesis path.

Translation uses the system Translation framework with its own OS/language checks and source/account lifetime. Its implementation is guarded for iOS 18 and Mac Catalyst 26, with an unavailable state on other current targets. It does not substitute a Foundation Models prompt for a translation service. System language availability and any system-managed language preparation are separate from Bluefin model readiness.

## Platform behavior

| Path | Source gate and fallback |
| --- | --- |
| On-device FM on iOS/iPadOS, Catalyst, and visionOS | Guarded version 26 API, default model available, supported current locale; otherwise ordinary controls |
| FM on tvOS/watchOS | Explicitly excluded; no inference-provider substitution |
| Speech preference input | Separate recognizer/permission gate and explicit on-device requirement; typing fallback |
| Read-aloud | Separate native voice service; available outside FM gates |
| Translation | Separate guarded system Translation path; fixed unavailable message elsewhere |
| Transcript reading | User-supplied text can be reviewed without FM; generation requires FM |

The provider is specifically `SystemLanguageModel.default`. Framework presence alone does not establish hardware, locale, region, or model readiness. Relevant primary references are [SystemLanguageModel](https://developer.apple.com/documentation/foundationmodels/systemlanguagemodel), [single-turn generation](https://developer.apple.com/documentation/foundationmodels/generating-content-and-performing-tasks-with-foundation-models), [Speech](https://developer.apple.com/documentation/speech), [Translation](https://developer.apple.com/documentation/translation), and [AVSpeechSynthesizer](https://developer.apple.com/documentation/avfaudio/avspeechsynthesizer).

## Verification and release evidence

The following tests are authored against the real owners and bridge. A source map is not a passing execution receipt.

| Test suite | Behavior covered |
| --- | --- |
| `crates/local-assist/src/tests.rs` and existing crate tests | Strict base contracts, bounds, source selection, consumed/stale tickets, deadlines, sensitive input, no-training gate |
| `grounded/tests.rs` | Comparison evidence, finite labels/references, duration arithmetic, source-bound chapter identities, capability/help/group/shortlist contracts |
| `text/tests.rs` | Separate transform schema, original citations, authorization/timing checks, watched-only prompt eligibility, rejection of unknown effects, account and consumption fences |
| Apple bridge `local_assistance` tests | Existing JSON dispatch, strict typed inputs, local account generation independent of API sessions |
| `LocalAssistanceTests` | Availability policy, retained inference permit, typed metadata/status input, exact description forwarding |
| `LocalGroundedAssistanceTests` | Public metadata minimization, input/account snapshots, exact time filters, chapter identities, and real bridge round trips |
| `LocalTranscriptTests` | SRT/WebVTT normalization and bounds; actual advancement versus seek/pause/source/account/occurrence discontinuity; real transform/recap/watched bridge round trips |
| `LocalAssistanceLanguageServicesTests` | Permission/capability races, canceled dictation, exact source/account matching, Unicode byte bounds |

Admitted Rust commands remain `cargo test --locked --offline -p bluefin-local-assist` and the existing Apple bridge test command with `portable-apple-check`. Native tests must link a Rust core built from the same candidate so the `Grounded` and `Text` variants actually exist behind the bridge. Tests injecting model output validate contracts without claiming that a simulator has an available on-device model.

Release qualification separately covers the native targets, older supported OS guards, and available eligible hardware. Physical model quality, cancellation latency, speech voices/languages, and system Translation availability require actual supported-device evidence. Preserve that distinction when reporting results.

## Implementation and upstream choice

The principal files are `crates/local-assist/src/{lib,grounded,text,references}.rs`, the existing Apple `rust/src/local_assistance.rs` bridge, and the native `LocalAssistance*`, `LocalTranscript.swift`, and `LocalTextAssistanceViews.swift` sources. Callers are in search, public title/music details, library details, player options, rooms, downloads, and settings.

The reviewed external wrapper was [blacktop/fm-rs at a47ef7b22f627732f5433687da2b64e634173341](https://github.com/blacktop/fm-rs/tree/a47ef7b22f627732f5433687da2b64e634173341). Bluefin did not import it: the existing Swift entry point and Rust JSON bridge already support a small public-framework adapter without an additional FFI owner. Independently authored Rust code follows the workspace license.

Apple-model input rights and output-purpose restrictions remain relevant; see the [Developer Program License Agreement](https://developer.apple.com/support/terms/apple-developer-program-license-agreement/) and [Foundation Models acceptable use requirements](https://developer.apple.com/support/terms/acceptable-use-requirements-for-the-foundation-models-framework/).
