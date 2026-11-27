//! Packaging boundary check. This tool is never linked into a client.
use std::{env, error::Error, fs, path::Path, process::Command};

const REVIEWED_NOQ_MANIFEST: &str =
    "apps/bluefin-apple/iroh-modern/vendor/noq-proto-1.4.0/Cargo.toml";
const LOCAL_MANIFESTS: &[&str] = &[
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
            static NEXT: std::sync::atomic::AtomicUsize =
                std::sync::atomic::AtomicUsize::new(0);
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
        let error = check_sources(
            &repo.join("crates/bluefin-discovery/src/catalog/upstream.rs"),
        )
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
            ("public.rs", "pub const ORIGIN: &str = \"https://musicbrainz.org\";"),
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
        graph["resolve"]["nodes"].as_array_mut().unwrap().push(json!({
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
}
