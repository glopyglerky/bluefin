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
