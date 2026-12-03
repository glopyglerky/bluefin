//! Legacy hosted-Vizio staging entry point. Inputs must already be qualified.
//! The canonical common-TV assembler is tools/stage-common.cjs.
use std::{env, fs, path::Path};

fn copy(source: impl AsRef<Path>, target: impl AsRef<Path>) -> std::io::Result<()> {
    let source = source.as_ref();
    let info = fs::symlink_metadata(source)?;
    assert!(info.is_file() && !info.file_type().is_symlink() && info.len() <= 32 * 1024 * 1024);
    fs::copy(source, target)?;
    Ok(())
}
fn main() -> std::io::Result<()> {
    let args: Vec<_> = env::args().collect();
    assert_eq!(
        args.len(),
        5,
        "stage <smarttv-source> <qualified-policy-wasm> <qualified-device-engine-dir> <new-output-dir>"
    );
    let root = Path::new(&args[1]);
    let universal = root
        .parent()
        .expect("apps directory")
        .join("bluefin-universal");
    let engine = Path::new(&args[3]);
    let out = Path::new(&args[4]);
    // Refuse an old/incomplete engine before creating an output package.
    for name in [
        "bluefin-device-engine.js",
        "bluefin_universal_bg.wasm",
        "device-engine.json",
    ] {
        assert!(fs::symlink_metadata(engine.join(name))?.is_file());
    }
    fs::create_dir(out)?;
    for name in [
        "index.html",
        "tv.css",
        "app.js",
        "policy.js",
        "public.js",
        "sports-presentation.js",
        "sports-discovery-ui.js",
        "youtube-catalog.js",
        "live-directory.js",
        "public-service.json",
        "icon.png",
        "device-engine.js",
        "device-links.js",
        "peer-audio.js",
    ] {
        copy(root.join("web").join(name), out.join(name))?;
    }
    copy(
        universal.join("sports-discovery.js"),
        out.join("sports-discovery.js"),
    )?;
    copy(root.join("vizio/platform.js"), out.join("platform.js"))?;
    copy(&args[2], out.join("bluefin_tv_playback.wasm"))?;
    fs::create_dir(out.join("device-engine"))?;
    for name in [
        "bluefin-device-engine.js",
        "bluefin_universal_bg.wasm",
        "device-engine.json",
    ] {
        copy(engine.join(name), out.join("device-engine").join(name))?;
    }
    fs::create_dir(out.join("assets"))?;
    for name in ["bluefin-connect-light.svg", "bluefin-connect-dark.svg"] {
        copy(
            universal.join("assets").join(name),
            out.join("assets").join(name),
        )?;
    }
    for name in ["media-worker.js", "mesh-policy.json"] {
        copy(universal.join(name), out.join(name))?;
    }
    fs::write(
        out.join("PACKAGE-STATUS.txt"),
        "Hosted web candidate only. No Vizio partner package, signing, installation or firmware acceptance.\n",
    )?;
    Ok(())
}
