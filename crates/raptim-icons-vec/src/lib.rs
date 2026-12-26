//! Zero-`resvg` compile-time vector icon table and `cpui-render` renderer for Raptim's
//! [`SystemAction`] icons.
//!
//! All 42 SVG assets under `ui/icons/system/*.svg` are parsed and lowered at build time (in
//! `build.rs`, pure `std`) into a compact static table of [`PathCmd`] commands in SVG viewBox
//! coordinates (`[-5.0..29.0]`), paired with each icon's rounded-square badge RGB color.

use std::cell::RefCell;
use std::f32::consts::TAU;

use cpui_render::{
    Color, FillRule, Frame, LineCap, LineJoin, Path, Rect, StrokeStyle, VectorRasterizer,
};
use raptim_core::model::SystemAction;

/// Minimum X/Y coordinate of the shared SVG viewBox (`viewBox="-5 -5 34 34"`).
pub const VIEWBOX_MIN: f32 = -5.0;
/// Width and height of the shared SVG viewBox (`viewBox="-5 -5 34 34"`).
pub const VIEWBOX_SIZE: f32 = 34.0;
/// Rounded-square badge corner radius in SVG viewBox units (`rx="7"`).
pub const BADGE_RADIUS_VB: f32 = 7.0;
/// Foreground stroke width in SVG viewBox units (`stroke-width="2"`).
pub const STROKE_WIDTH_VB: f32 = 2.0;

/// Lowered 2D path command in SVG viewBox coordinates (`[-5.0..29.0]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCmd {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    CubicTo(f32, f32, f32, f32, f32, f32),
    Close,
}

/// Static vector icon geometry and rounded-square badge RGB color for a [`SystemAction`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VectorIcon {
    pub badge_rgb: [u8; 3],
    ops: &'static [u8],
    coords: &'static [i16],
}

/// Decoded iterator over a [`VectorIcon`]'s fixed-point command stream.
#[derive(Clone, Debug)]
pub struct PathCmdIter {
    ops: &'static [u8],
    coords: &'static [i16],
    op_idx: usize,
    coord_idx: usize,
}

impl Iterator for PathCmdIter {
    type Item = PathCmd;

    fn next(&mut self) -> Option<Self::Item> {
        let &op = self.ops.get(self.op_idx)?;
        self.op_idx += 1;
        let decode = |v: i16| f32::from(v) / COORD_SCALE;
        let cmd = match op {
            0 => {
                let x = decode(self.coords[self.coord_idx]);
                let y = decode(self.coords[self.coord_idx + 1]);
                self.coord_idx += 2;
                PathCmd::MoveTo(x, y)
            }
            1 => {
                let x = decode(self.coords[self.coord_idx]);
                let y = decode(self.coords[self.coord_idx + 1]);
                self.coord_idx += 2;
                PathCmd::LineTo(x, y)
            }
            2 => {
                let c = &self.coords[self.coord_idx..self.coord_idx + 6];
                self.coord_idx += 6;
                PathCmd::CubicTo(
                    decode(c[0]),
                    decode(c[1]),
                    decode(c[2]),
                    decode(c[3]),
                    decode(c[4]),
                    decode(c[5]),
                )
            }
            _ => PathCmd::Close,
        };
        Some(cmd)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.ops.len() - self.op_idx;
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for PathCmdIter {}

impl VectorIcon {
    /// Returns the opaque [`Color`] of the icon's rounded-square badge.
    #[must_use]
    pub const fn badge_color(self) -> Color {
        let [r, g, b] = self.badge_rgb;
        Color::hex(((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    /// Returns an iterator over the decoded [`PathCmd`] commands in SVG viewBox coordinates.
    #[must_use]
    pub const fn cmds(self) -> PathCmdIter {
        PathCmdIter {
            ops: self.ops,
            coords: self.coords,
            op_idx: 0,
            coord_idx: 0,
        }
    }

    /// Returns the number of path commands in this icon.
    #[must_use]
    pub const fn len(self) -> usize {
        self.ops.len()
    }

    /// Returns `true` if this icon has no path commands.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.ops.is_empty()
    }
}

include!(concat!(env!("OUT_DIR"), "/system_icons_data.rs"));

/// Returns the static vector icon definition for `action`.
#[must_use]
pub fn vector_icon(action: SystemAction) -> VectorIcon {
    let (badge_rgb, op_start, op_end, coord_start) = ICON_META[icon_index(action)];
    VectorIcon {
        badge_rgb,
        ops: &ALL_OPS[usize::from(op_start)..usize::from(op_end)],
        coords: &ALL_COORDS[usize::from(coord_start)..],
    }
}

/// Returns the centered square region inside `bounds` where the icon badge and strokes are drawn.
///
/// Returns `None` when `bounds` has non-positive or non-finite dimensions.
#[must_use]
pub fn icon_square(bounds: Rect) -> Option<Rect> {
    if !bounds.x.is_finite()
        || !bounds.y.is_finite()
        || !bounds.w.is_finite()
        || !bounds.h.is_finite()
    {
        return None;
    }
    let edge = bounds.w.min(bounds.h);
    if edge <= 0.0 {
        return None;
    }
    let x = bounds.x + (bounds.w - edge) * 0.5;
    let y = bounds.y + (bounds.h - edge) * 0.5;
    Some(Rect::new(x, y, edge, edge))
}

/// Returns the rounded-square badge corner radius (`7/34 * edge`) for `bounds`.
#[must_use]
pub fn icon_badge_radius(bounds: Rect) -> f32 {
    icon_square(bounds).map_or(0.0, |sq| BADGE_RADIUS_VB / VIEWBOX_SIZE * sq.w)
}

/// Returns the foreground stroke style (`stroke_width = 2/34 * edge`, round cap & join) for
/// `bounds`.
#[must_use]
pub fn icon_stroke_style(bounds: Rect) -> StrokeStyle<'static> {
    let width = icon_square(bounds).map_or(0.0, |sq| STROKE_WIDTH_VB / VIEWBOX_SIZE * sq.w);
    StrokeStyle::new(width)
        .cap(LineCap::Round)
        .join(LineJoin::Round)
}

/// Clears `path` and writes the transformed foreground vector path for `action` scaled from
/// viewBox `[-5..29]` into `bounds`.
pub fn write_icon_path(action: SystemAction, bounds: Rect, path: &mut Path) {
    path.clear();
    let Some(square) = icon_square(bounds) else {
        return;
    };
    let scale = square.w / VIEWBOX_SIZE;
    let map_x = |vx: f32| square.x + (vx - VIEWBOX_MIN) * scale;
    let map_y = |vy: f32| square.y + (vy - VIEWBOX_MIN) * scale;

    for cmd in vector_icon(action).cmds() {
        match cmd {
            PathCmd::MoveTo(x, y) => {
                path.move_to(map_x(x), map_y(y));
            }
            PathCmd::LineTo(x, y) => {
                path.line_to(map_x(x), map_y(y));
            }
            PathCmd::CubicTo(x1, y1, x2, y2, x, y) => {
                path.cubic_to(
                    map_x(x1),
                    map_y(y1),
                    map_x(x2),
                    map_y(y2),
                    map_x(x),
                    map_y(y),
                );
            }
            PathCmd::Close => {
                path.close();
            }
        }
    }
}

/// Builds a new [`Path`] containing the foreground vector strokes for `action` scaled from
/// viewBox `[-5..29]` into `bounds`.
#[must_use]
pub fn build_icon_path(action: SystemAction, bounds: Rect) -> Path {
    let mut path = Path::new();
    write_icon_path(action, bounds, &mut path);
    path
}

thread_local! {
    static PATH_SCRATCH: RefCell<Path> = const { RefCell::new(Path::new()) };
}

/// Paints the rounded-square badge and white foreground strokes for `action` into `frame` within
/// `bounds`.
pub fn paint_system_icon(action: SystemAction, frame: &mut Frame<'_>, bounds: Rect) {
    let Some(square) = icon_square(bounds) else {
        return;
    };
    let icon = vector_icon(action);
    let scale = square.w / VIEWBOX_SIZE;
    let radius = BADGE_RADIUS_VB * scale;
    let stroke_style = StrokeStyle::new(STROKE_WIDTH_VB * scale)
        .cap(LineCap::Round)
        .join(LineJoin::Round);

    frame.rounded(square, radius, icon.badge_color());

    PATH_SCRATCH.with(|scratch| {
        let mut path = scratch.borrow_mut();
        write_icon_path(action, square, &mut path);
        frame.stroke_path(&path, stroke_style, Color::hex(0xFF_FFFF), square);
    });
}

/// Rasterizes `action` at `edge × edge` physical pixels into a non-premultiplied RGBA8 buffer
/// (`(width, height, rgba)`), suitable for `cpui::Bitmap::from_rgba` or `DecodedRgba`.
#[must_use]
pub fn rasterize_rgba(action: SystemAction, edge: u32) -> (u32, u32, Vec<u8>) {
    render_offscreen_rgba(edge, |frame, bounds| {
        paint_system_icon(action, frame, bounds);
    })
}

fn color_from_rgb([r, g, b]: [u8; 3]) -> Color {
    Color::hex(((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
}

fn render_offscreen_rgba(
    edge: u32,
    mut draw: impl FnMut(&mut Frame<'_>, Rect),
) -> (u32, u32, Vec<u8>) {
    if edge == 0 {
        return (0, 0, Vec::new());
    }
    let side = edge as f32;
    let bounds = Rect::new(0.0, 0.0, side, side);
    let mut rasterizer = VectorRasterizer::new();
    let snapshot = rasterizer.draw_transparent(side, side, 1.0, |frame| draw(frame, bounds));

    let mut rgba = Vec::with_capacity(snapshot.pixels.len() * 4);
    for &argb in &snapshot.pixels {
        let [r, g, b, a] = unpremultiply_argb(argb);
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    (snapshot.width, snapshot.height, rgba)
}

/// Rasterizes the official Rust logo (`ui/icons/rust.svg`, `106×106` viewBox, CC BY 4.0) at
/// `edge × edge` physical pixels into a non-premultiplied RGBA8 buffer colorized with `rgb`,
/// with the 5 gear-mount holes punched cleanly to transparent alpha (`alpha = 0`) using
/// antialiased circular SDF edges.
#[must_use]
pub fn rasterize_rust_logo_rgba(edge: u32, rgb: [u8; 3]) -> (u32, u32, Vec<u8>) {
    if edge == 0 {
        return (0, 0, Vec::new());
    }
    let scale = edge as f32 / 106.0;
    let color = color_from_rgb(rgb);

    let (w, h, mut rgba) = render_offscreen_rgba(edge, |frame, bounds| {
        let mut path = Path::new();
        let center = (53.0 * scale, 53.0 * scale);

        // Gear ring (`<circle r="43" fill="none" stroke-width="9" />`).
        path.arc(center, 43.0 * scale, 0.0, TAU).close();
        frame.stroke_path(&path, StrokeStyle::new(9.0 * scale), color, bounds);

        // 32 gear cogs (`points="46,3 51,0 46,-3"`, `stroke-width="3"`, every 11.25 deg).
        path.clear();
        for i in 0..32 {
            let (sin, cos) = (i as f32 * 11.25_f32).to_radians().sin_cos();
            let rot = |x: f32, y: f32| {
                (
                    (53.0 + x * cos - y * sin) * scale,
                    (53.0 + x * sin + y * cos) * scale,
                )
            };
            let p0 = rot(46.0, 3.0);
            let p1 = rot(51.0, 0.0);
            let p2 = rot(46.0, -3.0);
            path.move_to(p0.0, p0.1)
                .line_to(p1.0, p1.1)
                .line_to(p2.0, p2.1)
                .close();
        }
        frame.fill_path(&path, FillRule::NonZero, color, bounds);
        frame.stroke_path(
            &path,
            StrokeStyle::new(3.0 * scale).join(LineJoin::Round),
            color,
            bounds,
        );

        // 5 inward mounts (`points="-7,-42 0,-35 7,-42"`, `stroke-width="6"`, every 72 deg).
        path.clear();
        for i in 0..5 {
            let (sin, cos) = (i as f32 * 72.0_f32).to_radians().sin_cos();
            let rot = |x: f32, y: f32| {
                (
                    (53.0 + x * cos - y * sin) * scale,
                    (53.0 + x * sin + y * cos) * scale,
                )
            };
            let p0 = rot(-7.0, -42.0);
            let p1 = rot(0.0, -35.0);
            let p2 = rot(7.0, -42.0);
            path.move_to(p0.0, p0.1)
                .line_to(p1.0, p1.1)
                .line_to(p2.0, p2.1)
                .close();
        }
        frame.fill_path(&path, FillRule::NonZero, color, bounds);
        frame.stroke_path(
            &path,
            StrokeStyle::new(6.0 * scale).join(LineJoin::Round),
            color,
            bounds,
        );

        // Letter "R" (`transform="translate(0.5, 0.5)"`, `stroke-width="1"`, `stroke-linejoin="round"`).
        path.clear();
        let rpt = |x: f32, y: f32| ((53.5 + x) * scale, (53.5 + y) * scale);
        // Inner counter of R.
        let (x, y) = rpt(-9.0, -15.0);
        path.move_to(x, y);
        let (x, y) = rpt(4.0, -15.0);
        path.line_to(x, y);
        let (c1x, c1y) = rpt(12.0, -15.0);
        let (c2x, c2y) = rpt(12.0, -7.0);
        let (x, y) = rpt(4.0, -7.0);
        path.cubic_to(c1x, c1y, c2x, c2y, x, y);
        let (x, y) = rpt(-9.0, -7.0);
        path.line_to(x, y);
        path.close();

        // Outer silhouette of R.
        let (x, y) = rpt(-40.0, 22.0);
        path.move_to(x, y);
        for &(vx, vy) in &[
            (0.0, 22.0),
            (0.0, 11.0),
            (-9.0, 11.0),
            (-9.0, 3.0),
            (1.0, 3.0),
        ] {
            let (px, py) = rpt(vx, vy);
            path.line_to(px, py);
        }
        let (c1x, c1y) = rpt(12.0, 3.0);
        let (c2x, c2y) = rpt(6.0, 22.0);
        let (x, y) = rpt(15.0, 22.0);
        path.cubic_to(c1x, c1y, c2x, c2y, x, y);
        for &(vx, vy) in &[(40.0, 22.0), (40.0, 3.0), (34.0, 3.0), (34.0, 5.0)] {
            let (px, py) = rpt(vx, vy);
            path.line_to(px, py);
        }
        let (c1x, c1y) = rpt(34.0, 13.0);
        let (c2x, c2y) = rpt(25.0, 12.0);
        let (x, y) = rpt(24.0, 7.0);
        path.cubic_to(c1x, c1y, c2x, c2y, x, y);
        let (c1x, c1y) = rpt(23.0, 2.0);
        let (c2x, c2y) = rpt(19.0, -2.0);
        let (x, y) = rpt(18.0, -2.0);
        path.cubic_to(c1x, c1y, c2x, c2y, x, y);
        let (c1x, c1y) = rpt(33.0, -10.0);
        let (c2x, c2y) = rpt(24.0, -26.0);
        let (x, y) = rpt(12.0, -26.0);
        path.cubic_to(c1x, c1y, c2x, c2y, x, y);
        for &(vx, vy) in &[
            (-35.0, -26.0),
            (-35.0, -15.0),
            (-25.0, -15.0),
            (-25.0, 11.0),
            (-40.0, 11.0),
        ] {
            let (px, py) = rpt(vx, vy);
            path.line_to(px, py);
        }
        path.close();

        frame.fill_path(&path, FillRule::NonZero, color, bounds);
        frame.stroke_path(
            &path,
            StrokeStyle::new(1.0 * scale).join(LineJoin::Round),
            color,
            bounds,
        );
    });

    // Punch the 5 circular mount holes (`<mask id="holes">`: `(0, -40)` r=3, every 72 deg)
    // to true transparent alpha with antialiased circular SDF edges.
    let hr = 3.0 * scale;
    let margin = hr + 1.5;
    for i in 0..5 {
        let (sin, cos) = (i as f32 * 72.0_f32).to_radians().sin_cos();
        let hx = (53.0 + 40.0 * sin) * scale;
        let hy = (53.0 - 40.0 * cos) * scale;
        let x0 = (hx - margin).floor().max(0.0) as u32;
        let y0 = (hy - margin).floor().max(0.0) as u32;
        let x1 = ((hx + margin).ceil() as u32).min(w.saturating_sub(1));
        let y1 = ((hy + margin).ceil() as u32).min(h.saturating_sub(1));
        for py in y0..=y1 {
            let dy = (py as f32 + 0.5) - hy;
            for px in x0..=x1 {
                let dx = (px as f32 + 0.5) - hx;
                let dist = dx.hypot(dy) - hr;
                let keep = (dist + 0.5).clamp(0.0, 1.0);
                if keep < 1.0 {
                    let idx = ((py * w + px) * 4) as usize;
                    let a = ((rgba[idx + 3] as f32) * keep).round() as u8;
                    if a == 0 {
                        rgba[idx] = 0;
                        rgba[idx + 1] = 0;
                        rgba[idx + 2] = 0;
                        rgba[idx + 3] = 0;
                    } else {
                        rgba[idx + 3] = a;
                    }
                }
            }
        }
    }

    (w, h, rgba)
}

#[derive(Clone, Copy)]
enum CpuiTone {
    Primary,
    Mid,
    Top,
}

const CPUI_LOGO_POLYGONS: &[(CpuiTone, &[(f32, f32)])] = &[
    (
        CpuiTone::Mid,
        &[(19.88, 40.0), (26.80, 36.0), (26.80, 16.0), (19.88, 20.0)],
    ),
    (
        CpuiTone::Top,
        &[(19.88, 40.0), (40.66, 52.0), (47.59, 48.0), (26.80, 36.0)],
    ),
    (
        CpuiTone::Top,
        &[(12.95, 8.0), (40.66, 24.0), (47.59, 20.0), (19.88, 4.0)],
    ),
    (
        CpuiTone::Mid,
        &[(40.66, 32.0), (47.59, 28.0), (47.59, 20.0), (40.66, 24.0)],
    ),
    (
        CpuiTone::Mid,
        &[(40.66, 60.0), (47.59, 56.0), (47.59, 48.0), (40.66, 52.0)],
    ),
    (
        CpuiTone::Primary,
        &[
            (12.95, 8.0),
            (40.66, 24.0),
            (40.66, 32.0),
            (19.88, 20.0),
            (19.88, 40.0),
            (40.66, 52.0),
            (40.66, 60.0),
            (12.95, 44.0),
        ],
    ),
    (
        CpuiTone::Top,
        &[(37.20, 36.0), (44.12, 40.0), (51.05, 36.0), (44.12, 32.0)],
    ),
    (
        CpuiTone::Mid,
        &[(44.12, 48.0), (51.05, 44.0), (51.05, 36.0), (44.12, 40.0)],
    ),
    (
        CpuiTone::Primary,
        &[(37.20, 36.0), (44.12, 40.0), (44.12, 48.0), (37.20, 44.0)],
    ),
];

/// Rasterizes the official CPUI isometric 3D "C" cube logo (verbatim from `DEEIX-AI/cpui`
/// `docs/images/logo.svg` & `docs/images/logo-dark.svg`, `viewBox="0 0 64 64"`) at
/// `edge × edge` physical pixels into a non-premultiplied RGBA8 buffer.
#[must_use]
pub fn rasterize_cpui_logo_rgba(edge: u32, dark: bool) -> (u32, u32, Vec<u8>) {
    if edge == 0 {
        return (0, 0, Vec::new());
    }
    let scale = edge as f32 / 64.0;
    let tone_color = |tone: CpuiTone| match (dark, tone) {
        (false, CpuiTone::Primary) => Color::hex(0x0a_0a0a),
        (false, CpuiTone::Mid) => Color::hex(0xa3_a3a3),
        (false, CpuiTone::Top) => Color::hex(0xd4_d4d4),
        (true, CpuiTone::Primary) => Color::hex(0xfa_fafa),
        (true, CpuiTone::Mid) => Color::hex(0x73_7373),
        (true, CpuiTone::Top) => Color::hex(0x40_4040),
    };
    let seam_stroke = StrokeStyle::new(0.25 * scale).join(LineJoin::Round);

    render_offscreen_rgba(edge, |frame, bounds| {
        let mut path = Path::new();
        for &(tone, pts) in CPUI_LOGO_POLYGONS {
            path.clear();
            let (x0, y0) = pts[0];
            path.move_to(x0 * scale, y0 * scale);
            for &(x, y) in &pts[1..] {
                path.line_to(x * scale, y * scale);
            }
            path.close();
            let color = tone_color(tone);
            frame.fill_path(&path, FillRule::NonZero, color, bounds);
            frame.stroke_path(&path, seam_stroke, color, bounds);
        }
    })
}

#[inline]
fn unpremultiply_argb(argb: u32) -> [u8; 4] {
    let a = (argb >> 24) & 0xff;
    let pr = (argb >> 16) & 0xff;
    let pg = (argb >> 8) & 0xff;
    let pb = argb & 0xff;
    match a {
        0 => [0, 0, 0, 0],
        255 => [pr as u8, pg as u8, pb as u8, 255],
        _ => {
            let unpremul = |c: u32| ((c * 255 + a / 2) / a).min(255) as u8;
            [unpremul(pr), unpremul(pg), unpremul(pb), a as u8]
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::hash::{DefaultHasher, Hash, Hasher};

    use super::*;

    fn hash_cmds(cmds: PathCmdIter) -> u64 {
        let mut hasher = DefaultHasher::new();
        cmds.len().hash(&mut hasher);
        for cmd in cmds {
            match cmd {
                PathCmd::MoveTo(x, y) => {
                    0u8.hash(&mut hasher);
                    x.to_bits().hash(&mut hasher);
                    y.to_bits().hash(&mut hasher);
                }
                PathCmd::LineTo(x, y) => {
                    1u8.hash(&mut hasher);
                    x.to_bits().hash(&mut hasher);
                    y.to_bits().hash(&mut hasher);
                }
                PathCmd::CubicTo(x1, y1, x2, y2, x, y) => {
                    2u8.hash(&mut hasher);
                    for v in [x1, y1, x2, y2, x, y] {
                        v.to_bits().hash(&mut hasher);
                    }
                }
                PathCmd::Close => {
                    3u8.hash(&mut hasher);
                }
            }
        }
        hasher.finish()
    }

    fn parse_badge_rgb_from_svg(svg_bytes: &[u8]) -> [u8; 3] {
        let text = std::str::from_utf8(svg_bytes).expect("SVG artwork is UTF-8");
        let needle = "fill=\"#";
        let start = text.find(needle).expect("badge fill attribute") + needle.len();
        let hex = &text[start..start + 6];
        [
            u8::from_str_radix(&hex[0..2], 16).unwrap(),
            u8::from_str_radix(&hex[2..4], 16).unwrap(),
            u8::from_str_radix(&hex[4..6], 16).unwrap(),
        ]
    }

    fn pixel_at(rgba: &[u8], edge: u32, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * edge + x) * 4) as usize;
        [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
    }

    fn max_white_in_window(rgba: &[u8], edge: u32, cx: u32, cy: u32, radius: u32) -> u8 {
        let mut best = 0u8;
        let x0 = cx.saturating_sub(radius);
        let y0 = cy.saturating_sub(radius);
        let x1 = (cx + radius).min(edge - 1);
        let y1 = (cy + radius).min(edge - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let [r, g, b, a] = pixel_at(rgba, edge, x, y);
                if a == 255 {
                    best = best.max(r.min(g).min(b));
                }
            }
        }
        best
    }

    fn vb_to_px(v: f32, edge: u32) -> u32 {
        (((v - VIEWBOX_MIN) / VIEWBOX_SIZE) * edge as f32)
            .round()
            .clamp(0.0, (edge - 1) as f32) as u32
    }

    #[test]
    fn all_42_system_actions_have_valid_distinct_geometry() {
        assert_eq!(SystemAction::ALL.len(), 42);
        assert_eq!(ICON_META.len(), SystemAction::ALL.len());

        let mut seen_hashes = HashSet::new();
        for &action in SystemAction::ALL {
            let icon = vector_icon(action);
            assert!(!icon.is_empty(), "{action:?} has empty cmds");

            // Badge RGB must match the source SVG in raptim-core verbatim (proves exact ordering).
            let expected_rgb =
                parse_badge_rgb_from_svg(raptim_core::icons::system::artwork(action));
            assert_eq!(
                icon.badge_rgb, expected_rgb,
                "{action:?} badge_rgb mismatch vs raptim-core SVG"
            );
            assert_ne!(icon.badge_rgb, [0, 0, 0], "{action:?} invalid black badge");
            assert_ne!(
                icon.badge_rgb,
                [255, 255, 255],
                "{action:?} invalid white badge"
            );

            for cmd in icon.cmds() {
                let coords: &[f32] = match cmd {
                    PathCmd::MoveTo(x, y) | PathCmd::LineTo(x, y) => &[x, y],
                    PathCmd::CubicTo(x1, y1, x2, y2, x, y) => &[x1, y1, x2, y2, x, y],
                    PathCmd::Close => &[],
                };
                for &v in coords {
                    assert!(
                        v.is_finite() && (-6.0..=30.0).contains(&v),
                        "{action:?} coordinate out of [-6.0, 30.0]: {v}"
                    );
                }
            }

            let h = hash_cmds(icon.cmds());
            assert!(
                seen_hashes.insert(h),
                "{action:?} collides with another icon's geometry hash"
            );
        }
        assert_eq!(seen_hashes.len(), 42);
    }

    #[test]
    fn rasterize_rgba_all_42_icons_produce_badge_and_white_strokes() {
        const EDGE: u32 = 36;
        for &action in SystemAction::ALL {
            let icon = vector_icon(action);
            let [br, bg, bb] = icon.badge_rgb;
            let (w, h, rgba) = rasterize_rgba(action, EDGE);
            assert_eq!((w, h), (EDGE, EDGE), "{action:?} wrong dimensions");
            assert_eq!(rgba.len(), (EDGE * EDGE * 4) as usize);

            // Outer rounded-rect corners must stay transparent.
            for (cx, cy) in [(0, 0), (EDGE - 1, 0), (0, EDGE - 1), (EDGE - 1, EDGE - 1)] {
                assert_eq!(
                    pixel_at(&rgba, EDGE, cx, cy)[3],
                    0,
                    "{action:?} corner ({cx},{cy}) should be transparent"
                );
            }

            let mut badge_pixels = 0usize;
            let mut white_pixels = 0usize;
            let mut min_wx = EDGE;
            let mut max_wx = 0u32;
            let mut min_wy = EDGE;
            let mut max_wy = 0u32;

            for y in 0..EDGE {
                for x in 0..EDGE {
                    let [r, g, b, a] = pixel_at(&rgba, EDGE, x, y);
                    if a == 255 {
                        if r.abs_diff(br) <= 2 && g.abs_diff(bg) <= 2 && b.abs_diff(bb) <= 2 {
                            badge_pixels += 1;
                        }
                        if r >= 220 && g >= 220 && b >= 220 {
                            white_pixels += 1;
                            min_wx = min_wx.min(x);
                            max_wx = max_wx.max(x);
                            min_wy = min_wy.min(y);
                            max_wy = max_wy.max(y);
                        }
                    }
                }
            }

            assert!(
                badge_pixels >= 200,
                "{action:?} expected >= 200 badge pixels, got {badge_pixels}"
            );
            assert!(
                white_pixels >= 25,
                "{action:?} expected >= 25 bright white stroke pixels, got {white_pixels}"
            );
            assert!(
                max_wx > min_wx + 6 && max_wy > min_wy + 6,
                "{action:?} white strokes appear collapsed: x=[{min_wx}..{max_wx}], y=[{min_wy}..{max_wy}]"
            );
        }
    }

    #[test]
    fn key_complex_icons_have_expected_spatial_features() {
        const EDGE: u32 = 36;

        // 1. `moon` (Sleep): crescent with inner curve through (12, 12), outer arc at (3, 12) &
        //    (12, 21), and open badge space in the upper-right cutout near (18, 6).
        {
            let icon = vector_icon(SystemAction::Sleep);
            let (_, _, rgba) = rasterize_rgba(SystemAction::Sleep, EDGE);
            for (vx, vy) in [
                (12.0, 12.0),
                (3.0, 12.0),
                (12.0, 21.0),
                (12.0, 3.0),
                (21.0, 12.0),
            ] {
                let lum =
                    max_white_in_window(&rgba, EDGE, vb_to_px(vx, EDGE), vb_to_px(vy, EDGE), 1);
                assert!(
                    lum >= 200,
                    "moon stroke missing near ({vx}, {vy}): lum={lum}"
                );
            }
            let cutout = pixel_at(&rgba, EDGE, vb_to_px(18.0, EDGE), vb_to_px(6.0, EDGE));
            assert_eq!(cutout[3], 255);
            assert_eq!([cutout[0], cutout[1], cutout[2]], icon.badge_rgb);
        }

        // 2. `cog` (Services): outer ring r=8, inner ring r=2, and radial spokes at 12/3/6/9 o'clock.
        {
            let (_, _, rgba) = rasterize_rgba(SystemAction::Services, EDGE);
            for (vx, vy) in [
                (12.0, 4.0),
                (20.0, 12.0),
                (12.0, 20.0),
                (4.0, 12.0),
                (12.0, 10.0),
                (12.0, 14.0),
                (22.0, 12.0),
            ] {
                let lum =
                    max_white_in_window(&rgba, EDGE, vb_to_px(vx, EDGE), vb_to_px(vy, EDGE), 1);
                assert!(
                    lum >= 200,
                    "cog stroke missing near ({vx}, {vy}): lum={lum}"
                );
            }
        }

        // 3. `calculator` (Calculator): outer rect + display bar + all 7 `h.01` dot buttons.
        {
            let (_, _, rgba) = rasterize_rgba(SystemAction::Calculator, EDGE);
            for (vx, vy) in [
                (16.0, 10.0),
                (12.0, 10.0),
                (8.0, 10.0),
                (12.0, 14.0),
                (8.0, 14.0),
                (12.0, 18.0),
                (8.0, 18.0),
                (12.0, 6.0),
            ] {
                let lum =
                    max_white_in_window(&rgba, EDGE, vb_to_px(vx, EDGE), vb_to_px(vy, EDGE), 1);
                assert!(
                    lum >= 180,
                    "calculator dot/stroke missing near ({vx}, {vy}): lum={lum}"
                );
            }
        }

        // 4. `battery-charging` (PowerSettings): left shell, right shell, lightning bolt, terminal cap.
        {
            let (_, _, rgba) = rasterize_rgba(SystemAction::PowerSettings, EDGE);
            for (vx, vy) in [(2.0, 12.0), (18.0, 12.0), (10.0, 12.0), (22.0, 12.0)] {
                let lum =
                    max_white_in_window(&rgba, EDGE, vb_to_px(vx, EDGE), vb_to_px(vy, EDGE), 1);
                assert!(
                    lum >= 200,
                    "battery-charging feature missing near ({vx}, {vy}): lum={lum}"
                );
            }
        }

        // 5. `activity` (TaskManager): left/right baseline + tall top peak (9, 2) & bottom trough (15, 22).
        {
            let (_, _, rgba) = rasterize_rgba(SystemAction::TaskManager, EDGE);
            for (vx, vy) in [(2.0, 12.0), (9.0, 3.0), (15.0, 21.0), (22.0, 12.0)] {
                let lum =
                    max_white_in_window(&rgba, EDGE, vb_to_px(vx, EDGE), vb_to_px(vy, EDGE), 1);
                assert!(
                    lum >= 180,
                    "activity waveform missing near ({vx}, {vy}): lum={lum}"
                );
            }
        }

        // 6. `smile` (EmojiPanel): smooth cubic `s` mouth trough at (12, 16) + eye dots at (9, 9)/(15, 9).
        {
            let (_, _, rgba) = rasterize_rgba(SystemAction::EmojiPanel, EDGE);
            for (vx, vy) in [(12.0, 16.0), (9.0, 9.0), (15.0, 9.0), (12.0, 2.0)] {
                let lum =
                    max_white_in_window(&rgba, EDGE, vb_to_px(vx, EDGE), vb_to_px(vy, EDGE), 1);
                assert!(
                    lum >= 180,
                    "smile feature missing near ({vx}, {vy}): lum={lum}"
                );
            }
        }

        // 7. `circle-play` (MediaPlayPause): `<circle>` + `<polygon>` triangle.
        {
            let (_, _, rgba) = rasterize_rgba(SystemAction::MediaPlayPause, EDGE);
            for (vx, vy) in [(12.0, 2.0), (10.0, 8.0), (16.0, 12.0), (10.0, 16.0)] {
                let lum =
                    max_white_in_window(&rgba, EDGE, vb_to_px(vx, EDGE), vb_to_px(vy, EDGE), 1);
                assert!(
                    lum >= 180,
                    "circle-play feature missing near ({vx}, {vy}): lum={lum}"
                );
            }
        }

        // 8. `terminal` (CommandPrompt): `<polyline>` chevron + `<line>` prompt underline.
        {
            let (_, _, rgba) = rasterize_rgba(SystemAction::CommandPrompt, EDGE);
            for (vx, vy) in [(4.0, 5.0), (10.0, 11.0), (4.0, 17.0), (16.0, 19.0)] {
                let lum =
                    max_white_in_window(&rgba, EDGE, vb_to_px(vx, EDGE), vb_to_px(vy, EDGE), 1);
                assert!(
                    lum >= 180,
                    "terminal feature missing near ({vx}, {vy}): lum={lum}"
                );
            }
        }
    }

    #[test]
    fn rasterize_rgba_handles_edge_sizes_and_zero() {
        assert_eq!(
            rasterize_rgba(SystemAction::ShowDesktop, 0),
            (0, 0, Vec::new())
        );

        for edge in [16u32, 32, 48, 64] {
            let (w, h, rgba) = rasterize_rgba(SystemAction::StartupApps, edge);
            assert_eq!((w, h), (edge, edge));
            assert_eq!(rgba.len(), (edge * edge * 4) as usize);
            let white = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] == 255 && px[0] >= 220 && px[1] >= 220 && px[2] >= 220)
                .count();
            assert!(white > 0, "edge={edge} produced no white stroke pixels");
        }
    }

    #[test]
    fn helpers_build_icon_path_and_style_match_viewbox_ratios() {
        let bounds = Rect::new(4.0, 8.0, 68.0, 34.0);
        let sq = icon_square(bounds).expect("non-empty bounds");
        assert_eq!(sq, Rect::new(21.0, 8.0, 34.0, 34.0));
        assert!((icon_badge_radius(bounds) - 7.0).abs() < 1e-5);
        assert!((icon_stroke_style(bounds).width() - 2.0).abs() < 1e-5);

        let path = build_icon_path(SystemAction::WindowsSettings, bounds);
        assert!(!path.is_empty());
        assert!(
            build_icon_path(
                SystemAction::WindowsSettings,
                Rect::new(0.0, 0.0, 0.0, 34.0)
            )
            .is_empty()
        );
    }

    #[test]
    fn paint_system_icon_centers_within_non_square_bounds_and_ignores_degenerate() {
        let mut rasterizer = VectorRasterizer::new();
        let snap = rasterizer.draw_transparent(60.0, 36.0, 1.0, |frame| {
            // Degenerate bounds must be a silent no-op.
            paint_system_icon(
                SystemAction::Shutdown,
                frame,
                Rect::new(0.0, 0.0, 0.0, 36.0),
            );
            paint_system_icon(
                SystemAction::Shutdown,
                frame,
                Rect::new(0.0, 0.0, f32::NAN, 36.0),
            );
            // Non-square bounds (60x36) centers a 36x36 square at x = 12..48.
            paint_system_icon(
                SystemAction::Shutdown,
                frame,
                Rect::new(0.0, 0.0, 60.0, 36.0),
            );
        });
        assert_eq!((snap.width, snap.height), (60, 36));
        // Left/right margins outside x=12..48 must remain transparent.
        assert_eq!(snap.pixels[18 * 60 + 2] >> 24, 0);
        assert_eq!(snap.pixels[18 * 60 + 57] >> 24, 0);
        // Inside the centered square at (x=18, y=18), must be opaque.
        assert_eq!(snap.pixels[18 * 60 + 18] >> 24, 255);
    }

    #[test]
    fn static_table_size_is_compact() {
        let ops_bytes = std::mem::size_of_val(&ALL_OPS);
        let coords_bytes = std::mem::size_of_val(&ALL_COORDS);
        let meta_bytes = std::mem::size_of_val(&ICON_META);
        let total_bytes = ops_bytes + coords_bytes + meta_bytes;
        assert!(
            total_bytes < 8 * 1024,
            "static table unexpectedly large: {total_bytes} bytes ({} ops, {} coords)",
            ALL_OPS.len(),
            ALL_COORDS.len()
        );
    }

    #[test]
    fn rust_logo_rasterizes_with_punched_holes_and_inner_r_counter() {
        assert_eq!(
            rasterize_rust_logo_rgba(0, [0x18, 0x18, 0x18]),
            (0, 0, Vec::new())
        );

        const EDGE: u32 = 64;
        let fg = [0x18, 0x18, 0x18];
        let (w, h, rgba) = rasterize_rust_logo_rgba(EDGE, fg);
        assert_eq!((w, h), (EDGE, EDGE));
        assert_eq!(rgba.len(), (EDGE * EDGE * 4) as usize);

        // Outer corners must remain transparent.
        for (cx, cy) in [(0, 0), (EDGE - 1, 0), (0, EDGE - 1), (EDGE - 1, EDGE - 1)] {
            assert_eq!(pixel_at(&rgba, EDGE, cx, cy)[3], 0);
        }

        // Solid foreground pixels must match requested RGB.
        let solid = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] == 255 && px[0] == fg[0] && px[1] == fg[1] && px[2] == fg[2])
            .count();
        assert!(
            solid > 800,
            "expected >800 solid Rust logo pixels, got {solid}"
        );

        // Inner counter of letter R around logo coords (-2, -11) -> (51.5, 42.5) must be transparent.
        let scale = EDGE as f32 / 106.0;
        let rx = (51.5 * scale).floor() as u32;
        let ry = (42.5 * scale).floor() as u32;
        assert_eq!(
            pixel_at(&rgba, EDGE, rx, ry)[3],
            0,
            "inner counter of Rust 'R' at ({rx},{ry}) must be transparent"
        );

        // All 5 gear-mount holes at (0, -40) rotated by 72° must be punched to true alpha = 0.
        for i in 0..5 {
            let (sin, cos) = (i as f32 * 72.0_f32).to_radians().sin_cos();
            let hx = ((53.0 + 40.0 * sin) * scale).floor() as u32;
            let hy = ((53.0 - 40.0 * cos) * scale).floor() as u32;
            assert_eq!(
                pixel_at(&rgba, EDGE, hx, hy)[3],
                0,
                "Rust gear hole #{i} at ({hx},{hy}) must be punched transparent"
            );
        }

        // Dark-mode colorization uses white foreground.
        let (_, _, dark_rgba) = rasterize_rust_logo_rgba(EDGE, [0xff, 0xff, 0xff]);
        let white = dark_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] == 255 && px[0] == 255 && px[1] == 255 && px[2] == 255)
            .count();
        assert!(white > 800);
        assert_ne!(rgba, dark_rgba);
    }

    #[test]
    fn cpui_logo_rasterizes_distinct_light_and_dark_isometric_faces() {
        assert_eq!(rasterize_cpui_logo_rgba(0, false), (0, 0, Vec::new()));

        const EDGE: u32 = 64;
        let (lw, lh, light) = rasterize_cpui_logo_rgba(EDGE, false);
        let (dw, dh, dark) = rasterize_cpui_logo_rgba(EDGE, true);
        assert_eq!((lw, lh), (EDGE, EDGE));
        assert_eq!((dw, dh), (EDGE, EDGE));
        assert_eq!(light.len(), (EDGE * EDGE * 4) as usize);
        assert_ne!(light, dark, "Light and Dark CPUI logos must differ");

        for rgba in [&light, &dark] {
            for (cx, cy) in [(0, 0), (EDGE - 1, 0), (0, EDGE - 1), (EDGE - 1, EDGE - 1)] {
                assert_eq!(pixel_at(rgba, EDGE, cx, cy)[3], 0);
            }
        }

        let count_tone = |rgba: &[u8], target: [u8; 3]| {
            rgba.as_chunks::<4>()
                .0
                .iter()
                .filter(|px| {
                    px[3] == 255
                        && px[0].abs_diff(target[0]) <= 2
                        && px[1].abs_diff(target[1]) <= 2
                        && px[2].abs_diff(target[2]) <= 2
                })
                .count()
        };

        // Light theme: Primary #0a0a0a, Mid #a3a3a3, Top #d4d4d4
        assert!(count_tone(&light, [0x0a, 0x0a, 0x0a]) > 200);
        assert!(count_tone(&light, [0xa3, 0xa3, 0xa3]) > 100);
        assert!(count_tone(&light, [0xd4, 0xd4, 0xd4]) > 100);

        // Dark theme: Primary #fafafa, Mid #737373, Top #404040
        assert!(count_tone(&dark, [0xfa, 0xfa, 0xfa]) > 200);
        assert!(count_tone(&dark, [0x73, 0x73, 0x73]) > 100);
        assert!(count_tone(&dark, [0x40, 0x40, 0x40]) > 100);
    }
}
