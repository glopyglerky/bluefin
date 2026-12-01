# Public lyrics in native playback

Standalone lyric lookup accepts only the selected track's title, artist, optional album, and duration. It uses LRCLIB's public signature endpoint; it sends no Bluefin account, token, device identity, path, audio, or transcript. The endpoint is fixed and redirects are refused.

The portable Rust catalog module checks the returned title, artist, album when supplied, and recording duration before displaying its lyrics. Timed highlighting requires a known current recording duration within the provider's documented two-second tolerance. A mismatched version is rejected. Plain lyrics remain readable when timing cannot be established. Line highlighting follows the actual player's clock, including pauses and seeks; it does not invent per-word timing. Existing server and prepared Sing timelines continue to provide word timing when present.

Requests are bounded by connection/total deadlines and response/text/line limits. Native calls are sequential and spaced, identify Bluefin with its public repository, and honor provider retry delays with jitter. No registration or credential is embedded. Results are held by the current view and discarded when its track/session changes. There is no background library scan or bulk lyric download.

The native pane loads matching lyrics automatically when opened for the current song. It distinguishes an instrumental recording, no matching record, and network failure. The provider record remains linked alongside displayed lyrics. Provider coverage varies; absence is not filled with model-generated lyrics.

Implementation: `crates/bluefin-catalog/src/lyrics.rs`, native `public_lyrics.rs`, and `PublicLyrics.swift`. Portable tests cover signature/version rejection, real line timestamps, plain fallback, bounds, instrumental status and repeated/enhanced LRC tags. Native tests cover stale completion, track metadata isolation, source-link validation, and current-core FFI binding.

Upstream API contract: <https://lrclib.net/docs.txt>. The existing server-side LRCLIB integration and its attribution remain in `crates/ferrofin-providers/src/lrclib.rs`.
