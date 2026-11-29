# Bluefin server MPL components

The server combines existing GPL-3.0-only Ferrofin code with the exact MPL-2.0
components in [mpl-components.json](mpl-components.json). The global license
allowlist stays unchanged; deny.toml permits these 13 package versions only.
A version change requires a new compatibility and source check.

## Compatibility decision

MPL 2.0 sections 1.5, 1.12 and 3.3 permit these components to form part of the
GPL-3.0-only larger work. The covered source remains available under MPL 2.0
and is additionally distributed under GPL-3.0-only as part of that work.
Retain each original copyright and license notice, including notices inside
the source files. Modifications to MPL-covered files must preserve the
applicable MPL source rights.

The exact crate archives match Cargo.lock checksums. Their source contains
no separate Exhibit B opt-out or MPL 1.1 declaration. Both upstream root
license files were checked at the source commits recorded in the crates.
The Exhibit B appendix within the complete MPL text is not an opt-out notice.

| Project | Exact upstream source commit | Preserved license |
| --- | --- | --- |
| WebAuthn | d2c10d53ca5ef033d37ee6462e936e9eb72ad98c | [MPL 2.0](licenses/webauthn-MPL-2.0.txt) |
| Symphonia | 6d533f26150953a882a6a111ebd13f0abf7129d5 | [MPL 2.0](licenses/symphonia-MPL-2.0.txt) |

All allowed packages are version 0.5.5: base64urlsafedata; symphonia,
symphonia-bundle-flac, symphonia-bundle-mp3, symphonia-codec-pcm, symphonia-core,
symphonia-format-riff, symphonia-metadata, symphonia-utils-xiph;
webauthn-attestation-ca, webauthn-rs, webauthn-rs-core, and webauthn-rs-proto.
The manifest records their archive checksums, source URLs and license hashes.

## Stage the source supplement

Use Python 3.11 or later and a Cargo cache containing the exact original
crate archives. From the source checkout:

~~~sh
python3 scripts/stage-server-mpl.py \
  --crate-cache "$CARGO_HOME/registry/cache/index.crates.io-1949cf8c6b5b557f" \
  --output "$SERVER_RELEASE_DIR/mpl-source"
~~~

The command checks every archive against both Cargo.lock and the provenance
manifest before copying it. It stages the original source archives, both
unmodified MPL texts, this notice, the project's GPL text, the lockfile, and
SHA256SUMS. It writes a new output directory and performs no compilation,
test, audit certification, or network request.

These resources cover the named server components. Native client notice
inventories continue to describe their own dependency graphs.

## Complete server source delivery

When conveying a server binary, provide its notices and matching corresponding
source together. Use this package layout alongside the binary:

- mpl-source/: the checked component source supplement above.
- bluefin-source/: the exact public release source tree, including its
  Cargo.lock, vendored patches, build scripts and build instructions.
- native-sources/: the corresponding sources and build recipes for any
  required non-system native libraries in that binary's actual link inputs.
- SOURCE-MANIFEST.json: the public release commit and tree, binary SHA-256,
  source archive SHA-256, lockfile SHA-256, build target and features, and each
  native source archive's version, SHA-256 and public upstream location.

Export the public release commit with git archive, so repository history,
local settings and working files are excluded. In the exported source tree,
stage the complete locked Cargo source closure:

~~~sh
mkdir -p .cargo
cargo vendor --locked --offline --versioned-dirs source-vendor > .cargo/config.toml
~~~

Run that source preparation with the admitted complete Cargo cache. Keep the
generated relative source-vendor configuration, the original notices in every
vendored dependency, and the matching lockfile. Add the exact native source
closure and its build recipes from the qualified server build inputs.
Package those directories, the supplement and SOURCE-MANIFEST.json in a
source archive distributed alongside the server binary; publish hashes for
both. The source manifest records public identifiers and relative archive
paths. Record machine-specific build receipts separately.

Complete this source package for the actual release inputs before binary
conveyance. Private personal use does not itself distribute a server binary;
a later binary release must still supply its matching source and notices.
The MPL source supplement alone does not represent all server dependencies.

## Primary references

- [MPL 2.0, sections 1.5, 1.12 and 3.1-3.4](https://www.mozilla.org/en-US/MPL/2.0/)
- [Mozilla FAQ, questions 14 and 25](https://www.mozilla.org/en-US/MPL/2.0/FAQ/)
- [Mozilla's MPL/GPL combination guide](https://www.mozilla.org/en-US/MPL/2.0/combining-mpl-and-gpl/)
- [GNU's MPL 2.0 compatibility entry](https://www.gnu.org/licenses/license-list.html#MPL-2.0)
- [Cargo vendor command reference](https://doc.rust-lang.org/cargo/commands/cargo-vendor.html)
