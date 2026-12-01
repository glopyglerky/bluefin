# Candidate integration paths

Intended repository location for this tree: `docs/legal/bluefin-clients/`.
Keep inventory, provenance and original texts together. No source license changes.

Apple: copy the Apple notices text plus its referenced `third-party` resources into `apps/bluefin-apple/Resources/Legal/`, register them in each applicable app target, and expose them from the existing About/Account interface. Apply Rust resources to iOS/tvOS/Catalyst only; Watch currently links no Rust core. Do not create a Vision distribution scope from unbuilt code.

Android: copy the Android notices text plus its referenced resources into `apps/bluefin-android/app/src/main/assets/legal/`; expose local read-only access from About/Account. Package assets after review. Inspect the final APK and AAB, including text encoding, notices accessibility and native-library inventory. Project generation and product integration remain outstanding.

`inventory.json` separates normal runtime, host procedural macros, Maven runtime artifacts and reference-only toolchain evidence. `build-only-inventory.json` is audit metadata, not a shipped-package assertion. Notice text files are deduplicated by exact SHA256 bytes; distinct upstream copyright/NOTICE text is retained. Official standard-library HTML must accompany the plain text, since it contains additional original attributions.

Local vendored changes: noq-proto 1.4.0 has assembler compaction/retention repairs; netwatch 0.19.3 and netdev 0.46.3 have Apple interface/platform support patches. Preserve their original licenses and ship accurate modification/source disclosures with the corresponding source. Package version alone does not identify these modified copies.

SDK and host-only components are separate: Xcode/Apple SDK frameworks, OS Security/SystemConfiguration/Network, iconv/resolver/System libraries, Android SDK/platform APIs, JDK, Gradle and AGP are build or host interfaces. They are not copied wholesale as client dependencies. Swift system runtime linkage is a platform dependency; separately inspect any future embedded runtime libraries. No external model, server inference stack, FFmpeg, HLS JavaScript player or Spleeter model license is inferred from unused repository directories.

Review UNRESOLVED.md before distribution. This candidate provides notice evidence, not legal clearance or a store submission decision.

## Recovered evidence and compact indexes

Use NOTICE-INDEX.html as a resource entry point, or consume indexes/*.json from the native legal screen. Each JSON lists runtime candidate packages and relative original-text resources for one accepted target; host macros are omitted. Paths resolve relative to the JSON file. The refreshed iOS/tvOS device and Android indexes select the original Rust 1.99.1 HTML. The iOS ARM64 simulator index also selects the original 1.99.1 HTML. Other historical iOS/tvOS simulator indexes still select 1.95.0; Catalyst retains its earlier 1.99.1 selection. Preserve that original HTML and its links. Watch has no Rust linkage; Vision is not an accepted built Rust scope.

Keep first-party/LICENSE and first-party/README.md verbatim with the attribution. The repository-root files themselves are not replaced by this docs tree. The current BuildCore source has been inspected: default-feature locked release library builds, explicit remaps, iOS/tvOS 15.0 floors and explicit later-platform 26.0 floors. This source inspection does not prove a historical archive's build command.

The delta manifest is an allowlist under docs/legal/bluefin-clients only, with preimage and new hashes. Verify each preimage before applying changed files. Added legal resources must be copied with their exact bytes. Do not replace unrelated repository files. Parent owns product integration, corresponding-source route and final packaging acceptance. Original legal text is supplemented, not relicensed; recovered licensing explanations are not silently promoted to full grants.

## Production native catalog update — 2026-11-27

The five iOS/tvOS device and Android target indexes were reconciled against the passed, locked, offline Cargo metadata receipt for source 657d403cad535c6947a7eae99cf7bd437b5f4452. The source-tree audit record third-party/native-runtime-20261127.json preserves the receipt, graph and original archive hashes and the normal-edge traversal rule. This audit record is repository evidence; the packaged legal views consume the existing target-index and text-provenance formats.

The selected graphs contain 303 iOS, 303 tvOS, 305 Android arm64, 303 Android ARMv7 and 305 Android x86_64 Rust candidates. The 73 previously recorded Android Maven entries are retained per ABI. This update adds or refreshes 94 package/version text mappings across the targets, including four first-party packages and the vendored RustCrypto provider. Registry legal files come from the exact lockfile-checksummed archives; original text bytes are deduplicated by SHA-256. No old license, copyright or standard-library file was overwritten. The plain-text notices carry an additive current-device supplement before the unchanged earlier collection.

Only normal dependency edges are followed; host procedural macros and build/development-only branches are excluded. Cargo metadata can conservatively unify normal-dependency features selected by a root development dependency, so these remain candidate link inputs. Final static-library/ELF membership, dead stripping, native system-library treatment, packaging and device acceptance require their own receipts. No simulator, Catalyst, Vision, Watch, Maven or model scope is newly qualified here.

## ARM64 iOS simulator catalog notices — 2026-11-27

The apple-aarch64-apple-ios-sim index now selects the 303 normal-edge candidates from its own passed, locked, offline metadata receipt. Its package/version set equals the reconciled iOS device set, so the index reuses the exact existing original text resources. It selects the original Rust 1.99.1 standard-library HTML. No old notices or original text bytes were replaced.

The metadata ran on source 657d403cad535c6947a7eae99cf7bd437b5f4452. The audit record third-party/ios-simulator-runtime-20261127.json retains that actual source identity and proves that all 65 tracked graph-input manifests, locks, Cargo configurations and toolchain declarations have identical modes and bytes at integration base c11e2a6153c942d181e2832379c2a1a498366a60. This reconciles notice inputs only: a genuine same-source simulator static library, Xcode linking, isolated simulator tests and final packaged legal-resource verification require their own results. Other simulator targets and other previously unqualified scopes remain unchanged.

## Unified music search attribution

The unified music index includes the pinned T3 Code LS Unicode search module from source 32fc114ab9f54c16e3b6f35fc99979da226fdcd3. Its original MIT license is preserved verbatim in third-party/texts/935d8f2af0c703f9c39517ee57cc4930b19d02d533be930b63f0e82f93614b43.txt, referenced by every native target index that already includes bluefin-contract, and appended to the native notice texts. This is an additive source attribution; it does not change any target's qualification or distribution status. The browser packager includes the same exact bytes at licenses/T3-Code-LS-LICENSE.txt. The imported source header retains the SQLite public-domain table provenance. No model weights or remote provider runtime is included.

## Final Apple release target notices — 2026-11-29

The four current ARM64 iOS/tvOS device and simulator selections now each contain
303 conservative normal-edge Cargo candidates and the unchanged T3 Code LS
source attribution. Fresh source-only Cargo metadata used the exact target and
default-feature selection in each reviewed core recipe. The tvOS simulator
selection is reconciled against its full current graph, including rsa 0.10.0;
it is not a three-version edit to the older simulator inventory.

The current four-target rows in inventory.json are refreshed from that metadata.
The 66-candidate build/procedural-macro graph is recorded separately in
third-party/apple-release-runtime-20261129.json; 11 candidates also have normal
runtime paths and 55 appear only in build/host paths. The latter 55 are listed
per target in build-only-inventory.json and are excluded from runtime indexes.
Existing original-text and source-revision caveats are preserved. No additional
original license files are claimed for build-only entries whose prior inventory
had none. Development-only edges are excluded from both traversals.

The new audit records the base source, all tracked Cargo/toolchain graph inputs,
metadata and recipe hashes, full normal/build candidate sets, exact index
deltas, and the three verified new archive license mappings. All six original
license files match existing text resources byte for byte. Prior dated audit
records, original texts, modification notices, other target scopes and the old
plain-text notice collection remain unchanged. All four selected runtime
manifests carry standard-library archives whose metadata identifies Rust 1.99.1;
their indexes use the original 1.99.1 standard-library HTML. Final core,
bundle/filelist and platform acceptance
must still use the eventual exact integrated source and genuine job receipts.
The already retained Iroh relay-recovery notice also receives its missing
text-provenance entry, verified against the unchanged source file and dedicated
2026-11-28 source declaration; the notice text itself is unchanged.

## RSA signature feature reconciliation, 2026-11-29

The source-only successor `third-party/apple-release-rsa-features-20261129.json`
records fresh locked, offline metadata for all four current ARM64 Apple targets.
The provider explicitly enables `rsa` 0.10.0's `pkcs1v15` feature for its existing
TLS signature paths. Disabled defaults, `std`, `encoding`, caller-supplied
randomness and the package version remain unchanged. PSS has no separate feature.

Each target retains all 303 normal candidates and the same 66 build/host
candidates. The only resolved feature delta is `rsa` adding `pkcs1v15`; all
dependency edges and all 15 repository lockfiles are unchanged. The four indexes,
original legal texts and build-only inventory remain byte-identical. Current
inventory rows record the RSA feature and provider manifest hash. The predecessor
audit remains intact and supplies the full candidate lists and original-text
mapping; the successor records their checked equivalence and exact feature delta.
This preparation does not establish a successful build, test or platform result.

## Android Credential Manager candidates - 2026-11-30

The additive candidate inventory records 25 exact AARs and two Kotlin compatibility
JARs acquired from official Google Maven or Maven Central. All 73 existing Maven
entries remain unchanged. The historical gradle-components.json remains unchanged;
these candidates have not yet been selected by a current Gradle run.

The three Android ABI indexes include each candidate's original license declarations,
available archive/source notices and provenance. Google Play Services declarations
refer to the Android SDK License; they are not labeled Apache 2.0. Source-classifier
404 responses remain explicit. Official SHA-1 and available SHA-256 pins are recorded
separately from locally computed SHA-256 values.

The final package check must compare the actual resolved component/artifact graph,
selected candidate hashes, merged provider/biometric manifest and packaged notice
resources. A selected new component without a corresponding original-text mapping
must fail that check. This source preparation neither accepts a license nor proves
an APK, corresponding-source route or distribution clearance.

## Native dependency reconciliation record - 2026-11-30

The current 11 target indexes now follow the passed default-feature, locked,
offline Linux metadata run on source 625f9ea8984e28c1a7014a985900a8fd601aba62.
All eight Apple selections contain 303 normal-edge Cargo candidates. Android
arm64, ARMv7 and x86_64 contain 306, 304 and 306 respectively. Each Android index
retains its 73 original Maven entries and the 27 Credential Manager candidates
described above. Every index retains the T3 attribution
and its existing original standard-library HTML selection.

third-party/client-runtime-20261130.json records the actual source/tree, all 65
tracked graph-input pins, the full selected package/feature records, archive
checksums, original legal-text mappings and signed complete-log proof hashes.
The 3,340 current normal inventory rows are refreshed or added from those
graphs. Existing legal caveats, host/procedural-macro records, Maven evidence,
dated audits and original texts remain intact. curve25519-dalek 5.1.0 adds its
exact original LICENSE, including the new copyright notice; combine 4.6.9 uses
the exact LICENSE already retained. The plain-text supplements precede the
unchanged earlier collections. The old 5.0.0 text/provenance remains historical
evidence and is no longer the current version selection.

This is source notice reconciliation only. It does not expand platform build,
test, signing, installation or distribution acceptance, identify final linked
objects, or refresh the separately retained host/build and Maven graphs. The
iroh-modern bridge is resolved through the actual Apple/Android client locks;
its standalone development/benchmark lock is outside this metadata run.

The combined source also preserves the broader server and desktop dependency
inputs. Its root Cargo.lock, apps/bluefin-universal/Cargo.toml and
crates/ferrofin-api/Cargo.toml differ from three of the 65 graph-input pins in
the retained metadata record. That record remains bound to its named source;
it does not establish an exact metadata run on this combined source. The other
62 input pins match. A final locked dependency check must cover the combined
source before reusing this record as its qualification.
