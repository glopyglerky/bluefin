# Free Live TV

The standalone Live TV screen includes the European Commission's EBS and EBS+ channels without an account or media server. Settings > Free TV can hide the built-in lineup. Connecting a library retains its existing channels, guide and recording paths.

These are real broadcaster streams, not looping sample files. EBS carries EU-related news, public events and recorded coverage. EBS+ provides additional coverage and can show a holding screen between events. Bluefin does not manufacture programme listings, claim every channel is always on air, or infer a working video pipeline from a successful playlist request.

## Source and rights

The [European Commission's technical information](https://audiovisual.ec.europa.eu/en/about-ebs) describes its public streams and external embedding. Its [conditions of use](https://audiovisual.ec.europa.eu/en/conditions-of-use) license EU-owned audiovisual content under CC BY 4.0 except where noted, require attribution and unchanged meaning, and retain third-party rights. The player detail retains the source, license and non-endorsement text.

The two exact HTTPS HLS addresses are advertised by the Commission's own current corporate player, reached from its [EBS player](https://audiovisual.ec.europa.eu/embed/index.html?lg=int&channel=1):

- https://streams.prd.commavservices.eu/live/ebs/index.m3u8
- https://streams.prd.commavservices.eu/live/ebsplus/index.m3u8

The published embed resolves its relative scripts under /corporateplayer/. Bluefin reads no private service or credentials, copies no player implementation, and uses its native media player. Original audio and interpretation tracks remain available when included by the broadcaster.

## Apple navigation

On iPhone and Apple TV, Live TV opens with Guide and Sources controls, followed
by an All, Free, Library and Playlists source selector. Search filters the free
lineup and the public directory. The broadcaster-country filter belongs to the
directory and does not change the user's content-rights country.

The public channel list shows station artwork, descriptions, and the current and
upcoming programmes in local time. Bluefin reads the European Commission’s
[EbS programme grid](https://audiovisual.ec.europa.eu/en/ebs/grid) for the two
featured channels. The public directory uses its published US XMLTV feed and
matches listings to an exact station and feed. When a broadcaster leaves time
unscheduled or supplies no listings, the channel remains available to watch.

The connected antenna guide starts with a two-hour window and provides date,
Earlier, Now, Later and favorite-channel controls. It uses the tuners and
listings providers configured on the current library server. A configured
HDHomeRun with no assigned listings provider uses its own regional SiliconDust
XMLTV guide when the tuner supplies device authorization. Airings and coverage
come from that tuner's lineup. For other tuners, or channels the regional feed
omits, an administrator can assign an XMLTV or Schedules Direct provider in the
server's Live TV settings and map each channel to its station.

Use Sources to manage source switches and add a playlist. Saved playlists are
available from the Playlists selection and appear before the public directory
in All. Library opens the connected channel list on iPhone or the guide on
Apple TV. Switching categories preserves completed channel pages and cancels
unfinished requests while the category is hidden.

## Playback boundary

bluefin-catalog owns the bounded fixed channel catalog and exact identifier resolution. The native publicLiveChannels and publicLiveChannel operations accept no account, caller-supplied URL, authorization header or arbitrary source. Platform adapters decode those records. Playback uses the released channel URL, rechecks device settings and account generation, and never reports public viewing progress to a connected media server.

A source review on 29 November 2026 confirmed both master and media playlists from the broadcaster. That observation does not substitute for the release's native playback acceptance. Historical NASA TV playlists were excluded because the tested master still responded while its child playlist returned 404.

The initial lineup contains these two source-reviewed channels. It is not a claim that every free or ad-supported service can be retransmitted by Bluefin. Adding a provider requires its actual authorized playback or handoff contract; availability alone is insufficient to remove its ads, account requirements, geographic limits or rights notices.

## Android and browser adapters

Android and Android TV resolve the shared native operations without adding account fields, then hand the exact released stream to Media3. Their Live TV screen has a device preference for the free lineup and a separate route to connected-library channels. Public playback uses the normal foreground reader lifecycle, rechecks the current account and preference, and sends no library playback reports.

The universal browser loads the same serialized catalog from its release package when its optional Wasm engine is unavailable. The Rust regression compares those asset bytes semantically with the canonical catalog; packaging gives the catalog a content-derived name and binds the presentation script to it. Selecting a channel validates its fixed identifier and origin again. Playback uses native HLS or the existing bundled HLS decoder, retains bounded buffers and retries, and retires stale preparations on stop, account change or page departure. Public output is not routed through an authenticated library lease or room.

## Public channel directory

The IPTV.org source connects to the complete upstream channel and stream APIs. It
is enabled by default with its own persistent switch under Free TV. Browse/search
pages contain up to 40 channels. Country means the broadcaster's country; it does
not assert that the broadcaster grants viewing rights in a particular territory.
The two directly reviewed European Commission streams remain available separately.

The [upstream API](https://github.com/iptv-org/api) supplies channels, streams, station logos, countries and a
blocklist. Its [usage instructions and rights notice](https://github.com/iptv-org/iptv#legal)
describe public stream links intended for media players and the copyright-holder
removal process. The open directory metadata does not make the broadcasts public
domain. Bluefin retains broadcaster attribution and the upstream rights link, does
not record or download directory broadcasts, and does not claim broadcaster
endorsement.

Every refresh fetches the mandatory blocklist before publishing a new snapshot.
Closed, replaced, adult and blocked channels are excluded. Playback candidates must
be public HTTPS HLS URLs and must require neither authentication parameters nor
custom user-agent/referrer headers. Bluefin adds no bypass headers, proxy or account
token and preserves the upstream stream URL, including its advertisements and
ordinary parameters. Regional blocks and unavailable broadcasts remain broadcaster
decisions. Directory inclusion is upstream-provided information, not independent
verification of every broadcaster's rights.

publicLiveDirectoryBrowse and publicLiveDirectoryPlan validate both device
switches before any cache or network access. Playback accepts only a stable exact
channel/feed ID, resolves it again against the current snapshot and checks public
DNS. A caller cannot submit a stream URL. The shared snapshot lasts at most five
minutes, respects shorter upstream cache directives, and is never used after
expiry or a failed removal-list fetch. One fetch is in flight at a time; response
bodies, rows, deadlines and pages are bounded. Cursors bind the snapshot and filter,
so a changed upstream lineup cannot silently substitute the next page.

Native request cancellation uses the existing free-library cancellation lease.
The public HTTP endpoint accepts the same strict anonymous operations without
cookies or account authority. Physical playback acceptance is recorded separately
from metadata availability and unit tests.

## Your own public playlists

Libraries & sources > Add a source also accepts an extended M3U live-channel
playlist. Saved playlists appear under Live TV > Playlists on Apple clients and retain the
same source switch, remove, search and paging controls as other added libraries.
The app reads at most 8 MiB and 25,000 entries per playlist. It resolves an exact
item against that playlist again before playing and offers no broadcast download.

Public HTTPS HLS, MP4, MP3 and AAC entries can play. Private addresses, credentials,
signed/token-only URLs and entries requiring VLC/Kodi/custom HTTP headers are
not turned into playable channels. Authenticated library/TV servers continue to
use Bluefin Connect with their existing account controls.
A media-segment HLS manifest is not treated as a channel list.
