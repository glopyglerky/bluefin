//! Packaging boundary check. This tool is never linked into a client.
use std::{env, error::Error, fs, path::Path, process::Command};

const REVIEWED_NOQ_MANIFEST: &str =
    "apps/bluefin-apple/iroh-modern/vendor/noq-proto-1.4.0/Cargo.toml";
const REVIEWED_IROH_MANIFEST: &str = "vendor/iroh-server-1.4.1/Cargo.toml";
const LOCAL_MANIFESTS: &[&str] = &[
    REVIEWED_IROH_MANIFEST,
    "apps/bluefin-apple/rust/Cargo.toml",
    "apps/bluefin-apple/iroh-modern/Cargo.toml",
    "apps/bluefin-apple/iroh-modern/vendor/netdev-0.46.3/Cargo.toml",
    "apps/bluefin-apple/iroh-modern/vendor/netwatch-0.19.3/Cargo.toml",
    REVIEWED_NOQ_MANIFEST,
    "crates/bluefin-contract/Cargo.toml",
    "crates/bluefin-sync-play/Cargo.toml",
    "crates/bluefin-catalog/Cargo.toml",
    "crates/local-assist/Cargo.toml",
    "crates/mesh-connect/Cargo.toml",
    "vendor/rustls-provider-rustcrypto-pq/Cargo.toml",
    "apps/bluefin-android/rust/Cargo.toml",
    "apps/bluefin-universal/Cargo.toml",
];
const SHARED_SOURCE_ROOTS: &[&str] = &[
    "apps/bluefin-apple/rust/src",
    "apps/bluefin-apple/iroh-modern/src",
    "crates/bluefin-contract/src",
    "crates/bluefin-sync-play/src",
    "crates/bluefin-catalog/src",
    "crates/local-assist/src",
    "crates/mesh-connect/src",
    "vendor/rustls-provider-rustcrypto-pq/src",
];
struct Client {
    name: &'static str,
    manifest: &'static str,
    sources: &'static [&'static str],
}
const CLIENTS: &[Client] = &[
    Client {
        name: "apple",
        manifest: "apps/bluefin-apple/rust/Cargo.toml",
        sources: &["apps/bluefin-apple/Sources", "apps/bluefin-apple/include"],
    },
    Client {
        name: "android",
        manifest: "apps/bluefin-android/rust/Cargo.toml",
        sources: &[
            "apps/bluefin-android/app/src/main/java",
            "apps/bluefin-android/app/src/debug/java",
            "apps/bluefin-android/app/src/release/java",
            "apps/bluefin-android/app/src/main/AndroidManifest.xml",
            "apps/bluefin-android/rust/src",
        ],
    },
    Client {
        name: "universal",
        manifest: "apps/bluefin-universal/Cargo.toml",
        sources: &[
            "apps/bluefin-universal/src",
            "apps/bluefin-universal/media-worker.js",
            "apps/bluefin-universal/web-player.js",
            "apps/bluefin-universal/vendor",
            "apps/bluefin-universal/index.html",
        ],
    },
];
const FORBIDDEN: &[&str] = &[
    "x-api-key",
    "/api/v1/search",
    "/api/v1/request",
    "/api/v1/user",
];

fn has_service_name(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["seerr", "jellyseerr", "overseerr"].iter().any(|name| {
        lower.match_indices(name).any(|(index, _)| {
            index == 0
                || !text.as_bytes()[index - 1].is_ascii_alphanumeric()
                || (text.as_bytes()[index].is_ascii_uppercase()
                    && text.as_bytes()[index - 1].is_ascii_lowercase())
        })
    })
}

fn check_text(text: &str) -> Result<(), &'static str> {
    if has_service_name(text) {
        return Err("server discovery service");
    }
    let lower = text.to_ascii_lowercase();
    FORBIDDEN
        .iter()
        .copied()
        .find(|pattern| lower.contains(pattern))
        .map_or(Ok(()), Err)
}

const OFFICIAL_YOUTUBE_SOURCE: &str = "apps/bluefin-apple/Sources/YouTubeVideo.swift";
const NATIVE_WEB_MARKERS: &[&str] = &[
    "import WebKit",
    "WKWebView",
    "UIWebView",
    "import JavaScriptCore",
    "JSContext",
    "evaluateJavaScript(",
    "loadHTMLString(",
];
const YOUTUBE_BOUNDARY_REQUIREMENTS: &[&str] = &[
    "library.authenticated(\"youtubePrepare\"",
    "Bundle.main.bundleIdentifier",
    "configuration.allowsPictureInPictureMediaPlayback = false",
    "configuration.mediaTypesRequiringUserActionForPlayback = .all",
    "setAllMediaPlaybackSuspended(",
    "embed.scheme = \"https\"",
    "embed.host = \"www.youtube-nocookie.com\"",
    "embed.path = \"/embed/\" + first",
    "https://www.youtube.com/iframe_api",
    "referrerpolicy=\"strict-origin-when-cross-origin\"",
    ".init(name: \"controls\", value: \"1\")",
    ".init(name: \"autoplay\", value: \"0\")",
    "RustBridge.call(\"youtubePublicEligibility\"",
    "Double(preparation.expiresAt) > Date().timeIntervalSince1970",
    "message.frameInfo.isMainFrame",
    ".onDisappear { model.stop() }",
];

fn check_apple_web_source(relative: &str, text: &str) -> Result<(), &'static str> {
    if !NATIVE_WEB_MARKERS
        .iter()
        .any(|marker| text.contains(marker))
    {
        return Ok(());
    }
    if relative != OFFICIAL_YOUTUBE_SOURCE {
        return Err("Native web runtime outside the official YouTube adapter");
    }
    if YOUTUBE_BOUNDARY_REQUIREMENTS
        .iter()
        .any(|required| !text.contains(required))
    {
        return Err("Official YouTube identity, admission, controls or lifecycle guard missing");
    }
    // The exception admits one fixed provider player, never a URL-driven app shell,
    // arbitrary script execution, an extra JS engine, or a local-file web loader.
    for forbidden in [
        "UIWebView",
        "JavaScriptCore",
        "JSContext",
        ".load(",
        "loadFileURL(",
        "WKURLSchemeHandler",
        "eval(",
        "new Function(",
        "fetch(",
        "XMLHttpRequest",
        "document.write(",
        "window.location",
        "document.location",
    ] {
        if text.contains(forbidden) {
            return Err("Arbitrary web shell or script in the official-player exception");
        }
    }
    for line in text.lines().map(str::trim) {
        if line.contains(".loadHTMLString(")
            && !matches!(
                line,
                "view.loadHTMLString(html, baseURL: origin)"
                    | "webView.loadHTMLString(\"\", baseURL: nil)"
            )
        {
            return Err("Unreviewed HTML loader in the official-player exception");
        }
        if line.contains(".evaluateJavaScript(")
            && !(line.ends_with(".evaluateJavaScript(\"window.bluefinPause?.()\")")
                || line.ends_with(".evaluateJavaScript(\"window.bluefinDispose?.()\")"))
        {
            return Err("Unreviewed script bridge in the official-player exception");
        }
        // Every HTTPS literal is either the installed app identity, the fixed
        // YouTube SDK/video target, or the two provider policy links.
        if line.contains("https://")
            && ![
                "URL(string: \"https://\" + identifier)",
                "https://www.youtube.com/embed/\\(preparation.videoId)",
                "https://www.youtube.com/iframe_api",
                "https://www.youtube.com/t/terms",
                "https://policies.google.com/privacy",
            ]
            .iter()
            .any(|allowed| line.contains(allowed))
        {
            return Err("Unreviewed web origin in the official-player exception");
        }
    }
    Ok(())
}

fn check_apple_web_sources(repo: &Path, path: &Path) -> Result<(), Box<dyn Error>> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err("Native web source cannot be a symlink".into());
    }
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            check_apple_web_sources(repo, &entry?.path())?;
        }
        return Ok(());
    }
    let relative = path
        .strip_prefix(repo)?
        .to_str()
        .ok_or("Non-UTF8 native source path")?;
    check_apple_web_source(relative, &fs::read_to_string(path)?)
        .map_err(|reason| format!("{reason}: {relative}").into())
}

fn check_sources(path: &Path) -> Result<usize, Box<dyn Error>> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(format!("Native source must not be a symlink: {}", path.display()).into());
    }
    if path.is_dir() {
        return fs::read_dir(path)?
            .try_fold(0, |count, entry| Ok(count + check_sources(&entry?.path())?));
    }
    let text = fs::read_to_string(path)?;
    check_text(&text).map_err(|pattern| {
        format!(
            "Server integration marker {pattern:?} in native source {}",
            path.display()
        )
    })?;
    Ok(1)
}

fn check_packages(repo: &Path, metadata: &serde_json::Value) -> Result<usize, Box<dyn Error>> {
    if !metadata["resolve"]["nodes"].is_array() {
        return Err("Cargo must return a resolved dependency graph".into());
    }
    let packages = metadata["packages"]
        .as_array()
        .ok_or("Cargo packages missing")?;
    if packages.is_empty() {
        return Err("Cargo returned no packages".into());
    }
    for package in packages {
        let name = package["name"].as_str().ok_or("Package name missing")?;
        if has_service_name(name) {
            return Err(format!("Server integration package in native graph: {name}").into());
        }
        if name == "noq-proto" && !package["source"].is_null() {
            return Err("Native Iroh must select the reviewed local Noq source".into());
        }
        if name == "iroh" && !package["source"].is_null() {
            return Err("Native clients must select the reviewed local Iroh source".into());
        }
        if package["source"].is_null() {
            let manifest = Path::new(
                package["manifest_path"]
                    .as_str()
                    .ok_or("Manifest missing")?,
            )
            .canonicalize()?;
            if name == "noq-proto" && manifest != repo.join(REVIEWED_NOQ_MANIFEST).canonicalize()? {
                return Err("Native Iroh selected an unreviewed local Noq source".into());
            }
            if name == "iroh" && manifest != repo.join(REVIEWED_IROH_MANIFEST).canonicalize()? {
                return Err("Native client selected an unreviewed local Iroh source".into());
            }
            let allowed = LOCAL_MANIFESTS.iter().any(|relative| {
                repo.join(relative)
                    .canonicalize()
                    .is_ok_and(|path| path == manifest)
            });
            if !allowed {
                return Err(format!("Unapproved local dependency in native graph: {name}").into());
            }
        }
    }
    Ok(packages.len())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let repo = args.next().ok_or("Supply the repository root")?;
    let selection = args.next().unwrap_or_else(|| "apple".into());
    if args.next().is_some() {
        return Err("Supply repository root and optional apple/android/universal/all".into());
    }
    let repo = Path::new(&repo).canonicalize()?;
    if selection != "all" && !CLIENTS.iter().any(|client| selection == client.name) {
        return Err("Unknown client; select apple/android/universal/all".into());
    }
    for client in CLIENTS
        .iter()
        .filter(|client| selection == "all" || selection == client.name)
    {
        let output = Command::new("cargo")
            .args([
                "metadata",
                "--locked",
                "--all-features",
                "--format-version",
                "1",
                "--manifest-path",
            ])
            .arg(repo.join(client.manifest))
            .output()?;
        if !output.status.success() {
            return Err(
                "Native Cargo graph resolution failed; inspect cargo metadata locally".into(),
            );
        }
        let packages = check_packages(&repo, &serde_json::from_slice(&output.stdout)?)?;
        let mut sources = 0;
        for root in SHARED_SOURCE_ROOTS.iter().chain(client.sources) {
            let path = repo.join(root);
            sources += check_sources(&path).map_err(|error| {
                format!("Cannot inspect native source {}: {error}", path.display())
            })?;
        }
        if client.name == "apple" {
            check_apple_web_sources(&repo, &repo.join("apps/bluefin-apple/Sources"))?;
        }
        println!(
            "Native {} boundary passed: {packages} resolved packages, {sources} source files; no server connector dependency or direct service markers.",
            client.name
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn direct_service_calls_and_renamed_local_dependencies_are_rejected() {
        for text in ["JellyseerrClient", "Seerr", "X-Api-Key", "/api/v1/request"] {
            assert!(check_text(text).is_err(), "{text}");
        }
        assert!(check_text("/Bluefin/Discovery/Search").is_ok());
        assert!(check_text("CrlParseError").is_ok());
        assert!(check_text("createSeerrClient").is_err());
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let graph = json!({"resolve":{"nodes":[]}, "packages":[{
            "name":"innocent-name", "source":null,
            "manifest_path":repo.join("crates/ferrofin-api/Cargo.toml")
        }]});
        assert!(check_packages(repo, &graph).is_err());
    }

    #[test]
    fn exact_vendored_noq_manifest_is_admitted() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let graph = json!({"resolve":{"nodes":[]}, "packages":[{
            "name":"noq-proto", "source":null,
            "manifest_path":repo.join("apps/bluefin-apple/iroh-modern/vendor/noq-proto-1.4.0/Cargo.toml")
        }]});
        assert_eq!(check_packages(repo, &graph).unwrap(), 1);
    }

    #[test]
    fn only_the_reviewed_iroh_source_is_admitted() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let reviewed = json!({"resolve":{"nodes":[]}, "packages":[{
            "name":"iroh", "source":null,
            "manifest_path":repo.join(REVIEWED_IROH_MANIFEST)
        }]});
        assert_eq!(check_packages(repo, &reviewed).unwrap(), 1);
        let registry = json!({"resolve":{"nodes":[]}, "packages":[{
            "name":"iroh", "source":"registry+https://github.com/rust-lang/crates.io-index"
        }]});
        assert!(check_packages(repo, &registry).is_err());
        let alternate = json!({"resolve":{"nodes":[]}, "packages":[{
            "name":"iroh", "source":null,
            "manifest_path":repo.join("apps/bluefin-apple/rust/Cargo.toml")
        }]});
        assert!(check_packages(repo, &alternate).is_err());
    }

    #[test]
    fn registry_or_alternate_local_noq_is_rejected() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let registry = json!({"resolve":{"nodes":[]}, "packages":[{
            "name":"noq-proto", "source":"registry+https://github.com/rust-lang/crates.io-index"
        }]});
        assert!(check_packages(repo, &registry).is_err());
        let alternate = json!({"resolve":{"nodes":[]}, "packages":[{
            "name":"noq-proto", "source":null,
            "manifest_path":repo.join("apps/bluefin-apple/rust/Cargo.toml")
        }]});
        assert!(check_packages(repo, &alternate).is_err());
    }

    #[test]
    fn local_assistance_and_pinned_mesh_manifests_are_admitted() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let packages: Vec<_> = [
            ("bluefin-catalog", "crates/bluefin-catalog/Cargo.toml"),
            ("bluefin-local-assist", "crates/local-assist/Cargo.toml"),
            ("mesh-connect", "crates/mesh-connect/Cargo.toml"),
            (
                "rustls-provider-rustcrypto-pq",
                "vendor/rustls-provider-rustcrypto-pq/Cargo.toml",
            ),
        ]
        .into_iter()
        .map(|(name, path)| {
            json!({
                "name": name, "source": null, "manifest_path": repo.join(path)
            })
        })
        .collect();
        let graph = json!({"resolve":{"nodes":[]}, "packages":packages});
        assert_eq!(check_packages(repo, &graph).unwrap(), 4);
    }

    #[test]
    fn reviewed_client_names_cannot_admit_a_server_manifest() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        for name in [
            "bluefin-catalog",
            "bluefin-local-assist",
            "mesh-connect",
            "rustls-provider-rustcrypto-pq",
        ] {
            let graph = json!({"resolve":{"nodes":[]}, "packages":[{
                "name":name, "source":null,
                "manifest_path":repo.join("crates/ferrofin-api/Cargo.toml")
            }]});
            assert!(check_packages(repo, &graph).is_err(), "{name}");
        }
    }

    struct SourceFixture(std::path::PathBuf);

    impl SourceFixture {
        fn new(files: &[(&str, &str)]) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let build = std::path::PathBuf::from(
                env::var_os("CARGO_TARGET_DIR")
                    .expect("CARGO_TARGET_DIR must name bounded build storage"),
            );
            assert!(build.is_absolute() && build.is_dir());
            let path = build.join(format!(
                "client-boundary-source-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            let fixture = Self(path);
            for (name, text) in files {
                fs::write(fixture.0.join(name), text).unwrap();
            }
            fixture
        }
    }

    impl Drop for SourceFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn public_catalog_sources_pass_and_hosted_adapter_stays_outside_native_roots() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        assert!(check_sources(&repo.join("crates/bluefin-catalog/src")).unwrap() > 0);
        let error = check_sources(&repo.join("crates/bluefin-discovery/src/catalog/upstream.rs"))
            .unwrap_err();
        assert!(error.to_string().contains("x-api-key"), "{error}");
    }

    #[test]
    fn conditional_and_unconditional_native_credential_modules_are_rejected() {
        for declaration in [
            "pub mod credentialed;",
            "#[cfg(feature = \"hosted\")]\npub mod credentialed;",
        ] {
            let fixture = SourceFixture::new(&[
                ("lib.rs", declaration),
                ("credentialed.rs", "pub const HEADER: &str = \"X-Api-Key\";"),
            ]);
            let error = check_sources(&fixture.0).unwrap_err();
            assert!(error.to_string().contains("x-api-key"), "{error}");
        }
        let public = SourceFixture::new(&[
            ("lib.rs", "#[cfg(feature = \"http\")]\npub mod public;"),
            (
                "public.rs",
                "pub const ORIGIN: &str = \"https://musicbrainz.org\";",
            ),
        ]);
        assert_eq!(check_sources(&public.0).unwrap(), 2);
    }

    #[test]
    fn optional_feature_cannot_reintroduce_a_renamed_hosted_dependency() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let mut graph = json!({
            "resolve": {"nodes": [
                {"id": "client", "features": [], "deps": [
                    {"name": "bluefin_catalog", "pkg": "catalog",
                     "dep_kinds": [{"kind": null, "target": null}]}
                ]},
                {"id": "catalog", "features": ["http"], "deps": []}
            ]},
            "packages": [
                {"id": "client", "name": "bluefin-apple-core", "source": null,
                 "manifest_path": repo.join("apps/bluefin-apple/rust/Cargo.toml")},
                {"id": "catalog", "name": "bluefin-catalog", "source": null,
                 "manifest_path": repo.join("crates/bluefin-catalog/Cargo.toml")}
            ]
        });
        assert_eq!(check_packages(repo, &graph).unwrap(), 2);
        graph["resolve"]["nodes"][1]["features"] = json!(["http", "hosted"]);
        graph["resolve"]["nodes"][1]["deps"] = json!([{
            "name": "innocent_alias", "pkg": "hosted",
            "dep_kinds": [{"kind": null, "target": null}]
        }]);
        graph["resolve"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": "hosted", "features": [], "deps": []
            }));
        graph["packages"].as_array_mut().unwrap().push(json!({
            "id": "hosted", "name": "innocent-alias", "source": null,
            "manifest_path": repo.join("crates/bluefin-discovery/Cargo.toml")
        }));
        let error = check_packages(repo, &graph).unwrap_err();
        assert!(
            error.to_string().contains("Unapproved local dependency"),
            "{error}"
        );
    }

    #[test]
    fn registry_connector_and_unresolved_graph_are_rejected() {
        let graph = json!({"resolve":{"nodes":[]}, "packages":[{
            "name":"seerr-sdk", "source":"registry+https://example.com"
        }]});
        assert!(check_packages(Path::new("."), &graph).is_err());
        assert!(check_packages(Path::new("."), &json!({"packages":[]})).is_err());
    }
    #[test]
    fn only_the_official_youtube_component_can_host_the_native_web_player() {
        let reviewed = YOUTUBE_BOUNDARY_REQUIREMENTS.join("\n")
            + "\nimport WebKit\nWKWebView\nview.loadHTMLString(html, baseURL: origin)";
        assert!(check_apple_web_source(OFFICIAL_YOUTUBE_SOURCE, &reviewed).is_ok());
        for required in YOUTUBE_BOUNDARY_REQUIREMENTS {
            assert!(
                check_apple_web_source(
                    OFFICIAL_YOUTUBE_SOURCE,
                    &reviewed.replace(required, "removed reviewed guard")
                )
                .is_err(),
                "{required}"
            );
        }
        for path in [
            "apps/bluefin-apple/Sources/RootView.swift",
            "apps/bluefin-apple/Sources/Other/YouTubeVideo.swift",
            "apps/bluefin-apple/Sources/ProviderBrowser.swift",
        ] {
            assert!(check_apple_web_source(path, &reviewed).is_err());
        }
        for extra in [
            "\nview.load(request)",
            "\nview.loadHTMLString(userHTML, baseURL: origin)",
            "\nview.evaluateJavaScript(userScript)",
            "\nimport JavaScriptCore\nlet shell = JSContext()",
            "\nlet script = \"https://arbitrary.example/app.js\"",
            "\nfetch(userURL)",
        ] {
            assert!(
                check_apple_web_source(OFFICIAL_YOUTUBE_SOURCE, &(reviewed.clone() + extra))
                    .is_err(),
                "{extra}"
            );
        }
        assert!(
            check_apple_web_source(
                OFFICIAL_YOUTUBE_SOURCE,
                &reviewed.replace(
                    "library.authenticated(\"youtubePrepare\"",
                    "unvalidatedPlayer"
                )
            )
            .is_err()
        );
    }

    #[test]
    fn shipped_youtube_adapter_retains_the_narrow_web_boundary() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let source = fs::read_to_string(repo.join(OFFICIAL_YOUTUBE_SOURCE)).unwrap();
        check_apple_web_source(OFFICIAL_YOUTUBE_SOURCE, &source).unwrap();
    }
}
