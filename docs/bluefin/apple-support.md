# Apple launch support

The launch requirement covers Apple device models introduced during the three
years before release, together with supported models already covered by the
clients. Qualification must include the different display sizes and input
methods in that range. It must not exclude a model merely because a newer model
exists. The operating-system qualification target is the current and preceding
major release supported by each device. Existing older-system compatibility can
remain without expanding the first-release test matrix.

Bluefin provides native applications for iPhone, iPad, Mac, Apple TV, Apple Watch
and Apple Vision Pro. These are development targets, not a declaration that all
release tests have passed. Test compact phones, both iPhone Duo display states,
iPad window resizing and multitasking, Mac windows and keyboard navigation,
television remote focus, Watch screen sizes and spatial input. Playback quality
depends on the actual codec, display, audio route and system capabilities.
Show verified playback quality rather than inferring it from a device name.

The paired Watch setup should authorize a separate Watch session through the
signed-in iPhone, without asking the person to retype credentials or copying the
iPhone's session. Retain an independent setup path where a paired companion is
unavailable. Account changes, late authorization responses and retryable cleanup
must preserve the correct session owner. Native Watch playback should support
the system's media controls and the actual audio route.

Siri integrations should expose authenticated library search, item information,
availability and playback through supported App Intents. Answers must come from
the viewer's current authorized library. Requests for additional media use only
generic server-advertised actions when enabled by the server administrator.
Do not embed upstream discovery connectors in a native client or imply Siri can
answer arbitrary questions without a supported data or intent path.

Apple devices that do not install third-party applications use their supported
system integrations. HomePod and compatible speakers use AirPlay and the system
audio controls. AirPods and other supported audio devices use the native audio
route. Bluefin must not present these as separate installable applications or
claim device-specific audio formats without measuring the selected route.

## HomeView

Support both tabletop and wall-mounted HomeView through documented platform
capabilities:

- Safari provides the Bluefin web application with semantic, labeled controls,
  native media playback and captions. Test short and square viewports, including
  WebKit's recommended 448 by 364 CSS pixels, without identifying the device by
  its user-agent string. Controls must remain reachable by touch, keyboard and
  the browser's supported accessibility input.
- iPhone widgets provide glanceable, privacy-aware information through
  WidgetKit. A widget must distinguish unavailable, stale and signed-out state,
  and protect personal library information on shared displays. Widget actions
  need a real supported execution path; a decorative button is not acceptance.
- Compatible CarPlay audio and video applications can appear through the
  paired iPhone. Keep native media controls, account isolation and cleanup. Use
  only the system's reported playback capabilities. Video availability in a
  vehicle remains controlled by the system.
- Use supported Siri, Handoff and AirPlay behavior where it is available.
  Never infer that HomeView can execute an iPhone-only intent, open an arbitrary
  native application or continue a session merely because that path works on
  an iPhone.

HomeView has no separate third-party App Store. Do not advertise a HomeView app
download or invent a standalone HomeView application target. CarPlay
entitlements require approval and correct provisioning. Apple's video
entitlement cannot be combined with other CarPlay entitlements on iOS 26.3 and
later, so an audio/video deployment design must respect that restriction.
Development builds must not claim approved projection before it is provisioned
and tested.

Record browser, simulator, projected-widget and physical-device results
separately. A responsive browser capture proves layout in that browser; it does
not establish HomeView playback, voice input, widget interaction or household
privacy behavior. Unsupported capabilities remain unavailable with a clear
user-facing state.

Primary references:

- [Safari on Apple HomeView](https://webkit.org/blog/18608/safari-on-apple-homeview/)
- [CarPlay and HomeView app support](https://developer.apple.com/carplay/)
- [HomeView software capabilities](https://support.apple.com/en-us/127196)
- [CarPlay video entitlement](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.carplay-video)
- [Widget and HomeView agreement updates](https://developer.apple.com/news/?id=17mwd36z)

## iPhone release walkthrough

Use the same source and Rust core that will be packaged for the iPhone. Start
with a clean simulator and an authorized test library. Record the build,
appearance, orientation, actions, observed results and any gaps.

- **Home and libraries.** Open Home before setup and use a playable free item.
  Add files and connect a test library. Check that personal titles and saved
  sources lead Home once available. Open Free Libraries, scroll shelves and
  details, check artwork and attribution, and exercise source controls.
- **Navigation and Connect.** Walk Home, Search, Movies, TV Shows, Music,
  Sports, Live TV, Settings and nested menus in portrait and landscape.
  Scroll in both directions. Open Bluefin Connect and exercise Show my code,
  Scan or enter code, and Devices & sharing. Verify that Back returns to the
  Connect landing page and one Done returns to the originating app page.
  Test camera, photo, file and pasted-code input, saved-library reconnect,
  protected recovery, cancellation and one-use approval with authorized test
  devices. No NAS address field belongs in this native flow. Check focus,
  text, empty states and both appearances.
- **Live TV and guide.** Find Guide and Sources at the top of Live TV before
  scrolling. Exercise All, Free, Library and Playlists; verify that source and
  country filters describe the content they actually filter. Open a channel,
  return, and switch tabs without losing a completed channel-directory page.
  With an authorized library and programme data, open Guide, move through
  time and channels, then choose Now. Check current-time alignment, retained
  channel position, programme details and playback. A guest prompt or public
  channel list does not qualify a populated guide.
- **Library sources.** Filter Free Libraries by media type and enabled sources.
  Choose a source on a category shelf, open its detail and return. Filtering
  must not silently enable or disable sources. Check compact text rows for
  sources without artwork, loading/error states and the full See all route.
- **Now Playing.** Play a track, swipe down from the artwork and content, and
  confirm that playback continues in the mini player. Check seek, volume,
  taps and the close button. Return to the iPhone Home Screen and verify
  artwork and available play, pause, previous and next controls in the
  Dynamic Island on a supported build and device.
- **Sports and coverage.** Open live, upcoming and final games. Check
  score, clock, stats, game-state animation, play-by-play, standings and
  any connected TV, verified streaming or licensed radio options.
  Test following, compact and expanded Live Activities, stale states and
  scope changes. Remote updates and remote start require distinct
  ActivityKit verification. [Sports feed requirements](sports-feeds.md)
- **Delivery.** Record the exact integrated main source, Forge core and
  signed app before updating. Verify the installed iPhone version and
  rerun the affected flows. Simulator and SDK checks complement the
  installed-device result.

## Apple TV release walkthrough

Use the same source and Rust core as the signed TV package. Walk Home, each
media category, Live TV, Search, Sources, My library, Watch together and
Settings with the Siri Remote. Check that rail labels fit, every action can
receive focus, and Back returns to the expected page. Open Connect from its
normal route: the TV presentation fills the screen, has one Done action, and
keeps Back within the Connect workflow until it reaches the landing page.

Exercise the populated guide with enough channels and programmes to scroll in
both directions. Verify focus visibility, channel alignment, the Now control,
programme details and live playback. Check saved-library reconnect after an
in-place app update and a fresh app launch. A build, screenshot or unit test
alone does not establish remote navigation or successful reconnect.

## Bluefin Connect account authentication

The Connect landing page offers Show my code and Scan or enter code.
Devices & sharing contains device management and sharing settings. Camera,
photo and document pickers hand their result back to the same Connect
presentation after the picker has dismissed. Moving between Connect steps
does not recreate the invitation owner or add another modal dismissal.

There are two distinct code workflows:

- A device request identifies the requesting installation. A signed-in
  library owner previews that request and explicitly approves access before
  Bluefin issues its bound invitation. Scanning a request is not approval.
- A login or signup invitation enters the existing native account flow
  directly after deliberate input. It saves the device-bound request and
  uses the system authentication provider where the signed app configuration
  supports it. The server may require account verification before first
  passkey registration. An existing passkey follows the assertion flow.

Neither workflow asks the viewer for a NAS URL or opens a browser. A fresh scan
must not start an unrelated approval listener or replace an existing or
quarantined account. Saved recovery retains its existing request and owner.

Canceling authentication leaves the saved request available. Returning to the
screen prepares it without reopening the system sheet; an explicit resume
continues the same challenge. A consumed invitation is never redeemed again.
Account changes and a dismissed presentation cannot start another prompt or
adopt a session into the wrong account.

Signed application associations and provisioning remain prerequisites for
native passkeys. Device approval and passkey authentication have separate
acceptance requirements; success on one path does not qualify the other.
See [the native entry and custody contract](apple-native-connect-entry.md) and
[the mesh activation protocol](mesh-activation.md).
