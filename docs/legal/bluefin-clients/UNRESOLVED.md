# Remaining distribution evidence

This is an incomplete notice candidate, not distribution clearance. Recovered attribution does not establish store, media, provider, trademark or general legal approval.

1. The current repository-root LICENSE and README are preserved verbatim in first-party/. LICENSE SHA256: 3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986. This resolves their absence from the earlier client subset. It does not select or fulfill a GPLv3 section 6 corresponding-source route. Publication, corresponding source and accurate modification disclosures remain distribution-owner gates. Preserve the existing upstream attribution, including README statements concerning the fork. No relicensing is proposed. GPL text: https://www.gnu.org/licenses/gpl-3.0.html .

2. Fifteen previously listed Rust gaps were inspected against registry VCS revisions and actual upstream trees. Full original root license files were recovered for iroh-metrics-derive 1.0.1, jni-macros 0.22.4, jni-sys-macros 0.4.1 and n0-error-macros 1.0.1. These are host procedural macros, excluded from runtime indexes. The three first-party packages reference the actual repository LICENSE above. Eight full-grant gaps remain:

- block2 0.6.2 — normal runtime
- dispatch2 0.3.1 — normal runtime
- objc2 0.6.5 — normal runtime
- objc2-core-foundation 0.3.2 — normal runtime
- objc2-encode 4.1.0 — normal runtime
- objc2-security 0.3.2 — normal runtime
- objc2-system-configuration 0.3.2 — normal runtime
- enum-assoc 1.4.2 — host procedural macro

For the seven objc2-family packages, the exact revision root LICENSE.md is retained. It is an original licensing explanation, including Apple SDK derivation caveats and links, not a full MIT/Zlib/Apache grant with copyright. Complete recursive trees at each exact registry VCS revision contain that file but no additional full legal files in the package or its ancestors. A bounded check of the block2 revision's generated submodule tree also found no license-named file. enum-assoc's exact revision tree contains no license file. No generic SPDX boilerplate was inserted to imply these gaps are closed. Exact revisions, tree URLs, file hashes and paths are in third-party/source-evidence.json and inventory.json.

3. Android exact-version official source evidence has improved substantially. All 65 available sources classifiers among the 66 previously unresolved artifacts are retained as source evidence; original legal files and source copyright/license comments are added to the candidate. This includes poolingcontainer's comment following its Kotlin file annotation. Original names and links are preserved. Exact source/POM URLs and hashes are recorded. Official release-note source endpoints are included only when the section explicitly names the exact coordinate. Media3 1.6.1 is tied to upstream commit 839c4a90f2ab36e48be73e1b5e907f3283dce72e; its original root LICENSE is retained. Source archives establish the observed source comments; they do not by themselves prove absence of a NOTICE elsewhere in an upstream source tree. Some release endpoints/ancestor trees are unavailable, and some variant coordinates have no individually named endpoint in the inspected release section. Those source-revision/complete NOTICE checks remain open where not established; no Apache-only completeness claim is made. POM-linked license references retain their limited evidence label.

Both Guava auxiliary artifacts inherit Apache-2.0 from the exact published guava-parent 26.0-android POM, whose bytes/hash are retained. failureaccess 1.0.2's original sources and upstream tag commit 76b3b3f16dd95766f4fae27caa61699465cffc78 legal file are recovered. The selected listenablefuture 9999.0-empty-to-avoid-conflict-with-guava JAR contains only META-INF identity files, no classes/native payload, and its exact POM explicitly describes this placeholder. Its sources classifier is unavailable; this is not inferred merely from the version name. Parent licensing and v26.0 root COPYING are retained. No substantive ListenableFuture implementation is assigned to this placeholder; Guava's implementation remains under the existing Guava inventory.

4. graphics-path 1.0.1: official release notes identify endpoint 8a05a22af450d589ef911d772a001a49dcb05b71. Original native source legal comments from its C++ tree are added, including AOSP 2006, 2013, 2017 and 2022 attribution. CMake names Conic.cpp, PathIterator.cpp and pathway.cpp. Release build.gradle uses -nostdlib++, -fno-exceptions and -fno-rtti. This source evidence narrows the static C++ runtime question; it does not prove exact NDK/compiler-builtins membership or absence of all incorporated third-party code in the released native ELF. Source includes local math/vector helpers and Skia layout references; all observed original source headers are retained. Exact packaged native bytes still match the selected AAR for all three shipped ABIs; no libc++_shared.so is packaged. Exact binary build provenance/compiler-runtime attribution remains open. Installed NDK r28c notices remain reference-only, not evidence that this AAR used that NDK. Official release: https://developer.android.com/jetpack/androidx/releases/graphics#graphics-path-1.0.1 .

5. ring 0.17.14 retains its full license files and original native source legal comments. Package-wide conservative coverage does not prove final selected C/assembly membership or link-time stripping. Rust 1.95.0 and 1.99.1 original standard-library HTML notices remain unchanged, with their existing license resources. Their aggregates include multiple platform implementations. No narrower compiler-runtime membership is asserted.

6. Current BuildCore.rs is now supplied and hash-verified. It invokes cargo build --locked --release --lib --target from the Apple rust core directory with default features, explicit Rust/native path remaps and SDK selection. Default outputs are four arm64 iOS/tvOS device/simulator targets with 15.0 floors; explicitly selected Catalyst/Vision paths use 26.0 floors, and macOS floor is 26.0. Source inspection closes the missing-current-helper gap; it is not an execution receipt for retained historical archives. Runtime graph scope remains candidate link input, not proof of dead stripping. Watch links no Rust core. Vision has no accepted built Rust scope. No optional probe/development/QA scope is promoted to runtime.

7. Parent integration remains open: package the referenced resource tree, expose readable local notice access, verify final APK/AAB/Apple bundle bytes and accessibility, and fulfill applicable source/modification obligations separately. NOTICE-INDEX.html and indexes/*.json offer compact platform/target selections for native browsing. They add no product code. Original standard-library HTML is retained instead of a potentially incomplete text conversion. No production build, signing, device, account, publication or deployment acceptance is asserted.

## Native catalog notice reconciliation — 2026-11-27

The production device indexes now include the normal-edge candidates from the passed metadata receipt recorded in the source-tree audit file third-party/native-runtime-20261127.json, and select original Rust 1.99.1 standard-library notices. All 89 registry package versions missing from the earlier indexes now reference original license/NOTICE material recovered from their checksum-verified archives. Four additional first-party packages reference the unchanged repository LICENSE, and the vendored RustCrypto provider retains its original MIT and Apache texts. This closes those missing-resource mappings; it does not resolve the earlier objc2-family grant caveats, native object membership, source-publication obligations, or final packaging acceptance.

AWS-LC, RustCrypto, image/QR and related native-source notices are preserved at package scope. No claim is made that every source file or dependency candidate is present in a final binary, or that archive license filenames alone prove every source-header notice obligation. The source-tree audit records exact archive members and hashes so a final artifact review can narrow those questions without substituting generic license text.

## Four-target Apple notice reconciliation — 2026-11-29

The exact current iOS/tvOS device and simulator source graphs are reconciled in
third-party/apple-release-runtime-20261129.json. Each runtime index contains
303 normal-edge Cargo candidates plus the retained T3 source attribution; the
tvOS simulator's older catalog gap and the three changed package-version
mappings are corrected. Original license bytes and existing full-grant caveats
are preserved. The separate build/host graph is source inventory, not shipped
runtime scope. This metadata-only preparation does not establish a final core,
packaged legal-resource closure, device result or corresponding-source delivery.

## Credential Manager candidate selection - 2026-11-30

The 27 candidates in third-party/android-credential-candidates-20261130.json still
require a current Gradle-selected graph and final APK/legal-resource verification.
The ten Google Play Services/Google ID source classifiers returned HTTP 404. Their
published POM declarations, original archive manifests and official SDK license text
are retained, without inferring unpublished source notices or blanket distribution
permission. This supplement does not resolve any previously recorded legal gap.

## Client source notice reconciliation record - 2026-11-30

The 11 current target indexes and their 3,340 normal-runtime inventory rows are
reconciled against the actual default-feature, locked, offline metadata in
third-party/client-runtime-20261130.json. This corrects stale Catalyst/Vision
and Android candidate rows without qualifying any additional platform.
curve25519-dalek 5.1.0 now references the exact newly retained original LICENSE;
combine 4.6.9's refreshed inventory references its already retained exact text.
Earlier original texts, provenance, Maven/T3 attribution and standard-library
HTML selections remain unchanged. The existing full-grant, corresponding-source,
native object membership, final packaging and distribution questions above
remain separate. No product was compiled, tested, signed or installed by this
source-only metadata reconciliation.

The combined source also preserves the broader server and desktop dependency
inputs. Its root Cargo.lock, apps/bluefin-universal/Cargo.toml and
crates/ferrofin-api/Cargo.toml differ from three of the 65 graph-input pins in
the retained metadata record. That record remains bound to its named source;
it does not establish an exact metadata run on this combined source. The other
62 input pins match. A final locked dependency check must cover the combined
source before reusing this record as its qualification.

## Common mesh source supplement — 2026-12-01

The 31 newly selected package candidates are recorded in `third-party/mesh-protocol-sources-20261201.json`. Original legal files for `irpc-derive` were recovered at its published revision. The exact archive and recursive source trees for `binary-merge`, `inplace-vec-builder`, `genawaiter`, `genawaiter-macro` and `genawaiter-proc-macro` contain no separate full license file. Their original Cargo declarations are retained as declarations, without substituted copyright or boilerplate. Host procedural macros remain separate audit metadata. The added runtime rows conservatively include non-procedural source candidates; final selected target graphs, link membership and package verification remain separate.

## Mesh security and native LAN source update — 2026-12-01

`third-party/mesh-network-source-update-20261201.json` records 15 exact source
packages, their original legal texts, published revisions, and the differences
in the three owned Iroh/netwatch/netdev sources. It covers the Iroh 1.4.2
security update and native desktop/NAS LAN discovery. Portmapper is an optional
upstream declaration and is not selected in the five active application locks.
Apple and Android use their native OS discovery adapters. Their target indexes
retain other selected versions when a dependency has more than one version;
the new mappings are conservative source candidates, not proof of target link
membership. Historical source and build receipts retain their original scope.
