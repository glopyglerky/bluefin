# Native account adapter

The native-account feature exports mesh_connect::account on native targets.
It contains the same durable account journal, PQ request pool and media bridge
used by Apple/Android and universal desktop. It has no dependency on an app's
media catalogue, UI toolkit or operating-system credential provider.

## Storage and credential ownership

Run synchronous account::call on an owned worker thread, outside a Tokio
runtime. Calls accept at most 65,536 bytes of serialized JSON. Buffered responses
are bounded at 8 MiB. The caller must protect device seeds and session state,
serialize account mutations, fence stale worker completions and commit every
returned journal against its observed storage revision before another effect.

The operation field selects the shared interface:

| Operation | Input | Result and next step |
| --- | --- | --- |
| meshNativeCreate | Current Connect code, saved deviceSeed, deviceLabel | Commit exact device enrollment before Step |
| meshNativeRequestAccess | Saved deviceSeed, deviceLabel | Commit BR2 request/nonce before displaying QR |
| meshNativeInspect | Loaded journal | Present recovery state without a credential provider |
| meshNativeApprovalStatus | Loaded journal | Commit returned approval before Step acknowledges persistence |
| meshNativeStep | Loaded journal; resume, proceed or discard | Commit each transition before following again |
| meshDeviceEnrollResolve | Exact saved enrollment | Reconcile or cancel without minting a session |
| meshDeviceEnrollRejectionValidate | Original enrollment and typed rejection | Verify bindings locally before clearing |
| meshNativeSession | Protected completed session | Validate before activation |

Callers save installation identity separately before a new attempt. Account
cancellation and sign-out cannot delete that identity. Create accepts only
explicit DeviceConnect/DeviceApproval authority and creates fresh request IDs.
It does not reinterpret Login/Signup authority.

Legacy options, credential and callback interfaces remain for compatibility.
Production entry preserves an already prepared Finish and asks for a fresh
code when a legacy attempt needs a new credential ceremony. Normal Connect
needs no OS provider, RP, password or browser redirect.

Generic Used, expiry and transport failure are not no-grant proof. Resolution
is serialized with minting and returns the original live receipt or a typed
exact rejection. Commit that rejection before fallible cleanup. Listener
expiry cannot erase a saved enrollment.
See [Bluefin identity and Connect](../../docs/BLUEFIN_IDENTITY_CONNECT.md).

## API and lifecycle

Keep account::SessionConnection with the active application account. It captures
the original process generation and application-approved relay policy for API,
image, health and decoder work, so
a queued operation cannot reopen an old account after retirement. Its request,
image, health and media_proxy methods use that same validated configuration.

The lower-level account::request and request_with_headers accept the protected session,
logical target URL, method and optional JSON body. The logical URL is checked
against the captured account origin and converted to a path. Bytes travel only
through the pinned PQ connection. The JSON meshRequest operation exposes the
same path using method, url and optional body fields.

The session envelope is {"mesh": protectedSession, "relayAllowlist": [...]}.
Relay permission comes from the application configuration. An invitation cannot
authorize a relay. The desktop adapter requires a nonempty compiled policy and
decorates every journal operation and captured session with it. Missing/empty
policy is not an internet-capable desktop Connect distribution.

meshImage returns bounded image bytes and MIME through the same pinned session.
meshWarmConnection returns connected, retryable and reason from the real
System/Ping exchange. meshNetworkChanged notifies existing iroh endpoints.
meshSuspendResources retires only idle owners. meshCloseResources fences old
generations, closes endpoints and stops media bridges. meshRevoke requires the
original protected revoke request ID and an authenticated confirmation before the
app erases the durable grant.

Automatic request replay is limited to the existing explicit read-route
allowlist and the original exact onboarding request IDs. Unknown GET routes,
mutations, account denials, pin failures and password Options are not
automatically replayed.

## Decoder bridge

Prefer SessionConnection::media_proxy, MediaProxy::url and the owned guard.
MediaProxy::base is for an app-owned outer decoder adapter that also validates
item paths and rewrites playlist references. An unmodified remote HLS playlist
must not be handed to a decoder with direct network access. Drop closes the
listener and cancels pending readers. The bridge binds literal 127.0.0.1 with a
fresh random process capability, requires an exact Host, accepts only admitted
GET/HEAD media paths and refuses browser credential headers. It forwards bytes
only through its captured pinned session. It does not accept a remote destination.

The registry permits two proxies and four readers per proxy. Each reader has a
four-hour total budget, bounded request headers and bounded frame writes. The
owning app stops the bridge when playback ends, fails, is replaced, or the account
closes. The JSON equivalents are meshMediaProxyStart returning id/base and
meshMediaProxyStop taking that in-process id. Proxy IDs are not durable accounts
or transferable capabilities.

## Qualification inventory

No new dependency packages are required: the feature uses the workspace's
existing base64 0.22, httparse and Tokio versions. Native targets need Tokio
multi-thread runtime and macros. Browser builds do not enable native-account.

Forge must run the native-account mesh-connect tests and Apple adapter tests.
The moved tests keep their original behavioral assertions:

- account::mesh_native::tests: durable Begin/Finish, uncertain responses,
  cancellation/signup reconciliation, stale/invalid journals, native credentials,
  NAS/account binding, exact no-grant receipt handling and claim expiry.
- account::mesh_connection::connection_reuse_tests: real PQ channel reuse,
  known-read recovery, mutation refusal, cancellation, foreground generation
  fencing, idle suspension with a live decoder, endpoint retirement custody,
  saved onboarding retry and pin refusal. The production JSON request/health
  interface is exercised in the foreground test. The captured-session regression
  exercises API, image, health and media refusal after account retirement and
  confirms that only a newly captured owner can reopen the pinned endpoint.
- account::mesh_connection::sports_preference_body_tests: bounded body/frame
  behavior for the existing conditional preferences route.
- account::mesh_proxy::sports_logo_tests: canonical authenticated logo route.
- account::mesh_onboarding::tests and account::mesh_browser::tests: bounded
  invitation decoding and legacy data validation.
- recovery::tests: one shared expiry rule for native and browser clients.
- Apple mesh_connection::adapter_tests: actual Api media-fetch/Tunnel ownership
  through the shared proxy and FFI lifecycle admission while ordinary calls are
  busy.

Built-in-key custody, packaging entitlements, real-device media playback and
connection recovery still require their platform qualification. OS credential UI
and distro portal checks apply only to the optional legacy providers.
