# Bluefin platform port on netdev 0.47.0

This is a modified copy of `netdev 0.47.0`, canonical repository
https://github.com/shellrow/netdev, source revision
`363c76860cd7da926c49a7f49a45325743aa054c`.
Registry archive SHA256:
`98a4d13f8061600697d721c5fd45262aba533a7d4a7670e7c64fd02d68e4a9fb`.
The published source, Cargo metadata, and original MIT license are retained.

Bluefin's existing mobile SDK port is retained: iOS interface enumeration
also builds for tvOS and visionOS, and mobile IPv6 flags use the crate's
unknown-flags fallback rather than a private ioctl definition. Public
getifaddrs and Network.framework paths remain available. The new upstream
macOS-only SystemConfiguration dependencies remain macOS-only; obsolete
mobile dependency declarations from the older port are not reintroduced.

Modified files: `Cargo.toml`, `README.md`, `src/interface/mod.rs`,
`src/interface/ipv6_addr_flags.rs`,
`src/os/mod.rs`, `src/os/darwin/ipv6_addr_flags.rs`,
`src/os/unix/dns.rs`, `src/os/unix/interface.rs`, and
`src/os/unix/link_speed.rs`. Upstream's illumos DNS annotation and other
0.47.0 implementation changes remain intact.

This is a source port, not a new upstream release or a claim of runtime
acceptance on an Apple headset. Port author: GPT-6 Astra Pro, ChatGPT using
standalone Omnidia Forge, 2026-12-01. Original authorship and prior port
lineage remain in repository history and `VENDOR-PROVENANCE.json`.
