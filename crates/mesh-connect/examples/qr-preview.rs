//! Render deterministic scanner fixtures through the production QR renderer.
//! All default invitations and URLs are synthetic, with no network effects.
//!
//! Usage: qr-preview OUTPUT_DIRECTORY [SERVER_URL]

use mesh_connect::launch::WebLaunchBase;
use mesh_connect::{ConnectInvite, QrAppearance, QrRenderer, QrTheme};
use serde_json::json;
use std::{env, fs, path::PathBuf, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let output = PathBuf::from(args.next().ok_or("supply output directory")?);
    let server_url = args
        .next()
        .unwrap_or_else(|| "https://bluefin.test/web/bluefin/".to_owned());
    if args.next().is_some() {
        return Err("too many arguments".into());
    }
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../tests/fixtures/invite-v1.json"))?;
    let invite: ConnectInvite = serde_json::from_value(fixture["invite"].clone())?;
    let base = WebLaunchBase::parse("https://bluefin.test/web/bluefin/")?;
    let mut expanded = invite.clone();
    expanded.account_hint = Some([6; 32]);
    expanded
        .relay_urls
        .push("https://second-relay.example/".to_owned());
    expanded
        .direct_addresses
        .push("[2001:db8::1]:4433".parse()?);
    let cases = [
        ("server", server_url),
        (
            "server-fixture",
            "https://bluefin.test/web/bluefin/".to_owned(),
        ),
        (
            "mesh-passkey",
            format!(
                "https://bluefin.test/Bluefin/Accounts/Mesh/Passkey#{}.{}",
                "a".repeat(64),
                "b".repeat(64)
            ),
        ),
        (
            "passkey",
            "https://bluefin.test/Bluefin/Accounts/Passkey#0123456789abcdef0123456789abcdef"
                .to_owned(),
        ),
        ("invite-native", invite.to_code()?.replace('-', "")),
        ("invite-web", base.invitation_url(&invite)?),
        ("invite-web-expanded", base.invitation_url(&expanded)?),
    ];
    fs::create_dir_all(&output)?;
    let mut report = Vec::new();
    for (name, payload) in cases {
        let started = Instant::now();
        let renderer = QrRenderer::new(&payload)?;
        let matrix_micros = started.elapsed().as_micros() as u64;
        for (appearance, label) in [(QrAppearance::Light, "light"), (QrAppearance::Dark, "dark")] {
            let theme = QrTheme::for_appearance(appearance);
            let png_name = format!("{label}-{name}.png");
            let svg_name = format!("{label}-{name}.svg");
            let started = Instant::now();
            let svg = renderer.svg(&theme)?;
            let svg_micros = started.elapsed().as_micros() as u64;
            let started = Instant::now();
            let png = renderer.png(&theme)?;
            let png_micros = started.elapsed().as_micros() as u64;
            fs::write(output.join(&png_name), &png)?;
            fs::write(output.join(&svg_name), &svg)?;
            let mut display_images = Vec::new();
            let sides: &[u32] = match name {
                "server-fixture" | "passkey" => &[320, 390],
                "mesh-passkey" | "invite-native" | "invite-web" | "invite-web-expanded" => {
                    &[640, 960]
                }
                _ => &[],
            };
            if !sides.is_empty() {
                let original = image::load_from_memory(&png)?.to_rgb8();
                for &side in sides {
                    for (filter, filter_name) in [
                        (image::imageops::FilterType::Nearest, "nearest"),
                        (image::imageops::FilterType::Triangle, "triangle"),
                    ] {
                        let displayed = image::imageops::resize(&original, side, side, filter);
                        let display_name = format!("{label}-{name}-{side}-{filter_name}.png");
                        displayed.save(output.join(&display_name))?;
                        display_images
                            .push(json!({"file":display_name,"side":side,"filter":filter_name}));
                    }
                }
            }
            report.push(json!({
                "name":format!("{label}-{name}"), "case":name, "appearance":appearance,
                "payload":payload, "png":png_name, "svg":svg_name,
                "pngBytes":png.len(),"svgBytes":svg.len(),
                "pngRenderMicros":png_micros,"svgRenderMicros":svg_micros,
                "matrixEncodeMicros":matrix_micros,
                "diagnosticDisplays":display_images,
            }));
        }
    }
    let report = json!({"synthetic_invitations":true,"debugAssertions":cfg!(debug_assertions),
        "timingScope":"one matrix encode per payload; one real render per format/appearance; excludes file writes",
        "brandedClearanceStyle":"locators",
        "brandedLocatorClearanceModules":QrTheme::bluefin().quiet_zone_modules,
        "unbrandedMinimumQuietZoneModules":4,
        "appearanceColors":{"light":["#061727","#ccd0d3","#8289a5"],
                            "dark":["#061727","#ccd0d3","#8289a5"]},"cases":report});
    fs::write(
        output.join("preview.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
