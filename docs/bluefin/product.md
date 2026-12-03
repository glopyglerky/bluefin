# bluefin product requirements

Bluefin owns the client and server contracts. The goal is a single coherent
media system with native Apple navigation and playback, Rust protocol and
storage logic, and authenticated direct Iroh transport. Keep compatible
Jellyfin routes for existing libraries and clients. Negotiate Bluefin extensions
explicitly, using an authenticated versioned capability response. Transport
identity never replaces the viewer's media authorization.

## Shared experience

The Apple applications are the baseline for interaction, appearance, accessibility
and complete-task performance. Preserve bluefin's identity while meeting or
improving that baseline. Approval of one screen does not approve broken controls,
missing artwork or other pages.

Portrait layouts share the approved iOS player appearance across platforms.
The reference has a centered Now Playing heading between circular collapse and
overflow controls. Large artwork fills the content width with restrained corners.
Below it, the title has stronger weight than the artist and source-quality label.
A seek bar has elapsed and remaining time. Shuffle, previous, play/pause, next
and repeat form one transport row, with play/pause dominant. A low glass capsule
contains favorite, lyrics, output-route and queue actions. Preserve the spacing,
hierarchy and usable control sizes while adapting to text size and safe areas.
The private review reference stays outside the repository. Its appearance approval
does not establish playback or gesture acceptance.

Landscape layouts share a cinematic television experience on phones, tablets,
desktop, browser and TV. The current Apple TV UI and guide are rejected references.
Rebuild their hierarchy, art presentation, spacing and focus behavior against
native Apple quality. Adapt input to touch, keyboard and remote without creating
different navigation semantics. Rotation and window resizing retain selection,
scroll context, queue and playback position.

Use the exact [moonlit palette](moonlit-appearance.md): silver `#CCD0D3` backgrounds
and navy `#061727` text in light appearance, reversed in dark appearance, with
periwinkle `#8289A5` selections and accents. Media artwork keeps its own colors.
Use the official fin-and-waves variants consistently. Use a smooth canvas as
specified by [music and materials](music-playback-and-materials.md).
Public native Glass controls apply where supported. Older systems retain native
materials. Reduce Transparency and Reduce Motion retain readable solid controls.
Focus, selected, pressed, disabled and error states need individual review.

During active music playback, a restrained moving background responds to the
currently displayed album artwork, under BDP-039 / SYSPLAN-027. The earlier
artwork-motion request remains in force alongside the later silver/navy surface
and periwinkle accent direction. Preserve the approved paused player appearance
and layout. Text, tints and controls retain the brand palette in both appearances.
Reuse a qualifying displayed image for library and Apple Music playback; do not
fetch artwork again, decode pixels per frame or fabricate provider artwork to
color the background. Opaque provider views, missing art, inactive scenes and
Reduce Motion use the controlled palette fallback. Reduce Transparency uses a
solid background. Track/account changes and cancellation must discard stale art.
These requirements need actual target, accessibility and lifecycle qualification.

Review each page and its menus, sheets, deep options, scrolling, navigation,
loading, empty, error and recovery states. Verify every action, Back and Done,
keyboard and remote reachability, screen-reader labels and scaled text.
Glass appearance never substitutes for legibility or accessible input.

## Useful first load and interrupted connections

Launch into usable Home without briefly opening Sports or waiting for a connection.
Keep the dedicated Search/Browse experience separate from Home. Public discovery
works before a library is connected and distinguishes metadata from playable media.
Promote a person's library when present. Legal starter libraries remain small,
stream on demand and can be removed individually or together without deleting
personal media. Their current source-specific rights remain authoritative.

Fast first use includes usable controls, recognizable artwork and successful first
audio or video. A painted placeholder or successful catalog response is insufficient.
Record cold and warm launch, first useful shelf, first visible art, input response,
first audible audio or decoded video, and memory, CPU and transfer costs separately.
Use the same library, device and completed task when comparing candidates.
No unmeasured latency threshold or universal performance claim follows from this doc.

Exercise fast and slow networks, intermittent loss, offline launch, loss during
artwork and media preparation, and foreground resume after a network change.
Keep already authorized cached content useful, show actual freshness and failures,
and recover through the saved owner. Missing artwork uses an honest placeholder
and a recoverable failure state. It must not leave navigation blocked.
Coalesce and bound image work, downsample to display size, and reserve capacity
for navigation and playback. A cancelled page or account cannot publish late art.

Connect exposes identity, peer status, access and recovery through a simple native
flow. Logo selection creates one branded one-use invitation; successful consumption
returns the logo and another selection creates a fresh invitation. Camera, image
import, paste and manual input converge on the same owned request. The user does
not need to enter a hostname. Invite expiry must allow a practical handoff and is
separate from durable peer lifetime. Recover across restart, cellular/Wi-Fi changes,
loss and rejoin without replacing pins, replaying uncertain mutations or weakening
authorization. Offline and suspended execution cannot promise continuous connectivity.

## Required outcomes still needing qualification

The existing capability register retains BDP identities under SYSPLAN-027.
The following rows preserve distinct outcomes missing from, or broader than,
those parents. Owner functions route work to existing owners; they do not assign
new people or claim completion. The integration coordinator records the current
owner and acceptance evidence in the existing register.

| Outcome | Existing parent where applicable | Owner function and remaining proof |
| --- | --- | --- |
| Every page and control | No exact parent | UX and platform presentation owners review every state, appearance, orientation and action on the actual app. |
| Exact palette and logo variants | No exact parent | Shared theme/assets owner checks rendered controls and selected/focused states, preserving artwork colors and provider marks. |
| Practical invitation lifetime | No exact parent | Invitation owner tests delayed manual/assisted handoff, one-use rejection, visible expiry and recovery; investigates user duration choice. |
| Complete useful standalone peers | BDP-095, partial local-operation parent | Runtime and platform owners qualify independent first use and phone-to-TV sharing; document each capability gap without imposing an external-server prerequisite. |
| Public semantic and typo search | BDP-027, BDP-028, partial private-native parents | Catalog/ranking owner tests vague descriptions, misspellings and artist/album/song ranking with optional models and useful algorithm fallback. |
| Legal starter library and personal-library priority | No exact parent | Free-library/Home owner tests first-use play, individual/all removal, restore and promotion of personal libraries. No silent media download. |
| Full system media ecosystem | BDP-045, BDP-065, BDP-066, BDP-067, BDP-071, BDP-072, BDP-075 | OS/player owners qualify CarPlay, Android Auto, Watch, Siri, widgets, Now Playing and functional Dynamic Island music and live-game controls. Apple-only parents do not cover Android Auto. |
| Swipe-down player collapse | No exact parent | Now Playing owner tests artwork, lyrics and empty regions, with scroll and seek arbitration; collapse matches the down arrow. |
| Cross-platform synchronized playback | BDP-064, BDP-099, partial parents | Group timeline owner tests mixed phone/TV/desktop/browser playback, speakers/screens, pause, seek and rejoin with independent rights. Apple SharePlay alone is insufficient. |
| Editable navigation | No exact parent | Navigation preferences owner exposes all choices in More > Edit, persists ordering and preserves reachability after relaunch. |
| Dedicated Search and retained music browsing | No exact parent | Search/Home/music owners retain Home, put the approved Explorer layout in Search/Browse, reveal music search on pull, keep tabs stable and show preloaded Discover before refresh. |
| Ephemeral browser peer | BDP-073, BDP-088, partial parents | Web/mesh owners qualify QR launch, trusted TLS, temporary state cleanup, useful Lockdown-compatible fallback and matching orientation UI without a required personal server. |
| Operational permission boundaries | No exact product parent | Existing infrastructure/qualification owners preserve dated scope and current admission. Historical build, signing or storage permission cannot authorize a new effect. |
| Complete requirement handoff | No exact product parent | Current coordinator joins original requests to existing work, owners and blockers. A bounded fix leaves the remaining full scope visible. |
| Coherent automatic updates | No exact parent | Update/release owner qualifies upgrade/relaunch across installations with account custody, durable state and rollback preserved. |
| Music Assistant and Home Assistant breadth | BDP-070, partial home parent | Music/home integration owners test authorized discovery, playback control and recovery. A few Home Assistant actions do not establish full Music Assistant integration. |

Model proposals, source presence, catalog entries and documentation are distinct
from executed behavior. Unavailable platforms remain qualification gaps rather
than reduced product scope. Private native implementation and infrastructure
details remain outside the public bluefin product.

## Design references

[Manet](https://tilosoftware.io/manet/) is the principal music reference. Its
published screens use album artwork, native typography, restrained controls,
a compact player, and a focused full-screen player. Its documented features
include offline music, lyrics, Siri, CarPlay and normalization. Review the exact
listing/version because Manet Music and Manet Music Player are distinct listings.
Bluefin should provide useful equivalents without adding a paywall here.

[Infuse](https://firecore.com/infuse) is a video reference for library
organization, playback continuity, track and chapter controls, subtitles,
format negotiation, downloads and device synchronization. Its paid features
include additional formats, lossless audio, supported Dolby playback and sync.
[Prism](https://apps.apple.com/us/app/prism-music/id1335007451) is a reference
for music sorting/filtering, queue editing, playlists and offline use.

These are behavior and design references. Do not copy proprietary source,
branding, screenshots or album artwork into Bluefin. Reference screenshots
used for design review stay outside product source.

The [client comparison](client-benchmarks.md) records concrete parity gates,
including unresolved features. Do not infer parity from appearance or source.

## Completion criteria

Source presence and successful compilation do not establish completion. Each
user journey needs a recorded build, actual device/server result and relevant
failure-path checks.

- Native iPhone, iPad and Apple TV browsing, focus, Dynamic Type, VoiceOver,
  Reduce Motion, keyboard and orientation behavior.
- Account-scoped Home, library/search pagination, album/artist relationships,
  playlist create/edit/reorder/delete, favorites and library preferences.
- A persistent editable queue, repeat/shuffle, interruption/route recovery,
  Now Playing artwork, CarPlay controls, offline music, lyrics, normalization
  and a usable equalizer. Verify continuous audio instead of inferring gapless
  playback from a queue class.
- Native video playback, accurate resume/reporting, audio/subtitle selection,
  chapters, episodes/up-next, hardware-aware format and quality negotiation,
  AirPlay and Picture in Picture on supported hardware.
- Profile-aware live events with current/next programmes. Server authorization
  applies to catalog, playback, adoption and every transport. Hidden tiles are
  not an access boundary. A programme restriction must not grant an entire
  mixed-content channel.
- A current supported Iroh graph, pinned peers, viewer authorization, bounded
  streaming/backpressure, cancellation, reliable reconnect and Apple target
  qualification. Do not ship the legacy compatibility experiment.
- Native sharing, exact provider content links with system handoff/store
  fallback, Siri/Shortcuts, provisioned SharePlay, CarPlay audio/video and home
  integrations. Represent unavailable entitlements and partner APIs honestly.
- Real server acceptance without losing the installed deployment's essential
  authentication, catalog/adoption, HLS and guide behavior. Preserve its data
  and rollback. Qualify a replacement before touching the live service.
- Measured launch, browse/scroll, artwork, first audio/video, memory, CPU and
  transfer behavior. No performance or bit-perfect claim without measurement.

## Development boundaries

The existing Apple baseline targets iOS/tvOS 15 and later, with guarded newer capabilities.
This is not universal support for obsolete hardware without those operating
systems. Keep native system components. Use Rust for portable policy, protocol,
transport and persistence. The existing Swift, Kotlin, JavaScript and vendor-TV
implementations are explicit migration and qualification gaps against the native
Rust direction. Their presence does not establish an all-Rust artifact or authorize
an unrelated rewrite. Keep private deployment identifiers, credentials and family catalog data
outside product Git. No public app submission is authorized.
