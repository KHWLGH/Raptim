//! Raptim Fluent light/dark CPUI theme and semantic palette tokens matching `ui/chrome.slint`.

use cpui::{Appearance, Color, FontSet, FontSpec, Theme};

/// Fluent design tokens derived from Raptim's `ui/chrome.slint` palette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FluentPalette {
    pub dark: bool,
    pub canvas: Color,
    pub navigation: Color,
    pub surface: Color,
    pub elevated: Color,
    pub control_bg: Color,
    pub hover: Color,
    pub active: Color,
    pub stroke: Color,
    pub subtle_stroke: Color,
    pub elevated_stroke: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_active: Color,
    pub accent_foreground: Color,
    pub selection: Color,
    pub foreground: Color,
    pub muted: Color,
    pub scrim: Color,
    pub danger: Color,
    pub danger_hover: Color,
    pub hairline: f32,
    pub radius_sm: f32,
    pub radius_md: f32,
    pub radius_lg: f32,
}

impl FluentPalette {
    /// Builds semantic Fluent tokens for light or dark mode at `ui_scale` (user scale ratio).
    pub fn for_mode(dark: bool, ui_scale: f32) -> Self {
        let scale = if ui_scale.is_finite() && ui_scale > 0.0 {
            ui_scale.max(0.5)
        } else {
            1.0
        };
        let chrome_ratio = (1.0 / scale).min(1.0);
        let hairline = if (scale - 1.0).abs() < 0.001 {
            1.0
        } else {
            1.01 / scale
        };

        let white = Color::hex(0xffffff);
        let black = Color::hex(0x000000);

        if dark {
            let canvas = Color::hex(0x1c1c1c);
            let foreground = Color::hex(0xffffff);
            let accent = Color::hex(0x60cdff);
            Self {
                dark: true,
                canvas,
                navigation: canvas.mix(foreground, 0.035),
                surface: canvas.mix(white, 0.025),
                elevated: canvas.mix(white, 0.08),
                control_bg: Color::hex(0x3a3a3a),
                hover: canvas.mix(foreground, 0.10),
                active: canvas.mix(foreground, 0.16),
                stroke: canvas.mix(foreground, 0.13),
                subtle_stroke: Color::hex(0x353535),
                elevated_stroke: canvas.mix(foreground, 0.20),
                accent,
                accent_hover: accent.mix(white, 0.14),
                accent_active: accent.mix(black, 0.14),
                accent_foreground: Color::hex(0x000000),
                selection: canvas.mix(accent, 0.13),
                foreground,
                muted: canvas.mix(foreground, 0.62),
                scrim: black.alpha(0x80 as f32 / 255.0),
                danger: Color::hex(0xff99a4),
                danger_hover: Color::hex(0xc42b1c).alpha(0x36 as f32 / 255.0),
                hairline,
                radius_sm: 4.0,
                radius_md: 6.0,
                radius_lg: (8.0 * chrome_ratio).max(4.0),
            }
        } else {
            let canvas = Color::hex(0xfafafa);
            let foreground = Color::hex(0x181818);
            let accent = Color::hex(0x005fb8);
            Self {
                dark: false,
                canvas,
                navigation: canvas.mix(foreground, 0.035),
                surface: canvas.mix(white, 0.025),
                elevated: white,
                control_bg: white,
                hover: canvas.mix(foreground, 0.10),
                active: canvas.mix(foreground, 0.16),
                stroke: canvas.mix(foreground, 0.13),
                subtle_stroke: canvas.mix(foreground, 0.08),
                elevated_stroke: canvas.mix(foreground, 0.18),
                accent,
                accent_hover: accent.mix(black, 0.10),
                accent_active: accent.mix(black, 0.22),
                accent_foreground: white,
                selection: canvas.mix(accent, 0.13),
                foreground,
                muted: canvas.mix(foreground, 0.62),
                scrim: black.alpha(0x38 as f32 / 255.0),
                danger: Color::hex(0xc42b1c),
                danger_hover: Color::hex(0xc42b1c).alpha(0x18 as f32 / 255.0),
                hairline,
                radius_sm: 4.0,
                radius_md: 6.0,
                radius_lg: (8.0 * chrome_ratio).max(4.0),
            }
        }
    }

    /// Converts these semantic Fluent tokens into a matching `cpui::Theme`.
    pub fn to_cpui_theme(self) -> Theme {
        let base = if self.dark {
            Theme::dark()
        } else {
            Theme::light()
        };
        Theme {
            background: self.canvas,
            foreground: self.foreground,
            surface: self.control_bg,
            muted: self.navigation,
            muted_foreground: self.muted,
            border: if self.dark {
                Color::hex(0x484848)
            } else {
                Color::hex(0xdedede)
            },
            border_strong: if self.dark {
                Color::hex(0x525252)
            } else {
                Color::hex(0xd1d1d1)
            },
            accent: self.accent,
            accent_hover: self.accent_hover,
            accent_active: self.accent_active,
            accent_foreground: self.accent_foreground,
            switch_thumb_off: if self.dark {
                Color::hex(0xcfcfcf)
            } else {
                self.muted
            },
            secondary: self.surface,
            secondary_foreground: self.foreground,
            danger: self.danger,
            danger_hover: if self.dark {
                self.danger.mix(Color::hex(0xffffff), 0.12)
            } else {
                self.danger.mix(Color::hex(0x000000), 0.12)
            },
            danger_active: if self.dark {
                self.danger.mix(Color::hex(0x000000), 0.16)
            } else {
                self.danger.mix(Color::hex(0x000000), 0.24)
            },
            danger_foreground: if self.dark {
                Color::hex(0x1a1a1a)
            } else {
                Color::hex(0xffffff)
            },
            ring: self.accent.alpha(if self.dark { 0.40 } else { 0.28 }),
            scrim: self.scrim,
            tooltip: self.elevated,
            tooltip_foreground: self.foreground,
            selection: self.accent.alpha(if self.dark { 0.34 } else { 0.22 }),
            // Integer Fluent font sizes matching `ui/chrome.slint` (`12/13/14px`).
            font_size: 13.0,
            font_size_sm: 12.0,
            font_size_heading: 14.0,
            font_size_title: 16.0,
            text_scale: 1.0,
            radius_sm: 4.0,
            radius: 4.0,
            radius_lg: 8.0,
            control_height_sm: 26.0,
            control_height: 28.0,
            control_height_lg: 36.0,
            row_height: 28.0,
            spacing: 6.0,
            motion: 0.10,
            ..base
        }
    }
}

/// Returns the `(light, dark)` `cpui::Theme` pair for Raptim.
pub fn themes() -> (Theme, Theme) {
    (
        FluentPalette::for_mode(false, 1.0).to_cpui_theme(),
        FluentPalette::for_mode(true, 1.0).to_cpui_theme(),
    )
}

/// Maps `Settings::theme_mode` (`0 = System`, `1 = Light`, `2 = Dark`) to `cpui::Appearance`.
pub fn appearance_for_theme_mode(theme_mode: u8) -> Appearance {
    match theme_mode {
        1 => Appearance::Light,
        2 => Appearance::Dark,
        _ => Appearance::System,
    }
}

/// Windows Fluent font stack (`Segoe UI` / `Microsoft YaHei UI`) with full CJK + Latin coverage.
pub fn font_set(en: bool) -> FontSet {
    let mut fonts = FontSet::default();
    if en {
        fonts.ui.push(FontSpec::Name("Segoe UI".into()));
        fonts.ui.push(FontSpec::Name("Microsoft YaHei UI".into()));
    } else {
        fonts.ui.push(FontSpec::Name("Microsoft YaHei UI".into()));
        fonts.ui.push(FontSpec::Name("Segoe UI".into()));
    }
    fonts.mono.push(FontSpec::Name("Cascadia Mono".into()));
    fonts.mono.push(FontSpec::Name("Consolas".into()));
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fluent_themes_preserve_polarity_and_integer_font_sizes() {
        let light_pal = FluentPalette::for_mode(false, 1.0);
        let dark_pal = FluentPalette::for_mode(true, 1.0);
        assert_eq!(light_pal.canvas, Color::hex(0xfafafa));
        assert_eq!(light_pal.foreground, Color::hex(0x181818));
        assert_eq!(light_pal.accent, Color::hex(0x005fb8));
        assert_eq!(light_pal.elevated, Color::hex(0xffffff));
        assert_eq!(light_pal.control_bg, Color::hex(0xffffff));
        assert_eq!(light_pal.radius_md, 6.0);

        assert_eq!(dark_pal.canvas, Color::hex(0x1c1c1c));
        assert_eq!(dark_pal.foreground, Color::hex(0xffffff));
        assert_eq!(dark_pal.accent, Color::hex(0x60cdff));
        assert_eq!(dark_pal.control_bg, Color::hex(0x3a3a3a));
        assert_eq!(dark_pal.subtle_stroke, Color::hex(0x353535));
        assert_ne!(dark_pal.control_bg, dark_pal.elevated);
        assert_ne!(dark_pal.subtle_stroke, dark_pal.elevated);
        assert_eq!(dark_pal.radius_md, 6.0);

        let (light, dark) = themes();
        assert!(!light.is_dark());
        assert!(dark.is_dark());
        assert_eq!(light.surface, light_pal.control_bg);
        assert_eq!(dark.surface, dark_pal.control_bg);
        for t in [light, dark] {
            assert_eq!(t.font_size_sm, 12.0);
            assert_eq!(t.font_size, 13.0);
            assert_eq!(t.font_size_heading, 14.0);
            assert_eq!(t.radius_sm, 4.0);
            assert_eq!(t.radius, 4.0);
            assert_eq!(t.radius_lg, 8.0);
            assert_eq!(t.control_height_sm, 26.0);
            assert_eq!(t.control_height, 28.0);
        }
    }

    #[test]
    fn hairline_scales_inversely_and_clamps_invalid_scale() {
        assert_eq!(FluentPalette::for_mode(false, 1.0).hairline, 1.0);
        assert!((FluentPalette::for_mode(true, 1.5).hairline - (1.01 / 1.5)).abs() < 1e-4);
        assert_eq!(FluentPalette::for_mode(false, f32::NAN).hairline, 1.0);
    }

    #[test]
    fn appearance_mapping_covers_system_light_dark() {
        assert_eq!(appearance_for_theme_mode(0), Appearance::System);
        assert_eq!(appearance_for_theme_mode(1), Appearance::Light);
        assert_eq!(appearance_for_theme_mode(2), Appearance::Dark);
        assert_eq!(appearance_for_theme_mode(99), Appearance::System);
    }

    #[test]
    fn font_stack_includes_both_fluent_ui_families() {
        let zh = font_set(false);
        assert_eq!(zh.ui.len(), 2);
        let en = font_set(true);
        assert_eq!(en.ui.len(), 2);
        assert_ne!(zh.ui[0], en.ui[0]);
    }
}
