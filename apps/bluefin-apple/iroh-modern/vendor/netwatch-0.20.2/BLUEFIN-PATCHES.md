# Bluefin platform port on netwatch 0.20.2

This is a modified copy of the published `netwatch 0.20.2` crate from
https://github.com/n0-computer/net-tools at revision
`334793cfdaf3487db0c721b9312179a8ae3b0dcb`, path `netwatch`.
The registry archive SHA256 is
`2acf7a1ca9205d7c1fc9a1595193a8cbaa7537b4a07dca93c6ae3de7c8d0e597`.
Complete upstream source and published Cargo metadata are retained. MIT and
Apache-2.0 license texts were retrieved from that exact repository revision;
copyright notices are unchanged.

The Bluefin Apple mobile changes from the reviewed 0.19.3 source are carried
into 0.20.2. They select public interface enumeration and a cancellable,
five-second foreground snapshot monitor on iOS, tvOS, and visionOS. Mobile
builds do not use unavailable BSD routing constants or gateway metadata.
`portable-apple` continues selecting this implementation on macOS for fixtures.
The desktop BSD/Linux/Windows implementations keep the upstream 0.20.2 fixes.

Modified files: `Cargo.toml`, `build.rs`, `src/interfaces.rs`,
`src/interfaces/netdev_impl.rs`, `src/interfaces/apple_mobile.rs`,
`src/netmon.rs`, `src/netmon/actor.rs`, and `src/netmon/apple_mobile.rs`.
The manifest selects the reviewed netdev 0.47.0 on every native platform,
with its default gateway extras disabled on Apple mobile. Unused dependencies
removed by the prior port remain removed. No security check is disabled.

This port does not establish unrestricted background operation or physical
roaming acceptance. Those require the application and device qualification.
Port author: GPT-6 Astra Pro, ChatGPT using standalone Omnidia Forge,
2026-12-01. Original upstream and Bluefin patch lineage remains in the
repository history and `VENDOR-PROVENANCE.json`.
