//! Build unsigned candidates or archive and export an external TestFlight candidate.
//! Run only inside the admitted Apple build job, after BuildCore.rs.
#[path = "LegalResources.rs"]
mod legal_resources;
#[path = "PasskeyConfiguration.rs"]
mod passkey_configuration;
use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn outside(name: &str, source: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let path = PathBuf::from(env::var_os(name).ok_or_else(|| format!("Set {name}"))?);
    if !path.is_absolute() || path.starts_with(source) {
        return Err(format!("{name} must be absolute and outside source").into());
    }
    fs::create_dir_all(&path)?;
    let path = path.canonicalize()?;
    if path.starts_with(source) {
        return Err(format!("{name} resolves inside source").into());
    }
    Ok(path)
}
fn copy_tree(source: &Path, destination: &Path) -> Result<(), Box<dyn Error>> {
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Invalid bundle member name")?;
    if name.ends_with(".xctest") || name.ends_with(".xctest.dSYM") || name == "ServerModelFixture" {
        return Err(
            "Test payload found in application output; build with a fresh derived-data directory"
                .into(),
        );
    }
    // A fresh destination preserves earlier candidates and prevents accidental replacement.
    fs::create_dir(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let to = destination.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &to)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), to)?;
        } else {
            return Err("Unexpected non-file in application bundle".into());
        }
    }
    Ok(())
}

struct ReleaseSettings {
    team: String,
    build: String,
    allow_provisioning_updates: bool,
}

fn valid_build_number(value: &str) -> bool {
    if value.len() > 64 {
        return false;
    }
    let parts: Vec<_> = value.split('.').collect();
    parts.len() <= 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

impl ReleaseSettings {
    fn from_env() -> Result<Self, Box<dyn Error>> {
        match env::var("BLUEFIN_APP_PROFILE").as_deref() {
            Err(env::VarError::NotPresent) | Ok("provisioned") => {}
            _ => {
                return Err(
                    "TestFlight requires the provisioned project, not a Personal Team profile"
                        .into(),
                );
            }
        }
        let team = env::var("BLUEFIN_APPLE_TEAM_ID").map_err(|_| "Set BLUEFIN_APPLE_TEAM_ID")?;
        if team.len() != 10
            || !team
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(
                "BLUEFIN_APPLE_TEAM_ID must be a ten-character Apple team identifier".into(),
            );
        }
        let build = env::var("BLUEFIN_BUILD_NUMBER").map_err(|_| "Set BLUEFIN_BUILD_NUMBER")?;
        if !valid_build_number(&build) {
            return Err(
                "BLUEFIN_BUILD_NUMBER must use Apple's numeric major[.minor[.patch]] format".into(),
            );
        }
        let allow_provisioning_updates =
            match env::var("BLUEFIN_ALLOW_PROVISIONING_UPDATES").as_deref() {
                Err(env::VarError::NotPresent) | Ok("0") => false,
                Ok("1") => true,
                _ => return Err("BLUEFIN_ALLOW_PROVISIONING_UPDATES must be 0 or 1".into()),
            };
        Ok(Self {
            team,
            build,
            allow_provisioning_updates,
        })
    }
}

fn require_export_value(plist: &Path, key: &str, expected: &str) -> Result<(), Box<dyn Error>> {
    let output = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", &format!("Print :{key}")])
        .arg(plist)
        .output()?;
    if !output.status.success() || String::from_utf8(output.stdout)?.trim() != expected {
        return Err(format!("The TestFlight export option {key} must be {expected}").into());
    }
    Ok(())
}

fn export_archive(
    app: &Path,
    archive: &Path,
    destination: &Path,
    settings: &ReleaseSettings,
) -> Result<(), Box<dyn Error>> {
    let options = destination.join("ExportOptions.plist");
    fs::copy(app.join("ExportOptions-TestFlight.plist"), &options)?;
    if !Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", &format!("Add :teamID string {}", settings.team)])
        .arg(&options)
        .status()?
        .success()
    {
        return Err("Could not bind the export to the selected Apple team".into());
    }
    let mut export = Command::new("xcodebuild");
    export
        .arg("-exportArchive")
        .arg("-archivePath")
        .arg(archive)
        .arg("-exportPath")
        .arg(destination.join("export"))
        .arg("-exportOptionsPlist")
        .arg(&options);
    if settings.allow_provisioning_updates {
        export.arg("-allowProvisioningUpdates");
    }
    if !export.status()?.success() {
        return Err("TestFlight archive export failed; retain the archive and diagnostics".into());
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let app = env::current_dir()?.canonicalize()?;
    let project = match env::var("BLUEFIN_APP_PROFILE") {
        Err(env::VarError::NotPresent) => "Bluefin.xcodeproj",
        Ok(profile) if profile == "provisioned" => "Bluefin.xcodeproj",
        Ok(profile) if profile == "personal" => "BluefinPersonal.xcodeproj",
        _ => return Err("BLUEFIN_APP_PROFILE must be personal or provisioned".into()),
    };
    if !app.join(project).join("project.pbxproj").is_file() {
        return Err(format!("Generate {project} in apps/bluefin-apple first").into());
    }
    let repo = app.ancestors().nth(2).ok_or("Missing repository")?;
    let derived = outside("BLUEFIN_XCODE_DERIVED", repo)?;
    let output = outside("BLUEFIN_APP_OUT", repo)?;
    let core = PathBuf::from(env::var_os("BLUEFIN_CORE_OUT").ok_or("Set BLUEFIN_CORE_OUT")?)
        .canonicalize()?;
    let targets = [
        (
            "ios-sim",
            "Bluefin",
            "aarch64-apple-ios-sim",
            "iOS Simulator",
            "Release-iphonesimulator",
        ),
        (
            "ios",
            "Bluefin",
            "aarch64-apple-ios",
            "iOS",
            "Release-iphoneos",
        ),
        (
            "tvos-sim",
            "BluefinTV",
            "aarch64-apple-tvos-sim",
            "tvOS Simulator",
            "Release-appletvsimulator",
        ),
        (
            "tvos",
            "BluefinTV",
            "aarch64-apple-tvos",
            "tvOS",
            "Release-appletvos",
        ),
    ];
    let requested = env::args().nth(1);
    let testflight = matches!(
        requested.as_deref(),
        Some("testflight-ios" | "testflight-tvos")
    );
    let selection = requested.as_deref().map(|value| {
        if testflight {
            value.trim_start_matches("testflight-")
        } else {
            value
        }
    });
    if env::args().len() > 2 || selection.is_some_and(|s| !targets.iter().any(|t| t.0 == s)) {
        return Err("Supply ios-sim, ios, tvos-sim, tvos, testflight-ios, testflight-tvos, or no argument for unsigned candidates".into());
    }
    let release = if testflight {
        Some(ReleaseSettings::from_env()?)
    } else {
        None
    };
    if testflight {
        let options = app.join("ExportOptions-TestFlight.plist");
        for (key, expected) in [
            ("method", "app-store-connect"),
            ("destination", "export"),
            ("testFlightInternalTestingOnly", "false"),
            ("manageAppVersionAndBuildNumber", "false"),
        ] {
            require_export_value(&options, key, expected)?;
        }
    }
    let jobs = env::var("BLUEFIN_XCODE_JOBS").unwrap_or_else(|_| "1".into());
    if jobs.parse::<u32>().map_or(true, |count| count == 0) {
        return Err(
            "BLUEFIN_XCODE_JOBS must be the positive job count admitted by the build owner".into(),
        );
    }
    let passkey_rp = passkey_configuration::from_env(testflight)?;
    let legal_tool = legal_resources::prepare(repo, &derived)?;
    for (name, scheme, triple, platform, products) in targets {
        if selection.is_some_and(|s| s != name) {
            continue;
        }
        let library = core.join(triple);
        if !library.join("libbluefin_apple_core.a").is_file() {
            return Err(format!("Missing {triple} core").into());
        }
        let candidate = if testflight {
            format!("testflight-{name}")
        } else {
            name.to_owned()
        };
        let data = derived.join(&candidate);
        let destination = output.join(&candidate);
        let archive = destination.join(format!("{scheme}.xcarchive"));
        if testflight {
            if data.exists() {
                return Err("TestFlight archiving requires fresh derived data".into());
            }
            fs::create_dir(&destination)?;
        }
        let mut command = Command::new("xcodebuild");
        command
            .args([
                "-project",
                project,
                "-scheme",
                scheme,
                "-configuration",
                "Release",
                "-jobs",
                &jobs,
                "-destination",
            ])
            .arg(format!("generic/platform={platform}"))
            .arg("-derivedDataPath")
            .arg(&data)
            .arg(format!("BLUEFIN_RUST_LIB_DIR={}", library.display()))
            .arg(format!(
                "BLUEFIN_LEGAL_RESOURCES_TOOL={}",
                legal_tool.tool.display()
            ))
            .arg(format!(
                "BLUEFIN_LEGAL_FILELIST_DIR={}",
                legal_tool.lists.display()
            ));
        if let Some(rp_id) = &passkey_rp {
            command.arg(format!("BLUEFIN_PASSKEY_RP_ID={rp_id}"));
        }
        if let Some(settings) = &release {
            command
                .arg("CODE_SIGNING_ALLOWED=YES")
                .arg(format!("DEVELOPMENT_TEAM={}", settings.team))
                .arg(format!("CURRENT_PROJECT_VERSION={}", settings.build))
                .arg("-archivePath")
                .arg(&archive);
            if settings.allow_provisioning_updates {
                command.arg("-allowProvisioningUpdates");
            }
            command.arg("archive");
        } else {
            command.arg("CODE_SIGNING_ALLOWED=NO").arg("build");
        }
        let status = command.status()?;
        if !status.success() {
            return Err(format!("{name} build failed: {status}").into());
        }
        if let Some(settings) = &release {
            export_archive(&app, &archive, &destination, settings)?;
            println!(
                "Retained {name} archive and external TestFlight export. Upload and Apple review are still required."
            );
            continue;
        }
        fs::create_dir_all(&destination)?;
        let bundle = format!("{scheme}.app");
        copy_tree(
            &data.join("Build/Products").join(products).join(&bundle),
            &destination.join(&bundle),
        )?;
        println!("Retained unsigned {name} application");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::valid_build_number;

    #[test]
    fn accepts_numeric_apple_release_build_versions() {
        for value in ["0", "1", "18", "20261127", "1.0", "42.99.99"] {
            assert!(valid_build_number(value), "{value}");
        }
    }

    #[test]
    fn refuses_malformed_and_out_of_range_release_build_versions() {
        assert!(!valid_build_number(&"1".repeat(65)));
        for value in [
            "",
            "1.2.3.4",
            "1.",
            ".1",
            "1..2",
            "-1",
            "1 2",
            "$(id)",
            "1\nCODE_SIGNING_ALLOWED=NO",
        ] {
            assert!(!valid_build_number(value), "{value}");
        }
    }
}
