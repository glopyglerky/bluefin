# Bluefin Blobs and Gossip integration

Reviewed 2026-12-01. Source integration and qualification are separate below.

## Source selection

| Component | Pinned crate | Published source commit | Selected surface |
| --- | --- | --- | --- |
| Iroh | 1.4.2 | `2131f266da11d37700e7afb6b6b59925cdaa7037` + retained Bluefin patches | Shared installation endpoint, direct/admitted-relay routes |
| Iroh Blobs | 0.105.0 | `7a7c410f31c9da90854099f4a5d5fdf20da840c3` | Memory/store API and verified Bao range codecs |
| Iroh Gossip | 0.102.0 | `a16f016cf1397e9924ab5690d9dfa080cb0f80b3` | Sans-I/O HyParView/Plumtree topic state machine |

Blobs and Gossip have their default features disabled. Both permit Iroh 1.x;
the application's exact 1.4.2 transport and existing source patch remain
selected. These additions do not register either stock network handler.

Primary source records:

- [Blobs 0.105.0 source](https://docs.rs/crate/iroh-blobs/0.105.0/source/), particularly `src/api/blobs.rs`, `src/store/mem.rs`, `src/protocol.rs` and `src/provider.rs`.
- [Gossip 0.102.0 source](https://docs.rs/crate/iroh-gossip/0.102.0/source/), particularly `src/proto/topic.rs`, `src/proto/plumtree.rs`, `src/proto/hyparview.rs` and `src/net.rs`.
- [Upstream Blobs push authorization correction](https://www.iroh.computer/blog/iroh-blobs-push-fix): a Get check does not authorize Push, GetMany or Observe; older EventMask configurations could bypass push authorization.
- [Upstream Gossip progress toward 1.0](https://www.iroh.computer/blog/iroh-gossip-road-to-1-0): 0.102 addresses slow-peer progress; topic authorization remains application work at this selected version.
- The upstream protocol documentation identifies the [HyParView paper](https://asc.di.fct.unl.pt/~jleitao/pdf/dsn07-leitao.pdf) and [Plumtree paper](https://asc.di.fct.unl.pt/~jleitao/pdf/srds07-leitao.pdf).

The two new crate archives and their original license texts are recorded in
`../legal/bluefin-clients/third-party/mesh-protocol-sources-20261201.json`.

## Transport and authority

`native::mesh_runtime::MeshRuntime` starts one Blobs listener and one Gossip
listener using the same protected `DeviceIdentity`. The installation endpoint
owner multiplexes `bluefin/blobs/1` and `bluefin/gossip/1` alongside account,
pairing and media protocols. Each connection must pass the existing inner
hybrid X25519MLKEM768 and ML-DSA65 mutual TLS checks. A public blob hash or topic
identifier never substitutes for those identity proofs or for local permission.

The application supplies three independent decisions:

1. `set_peers` supplies confirmed, saved identity pins and bounded route hints.
   It grants no content access and joins no topic.
2. `join` explicitly selects the saved peers allowed to participate in that
   topic. Group scope is a separate, durable application preference. Learned
   membership cannot add an unapproved route. Different topics never forward
   to one another.
3. `grant` approves one locally owned source hash for one exact peer, until a
   deadline and within a transfer budget. Downloads live in a separate store
   and cannot become shareable sources merely by being received.

The Blobs service implements only exact, recipient-bound range reads. Push,
GetMany and Observe requests fail closed. A short registry lock admits a
grant; a separate fence serializes that grant's store read and response. A
stalled grant cannot block another recipient. Revocation removes new admission,
marks the grant retired, and awaits only that grant's existing fence. Retirement
and expiry are rechecked after asynchronous store work, immediately before
sending. Previously delivered bytes cannot be recalled from a recipient.

Gossip accepts only typed invalidations: Catalog, Sharing or Connections plus a
generation. Its pinned wire view checks the upstream message hash and notice
encoding before the state machine can cache or forward payload messages. The
application treats these as hints to refresh current authoritative state, not
as catalog contents, grants, receipts, or proof of the original publisher.
The reported `via` peer is the immediately preceding hop. NeighborUp and queue
gaps also require an authoritative refresh after reconnection.

Every peer has an independent bounded outgoing queue. The adapter feeds
SendDropped, PeerDisconnected and timer events back into upstream's state
machine. Removing topic membership gates new inbound admission and queued
outbound messages, including a second check after a slow connection attempt.
A packet already admitted to a send may still arrive after a roster change.
Inbound gossip admission reserves at most two channels per outer peer key,
within 64 overall, and refuses keys absent from every approved roster before
the inner handshake. The completed PQ certificate is checked again before
receiving frames; outer admission alone grants no topic access. Public LAN
route probes use the sibling Blobs service and do not join a topic.
The scheduler reserves at most 256 timers per topic, within 8,192 overall.
If a topic exceeds that budget, the adapter discards that topic's entire
upstream state and old timers, reports a gap, and rejoins its unchanged
approved roster. It never leaves scheduled flags alive after dropping their
timers, and other topics keep their existing expiry and repair timers.

## Runtime, custody and limits

The integration is Rust with an explicit `std`/async execution boundary.
Socket/relay creation, clocks and task scheduling are isolated in
`mesh_protocol_platform`. The native implementation uses Tokio. The browser
implementation uses the project's browser endpoint and `n0-future`; it does
not claim native socket binding. Neither the upstream Store nor the upstream
protocol engine is claimed to be `no_std`.

The default runtime keeps transient memory stores. It accepts at most 64 saved
peers, 32 explicit topics, 128 source hashes and 128 cached hashes. A blob is at
most 4 MiB; each store reserves at most 32 MiB of logical content. Downloads
reserve the full advertised size before importing a partial range. Four outgoing
blob operations may run concurrently. Blob responses carry independently
verified 16 KiB ranges; frames retain the transport's 64 KiB ceiling. Gossip
frames are capped at 8 KiB and admitted peer traffic is rate bounded.

`start_with_stores` accepts independent platform-owned source and download
stores. The platform retains their protected custody and disk policy. It may
call `register_owned` only after restoring local source approval; the runtime
checks complete stored hash/size before admission. Reopening a store restores
no pairing, group membership or grant automatically. The runtime never accepts
a file path from a remote peer.

The native JSON bridge currently imports at most 32 KiB per call, exposed as
`max_import_bytes`. This is a bounded chunk interface. It does not by itself
provide unlimited full-file import or persistence. Existing large-file media
streaming remains a separate explicit sharing path. Applications must report
these limits instead of treating repeated chunks as unlimited storage.

`status` returns actual observed outgoing PQ session phases (Idle, Connecting,
Connected, Retrying), bounded last-error categories, active grants, explicit
topics and storage reservations. Connected is an observation, not a promise of
future reachability. `events(after)` supplies a bounded cursor stream and an
explicit refresh flag for gaps. `network_change` refreshes Iroh and rejoins only
already-approved topics. Route replacement preserves pins; pin removal or
change also revokes that peer's grants and topic membership.

## Application integration

Apple and Android use the same native JSON operations:
`meshProtocolsStart`, `Peers`, `Status`, `Join`, `Leave`, `Events`, `Notify`,
`Import`, `Grant`, `Fetch`, `Revoke`, `RevokePeer`, `NetworkChanged`, and `Stop`.
Each requires the protected device seed. Only Start takes the configured relay
allowlist. Requests reject account credentials, arbitrary paths and unrelated
fields. Lifecycle/revocation operations bypass ordinary busy admission.

At startup, the platform starts the runtime, restores confirmed peer routes,
then rejoins only previously approved scopes. It persists those preferences
separately from transient runtime status and restores source grants only by an
explicit local sharing decision. Stopping protocol leases does not close
independently owned account, pairing or media services.

## Qualification boundaries

Foreground standalone Forge runs exercise the real upstream stores/state
machines through real PQ channels on loopback. The tests cover verified range
resume, exact recipient checks, revoked future reads, disallowed provider
operations, independent progress under a stalled grant, three-peer forwarding,
unknown-peer denial, source/download separation, and explicit source restoration.
The browser target compiles the same protocol modules with its actual endpoint
and scheduler adapter. Browser compilation does not establish a live browser
exchange, and loopback exchange does not establish physical device, relay,
network-transition or installed-product acceptance. Those are recorded by the
application qualification and installation lanes.
