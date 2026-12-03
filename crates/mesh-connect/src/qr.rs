use std::{fmt::Write as _, io::Cursor};

use image::{ImageEncoder, ImageFormat, ImageReader, Rgb, RgbImage};
use qrcode::{
    Color, EcLevel, QrCode,
    canvas::{Canvas, Module},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{ConnectInvite, Error, Result};

const MAX_IMAGE_INPUT: usize = 8 * 1024 * 1024;
const MAX_IMAGE_SIDE: u32 = 4096;
const MAX_IMAGE_PIXELS: u64 = 8 * 1024 * 1024;
const MAX_GRIDS: usize = 32;
const MAX_QR_TEXT_BYTES: usize = 4096;
const BLUEFIN_INK: [u8; 3] = [6, 23, 39];
const BLUEFIN_MARK_PAPER: [u8; 3] = [204, 208, 211];
const BLUEFIN_LAVENDER: [u8; 3] = [130, 137, 165];
const LOGO_LEFT: f64 = 200.0;
const LOGO_TOP: f64 = 210.0;
const LOGO_SIDE: u64 = 610;
// The enlarged positive symbol, including its selected clearance, stays inside
// the original fin without adding a rectangular field outside the silhouette.
const SYMBOL_LEFT: f64 = 430.0;
const SYMBOL_TOP: f64 = 403.5;
const SYMBOL_SIDE: u64 = 191;

// Original Bluefin artwork, also used by the Apple icon and BluefinMark.
// Coordinates are the DrawIcon.swift paths reflected into image coordinates.
const FIN_PATH: &str =
    "M225 604C388 534 410 344 620 239C580 399 670 554 790 604C560 554 420 687 225 604Z";
const WAVE_PATH: &str = "M235 724C430 789 575 644 790 712M235 784C430 849 575 704 790 772";

/// The two established Bluefin app appearances; payloads do not change with it.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QrAppearance {
    /// Light canvas, navy QR cells, and lavender waves.
    #[default]
    Light,
    /// Navy canvas, light fin, and lavender waves.
    Dark,
}

/// A positive QR symbol composed with Bluefin's original fin silhouette.
///
/// The appearance changes presentation only. Every data bit and function
/// pattern stays intact inside the original fin. The finder/format corners
/// retain light locator clearance; ornament may fill the remaining perimeter.
/// Both appearances use navy on light gray; lavender appears only in the waves.
#[derive(Clone, Debug)]
pub struct QrTheme {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub accent: [u8; 3],
    pub module_pixels: u32,
    /// Branded art accepts 1 through 16 light modules at the locator corners,
    /// without a complete quiet zone. Unbranded themes use this width for their
    /// full quiet zone and require at least four modules. Zero is invalid.
    pub quiet_zone_modules: u32,
    pub bluefin_branding: bool,
    pub appearance: QrAppearance,
}

impl QrTheme {
    /// Compatibility default, using the light Bluefin appearance.
    pub fn bluefin() -> Self {
        Self::bluefin_light()
    }

    /// The three official Bluefin colors on a light canvas.
    /// The selected art profile uses one module of light locator clearance.
    pub fn bluefin_light() -> Self {
        Self {
            foreground: BLUEFIN_INK,
            background: BLUEFIN_MARK_PAPER,
            accent: BLUEFIN_LAVENDER,
            module_pixels: 6,
            quiet_zone_modules: 1,
            bluefin_branding: true,
            appearance: QrAppearance::Light,
        }
    }

    /// The three official Bluefin colors on a navy canvas, with a positive QR.
    pub fn bluefin_dark() -> Self {
        Self {
            background: BLUEFIN_INK,
            appearance: QrAppearance::Dark,
            ..Self::bluefin_light()
        }
    }

    /// Select an appearance without changing or reissuing the encoded payload.
    pub fn for_appearance(appearance: QrAppearance) -> Self {
        match appearance {
            QrAppearance::Light => Self::bluefin_light(),
            QrAppearance::Dark => Self::bluefin_dark(),
        }
    }

    fn symbol_paper(&self) -> [u8; 3] {
        if self.bluefin_branding {
            BLUEFIN_MARK_PAPER
        } else {
            self.background
        }
    }

    fn validate(&self) -> Result<()> {
        let light = luminance(self.symbol_paper());
        let dark = luminance(self.foreground);
        let branded_palette = self.foreground == BLUEFIN_INK
            && self.accent == BLUEFIN_LAVENDER
            && self.background
                == match self.appearance {
                    QrAppearance::Light => BLUEFIN_MARK_PAPER,
                    QrAppearance::Dark => BLUEFIN_INK,
                };
        // Only the exact official art profile may use locator-only clearance.
        // General QR themes retain the standard four-module quiet zone.
        let minimum_quiet_zone = if self.bluefin_branding && branded_palette {
            1
        } else {
            4
        };
        if self.quiet_zone_modules < minimum_quiet_zone
            || self.quiet_zone_modules > 16
            || !(3..=12).contains(&self.module_pixels)
            || light < 0.20
            || dark > 0.10
            || (light + 0.05) / (dark + 0.05) < 7.0
            || self.bluefin_branding && !branded_palette
        {
            return Err(Error::InvalidTheme);
        }
        Ok(())
    }
}

impl Default for QrTheme {
    fn default() -> Self {
        Self::bluefin()
    }
}

fn luminance(color: [u8; 3]) -> f64 {
    let linear = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color[0]) + 0.7152 * linear(color[1]) + 0.0722 * linear(color[2])
}

fn text_code(text: &str) -> Result<QrCode> {
    if text.is_empty() {
        return Err(Error::InvalidCode);
    }
    if text.len() > MAX_QR_TEXT_BYTES {
        return Err(Error::TooLarge);
    }
    QrCode::with_error_correction_level(text.as_bytes(), EcLevel::H).map_err(|_| Error::TooLarge)
}

fn code(invite: &ConnectInvite) -> Result<QrCode> {
    // Ungrouped ASCII gives QR alphanumeric mode more room. The capsule,
    // checksum and capability are identical to the human grouped code.
    text_code(&invite.to_code()?.replace('-', ""))
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// Deterministic SVG without external resources, scripts or payload metadata.
/// Invitation images carry secrets and require the same custody as the code.
pub fn qr_svg(invite: &ConnectInvite, theme: &QrTheme) -> Result<String> {
    render_svg(&code(invite)?, theme)
}

pub fn qr_svg_for_web(
    invite: &ConnectInvite,
    base: &crate::launch::WebLaunchBase,
    theme: &QrTheme,
) -> Result<String> {
    qr_svg_for_text(&base.invitation_url(invite)?, theme)
}

/// Render an exact UTF-8 payload, such as a server-issued passkey URL.
///
/// This function renders only; it does not validate, redeem or grant authority
/// to the payload. The bound is checked before QR encoding.
pub fn qr_svg_for_text(text: &str, theme: &QrTheme) -> Result<String> {
    QrRenderer::new(text)?.svg(theme)
}

pub fn qr_png(invite: &ConnectInvite, theme: &QrTheme) -> Result<Vec<u8>> {
    render_png(&code(invite)?, theme)
}

pub fn qr_png_for_web(
    invite: &ConnectInvite,
    base: &crate::launch::WebLaunchBase,
    theme: &QrTheme,
) -> Result<Vec<u8>> {
    qr_png_for_text(&base.invitation_url(invite)?, theme)
}

/// Lossless PNG of the exact text, with the same symbol geometry as SVG.
pub fn qr_png_for_text(text: &str, theme: &QrTheme) -> Result<Vec<u8>> {
    QrRenderer::new(text)?.png(theme)
}

/// Native vector instructions for the established Bluefin QR artwork.
///
/// Version 1 uses the original fin and wave paths in the declared view box.
/// Module coordinates are integers relative to origin, scaled by step.
/// Rounded modules and decoration have a radius of 0.32 module units. Clip only
/// decorations to the fin; payload modules retain their full locator clearance.
/// This carries the encoded capability and needs the same custody as its image.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QrVectorPlan {
    pub version: u8,
    pub view_box: [f64; 4],
    pub origin: [f64; 2],
    pub step: f64,
    pub decorations: Vec<[i32; 2]>,
    pub square_modules: Vec<[i32; 2]>,
    pub rounded_modules: Vec<[i32; 2]>,
    pub background: [u8; 3],
    pub paper: [u8; 3],
    pub ink: [u8; 3],
    pub accent: [u8; 3],
}

/// A locally encoded payload reusable for appearance and image exports.
///
/// This owns only the encoded matrix, does not perform network requests, and
/// must retain the same private, expiring custody as the original invitation.
pub struct QrRenderer {
    code: QrCode,
}

impl QrRenderer {
    /// Encode a bounded exact payload once; no capability is issued or redeemed.
    pub fn new(text: &str) -> Result<Self> {
        Ok(Self {
            code: text_code(text)?,
        })
    }

    /// Render compact self-contained vector artwork for this same payload.
    pub fn svg(&self, theme: &QrTheme) -> Result<String> {
        render_svg(&self.code, theme)
    }

    /// Render a lossless three-color PNG for this same payload.
    pub fn png(&self, theme: &QrTheme) -> Result<Vec<u8>> {
        render_png(&self.code, theme)
    }

    /// Return the same branded geometry for resolution-independent native drawing.
    /// General unbranded themes are not part of this versioned artwork contract.
    pub fn vector(&self, theme: &QrTheme) -> Result<QrVectorPlan> {
        render_vector(&self.code, theme)
    }
}

#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

impl Point {
    const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

struct BrandMark {
    fin: Vec<Point>,
    waves: [Vec<Point>; 2],
}

impl BrandMark {
    fn new() -> Self {
        let mut fin = vec![Point::new(225.0, 604.0)];
        append_curve(
            &mut fin,
            Point::new(388.0, 534.0),
            Point::new(410.0, 344.0),
            Point::new(620.0, 239.0),
        );
        append_curve(
            &mut fin,
            Point::new(580.0, 399.0),
            Point::new(670.0, 554.0),
            Point::new(790.0, 604.0),
        );
        append_curve(
            &mut fin,
            Point::new(560.0, 554.0),
            Point::new(420.0, 687.0),
            Point::new(225.0, 604.0),
        );
        let waves = [724.0, 784.0].map(|baseline| {
            let mut wave = vec![Point::new(235.0, baseline)];
            append_curve(
                &mut wave,
                Point::new(430.0, baseline + 65.0),
                Point::new(575.0, baseline - 80.0),
                Point::new(790.0, baseline - 12.0),
            );
            wave
        });
        Self { fin, waves }
    }

    #[cfg(test)]
    fn fin_at(&self, p: Point) -> bool {
        let mut inside = false;
        for edge in self.fin.windows(2) {
            let [a, b] = [edge[0], edge[1]];
            if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                inside = !inside;
            }
        }
        inside
    }

    #[cfg(test)]
    fn wave_at(&self, p: Point) -> bool {
        self.waves.iter().any(|wave| {
            wave.windows(2).any(|edge| {
                let [a, b] = [edge[0], edge[1]];
                let dx = b.x - a.x;
                let dy = b.y - a.y;
                let t =
                    (((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                (p.x - a.x - t * dx).powi(2) + (p.y - a.y - t * dy).powi(2) <= 100.0
            })
        })
    }

    #[cfg(test)]
    fn contains(&self, p: Point) -> bool {
        self.fin_at(p) || self.wave_at(p)
    }
}

fn append_curve(path: &mut Vec<Point>, b: Point, c: Point, d: Point) {
    let a = *path.last().expect("a curve starts at an existing point");
    for step in 1..=128 {
        let t = f64::from(step) / 128.0;
        let u = 1.0 - t;
        path.push(Point::new(
            u.powi(3) * a.x + 3.0 * u * u * t * b.x + 3.0 * u * t * t * c.x + t.powi(3) * d.x,
            u.powi(3) * a.y + 3.0 * u * u * t * b.y + 3.0 * u * t * t * c.y + t.powi(3) * d.y,
        ));
    }
}

// Use the encoder's own unfilled canvas as the authority for reserved cells.
// This includes version/format bits as well as every alignment pattern.
fn functional_patterns(qr: &QrCode) -> Canvas {
    let mut canvas = Canvas::new(qr.version(), qr.error_correction_level());
    canvas.draw_all_functional_patterns();
    canvas
}

#[derive(Clone, Copy)]
struct Cell {
    fill: [u8; 3],
    rounded: bool,
}

fn cell(qr: &QrCode, theme: &QrTheme, functions: &Canvas, x: usize, y: usize) -> Cell {
    let dark = qr[(x, y)] == Color::Dark;
    Cell {
        fill: if dark {
            theme.foreground
        } else {
            theme.symbol_paper()
        },
        rounded: theme.bluefin_branding
            && dark
            && functions.get(x as i16, y as i16) == Module::Empty,
    }
}

/// Raster coordinates are integral so saved PNG modules never get resampled.
struct Layout {
    side: u32,
    origin_x: i32,
    origin_y: i32,
    step: u32,
}

impl Layout {
    fn new(width: usize, theme: &QrTheme) -> Result<Self> {
        let modules = width as u64 + 2 * u64::from(theme.quiet_zone_modules);
        let symbol_pixels = modules * u64::from(theme.module_pixels);
        let side = if theme.bluefin_branding {
            (symbol_pixels * LOGO_SIDE).div_ceil(SYMBOL_SIDE)
        } else {
            symbol_pixels
        };
        // Check the complete allocation, not just the inscribed data square.
        if side > u64::from(MAX_IMAGE_SIDE) || side * side > MAX_IMAGE_PIXELS {
            return Err(Error::TooLarge);
        }
        let side = u32::try_from(side).map_err(|_| Error::TooLarge)?;
        let quiet = theme.quiet_zone_modules * theme.module_pixels;
        let (origin_x, origin_y) = if theme.bluefin_branding {
            (
                ((SYMBOL_LEFT - LOGO_LEFT) * f64::from(side) / LOGO_SIDE as f64).round() as i32
                    + quiet as i32,
                ((SYMBOL_TOP - LOGO_TOP) * f64::from(side) / LOGO_SIDE as f64).round() as i32
                    + quiet as i32,
            )
        } else {
            (quiet as i32, quiet as i32)
        };
        Ok(Self {
            side,
            origin_x,
            origin_y,
            step: theme.module_pixels,
        })
    }

    fn pixel_point(&self, p: Point) -> Point {
        let scale = f64::from(self.side) / LOGO_SIDE as f64;
        Point::new((p.x - LOGO_LEFT) * scale, (p.y - LOGO_TOP) * scale)
    }

    fn icon_point(&self, x: f64, y: f64) -> Point {
        let scale = LOGO_SIDE as f64 / f64::from(self.side);
        Point::new(LOGO_LEFT + x * scale, LOGO_TOP + y * scale)
    }
}

// Each row may contain several spans: the fin's concave lower edge is not a
// triangle, and must retain the exact original curve rather than a convex hull.
type FinRows = Vec<Vec<(u32, u32)>>;

fn fin_rows(mark: &BrandMark, layout: &Layout) -> FinRows {
    let mut rows = Vec::with_capacity(layout.side as usize);
    for y in 0..layout.side {
        let icon_y = layout.icon_point(0.0, f64::from(y) + 0.5).y;
        let mut crossings = Vec::new();
        for edge in mark.fin.windows(2) {
            let [a, b] = [edge[0], edge[1]];
            if (a.y > icon_y) != (b.y > icon_y) {
                crossings.push(a.x + (b.x - a.x) * (icon_y - a.y) / (b.y - a.y));
            }
        }
        crossings.sort_by(f64::total_cmp);
        let pixel_edge = |x: f64| {
            ((x - LOGO_LEFT) * f64::from(layout.side) / LOGO_SIDE as f64 - 0.5)
                .ceil()
                .clamp(0.0, f64::from(layout.side)) as u32
        };
        rows.push(
            crossings
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| (pixel_edge(pair[0]), pixel_edge(pair[1])))
                .filter(|(left, right)| left < right)
                .collect(),
        );
    }
    rows
}

fn intersects_fin(rows: &FinRows, x: i32, y: i32, step: u32) -> bool {
    let top = y.max(0) as usize;
    let bottom = (y + step as i32).max(0).min(rows.len() as i32) as usize;
    rows.get(top..bottom).is_some_and(|rows| {
        rows.iter().any(|row| {
            row.iter()
                .any(|&(left, right)| x < right as i32 && x + step as i32 > left as i32)
        })
    })
}

fn decorations(
    width: usize,
    theme: &QrTheme,
    layout: &Layout,
    rows: &FinRows,
    mut visit: impl FnMut(i32, i32),
) {
    let step = layout.step as i32;
    let q = theme.quiet_zone_modules as i32;
    let n = width as i32;
    let end = n + q;
    let x_start = (-layout.origin_x).div_euclid(step);
    let x_end = (layout.side as i32 - layout.origin_x + step - 1).div_euclid(step);
    let y_start = (-layout.origin_y).div_euclid(step);
    let y_end = (layout.side as i32 - layout.origin_y + step - 1).div_euclid(step);
    for y in y_start..y_end {
        for x in x_start..x_end {
            // Match the selected reference: preserve every actual data cell
            // and the three finder/format corner rectangles. Other perimeter
            // cells may carry the same fin-clipped reference ornament.
            let data = (0..n).contains(&x) && (0..n).contains(&y);
            let top_left = (-q..9).contains(&x) && (-q..9).contains(&y);
            let top_right = (n - 9..end).contains(&x) && (-q..9).contains(&y);
            let bottom_left = (-q..9).contains(&x) && (n - 9..end).contains(&y);
            if data || top_left || top_right || bottom_left {
                continue;
            }
            let px = layout.origin_x + x * step;
            let py = layout.origin_y + y * step;
            // Keep uncertain boundary cells for the vector clip. The one-pixel
            // margin covers curve intersections between raster sample centers.
            if !intersects_fin(rows, px - 1, py - 1, layout.step + 2) {
                continue;
            }
            if ornament_at(x, y) {
                visit(x, y);
            }
        }
    }
}

fn ornament_at(x: i32, y: i32) -> bool {
    // Match the selected reference's public, nonsemantic decoration exactly.
    // Hash only signed cell coordinates, never the invitation or its secret.
    let digest = Sha256::digest(format!("{x},{y}").as_bytes());
    u16::from_be_bytes([digest[0], digest[1]]) % 100 < 51
}

fn push_use(svg: &mut String, x: i32, y: i32) {
    // A shared rounded symbol keeps dense invitation SVGs small; no thousands
    // of duplicate corner paths or independent style attributes are emitted.
    write!(svg, "<use href=\"#dot\" x=\"{x}\" y=\"{y}\"/>").unwrap();
}

fn render_vector(qr: &QrCode, theme: &QrTheme) -> Result<QrVectorPlan> {
    theme.validate()?;
    if !theme.bluefin_branding {
        return Err(Error::InvalidTheme);
    }
    let layout = Layout::new(qr.width(), theme)?;
    let functions = functional_patterns(qr);
    let origin = layout.icon_point(f64::from(layout.origin_x), f64::from(layout.origin_y));
    let mut plan = QrVectorPlan {
        version: 1,
        view_box: [LOGO_LEFT, LOGO_TOP, LOGO_SIDE as f64, LOGO_SIDE as f64],
        origin: [origin.x, origin.y],
        step: f64::from(layout.step) * LOGO_SIDE as f64 / f64::from(layout.side),
        decorations: Vec::new(),
        square_modules: Vec::new(),
        rounded_modules: Vec::new(),
        background: theme.background,
        paper: theme.symbol_paper(),
        ink: theme.foreground,
        accent: theme.accent,
    };
    let mark = BrandMark::new();
    let rows = fin_rows(&mark, &layout);
    decorations(qr.width(), theme, &layout, &rows, |x, y| {
        plan.decorations.push([x, y]);
    });
    for y in 0..qr.width() {
        for x in 0..qr.width() {
            if qr[(x, y)] == Color::Light {
                continue;
            }
            let modules = if cell(qr, theme, &functions, x, y).rounded {
                &mut plan.rounded_modules
            } else {
                &mut plan.square_modules
            };
            modules.push([x as i32, y as i32]);
        }
    }
    Ok(plan)
}

fn render_svg(qr: &QrCode, theme: &QrTheme) -> Result<String> {
    theme.validate()?;
    let layout = Layout::new(qr.width(), theme)?;
    let functions = functional_patterns(qr);
    let mut svg = String::new();
    if theme.bluefin_branding {
        let origin = layout.icon_point(f64::from(layout.origin_x), f64::from(layout.origin_y));
        let step = f64::from(layout.step) * LOGO_SIDE as f64 / f64::from(layout.side);
        write!(svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{0}\" height=\"{0}\" viewBox=\"200 210 610 610\" role=\"img\" aria-label=\"Bluefin QR code\"><defs><rect id=\"dot\" width=\"1\" height=\"1\" rx=\"0.32\"/><clipPath id=\"fin\"><path d=\"{FIN_PATH}\"/></clipPath></defs><rect x=\"200\" y=\"210\" width=\"610\" height=\"610\" fill=\"{1}\"/><path d=\"{FIN_PATH}\" fill=\"{2}\"/><g clip-path=\"url(#fin)\"><g transform=\"translate({3:.8} {4:.8}) scale({step:.8})\" fill=\"{5}\">",
            layout.side, hex(theme.background), hex(theme.symbol_paper()),
            origin.x, origin.y, hex(theme.foreground),
        ).unwrap();
        let mark = BrandMark::new();
        let rows = fin_rows(&mark, &layout);
        let mut current_row = None;
        decorations(qr.width(), theme, &layout, &rows, |x, y| {
            // Share each row's y offset as well as the rounded unit dot. The
            // reference pattern stays exact without repeated style attributes.
            if current_row != Some(y) {
                if current_row.is_some() {
                    svg.push_str("</g>");
                }
                write!(svg, "<g transform=\"translate(0 {y})\">").unwrap();
                current_row = Some(y);
            }
            write!(svg, "<use href=\"#dot\" x=\"{x}\"/>").unwrap();
        });
        if current_row.is_some() {
            svg.push_str("</g>");
        }
        write!(
            svg,
            "</g></g><g transform=\"translate({0:.8} {1:.8}) scale({step:.8})\" fill=\"{2}\">",
            origin.x,
            origin.y,
            hex(theme.foreground),
        )
        .unwrap();
    } else {
        write!(svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{0}\" height=\"{0}\" viewBox=\"0 0 {0} {0}\" role=\"img\" aria-label=\"QR code\"><rect width=\"100%\" height=\"100%\" fill=\"{1}\"/><g transform=\"translate({2} {3}) scale({4})\" fill=\"{5}\">",
            layout.side, hex(theme.background), layout.origin_x, layout.origin_y,
            layout.step, hex(theme.foreground),
        ).unwrap();
    }
    let mut square_path = String::new();
    for y in 0..qr.width() {
        for x in 0..qr.width() {
            if qr[(x, y)] == Color::Light {
                continue;
            }
            if cell(qr, theme, &functions, x, y).rounded {
                push_use(&mut svg, x as i32, y as i32);
            } else {
                write!(square_path, "M{x} {y}h1v1h-1z").unwrap();
            }
        }
    }
    write!(
        svg,
        "<path d=\"{square_path}\" shape-rendering=\"crispEdges\"/></g>"
    )
    .unwrap();
    if theme.bluefin_branding {
        write!(svg,
            "<path d=\"{WAVE_PATH}\" fill=\"none\" stroke=\"{}\" stroke-width=\"20\" stroke-linecap=\"round\"/>",
            hex(theme.accent),
        ).unwrap();
    }
    svg.push_str("</svg>");
    if svg.len() > MAX_IMAGE_INPUT {
        return Err(Error::TooLarge);
    }
    Ok(svg)
}
fn rounded_pixel(px: u32, py: u32, scale: u32) -> bool {
    let x = (f64::from(px) + 0.5) / f64::from(scale);
    let y = (f64::from(py) + 0.5) / f64::from(scale);
    let dx = (0.32 - x).max(x - 0.68).max(0.0);
    let dy = (0.32 - y).max(y - 0.68).max(0.0);
    dx * dx + dy * dy <= 0.32 * 0.32
}

fn paint_cell(
    image: &mut RgbImage,
    x: i32,
    y: i32,
    scale: u32,
    cell: Cell,
    clip: Option<&FinRows>,
) {
    for dy in 0..scale {
        let py = y + dy as i32;
        if py < 0 || py >= image.height() as i32 {
            continue;
        }
        for dx in 0..scale {
            let px = x + dx as i32;
            if px < 0 || px >= image.width() as i32 || cell.rounded && !rounded_pixel(dx, dy, scale)
            {
                continue;
            }
            if clip.is_some_and(|rows| {
                !rows[py as usize]
                    .iter()
                    .any(|&(left, right)| left <= px as u32 && (px as u32) < right)
            }) {
                continue;
            }
            image.put_pixel(px as u32, py as u32, Rgb(cell.fill));
        }
    }
}

fn paint_waves(image: &mut RgbImage, mark: &BrandMark, layout: &Layout, color: [u8; 3]) {
    let radius = 10.0 * f64::from(layout.side) / LOGO_SIDE as f64;
    for wave in &mark.waves {
        for edge in wave.windows(2) {
            let [a, b] = [layout.pixel_point(edge[0]), layout.pixel_point(edge[1])];
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let left = (a.x.min(b.x) - radius).floor().max(0.0) as u32;
            let right = (a.x.max(b.x) + radius).ceil().min(f64::from(layout.side)) as u32;
            let top = (a.y.min(b.y) - radius).floor().max(0.0) as u32;
            let bottom = (a.y.max(b.y) + radius).ceil().min(f64::from(layout.side)) as u32;
            for y in top..bottom {
                for x in left..right {
                    let px = f64::from(x) + 0.5 - a.x;
                    let py = f64::from(y) + 0.5 - a.y;
                    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                    if (px - t * dx).powi(2) + (py - t * dy).powi(2) <= radius * radius {
                        image.put_pixel(x, y, Rgb(color));
                    }
                }
            }
        }
    }
}

fn render_png(qr: &QrCode, theme: &QrTheme) -> Result<Vec<u8>> {
    theme.validate()?;
    let layout = Layout::new(qr.width(), theme)?;
    let functions = functional_patterns(qr);
    let mut img = RgbImage::from_pixel(layout.side, layout.side, Rgb(theme.background));
    if theme.bluefin_branding {
        let mark = BrandMark::new();
        let rows = fin_rows(&mark, &layout);
        for (y, spans) in rows.iter().enumerate() {
            for &(left, right) in spans {
                for x in left..right {
                    img.put_pixel(x, y as u32, Rgb(theme.symbol_paper()));
                }
            }
        }
        decorations(qr.width(), theme, &layout, &rows, |x, y| {
            paint_cell(
                &mut img,
                layout.origin_x + x * layout.step as i32,
                layout.origin_y + y * layout.step as i32,
                layout.step,
                Cell {
                    fill: theme.foreground,
                    rounded: true,
                },
                Some(&rows),
            );
        });
        paint_waves(&mut img, &mark, &layout, theme.accent);
    }
    for y in 0..qr.width() {
        for x in 0..qr.width() {
            let styled = cell(qr, theme, &functions, x, y);
            if qr[(x, y)] == Color::Dark {
                paint_cell(
                    &mut img,
                    layout.origin_x + x as i32 * layout.step as i32,
                    layout.origin_y + y as i32 * layout.step as i32,
                    layout.step,
                    styled,
                    None,
                );
            }
        }
    }
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut bytes,
        image::codecs::png::CompressionType::Best,
        image::codecs::png::FilterType::Adaptive,
    )
    .write_image(
        img.as_raw(),
        img.width(),
        img.height(),
        image::ExtendedColorType::Rgb8,
    )
    .map_err(|_| Error::InvalidImage)?;
    if bytes.len() > MAX_IMAGE_INPUT {
        return Err(Error::TooLarge);
    }
    Ok(bytes)
}

/// Decode saved PNG/JPEG images and screenshots locally. Every detected valid
/// capsule must agree, so a screenshot cannot silently choose a different
/// account/server. Invalid/expired imports never require an external upload.
pub fn decode_qr_image(input: &[u8]) -> Result<ConnectInvite> {
    match decode_connect_qr_image(input)? {
        crate::ConnectCode::Invitation(invite) => Ok(*invite),
        crate::ConnectCode::DeviceRequest(_) => Err(Error::InvalidFields),
    }
}

/// Decode one invitation or untrusted device request with the same image/grid
/// bounds and ambiguity checks. An image containing both is always rejected.
pub fn decode_connect_qr_image(input: &[u8]) -> Result<crate::ConnectCode> {
    if input.is_empty() || input.len() > MAX_IMAGE_INPUT {
        return Err(Error::TooLarge);
    }
    let format = image::guess_format(input).map_err(|_| Error::InvalidImage)?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return Err(Error::InvalidImage);
    }
    let (width, height) = ImageReader::with_format(Cursor::new(input), format)
        .into_dimensions()
        .map_err(|_| Error::InvalidImage)?;
    if width == 0
        || height == 0
        || width > MAX_IMAGE_SIDE
        || height > MAX_IMAGE_SIDE
        || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
    {
        return Err(Error::TooLarge);
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let mut reader = ImageReader::with_format(Cursor::new(input), format);
    reader.limits(limits);
    let gray = reader.decode().map_err(|_| Error::InvalidImage)?.to_luma8();
    let Some(threshold) = otsu_threshold(&gray) else {
        return Err(Error::NoCode);
    };
    let mut found: Option<crate::ConnectCode> = None;
    let mut seen = std::collections::BTreeSet::new();
    let mut candidates = 0usize;
    let mut accept = |text: String| -> Result<()> {
        if !seen.insert(text.clone()) {
            return Ok(());
        }
        let invite = match crate::ConnectCode::parse(&text) {
            Ok(invite) => invite,
            Err(error) if looks_like_invitation(&text) => return Err(error),
            Err(_) => return Ok(()),
        };
        if let Some(old) = &found {
            if old != &invite {
                return Err(Error::AmbiguousImage);
            }
        } else {
            found = Some(invite);
        }
        Ok(())
    };
    let mut scan =
        |scan_width: u32, scan_height: u32, luminance: &dyn Fn(usize, usize) -> u8| -> Result<()> {
            for cutoff in [None, Some(threshold)] {
                let mut prepared = match cutoff {
                    None => rqrr::PreparedImage::prepare_from_greyscale(
                        scan_width as usize,
                        scan_height as usize,
                        luminance,
                    ),
                    Some(cutoff) => rqrr::PreparedImage::prepare_from_bitmap(
                        scan_width as usize,
                        scan_height as usize,
                        |x, y| luminance(x, y) <= cutoff,
                    ),
                };
                let grids = prepared.detect_grids();
                if grids.len() > MAX_GRIDS - candidates {
                    return Err(Error::TooLarge);
                }
                candidates += grids.len();
                for grid in grids {
                    let Ok((_, text)) = grid.decode() else {
                        continue;
                    };
                    accept(text)?;
                }
            }
            Ok(())
        };
    for scale in [1u32, 2] {
        let scan_width = width * scale;
        let scan_height = height * scale;
        // Small display captures need enough samples for the detector. Read
        // repeated source pixels directly instead of allocating a resized RGB
        // image. The same original side, pixel and aggregate grid limits apply.
        if scale == 2
            && (width > 1024
                || height > 1024
                || scan_width > MAX_IMAGE_SIDE
                || scan_height > MAX_IMAGE_SIDE
                || u64::from(scan_width) * u64::from(scan_height) > MAX_IMAGE_PIXELS)
        {
            continue;
        }
        scan(scan_width, scan_height, &|x, y| {
            gray.get_pixel(x as u32 / scale, y as u32 / scale).0[0]
        })?;
    }
    // Give dense square display captures a detector view of only the known
    // symbol envelope, with virtual light padding. Every source sample is
    // unchanged; no RGB crop or resized image is allocated.
    // Scan all four orientations even after a success, using the same aggregate
    // grid budget and payload set as the complete-image preparations above.
    if width == height && width <= 1024 {
        const PADDING: u32 = 16;
        let left = ((SYMBOL_LEFT - LOGO_LEFT) * f64::from(width) / LOGO_SIDE as f64).round() as u32;
        let top = ((SYMBOL_TOP - LOGO_TOP) * f64::from(height) / LOGO_SIDE as f64).round() as u32;
        let side = (u64::from(width) * SYMBOL_SIDE).div_ceil(LOGO_SIDE) as u32;
        let scan_side = (side + 2 * PADDING) * 2;
        if left + side <= width
            && top + side <= height
            && scan_side <= MAX_IMAGE_SIDE
            && u64::from(scan_side) * u64::from(scan_side) <= MAX_IMAGE_PIXELS
        {
            for rotation in 0..4 {
                scan(scan_side, scan_side, &|x, y| {
                    let x = x as u32 / 2;
                    let y = y as u32 / 2;
                    if x < PADDING || y < PADDING || x >= PADDING + side || y >= PADDING + side {
                        return u8::MAX;
                    }
                    let x = left + x - PADDING;
                    let y = top + y - PADDING;
                    let (x, y) = match rotation {
                        0 => (x, y),
                        1 => (width - 1 - y, x),
                        2 => (width - 1 - x, height - 1 - y),
                        _ => (y, height - 1 - x),
                    };
                    gray.get_pixel(x, y).0[0]
                })?;
            }
        }
    }
    drop(scan);
    // The official default artwork has an exact square placement even when
    // a small display loses finder grouping or yields a skewed perspective.
    // General images and custom themes still use the full detector above.
    // Try every legal version against the canonical six-pixel/one-module
    // layout; a hypothetical layout beyond renderer limits is not an error
    // in this input. No payload or format bit is supplied by this geometry.
    if width == height && width <= 1024 {
        let theme = QrTheme::bluefin();
        for version in 1..=40 {
            let size = 17 + 4 * version as usize;
            let Ok(layout) = Layout::new(size, &theme) else {
                continue;
            };
            let data_side = size as u32 * layout.step;
            if layout.origin_x < 0
                || layout.origin_y < 0
                || layout.origin_x as u32 + data_side > layout.side
                || layout.origin_y as u32 + data_side > layout.side
            {
                continue;
            }
            let mut functions = Canvas::new(qrcode::types::Version::Normal(version), EcLevel::H);
            functions.draw_all_functional_patterns();
            for rotation in 0..4 {
                let sample = |x: usize, y: usize| {
                    // Pixel edges scale directly. floor selects the nearest
                    // displayed pixel center without a half-pixel shift.
                    let x = ((f64::from(layout.origin_x)
                        + (x as f64 + 0.5) * f64::from(layout.step))
                        * f64::from(width)
                        / f64::from(layout.side))
                    .floor() as u32;
                    let y = ((f64::from(layout.origin_y)
                        + (y as f64 + 0.5) * f64::from(layout.step))
                        * f64::from(height)
                        / f64::from(layout.side))
                    .floor() as u32;
                    let (x, y) = match rotation {
                        0 => (x, y),
                        1 => (width - 1 - y, x),
                        2 => (width - 1 - x, height - 1 - y),
                        _ => (y, height - 1 - x),
                    };
                    gray.get_pixel(x, y).0[0]
                };
                let Some(cutoff) = branded_function_cutoff(size, &functions, &sample) else {
                    continue;
                };
                // A matched layout is another detected grid, even if decode
                // fails or repeats a previously accepted invitation.
                if candidates == MAX_GRIDS {
                    return Err(Error::TooLarge);
                }
                candidates += 1;
                let grid = rqrr::SimpleGrid::from_func(size, |x, y| sample(x, y) <= cutoff);
                if let Ok((_, text)) = rqrr::Grid::new(grid).decode() {
                    accept(text)?;
                }
            }
        }
    }
    drop(accept);
    found.ok_or(Error::NoCode)
}

// A candidate must preserve every known function cell under one observed
// contrast split. Canvas includes both encoded-version copies and alignment
// patterns. Its format fields are placeholders, so exclude exactly those
// positions while retaining the fixed dark module at (8, size - 8).
// The sampled bits themselves are never replaced or repaired.
fn branded_function_cutoff(
    size: usize,
    functions: &Canvas,
    sample: &dyn Fn(usize, usize) -> u8,
) -> Option<u8> {
    let mut dark_max = 0u8;
    let mut light_min = u8::MAX;
    let mut dark_seen = false;
    let mut light_seen = false;
    for y in 0..size {
        for x in 0..size {
            let format = (y == 8 && (x <= 5 || x == 7 || x == 8 || x >= size - 8))
                || (x == 8 && (y <= 5 || y == 7 || y == 8 || y >= size - 7));
            if format {
                continue;
            }
            let module = functions.get(x as i16, y as i16);
            if module == Module::Empty {
                continue;
            }
            let value = sample(x, y);
            if module.is_dark() {
                dark_max = dark_max.max(value);
                dark_seen = true;
            } else {
                light_min = light_min.min(value);
                light_seen = true;
            }
            if dark_max >= light_min {
                return None;
            }
        }
    }
    (dark_seen && light_seen).then_some(((u16::from(dark_max) + u16::from(light_min)) / 2) as u8)
}

// Global separation complements the existing adaptive detector for clean
// screenshots and the two light colors in the dark Bluefin artwork.
fn otsu_threshold(gray: &image::GrayImage) -> Option<u8> {
    let mut histogram = [0u64; 256];
    for pixel in gray.pixels() {
        histogram[pixel.0[0] as usize] += 1;
    }
    let total = u64::from(gray.width()) * u64::from(gray.height());
    let sum: u64 = histogram
        .iter()
        .enumerate()
        .map(|(value, count)| value as u64 * count)
        .sum();
    let mut dark_count = 0u64;
    let mut dark_sum = 0u64;
    let mut best_score = -1.0;
    let mut threshold = None;
    for (value, count) in histogram.iter().copied().enumerate() {
        dark_count += count;
        dark_sum += value as u64 * count;
        if dark_count == 0 {
            continue;
        }
        let light_count = total - dark_count;
        if light_count == 0 {
            break;
        }
        let difference =
            dark_sum as f64 / dark_count as f64 - (sum - dark_sum) as f64 / light_count as f64;
        let score = dark_count as f64 * light_count as f64 * difference * difference;
        if score > best_score {
            best_score = score;
            threshold = Some(value as u8);
        }
    }
    threshold
}

pub fn decode_qr_image_at(input: &[u8], now_unix_ms: u64) -> Result<ConnectInvite> {
    let invite = decode_qr_image(input)?;
    invite.validate_at(now_unix_ms)?;
    Ok(invite)
}

fn looks_like_invitation(text: &str) -> bool {
    if crate::DeviceApprovalRequest::looks_like(text) {
        return true;
    }
    let text = text.trim_ascii().to_ascii_lowercase();
    text.starts_with("mesh-connect://invite/")
        || text.starts_with("bluefin://connect/")
        || (text.starts_with("https://") && text.contains("#bluefin-connect="))
        || (text.starts_with("mc") && text.as_bytes().get(2).is_some_and(u8::is_ascii_digit))
}

#[cfg(test)]
mod brand_tests {
    use super::*;
    use qrcode::Version;

    #[test]
    fn every_version_keeps_function_patterns_data_bits_and_symbol_envelope() {
        let mark = BrandMark::new();
        for theme in [QrTheme::bluefin_light(), QrTheme::bluefin_dark()] {
            for version in 1..=40 {
                let qr =
                    QrCode::with_version(b"Bluefin", Version::Normal(version), EcLevel::H).unwrap();
                let functions = functional_patterns(&qr);
                for y in 0..qr.width() {
                    for x in 0..qr.width() {
                        let styled = cell(&qr, &theme, &functions, x, y);
                        let dark = qr[(x, y)] == Color::Dark;
                        assert_eq!(
                            luminance(styled.fill) < 0.2,
                            dark,
                            "version {version}: data state changed at ({x},{y})"
                        );
                        if functions.get(x as i16, y as i16) != Module::Empty {
                            assert!(
                                !styled.rounded,
                                "version {version}: function corners changed"
                            );
                            assert_eq!(
                                styled.fill,
                                if dark {
                                    theme.foreground
                                } else {
                                    theme.symbol_paper()
                                },
                                "version {version}: function color changed at ({x},{y})"
                            );
                        }
                    }
                }
                for quiet_zone_modules in [1, 4, 16] {
                    let small = QrTheme {
                        module_pixels: 3,
                        quiet_zone_modules,
                        ..theme.clone()
                    };
                    let layout = Layout::new(qr.width(), &small).unwrap();
                    let q = small.quiet_zone_modules * layout.step;
                    let left = layout.origin_x - q as i32;
                    let top = layout.origin_y - q as i32;
                    let side = (qr.width() as u32 + 2 * small.quiet_zone_modules) * layout.step;
                    assert!(left >= 0 && top >= 0);
                    assert!(
                        left as u32 + side <= layout.side && top as u32 + side <= layout.side,
                        "version {version}: symbol envelope escaped image"
                    );
                    for x in [left, left + side as i32 - 1] {
                        for y in [top, top + side as i32 - 1] {
                            assert!(
                                mark.fin_at(
                                    layout.icon_point(f64::from(x) + 0.5, f64::from(y) + 0.5,)
                                ),
                                "version {version}: symbol envelope escaped the original fin"
                            );
                        }
                    }
                }
                if version >= 7 {
                    assert_ne!(functions.get(qr.width() as i16 - 11, 0), Module::Empty);
                    assert_ne!(functions.get(0, qr.width() as i16 - 11), Module::Empty);
                }
            }
        }
    }

    #[test]
    fn silhouette_and_locator_clearance_use_only_the_three_appearance_colors() {
        let qr = text_code("https://bluefin.test/").unwrap();
        let mark = BrandMark::new();
        for theme in [QrTheme::bluefin_light(), QrTheme::bluefin_dark()] {
            let bytes = render_png(&qr, &theme).unwrap();
            let image = image::load_from_memory(&bytes).unwrap().to_rgb8();
            let layout = Layout::new(qr.width(), &theme).unwrap();
            let q = theme.quiet_zone_modules * layout.step;
            let left = layout.origin_x as u32 - q;
            let top = layout.origin_y as u32 - q;
            let end_x = layout.origin_x as u32 + qr.width() as u32 * layout.step + q;
            let end_y = layout.origin_y as u32 + qr.width() as u32 * layout.step + q;
            let corner_right = layout.origin_x as u32 + 9 * layout.step;
            let corner_bottom = layout.origin_y as u32 + 9 * layout.step;
            let far_corner_x = layout.origin_x as u32 + (qr.width() as u32 - 9) * layout.step;
            let far_corner_y = layout.origin_y as u32 + (qr.width() as u32 - 9) * layout.step;
            let allowed = [BLUEFIN_INK, BLUEFIN_MARK_PAPER, BLUEFIN_LAVENDER];
            let mut colors = std::collections::BTreeSet::new();
            let mut decorated_perimeter = false;
            for (x, y, pixel) in image.enumerate_pixels() {
                colors.insert(pixel.0);
                assert!(allowed.contains(&pixel.0));
                if pixel.0 == BLUEFIN_LAVENDER {
                    assert!(
                        mark.wave_at(layout.icon_point(f64::from(x) + 0.5, f64::from(y) + 0.5)),
                        "lavender escaped the original waves"
                    );
                }
                if left <= x
                    && x < end_x
                    && top <= y
                    && y < end_y
                    && (x < layout.origin_x as u32
                        || x >= end_x - q
                        || y < layout.origin_y as u32
                        || y >= end_y - q)
                {
                    let top_left = x < corner_right && y < corner_bottom;
                    let top_right = x >= far_corner_x && y < corner_bottom;
                    let bottom_left = x < corner_right && y >= far_corner_y;
                    if top_left || top_right || bottom_left {
                        assert_eq!(
                            pixel.0, BLUEFIN_MARK_PAPER,
                            "locator clearance was decorated or inverted"
                        );
                    } else {
                        assert!(
                            pixel.0 == BLUEFIN_MARK_PAPER || pixel.0 == BLUEFIN_INK,
                            "perimeter used a non-QR color"
                        );
                        decorated_perimeter |= pixel.0 == BLUEFIN_INK;
                    }
                }
                if x % 13 == 0
                    && y % 13 == 0
                    && !mark.contains(layout.icon_point(f64::from(x) + 0.5, f64::from(y) + 0.5))
                {
                    assert_eq!(
                        pixel.0, theme.background,
                        "art escaped the original silhouette"
                    );
                }
            }
            assert!(
                decorated_perimeter,
                "branded ornament must interrupt the clear perimeter"
            );
            assert_eq!(
                colors.len(),
                3,
                "only the three actual app colors are permitted"
            );
            assert!(!colors.contains(&[255, 255, 255]));
            assert!(!colors.contains(&[0, 0, 0]));
        }
    }

    #[test]
    fn complete_output_bounds_are_checked_before_allocating_pixels() {
        let theme = QrTheme {
            module_pixels: 12,
            ..QrTheme::bluefin()
        };
        assert!(matches!(Layout::new(177, &theme), Err(Error::TooLarge)));
        let qr = QrCode::with_version(b"Bluefin", Version::Normal(40), EcLevel::H).unwrap();
        assert!(matches!(render_png(&qr, &theme), Err(Error::TooLarge)));
        assert!(matches!(render_svg(&qr, &theme), Err(Error::TooLarge)));
        assert_eq!(
            serde_json::from_str::<QrAppearance>("\"dark\"").unwrap(),
            QrAppearance::Dark
        );
        assert!(serde_json::from_str::<QrAppearance>("\"unknown\"").is_err());
        let mut nonbrand_accent = QrTheme::bluefin_dark();
        nonbrand_accent.accent = [45, 55, 65];
        assert!(matches!(
            nonbrand_accent.validate(),
            Err(Error::InvalidTheme)
        ));
    }

    #[test]
    fn locator_clearance_requires_the_exact_official_branded_profile() {
        for base in [QrTheme::bluefin_light(), QrTheme::bluefin_dark()] {
            assert_eq!(base.quiet_zone_modules, 1);
            for quiet_zone_modules in [0, 1, 3, 4, 16, 17] {
                let branded = QrTheme {
                    quiet_zone_modules,
                    ..base.clone()
                };
                assert_eq!(
                    branded.validate().is_ok(),
                    (1..=16).contains(&quiet_zone_modules),
                    "official locator clearance {quiet_zone_modules}"
                );
                let unbranded = QrTheme {
                    bluefin_branding: false,
                    background: BLUEFIN_MARK_PAPER,
                    ..branded.clone()
                };
                assert_eq!(
                    unbranded.validate().is_ok(),
                    (4..=16).contains(&quiet_zone_modules),
                    "unbranded clearance {quiet_zone_modules}"
                );
            }
            let wrong_palette = QrTheme {
                foreground: [0, 0, 0],
                ..base
            };
            assert!(matches!(wrong_palette.validate(), Err(Error::InvalidTheme)));
        }
    }

    #[test]
    fn reference_ornament_contains_no_finder_pattern() {
        // The largest QR version and quiet zone at the smallest admitted module
        // size cover every signed coordinate used by smaller rendered symbols.
        let theme = QrTheme {
            module_pixels: 3,
            quiet_zone_modules: 16,
            ..QrTheme::bluefin()
        };
        let layout = Layout::new(177, &theme).unwrap();
        let step = layout.step as i32;
        let left = (-layout.origin_x).div_euclid(step) - 7;
        let top = (-layout.origin_y).div_euclid(step) - 7;
        let right = (layout.side as i32 - layout.origin_x + step - 1).div_euclid(step) + 7;
        let bottom = (layout.side as i32 - layout.origin_y + step - 1).div_euclid(step) + 7;
        let cells: Vec<Vec<bool>> = (top..bottom)
            .map(|y| (left..right).map(|x| ornament_at(x, y)).collect())
            .collect();
        for y in 0..cells.len() - 6 {
            for x in 0..cells[0].len() - 6 {
                let finder = (0usize..7).all(|dy| {
                    (0usize..7).all(|dx| {
                        let radius = dx.abs_diff(3).max(dy.abs_diff(3));
                        cells[y + dy][x + dx] == (radius == 3 || radius <= 1)
                    })
                });
                assert!(!finder, "decorative finder at ({x},{y})");
            }
        }
    }
}
