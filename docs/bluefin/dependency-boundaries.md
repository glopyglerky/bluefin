# Dependency boundaries and release gates

## Workspace inheritance

Root workspace members inherit their dependency sources and version requirements
from Cargo.toml. Consolidated definitions keep defaults and feature lists neutral.
Each member still declares its own default-feature choice, features, optionality,
dependency kind, and target condition. This matters because Apple, Android, and
universal clients also consume these crates through independently locked workspaces.

Cargo adds inherited features. Moving a member's feature list into a shared root
definition can therefore add server features to a client build. Keep those lists
at the member and compare the client graphs whenever inheritance changes.

The root graph intentionally retains several incompatible dependency generations.
Versioned aliases preserve those API boundaries without making client locks follow
the server's resolved versions.

| Current dependency | Compatibility alias | Compatibility requirement |
| --- | --- | --- |
| sha2 0.11.1 | sha2-010 | 0.10.9 |
| base64 0.23.1 | base64-022 | 0.22.1 |
| getrandom =0.4.3 | getrandom-03 | 0.3 |

Rust imports use underscores for these aliases, such as sha2_010. The aliases
change dependency names, not hashing, encoding, or random-byte behavior.

A root all-features comparison alone does not establish client compatibility.
Compare resolved package names, versions, sources, enabled features, dependency
kinds, and target conditions for the root default and all-features graphs, Apple
iOS and tvOS, Android, browser Wasm, and desktop. Preserve each standalone lock.
The Apple Noq compaction-retention check is another independent workspace and
must remain available to the Apple build recipes.

## Cryptography providers

The server HTTPS listener and MusicKit developer-token signing use AWS-LC.
MusicKit uses ECDSA_P256_SHA256_FIXED_SIGNING with the existing AWS-LC 1.18.1
dependency. The ES256 signature remains a fixed 64-byte r-and-s value. The token
test checks the signature with ECDSA_P256_SHA256_FIXED and checks the bounded
expiry and exact origin.

The retained Iroh outer transport deliberately uses tls-ring. Browser QUIC and
relay WebSockets also have ring dependencies. These are separate from the strict
inner RustCrypto post-quantum provider; changing the JWT signer does not change
either transport provider.

The ring ban in deny.toml permits only the observed direct upstream parents:
noq-proto, quinn-proto, rustls, rustls-webpki, and tokio-websockets. cargo-deny
0.20.2 matches wrapper package names, not version constraints. Every direct parent
must match, so a new direct application dependency remains denied. Review this
list against the locked dependency graph when upgrading a transport dependency.
Advisory, license, source, and other dependency policies still apply.

## Coverage and the real Wasm guest

The coverage script addresses crates by Cargo package name and builds exclusions
from their source directory names. In particular, crates/local-assist is the
bluefin-local-assist package. The threshold remains 80 percent per crate, with
the existing ferrofin-traits and server-composition exclusions.

The real guest integration test builds examples/wasm-hello and reads the emitted
compiler-artifact message for ferrofin_wasm_hello. Cargo's filename respects the
actual CARGO_TARGET_DIR and configuration, including an external cache. The test
must continue to run with FERROFIN_WASM_GUEST_TESTS=1 and a provisioned
wasm32-wasip2 toolchain. Its host-side RSS measurement requires Linux.

Metadata comparisons and archive checksum inventories establish source and
dependency consistency. They do not replace the admitted build, signature test,
coverage, policy checks, or the full real-guest execution.
