#![cfg(feature = "images")]
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use mesh_connect::{
    ConnectInvite, Error, QrTheme, decode_qr_image, decode_qr_image_at, qr_png, qr_png_for_text,
    qr_svg, qr_svg_for_text,
};
use std::io::Cursor;
fn invite() -> ConnectInvite {
    let f: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/invite-v1.json")).unwrap();
    serde_json::from_value(f["invite"].clone()).unwrap()
}
fn png(img: RgbImage) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[test]
fn device_request_image_is_not_a_grant_and_mixed_codes_are_ambiguous() {
    use mesh_connect::{ConnectCode, DeviceApprovalRequest, decode_connect_qr_image};
    let request = DeviceApprovalRequest::new([7; 32], "Living Room TV".into(), 1_000_000).unwrap();
    let bytes = qr_png_for_text(
        &request.to_code().unwrap().replace('-', ""),
        &QrTheme::bluefin(),
    )
    .unwrap();
    let decoded = decode_connect_qr_image(&bytes).unwrap();
    assert!(matches!(decoded,ConnectCode::DeviceRequest(ref value) if value==&request));
    assert!(
        decode_qr_image(&bytes).is_err(),
        "legacy invitation-only consumers never receive a request as authority"
    );
    let one = image::load_from_memory(&bytes).unwrap().to_rgb8();
    let two = image::load_from_memory(&qr_png(&invite(), &QrTheme::bluefin()).unwrap())
        .unwrap()
        .to_rgb8();
    let mut combined = RgbImage::from_pixel(
        one.width() + two.width() + 80,
        one.height().max(two.height()) + 40,
        Rgb([255, 255, 255]),
    );
    image::imageops::replace(&mut combined, &one, 20, 20);
    image::imageops::replace(&mut combined, &two, i64::from(one.width() + 60), 20);
    let mixed = png(combined);
    assert!(matches!(
        decode_connect_qr_image(&mixed),
        Err(Error::AmbiguousImage)
    ));
    assert!(matches!(
        decode_qr_image(&mixed),
        Err(Error::AmbiguousImage)
    ));
}
#[test]
fn bluefin_saved_image_jpeg_screenshot_rotation_and_crop_roundtrip() {
    let invite = invite();
    let theme = QrTheme::bluefin();
    let bytes = qr_png(&invite, &theme).unwrap();
    assert_eq!(bytes, qr_png(&invite, &theme).unwrap());
    assert_eq!(decode_qr_image(&bytes).unwrap(), invite);
    assert!(matches!(
        decode_qr_image_at(&bytes, invite.expires_at_unix_ms),
        Err(Error::Expired)
    ));
    let original = image::load_from_memory(&bytes).unwrap().to_rgb8();
    let mut jpeg = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(original.clone())
        .write_to(&mut jpeg, ImageFormat::Jpeg)
        .unwrap();
    assert_eq!(decode_qr_image(jpeg.get_ref()).unwrap(), invite);
    let mut screen = RgbImage::from_pixel(
        original.width() + 180,
        original.height() + 250,
        Rgb([225, 230, 240]),
    );
    image::imageops::replace(&mut screen, &original, 70, 100);
    for rotated in [
        screen.clone(),
        image::imageops::rotate90(&screen),
        image::imageops::rotate180(&screen),
        image::imageops::rotate270(&screen),
    ] {
        assert_eq!(decode_qr_image(&png(rotated)).unwrap(), invite);
    }
    let cropped = image::imageops::crop_imm(
        &screen,
        45,
        70,
        original.width() + 50,
        original.height() + 60,
    )
    .to_image();
    assert_eq!(decode_qr_image(&png(cropped)).unwrap(), invite);
    let svg = qr_svg(&invite, &theme).unwrap();
    assert!(svg.contains("M225 604C388 534 410 344 620 239"));
    assert!(svg.contains("shape-rendering=\"crispEdges\""));
    assert!(!svg.contains(&invite.to_code().unwrap()));
    assert!(!svg.contains("<script"));
}
#[test]
fn two_distinct_valid_codes_are_never_silently_selected() {
    let a = invite();
    let mut b = a.clone();
    b.invitation_id = [9; 32];
    b.secret = [10; 32];
    let one = image::load_from_memory(&qr_png(&a, &QrTheme::bluefin()).unwrap())
        .unwrap()
        .to_rgb8();
    let two = image::load_from_memory(&qr_png(&b, &QrTheme::bluefin()).unwrap())
        .unwrap()
        .to_rgb8();
    let mut screenshot = RgbImage::from_pixel(
        one.width() + two.width() + 80,
        one.height().max(two.height()) + 40,
        Rgb([255, 255, 255]),
    );
    image::imageops::replace(&mut screenshot, &one, 20, 20);
    image::imageops::replace(&mut screenshot, &two, i64::from(one.width() + 60), 20);
    assert!(matches!(
        decode_qr_image(&png(screenshot)),
        Err(Error::AmbiguousImage)
    ));
}
#[test]
fn image_and_theme_resource_bounds_apply_before_qr_detection() {
    let invite = invite();
    let mut theme = QrTheme::bluefin();
    theme.foreground = [220, 220, 220];
    assert!(matches!(qr_png(&invite, &theme), Err(Error::InvalidTheme)));
    theme = QrTheme::bluefin();
    theme.quiet_zone_modules = 0;
    assert!(matches!(qr_svg(&invite, &theme), Err(Error::InvalidTheme)));
    assert!(matches!(
        decode_qr_image(&vec![0; 8 * 1024 * 1024 + 1]),
        Err(Error::TooLarge)
    ));
    let oversized = png(RgbImage::from_pixel(4097, 1, Rgb([255, 255, 255])));
    assert!(matches!(decode_qr_image(&oversized), Err(Error::TooLarge)));
    assert!(decode_qr_image(b"<svg/>").is_err());
}

#[test]
fn recognized_unsupported_code_cannot_be_hidden_beside_a_valid_invite() {
    let invite = invite();
    let valid = image::load_from_memory(&qr_png(&invite, &QrTheme::bluefin()).unwrap())
        .unwrap()
        .to_rgb8();
    let unsupported = invite.to_code().unwrap().replacen("MC1-", "MC2-", 1);
    let code =
        qrcode::QrCode::with_error_correction_level(unsupported, qrcode::EcLevel::H).unwrap();
    let side = (code.width() + 8) as u32 * 6;
    let mut other = RgbImage::from_pixel(side, side, Rgb([255, 255, 255]));
    for y in 0..code.width() {
        for x in 0..code.width() {
            if code[(x, y)] == qrcode::Color::Dark {
                for py in 0..6 {
                    for px in 0..6 {
                        other.put_pixel(
                            (x as u32 + 4) * 6 + px,
                            (y as u32 + 4) * 6 + py,
                            Rgb([0, 0, 0]),
                        );
                    }
                }
            }
        }
    }
    let mut screenshot = RgbImage::from_pixel(
        valid.width() + other.width() + 80,
        valid.height().max(other.height()) + 40,
        Rgb([255, 255, 255]),
    );
    image::imageops::replace(&mut screenshot, &valid, 20, 20);
    image::imageops::replace(&mut screenshot, &other, i64::from(valid.width() + 60), 20);
    assert!(decode_qr_image(&png(screenshot)).is_err());
}

fn decoded_texts(bytes: &[u8]) -> Vec<String> {
    let gray = image::load_from_memory(bytes).unwrap().to_luma8();
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(
        gray.width() as usize,
        gray.height() as usize,
        |x, y| gray.get_pixel(x as u32, y as u32).0[0],
    );
    let values: Vec<String> = prepared
        .detect_grids()
        .into_iter()
        .filter_map(|grid| grid.decode().ok().map(|(_, text)| text))
        .collect();
    values
}

fn decoded_text(bytes: &[u8]) -> String {
    let values = decoded_texts(bytes);
    assert_eq!(values.len(), 1);
    values.into_iter().next().unwrap()
}

#[test]
fn appearance_symbols_preserve_every_bit_and_locator_clearance_at_supported_module_sizes() {
    let text = "https://bluefin.test/Bluefin/Accounts/Passkey#0123456789abcdef0123456789abcdef";
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::H).unwrap();
    for base in [QrTheme::bluefin_light(), QrTheme::bluefin_dark()] {
        for scale in [3, 4, 6, 12] {
            let theme = QrTheme {
                module_pixels: scale,
                ..base.clone()
            };
            let bytes = qr_png_for_text(text, &theme).unwrap();
            assert_eq!(decoded_text(&bytes), text, "module scale {scale}");
            let rendered = image::load_from_memory(&bytes).unwrap().to_rgb8();
            let symbol_side = (code.width() as u32 + 2 * theme.quiet_zone_modules) * scale;
            let canvas = (u64::from(symbol_side) * 610).div_ceil(191) as u32;
            assert_eq!(rendered.width(), canvas);
            assert_eq!(rendered.height(), canvas);
            let left = (230.0 * f64::from(canvas) / 610.0).round() as u32;
            let top = (193.5 * f64::from(canvas) / 610.0).round() as u32;
            let q = theme.quiet_zone_modules * scale;
            let paper = [204, 208, 211];
            for y in 0..code.width() {
                for x in 0..code.width() {
                    let center = rendered
                        .get_pixel(
                            left + q + x as u32 * scale + scale / 2,
                            top + q + y as u32 * scale + scale / 2,
                        )
                        .0;
                    if code[(x, y)] == qrcode::Color::Dark {
                        assert_eq!(
                            center,
                            [6, 23, 39],
                            "dark payload bit changed at ({x},{y}), scale {scale}"
                        );
                    } else {
                        assert_eq!(
                            center, paper,
                            "light payload bit changed at ({x},{y}), scale {scale}"
                        );
                    }
                }
            }
            let corner_end = q + 9 * scale;
            let far_corner_start = q + (code.width() as u32 - 9) * scale;
            let mut decorated_perimeter = false;
            for y in 0..symbol_side {
                for x in 0..symbol_side {
                    if x < q || x >= symbol_side - q || y < q || y >= symbol_side - q {
                        let pixel = rendered.get_pixel(left + x, top + y).0;
                        let top_left = x < corner_end && y < corner_end;
                        let top_right = x >= far_corner_start && y < corner_end;
                        let bottom_left = x < corner_end && y >= far_corner_start;
                        if top_left || top_right || bottom_left {
                            assert_eq!(
                                pixel, paper,
                                "decoration crossed or inverted the locator clearance"
                            );
                        } else {
                            assert!(
                                pixel == paper || pixel == [6, 23, 39],
                                "perimeter used a non-QR color"
                            );
                            decorated_perimeter |= pixel == [6, 23, 39];
                        }
                    }
                }
            }
            assert!(
                decorated_perimeter,
                "branded ornament must interrupt the clear perimeter"
            );
            let svg = qr_svg_for_text(text, &theme).unwrap();
            assert!(svg.contains(&format!(
                "width=\"{canvas}\" height=\"{canvas}\" viewBox=\"200 210 610 610\""
            )));
            assert!(svg.contains("M225 604C388 534 410 344 620 239"));
            assert!(svg.contains("M235 724C430 789 575 644 790 712"));
            assert!(svg.contains("<use href=\"#dot\""));
            assert!(!svg.contains("#ffffff") && !svg.contains("#000000"));
            assert!(!svg.contains("#a3acb1"));
            assert_eq!(
                svg.matches("#8289a5").count(),
                1,
                "lavender belongs only to the waves"
            );
            assert_eq!(
                svg.matches("<rect").count(),
                2,
                "no paper rectangle outside the fin"
            );
            assert!(!svg.contains(text), "URL must not leak into SVG metadata");
            assert!(
                !svg.contains("font-family"),
                "typography belongs to the app"
            );
        }
    }
}

#[test]
fn unbranded_symbols_preserve_the_complete_four_module_quiet_zone() {
    let text = "https://bluefin.test/web/bluefin/";
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::H).unwrap();
    for scale in [3, 4, 6, 12] {
        let theme = QrTheme {
            bluefin_branding: false,
            quiet_zone_modules: 4,
            module_pixels: scale,
            ..QrTheme::bluefin_light()
        };
        let bytes = qr_png_for_text(text, &theme).unwrap();
        assert_eq!(decoded_text(&bytes), text, "unbranded module scale {scale}");
        let image = image::load_from_memory(&bytes).unwrap().to_rgb8();
        let side = (code.width() as u32 + 8) * scale;
        let q = 4 * scale;
        assert_eq!(image.dimensions(), (side, side));
        for y in 0..side {
            for x in 0..side {
                if x < q || x >= side - q || y < q || y >= side - q {
                    assert_eq!(
                        image.get_pixel(x, y).0,
                        [204, 208, 211],
                        "unbranded quiet zone must remain completely clear"
                    );
                }
            }
        }
        let svg = qr_svg_for_text(text, &theme).unwrap();
        assert!(svg.contains(&format!("viewBox=\"0 0 {side} {side}\"")));
        assert!(!svg.contains("<use") && !svg.contains("<clipPath"));
    }
}

#[test]
fn generic_display_scans_preserve_full_source_and_record_decoder_limits() {
    let ordinary = "https://bluefin.test/Bluefin/Accounts/Passkey#0123456789abcdef0123456789abcdef";
    let dense = format!(
        "https://bluefin.test/Bluefin/Accounts/Mesh/Passkey#{}.{}",
        "a".repeat(64),
        "b".repeat(64)
    );
    let mut diagnostics = Vec::new();
    for theme in [QrTheme::bluefin_light(), QrTheme::bluefin_dark()] {
        for (label, text, sides) in [
            (
                "server",
                "https://bluefin.test/web/bluefin/",
                &[320, 390][..],
            ),
            ("passkey", ordinary, &[320, 390][..]),
            ("mesh-passkey", dense.as_str(), &[640, 960][..]),
        ] {
            let bytes = qr_png_for_text(text, &theme).unwrap();
            let values = decoded_texts(&bytes);
            assert_eq!(
                values,
                vec![text.to_owned()],
                "{:?}/{label}: the full exported image must decode exactly",
                theme.appearance,
            );
            let original = image::load_from_memory(&bytes).unwrap().to_rgb8();
            for &side in sides {
                for filter in [
                    image::imageops::FilterType::Nearest,
                    image::imageops::FilterType::Triangle,
                ] {
                    let displayed = image::imageops::resize(&original, side, side, filter);
                    let values = decoded_texts(&png(displayed));
                    if values.len() != 1 || values[0] != text {
                        diagnostics.push(format!(
                            "{:?}/{label}/{side}px/{filter:?}: {} decoded values or wrong payload",
                            theme.appearance,
                            values.len()
                        ));
                    }
                }
            }
        }
    }
    // These are generic URL camera fixtures, not capsule imports. Independent
    // ZXing and Apple Vision qualification gates their display sizes. Retain
    // rqrr's decoder-specific misses explicitly instead of claiming a pass.
    println!(
        "Generic display rqrr diagnostics (camera acceptance uses independent decoders): {}\n{}",
        diagnostics.len(),
        diagnostics.join("\n"),
    );
}

#[test]
fn lossless_images_and_compact_vectors_fit_existing_client_limits() {
    let passkey =
        "https://bluefin.example/Bluefin/Accounts/Passkey#0123456789abcdef0123456789abcdef";
    for theme in [QrTheme::bluefin_light(), QrTheme::bluefin_dark()] {
        assert!(
            qr_png_for_text(passkey, &theme).unwrap().len() <= 64 * 1024,
            "ordinary passkey PNG exceeds the existing Android fetch cap"
        );
        let invite = invite();
        let bytes = qr_png(&invite, &theme).unwrap();
        assert!(bytes.len() <= 1024 * 1024, "native bridge PNG cap");
        assert_eq!(
            decode_qr_image(&bytes).unwrap(),
            invite,
            "decorative modules must not exhaust the 32-grid scan bound"
        );
        let svg = qr_svg(&invite, &theme).unwrap();
        assert!(svg.len() <= 1024 * 1024, "vector must remain compact");
    }
}

#[test]
fn branded_contrast_and_generic_input_remain_bounded() {
    let mut theme = QrTheme::bluefin();
    theme.foreground = [80, 80, 80];
    assert!(matches!(
        qr_png_for_text("Bluefin", &theme),
        Err(Error::InvalidTheme)
    ));
    theme.bluefin_branding = false;
    theme.background = [255, 255, 255];
    theme.quiet_zone_modules = 4;
    assert!(qr_png_for_text("Bluefin", &theme).is_ok());
    assert!(matches!(
        qr_png_for_text("", &QrTheme::bluefin()),
        Err(Error::InvalidCode)
    ));
    assert!(matches!(
        qr_svg_for_text(&"x".repeat(4097), &QrTheme::bluefin()),
        Err(Error::TooLarge)
    ));
}

#[test]
fn dense_invitation_images_import_at_640_and_960_physical_pixels() {
    let invite = invite();
    let base =
        mesh_connect::launch::WebLaunchBase::parse("https://bluefin.test/web/bluefin/").unwrap();
    let mut expanded = invite.clone();
    expanded.account_hint = Some([6; 32]);
    expanded
        .relay_urls
        .push("https://second-relay.example/".to_owned());
    expanded
        .direct_addresses
        .push("[2001:db8::1]:4433".parse().unwrap());
    let variants = [
        (
            "native",
            invite.to_code().unwrap().replace('-', ""),
            invite.clone(),
        ),
        ("web", base.invitation_url(&invite).unwrap(), invite.clone()),
        (
            "expanded-web",
            base.invitation_url(&expanded).unwrap(),
            expanded,
        ),
    ];
    let mut failures = Vec::new();
    for theme in [QrTheme::bluefin_light(), QrTheme::bluefin_dark()] {
        for (label, text, expected) in &variants {
            let bytes = qr_png_for_text(text, &theme).unwrap();
            assert_eq!(&decode_qr_image(&bytes).unwrap(), expected);
            let original = image::load_from_memory(&bytes).unwrap().to_rgb8();
            for side in [640, 960] {
                for filter in [
                    image::imageops::FilterType::Nearest,
                    image::imageops::FilterType::Triangle,
                ] {
                    let displayed = png(image::imageops::resize(&original, side, side, filter));
                    match decode_qr_image(&displayed) {
                        Ok(found) if &found == expected => {}
                        Ok(_) => failures.push(format!(
                            "{:?}/{label}/{side}px/{filter:?}: different invitation",
                            theme.appearance
                        )),
                        Err(error) => failures.push(format!(
                            "{:?}/{label}/{side}px/{filter:?}: {error:?}",
                            theme.appearance
                        )),
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn dense_light_display() -> (ConnectInvite, RgbImage) {
    let invite = invite();
    let bytes = qr_png(&invite, &QrTheme::bluefin_light()).unwrap();
    let original = image::load_from_memory(&bytes).unwrap().to_rgb8();
    let displayed =
        image::imageops::resize(&original, 960, 960, image::imageops::FilterType::Triangle);
    (invite, displayed)
}

#[test]
fn normalized_fin_imports_preserve_rotation_and_expiry_checks() {
    let (invite, displayed) = dense_light_display();
    for rotated in [
        displayed.clone(),
        image::imageops::rotate90(&displayed),
        image::imageops::rotate180(&displayed),
        image::imageops::rotate270(&displayed),
    ] {
        let bytes = png(rotated);
        assert_eq!(decode_qr_image(&bytes).unwrap(), invite);
        assert!(matches!(
            decode_qr_image_at(&bytes, invite.expires_at_unix_ms),
            Err(Error::Expired)
        ));
    }
}

#[test]
fn normalized_fin_imports_cannot_hide_another_or_unsupported_invitation() {
    let (invite, displayed) = dense_light_display();
    assert_eq!(decode_qr_image(&png(displayed.clone())).unwrap(), invite);
    let mut different = invite.clone();
    different.invitation_id = [9; 32];
    different.secret = [10; 32];
    let unsupported = invite
        .to_code()
        .unwrap()
        .replacen("MC1-", "MC2-", 1)
        .replace('-', "");
    let theme = QrTheme {
        bluefin_branding: false,
        quiet_zone_modules: 4,
        module_pixels: 3,
        ..QrTheme::bluefin_light()
    };
    for (text, unsupported_version) in [
        (different.to_code().unwrap().replace('-', ""), false),
        (unsupported.clone(), true),
    ] {
        let other = image::load_from_memory(&qr_png_for_text(&text, &theme).unwrap())
            .unwrap()
            .to_rgb8();
        assert!(other.width() + 4 < 297 && other.height() + 4 < 297);
        let mut screenshot = displayed.clone();
        // At 960px every rotated fin region starts at or beyond pixel 297
        // on both axes. Keep this complete, legal three-pixel symbol outside
        // all of them; full-image and normalized scans share their result set.
        image::imageops::replace(&mut screenshot, &other, 4, 4);
        let result = decode_qr_image(&png(screenshot));
        if unsupported_version {
            assert!(matches!(result, Err(Error::UnsupportedVersion)));
        } else {
            assert!(matches!(result, Err(Error::AmbiguousImage)));
        }
    }
    let unsupported_image =
        image::load_from_memory(&qr_png_for_text(&unsupported, &QrTheme::bluefin_light()).unwrap())
            .unwrap()
            .to_rgb8();
    let mut screenshot = image::imageops::resize(
        &unsupported_image,
        960,
        960,
        image::imageops::FilterType::Triangle,
    );
    let valid = image::load_from_memory(&qr_png(&invite, &theme).unwrap())
        .unwrap()
        .to_rgb8();
    assert!(valid.width() + 4 < 297 && valid.height() + 4 < 297);
    image::imageops::replace(&mut screenshot, &valid, 4, 4);
    assert!(matches!(
        decode_qr_image(&png(screenshot)),
        Err(Error::UnsupportedVersion)
    ));
}

#[test]
fn native_vector_plan_preserves_payload_geometry_and_scans() {
    use mesh_connect::QrRenderer;
    use std::collections::BTreeMap;

    let invitation = format!("bluefin://connect/{}", invite().to_code().unwrap());
    for text in ["bluefin://connect/vector-presentation", invitation.as_str()] {
        let qr = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::H).unwrap();
        for base in [QrTheme::bluefin_light(), QrTheme::bluefin_dark()] {
            for scale in [3, 6] {
                let theme = QrTheme {
                    module_pixels: scale,
                    ..base.clone()
                };
                let renderer = QrRenderer::new(text).unwrap();
                let plan = renderer.vector(&theme).unwrap();
                assert_eq!(plan.version, 1);
                assert_eq!(plan.view_box, [200.0, 210.0, 610.0, 610.0]);
                assert_eq!(plan.background, theme.background);
                assert_eq!(plan.paper, [204, 208, 211]);
                assert_eq!(plan.ink, theme.foreground);
                assert_eq!(plan.accent, theme.accent);
                let original = image::load_from_memory(&renderer.png(&theme).unwrap())
                    .unwrap()
                    .to_rgb8();
                let factor = f64::from(original.width()) / plan.view_box[2];
                assert!((plan.step * factor - f64::from(scale)).abs() < 1e-9);
                let origin = [
                    ((plan.origin[0] - plan.view_box[0]) * factor).round() as u32,
                    ((plan.origin[1] - plan.view_box[1]) * factor).round() as u32,
                ];

                let mut modules = BTreeMap::new();
                for (rounded, cells) in
                    [(false, &plan.square_modules), (true, &plan.rounded_modules)]
                {
                    for &[x, y] in cells {
                        assert!(x >= 0 && y >= 0 && x < qr.width() as i32 && y < qr.width() as i32);
                        assert!(
                            modules.insert((x, y), rounded).is_none(),
                            "a module was duplicated"
                        );
                        let px = origin[0] + x as u32 * scale;
                        let py = origin[1] + y as u32 * scale;
                        assert_eq!(
                            original.get_pixel(px + scale / 2, py + scale / 2).0,
                            plan.ink
                        );
                        if scale >= 6 {
                            assert_eq!(
                                original.get_pixel(px, py).0,
                                if rounded { plan.paper } else { plan.ink },
                                "native module classification differs from the existing image at {x},{y}",
                            );
                        }
                    }
                }
                for y in 0..qr.width() {
                    for x in 0..qr.width() {
                        assert_eq!(
                            modules.contains_key(&(x as i32, y as i32)),
                            qr[(x, y)] == qrcode::Color::Dark,
                            "native vector changed the payload bit at {x},{y}",
                        );
                    }
                }

                // Draw the emitted symbol using only its published module coordinates
                // and rounded-corner contract, then use the independent QR decoder.
                // Four paper modules surround this isolated symbol; the full branded
                // composition and locator exclusions are checked by the image suite.
                let mut rendered = RgbImage::from_pixel(
                    (qr.width() as u32 + 8) * 6,
                    (qr.width() as u32 + 8) * 6,
                    Rgb(plan.paper),
                );
                for ((x, y), rounded) in modules {
                    for py in 0..6 {
                        for px in 0..6 {
                            let dx = (0.32_f64 - (f64::from(px) + 0.5) / 6.0)
                                .max((f64::from(px) + 0.5) / 6.0 - 0.68)
                                .max(0.0);
                            let dy = (0.32_f64 - (f64::from(py) + 0.5) / 6.0)
                                .max((f64::from(py) + 0.5) / 6.0 - 0.68)
                                .max(0.0);
                            if !rounded || dx * dx + dy * dy <= 0.32 * 0.32 {
                                rendered.put_pixel(
                                    24 + x as u32 * 6 + px,
                                    24 + y as u32 * 6 + py,
                                    Rgb(plan.ink),
                                );
                            }
                        }
                    }
                }
                assert_eq!(decoded_text(&png(rendered)), text);
            }
        }
    }
}

#[test]
fn native_vector_plan_preserves_svg_decoration_and_serialized_contract() {
    use mesh_connect::QrRenderer;
    use std::collections::BTreeSet;

    let text = "bluefin://connect/vector-presentation";
    let renderer = QrRenderer::new(text).unwrap();
    for theme in [QrTheme::bluefin_light(), QrTheme::bluefin_dark()] {
        let plan = renderer.vector(&theme).unwrap();
        let svg = renderer.svg(&theme).unwrap();
        let decoration = svg
            .split_once("<g clip-path=\"url(#fin)\">")
            .unwrap()
            .1
            .split_once("</g></g>")
            .unwrap()
            .0;
        let mut svg_cells = BTreeSet::new();
        for row in decoration.split("<g transform=\"translate(0 ").skip(1) {
            let (y, content) = row.split_once(")\">").unwrap();
            let y: i32 = y.parse().unwrap();
            for cell in content.split("<use href=\"#dot\" x=\"").skip(1) {
                let x: i32 = cell.split_once("\"/>").unwrap().0.parse().unwrap();
                assert!(svg_cells.insert([x, y]));
            }
        }
        let cells: BTreeSet<_> = plan.decorations.iter().copied().collect();
        assert!(!cells.is_empty());
        assert_eq!(cells.len(), plan.decorations.len());
        assert_eq!(
            cells, svg_cells,
            "vector decoration differs from the existing fin-clipped SVG"
        );

        let value = serde_json::to_value(&plan).unwrap();
        let fields: BTreeSet<_> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            fields,
            BTreeSet::from([
                "version",
                "viewBox",
                "origin",
                "step",
                "decorations",
                "squareModules",
                "roundedModules",
                "background",
                "paper",
                "ink",
                "accent",
            ])
        );
        assert_eq!(value["version"], 1);
        assert_eq!(
            value["viewBox"],
            serde_json::json!([200.0, 210.0, 610.0, 610.0])
        );
        assert!(!value.to_string().contains(text));
    }

    let general = QrTheme {
        bluefin_branding: false,
        quiet_zone_modules: 4,
        ..QrTheme::bluefin_light()
    };
    assert!(matches!(
        renderer.vector(&general),
        Err(Error::InvalidTheme)
    ));
    let invalid = QrTheme {
        quiet_zone_modules: 0,
        ..QrTheme::bluefin_light()
    };
    assert!(matches!(
        renderer.vector(&invalid),
        Err(Error::InvalidTheme)
    ));
}
