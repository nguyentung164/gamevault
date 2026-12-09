#![allow(dead_code)]

use crate::models::{StudioAccent, ThemePreset, UiFont, clamp_ui_font_size};
use gpui_kit::component::{Colorize as _, Theme, ThemeColor, ThemeMode};
use gpui_kit::{App, Hsla, Image, ImageFormat, Rgba, SharedString, Window, hsla, px, rgb, transparent_black};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Embedded transparent squircle GameVault app logo (128x128 PNG) cached in GPU memory for
/// Sidebar brand header, Compact Icon Rail, Dashboard crest and Settings → About.
const APP_LOGO_PNG_BYTES: &[u8] = include_bytes!("../assets/gamevault-logo-128.png");
static APP_LOGO_IMAGE: OnceLock<Arc<Image>> = OnceLock::new();

pub fn app_logo_image() -> Arc<Image> {
    APP_LOGO_IMAGE
        .get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, APP_LOGO_PNG_BYTES.to_vec())))
        .clone()
}

/// Monospace font matching FM27 Studio (`--font-mono`) for versions, shortcuts, telemetry & paths.
pub const STUDIO_MONO_FONT: &str = "JetBrains Mono";

const BUNDLED_FONTS: &[&[u8]] = &[
    // Plus Jakarta Sans (FM27 Studio primary UI sans-serif, full Vietnamese diacritics)
    include_bytes!("../assets/fonts/PlusJakartaSans-Regular.ttf"),
    include_bytes!("../assets/fonts/PlusJakartaSans-Medium.ttf"),
    include_bytes!("../assets/fonts/PlusJakartaSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/PlusJakartaSans-Bold.ttf"),
    include_bytes!("../assets/fonts/PlusJakartaSans-ExtraBold.ttf"),
    // Inter (FM27 Studio secondary UI sans-serif, full Vietnamese diacritics)
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Inter-Bold.ttf"),
    // JetBrains Mono (FM27 Studio monospace font for version tags, Ctrl+K & telemetry)
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-SemiBold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
];

/// Register embedded static TTF fonts (Plus Jakarta Sans, Inter, JetBrains Mono) into GPUI's
/// in-memory DirectWrite font collection so typography renders identically offline on every PC.
pub fn register_bundled_fonts(cx: &App) {
    let fonts: Vec<Cow<'static, [u8]>> = BUNDLED_FONTS
        .iter()
        .map(|bytes| Cow::Borrowed(*bytes))
        .collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("GameVault: failed to register bundled fonts: {err:#}");
    }
}

#[derive(Clone, Copy)]
struct PaletteSpec {
    background: u32,
    sidebar: u32,
    group_box: u32,
    secondary: u32,
    popover: u32,
    border: u32,
    foreground: u32,
    muted_foreground: u32,
    primary: u32,
    primary_foreground: u32,
    success: u32,
    success_foreground: u32,
    warning: u32,
    warning_foreground: u32,
    danger: u32,
    danger_foreground: u32,
    info: u32,
    info_foreground: u32,
}

#[inline]
fn hex(code: u32) -> Hsla {
    rgb(code).into()
}

fn palette_spec(preset: ThemePreset, accent: StudioAccent) -> Option<PaletteSpec> {
    let (dark_acc, dark_acc_fg) = accent.dark_primary_hex();
    let (light_acc, light_acc_fg) = accent.light_primary_hex();
    match preset {
        // FM27 Studio Obsidian Slate Dark (Borderless Tonal Architecture)
        ThemePreset::DefaultDark => Some(PaletteSpec {
            background: 0x13161d,
            sidebar: 0x0d0f14,
            group_box: 0x1a1e28,
            secondary: 0x232937,
            popover: 0x181c26,
            border: 0x252b3b,
            foreground: 0xf2f4f8,
            muted_foreground: 0x959eb3,
            primary: dark_acc,
            primary_foreground: dark_acc_fg,
            success: 0x22d36b,
            success_foreground: 0x04150a,
            warning: 0xf4b731,
            warning_foreground: 0x1a1102,
            danger: 0xff4d57,
            danger_foreground: 0xffffff,
            info: 0x38bdf8,
            info_foreground: 0x082f49,
        }),
        // FM27 Studio Porcelain Light (Borderless Tonal Architecture)
        ThemePreset::DefaultLight => Some(PaletteSpec {
            background: 0xf3f5f9,
            sidebar: 0xe7ebf2,
            group_box: 0xffffff,
            secondary: 0xe9edf5,
            popover: 0xffffff,
            border: 0xdde2ec,
            foreground: 0x141720,
            muted_foreground: 0x5a6378,
            primary: light_acc,
            primary_foreground: light_acc_fg,
            success: 0x10a852,
            success_foreground: 0xffffff,
            warning: 0xd97706,
            warning_foreground: 0xffffff,
            danger: 0xdc2626,
            danger_foreground: 0xffffff,
            info: 0x0284c7,
            info_foreground: 0xffffff,
        }),
        ThemePreset::CatppuccinLatte => Some(PaletteSpec {
            background: 0xeff1f5,
            sidebar: 0xe6e9ef,
            group_box: 0xffffff,
            secondary: 0xdce0e8,
            popover: 0xffffff,
            border: 0xccd0da,
            foreground: 0x4c4f69,
            muted_foreground: 0x6c6f85,
            primary: 0x8839ef,
            primary_foreground: 0xffffff,
            success: 0x40a02b,
            success_foreground: 0xffffff,
            warning: 0xdf8e1d,
            warning_foreground: 0xffffff,
            danger: 0xd20f39,
            danger_foreground: 0xffffff,
            info: 0x1e66f5,
            info_foreground: 0xffffff,
        }),
        ThemePreset::MatchaMilk => Some(PaletteSpec {
            background: 0xf3f7f2,
            sidebar: 0xe3ece2,
            group_box: 0xfbfdfb,
            secondary: 0xe7f0e6,
            popover: 0xfcfefc,
            border: 0xcfe0cd,
            foreground: 0x223027,
            muted_foreground: 0x5c7163,
            primary: 0x468c67,
            primary_foreground: 0xffffff,
            success: 0x4a9468,
            success_foreground: 0xffffff,
            warning: 0xc98a4b,
            warning_foreground: 0xffffff,
            danger: 0xcf6a72,
            danger_foreground: 0xffffff,
            info: 0x5a8fb8,
            info_foreground: 0xffffff,
        }),
        ThemePreset::SkyCloud => Some(PaletteSpec {
            background: 0xf2f7fc,
            sidebar: 0xe0ecf7,
            group_box: 0xfbfdff,
            secondary: 0xe5eff9,
            popover: 0xfcfdff,
            border: 0xcbddf0,
            foreground: 0x213042,
            muted_foreground: 0x5e738c,
            primary: 0x5086d4,
            primary_foreground: 0xffffff,
            success: 0x4e9a7c,
            success_foreground: 0xffffff,
            warning: 0xd19252,
            warning_foreground: 0xffffff,
            danger: 0xd47082,
            danger_foreground: 0xffffff,
            info: 0x5299c7,
            info_foreground: 0xffffff,
        }),
        ThemePreset::RosePineDawn => Some(PaletteSpec {
            background: 0xfaf4ed,
            sidebar: 0xf2e9e1,
            group_box: 0xfffaf3,
            secondary: 0xeee5dc,
            popover: 0xfffaf3,
            border: 0xdfdad9,
            foreground: 0x575279,
            muted_foreground: 0x797593,
            primary: 0xb4637a,
            primary_foreground: 0xffffff,
            success: 0x286983,
            success_foreground: 0xffffff,
            warning: 0xd7827e,
            warning_foreground: 0xffffff,
            danger: 0xb4637a,
            danger_foreground: 0xffffff,
            info: 0x56949f,
            info_foreground: 0xffffff,
        }),
        ThemePreset::CatppuccinMocha => Some(PaletteSpec {
            background: 0x1e1e2e,
            sidebar: 0x181825,
            group_box: 0x313244,
            secondary: 0x313244,
            popover: 0x1e1e2e,
            border: 0x45475a,
            foreground: 0xcdd6f4,
            muted_foreground: 0xa6adc8,
            primary: 0xcba6f7,
            primary_foreground: 0x11111b,
            success: 0xa6e3a1,
            success_foreground: 0x11111b,
            warning: 0xf9e2af,
            warning_foreground: 0x11111b,
            danger: 0xf38ba8,
            danger_foreground: 0x11111b,
            info: 0x89b4fa,
            info_foreground: 0x11111b,
        }),
        ThemePreset::MatchaNight => Some(PaletteSpec {
            background: 0x1c2421,
            sidebar: 0x151c19,
            group_box: 0x25302c,
            secondary: 0x2b3833,
            popover: 0x212b27,
            border: 0x374741,
            foreground: 0xeaf3ee,
            muted_foreground: 0x9db2a7,
            primary: 0x86d4ac,
            primary_foreground: 0x12211a,
            success: 0x9be0a8,
            success_foreground: 0x12211a,
            warning: 0xf3d499,
            warning_foreground: 0x241b0c,
            danger: 0xf29ca8,
            danger_foreground: 0x261115,
            info: 0x93c8f2,
            info_foreground: 0x0f1f2e,
        }),
        ThemePreset::SakuraDusk => Some(PaletteSpec {
            background: 0x221c24,
            sidebar: 0x1a151c,
            group_box: 0x2d2530,
            secondary: 0x352c39,
            popover: 0x27202a,
            border: 0x443849,
            foreground: 0xf7eef2,
            muted_foreground: 0xb5a1ae,
            primary: 0xf4a7bb,
            primary_foreground: 0x261219,
            success: 0x9cd9b8,
            success_foreground: 0x112219,
            warning: 0xf7caa0,
            warning_foreground: 0x26190d,
            danger: 0xf38fa0,
            danger_foreground: 0x261015,
            info: 0xa7c4f5,
            info_foreground: 0x111c2e,
        }),
        ThemePreset::Nord => Some(PaletteSpec {
            background: 0x2e3440,
            sidebar: 0x272c36,
            group_box: 0x3b4252,
            secondary: 0x434c5e,
            popover: 0x3b4252,
            border: 0x4c566a,
            foreground: 0xeceff4,
            muted_foreground: 0xb4bece,
            primary: 0x88c0d0,
            primary_foreground: 0x2e3440,
            success: 0xa3be8c,
            success_foreground: 0x2e3440,
            warning: 0xebcb8b,
            warning_foreground: 0x2e3440,
            danger: 0xbf616a,
            danger_foreground: 0xeceff4,
            info: 0x81a1c1,
            info_foreground: 0x2e3440,
        }),
    }
}

fn apply_palette_to_colors(c: &mut ThemeColor, p: PaletteSpec, is_dark: bool) {
    let bg = hex(p.background);
    let sidebar = hex(p.sidebar);
    let group_box = hex(p.group_box);
    let secondary = hex(p.secondary);
    let popover = hex(p.popover);
    let border = hex(p.border);
    let fg = hex(p.foreground);
    let muted_fg = hex(p.muted_foreground);

    let primary = hex(p.primary);
    let primary_fg = hex(p.primary_foreground);
    let success = hex(p.success);
    let success_fg = hex(p.success_foreground);
    let warning = hex(p.warning);
    let warning_fg = hex(p.warning_foreground);
    let danger = hex(p.danger);
    let danger_fg = hex(p.danger_foreground);
    let info = hex(p.info);
    let info_fg = hex(p.info_foreground);

    let transparent = transparent_black();

    // Derived interactive hover/active shades with crisp contrast across both dark & Bento light surfaces.
    let primary_hover = if is_dark {
        bg.blend(primary.opacity(0.88))
    } else {
        primary.blend(fg.opacity(0.10))
    };
    let primary_active = if is_dark {
        bg.blend(primary.opacity(0.74))
    } else {
        primary.blend(fg.opacity(0.18))
    };

    let secondary_hover = secondary.blend(fg.opacity(if is_dark { 0.08 } else { 0.05 }));
    let secondary_active = secondary.blend(fg.opacity(if is_dark { 0.15 } else { 0.10 }));

    let button_bg = group_box;
    let button_hover = group_box.blend(fg.opacity(if is_dark { 0.08 } else { 0.04 }));
    let button_active = group_box.blend(fg.opacity(if is_dark { 0.15 } else { 0.08 }));

    let success_hover = if is_dark { bg.blend(success.opacity(0.88)) } else { success.blend(fg.opacity(0.10)) };
    let success_active = if is_dark { bg.blend(success.opacity(0.74)) } else { success.blend(fg.opacity(0.18)) };
    let warning_hover = if is_dark { bg.blend(warning.opacity(0.88)) } else { warning.blend(fg.opacity(0.10)) };
    let warning_active = if is_dark { bg.blend(warning.opacity(0.74)) } else { warning.blend(fg.opacity(0.18)) };
    let danger_hover = if is_dark { bg.blend(danger.opacity(0.88)) } else { danger.blend(fg.opacity(0.10)) };
    let danger_active = if is_dark { bg.blend(danger.opacity(0.74)) } else { danger.blend(fg.opacity(0.18)) };
    let info_hover = if is_dark { bg.blend(info.opacity(0.88)) } else { info.blend(fg.opacity(0.10)) };
    let info_active = if is_dark { bg.blend(info.opacity(0.74)) } else { info.blend(fg.opacity(0.18)) };

    let list_even = if is_dark {
        group_box.blend(fg.opacity(0.022))
    } else {
        group_box.blend(fg.opacity(0.02))
    };
    let list_hover = if is_dark {
        group_box.blend(fg.opacity(0.055))
    } else {
        group_box.blend(fg.opacity(0.045))
    };
    let list_active = primary.opacity(if is_dark { 0.14 } else { 0.12 });
    let list_active_border = transparent;

    let sidebar_accent = secondary;

    // Core surfaces & typography
    c.background = bg;
    c.foreground = fg;
    c.border = border;
    c.input = border;
    c.ring = primary.opacity(0.65);
    c.caret = primary;
    c.window_border = border;
    c.overlay = bg.opacity(0.55);

    c.group_box = group_box;
    c.group_box_foreground = fg;
    c.accordion = group_box;
    c.popover = popover;
    c.popover_foreground = fg;
    c.muted = group_box;
    c.muted_foreground = muted_fg;
    c.skeleton = secondary;
    c.description_list_label = group_box;
    c.description_list_label_foreground = muted_fg;

    // Accent & Secondary
    c.accent = secondary;
    c.accent_foreground = fg;
    c.secondary = secondary;
    c.secondary_foreground = fg;
    c.secondary_hover = secondary_hover;
    c.secondary_active = secondary_active;

    // Primary
    c.primary = primary;
    c.primary_foreground = primary_fg;
    c.primary_hover = primary_hover;
    c.primary_active = primary_active;

    // Default, Primary & Secondary Buttons
    c.button = button_bg;
    c.button_foreground = fg;
    c.button_hover = button_hover;
    c.button_active = button_active;

    c.button_primary = primary;
    c.button_primary_foreground = primary_fg;
    c.button_primary_hover = primary_hover;
    c.button_primary_active = primary_active;

    c.button_secondary = secondary;
    c.button_secondary_foreground = fg;
    c.button_secondary_hover = secondary_hover;
    c.button_secondary_active = secondary_active;

    // Semantic statuses + tinted semantic buttons (matching gpui-component convention)
    c.success = success;
    c.success_foreground = success_fg;
    c.success_hover = success_hover;
    c.success_active = success_active;
    c.button_success = success.mix_oklab(transparent, 0.2);
    c.button_success_foreground = success;
    c.button_success_hover = success.mix_oklab(transparent, 0.3);
    c.button_success_active = success.mix_oklab(transparent, 0.4);

    c.warning = warning;
    c.warning_foreground = warning_fg;
    c.warning_hover = warning_hover;
    c.warning_active = warning_active;
    c.button_warning = warning.mix_oklab(transparent, 0.2);
    c.button_warning_foreground = warning;
    c.button_warning_hover = warning.mix_oklab(transparent, 0.3);
    c.button_warning_active = warning.mix_oklab(transparent, 0.4);

    c.danger = danger;
    c.danger_foreground = danger_fg;
    c.danger_hover = danger_hover;
    c.danger_active = danger_active;
    c.button_danger = danger.mix_oklab(transparent, 0.2);
    c.button_danger_foreground = danger;
    c.button_danger_hover = danger.mix_oklab(transparent, 0.3);
    c.button_danger_active = danger.mix_oklab(transparent, 0.4);

    c.info = info;
    c.info_foreground = info_fg;
    c.info_hover = info_hover;
    c.info_active = info_active;
    c.button_info = info.mix_oklab(transparent, 0.2);
    c.button_info_foreground = info;
    c.button_info_hover = info.mix_oklab(transparent, 0.3);
    c.button_info_active = info.mix_oklab(transparent, 0.4);

    // Sidebar
    c.sidebar = sidebar;
    c.sidebar_foreground = fg;
    c.sidebar_border = transparent;
    c.sidebar_accent = sidebar_accent;
    c.sidebar_accent_foreground = fg;
    c.sidebar_primary = primary;
    c.sidebar_primary_foreground = primary_fg;

    // Chrome: TitleBar (lives on main canvas), StatusBar & Tabs
    c.title_bar = bg;
    c.title_bar_border = transparent;
    c.status_bar = sidebar;
    c.status_bar_border = transparent;
    c.tab_bar = bg;
    c.tab_bar_segmented = secondary;
    c.tab = transparent;
    c.tab_foreground = muted_fg;
    c.tab_active = group_box;
    c.tab_active_foreground = fg;

    // Lists & Tables
    c.list = group_box;
    c.list_even = list_even;
    c.list_head = group_box;
    c.list_hover = list_hover;
    c.list_active = list_active;
    c.list_active_border = list_active_border;
    c.list_highlight_foreground = primary;

    c.table = group_box;
    c.table_even = list_even;
    c.table_head = group_box;
    c.table_head_foreground = muted_fg;
    c.table_foot = group_box;
    c.table_foot_foreground = muted_fg;
    c.table_hover = list_hover;
    c.table_active = list_active;
    c.table_active_border = list_active_border;
    c.table_row_border = transparent;

    // Scrollbars, Selection, Links & Form controls
    c.scrollbar = transparent;
    c.scrollbar_thumb = border.blend(fg.opacity(0.18)).opacity(0.85);
    c.scrollbar_thumb_hover = border.blend(fg.opacity(0.32));
    c.selection = primary.opacity(0.28);
    c.drag_border = primary;
    c.drop_target = primary.opacity(0.18);

    c.link = primary;
    c.link_hover = primary.blend(fg.opacity(0.2));
    c.link_active = primary_active;

    c.progress_bar = primary;
    c.slider_bar = primary;
    c.slider_thumb = primary_fg;
    c.switch = if is_dark { border } else { hex(0xcbd5e1) };
    c.switch_thumb = if is_dark { fg } else { hex(0xffffff) };

    // Base & Chart hues
    c.red = danger;
    c.red_light = bg.blend(danger.opacity(0.8));
    c.green = success;
    c.green_light = bg.blend(success.opacity(0.8));
    c.blue = info;
    c.blue_light = bg.blend(info.opacity(0.8));
    c.yellow = warning;
    c.yellow_light = bg.blend(warning.opacity(0.8));
    c.magenta = primary;
    c.magenta_light = bg.blend(primary.opacity(0.8));
    c.cyan = info;
    c.cyan_light = bg.blend(info.opacity(0.8));

    // Distinct high-contrast chart palette (never blends primary & info together, e.g. on Nord)
    let chart_purple = if is_dark { hex(0xb48ead) } else { hex(0x7c3aed) };
    c.chart_1 = primary;
    c.chart_2 = warning;
    c.chart_3 = chart_purple;
    c.chart_4 = success;
    c.chart_5 = danger;
    c.chart_bullish = success;
    c.chart_bearish = danger;
    c.chart_grid = border.opacity(0.6);
}

/// Borderless Tonal Surface Architecture (FM27 Studio zero-1px-border system).
/// Cards and containers separate purely through tonal elevation + soft shadows.
pub fn card_hairline_border(_is_dark: bool) -> Hsla {
    transparent_black()
}

/// Recessed tonal well color (search inputs, segmented tracks, progress tracks, kbd chips).
/// Mirrors FM27 Studio `--bg-well` (`#0f1218` dark / `#e5e9f1` light) for any theme preset.
pub fn surface_well(is_dark: bool, theme: &ThemeColor) -> Hsla {
    if is_dark {
        theme.background.blend(theme.sidebar.opacity(0.78))
    } else {
        theme.background.blend(theme.sidebar.opacity(0.68))
    }
}

/// Elevated tonal surface hover state (FM27 Studio `--bg-elevated-hover`).
pub fn surface_elevated_hover(is_dark: bool, theme: &ThemeColor) -> Hsla {
    theme
        .secondary
        .blend(theme.foreground.opacity(if is_dark { 0.08 } else { 0.05 }))
}

/// Interactive card hover lift tint (FM27 Studio `--bg-card-hover`).
pub fn surface_card_hover(is_dark: bool, theme: &ThemeColor) -> Hsla {
    if is_dark {
        theme.group_box.blend(theme.foreground.opacity(0.04))
    } else {
        theme.group_box.blend(theme.background.opacity(0.28))
    }
}

/// Alternating zebra row tint (FM27 Studio `--bg-row-alt`).
pub fn surface_row_alt(is_dark: bool) -> Hsla {
    if is_dark {
        hsla(0., 0., 1.0, 0.02)
    } else {
        hsla(0.62, 0.45, 0.11, 0.022)
    }
}

/// Subtle row hover tint (FM27 Studio `--bg-row-hover`).
pub fn surface_row_hover(is_dark: bool) -> Hsla {
    if is_dark {
        hsla(0., 0., 1.0, 0.05)
    } else {
        hsla(0.62, 0.45, 0.11, 0.05)
    }
}

/// Soft accent wash (FM27 Studio `--accent-soft`).
pub fn accent_soft(theme: &ThemeColor) -> Hsla {
    theme.primary.opacity(0.13)
}

/// Subtle muted ink for section eyebrows & tertiary captions (FM27 Studio `--ink-muted`).
pub fn muted_ink(theme: &ThemeColor) -> Hsla {
    theme.muted_foreground.opacity(0.76)
}

/// Apply one of GameVault's curated themes + studio accent + UI font & font size to GPUI's global `Theme`.
///
/// Resets clean dark/light base tokens via `Theme::change` first, then applies
/// preset palette overrides, font family, and font size via `Theme::update` + `window.set_rem_size`
/// so `Theme.colors`, `Theme.tokens`, and `rem`-based text sizes stay completely synchronized.
pub fn apply_theme_preset(
    preset: ThemePreset,
    accent: StudioAccent,
    ui_font: UiFont,
    font_size_px: f32,
    mut window: Option<&mut Window>,
    cx: &mut App,
) {
    let is_dark = preset.is_dark();
    let mode = if is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    let clamped_size = clamp_ui_font_size(font_size_px);
    Theme::change(mode, window.as_deref_mut(), cx);

    let font_name = SharedString::from(ui_font.family_name());
    let mono_name = SharedString::from(STUDIO_MONO_FONT);
    if let Some(spec) = palette_spec(preset, accent) {
        Theme::update(cx, |theme| {
            apply_palette_to_colors(&mut theme.colors, spec, is_dark);
            theme.font_family = font_name;
            theme.mono_font_family = mono_name;
            theme.font_size = px(clamped_size);
        });
    } else {
        Theme::update(cx, |theme| {
            theme.font_family = font_name;
            theme.mono_font_family = mono_name;
            theme.font_size = px(clamped_size);
        });
    }

    if let Some(win) = window {
        win.set_rem_size(px(clamped_size));
        win.refresh();
    }
}

/// Update only the active UI font family without resetting theme colors.
pub fn apply_ui_font(ui_font: UiFont, cx: &mut App) {
    let font_name = SharedString::from(ui_font.family_name());
    let mono_name = SharedString::from(STUDIO_MONO_FONT);
    Theme::update(cx, |theme| {
        theme.font_family = font_name;
        theme.mono_font_family = mono_name;
    });
}

/// Update global application font size (`rem` root scale + Theme font size) instantaneously.
pub fn apply_ui_font_size(font_size_px: f32, window: Option<&mut Window>, cx: &mut App) {
    let clamped = clamp_ui_font_size(font_size_px);
    Theme::update(cx, |theme| {
        theme.font_size = px(clamped);
    });
    if let Some(win) = window {
        win.set_rem_size(px(clamped));
        win.refresh();
    }
}

/// Return `(background_preview, accent_preview)` colors for rendering theme selector pills.
pub fn theme_swatch_color(preset: ThemePreset) -> (Hsla, Hsla) {
    match preset {
        ThemePreset::DefaultDark => (hex(0x0d0f14), hex(0x22d36b)),
        ThemePreset::DefaultLight => (hex(0xe7ebf2), hex(0x10a852)),
        ThemePreset::CatppuccinMocha => (hex(0x1e1e2e), hex(0xcba6f7)),
        ThemePreset::CatppuccinLatte => (hex(0xe6e9ef), hex(0x8839ef)),
        ThemePreset::MatchaNight => (hex(0x1c2421), hex(0x86d4ac)),
        ThemePreset::MatchaMilk => (hex(0xe3ece2), hex(0x468c67)),
        ThemePreset::SakuraDusk => (hex(0x221c24), hex(0xf4a7bb)),
        ThemePreset::RosePineDawn => (hex(0xf2e9e1), hex(0xb4637a)),
        ThemePreset::Nord => (hex(0x2e3440), hex(0x88c0d0)),
        ThemePreset::SkyCloud => (hex(0xe0ecf7), hex(0x5086d4)),
    }
}

pub fn studio_accent_swatch(accent: StudioAccent) -> Hsla {
    hex(accent.swatch_hex())
}

static DOMINANT_ACCENT_CACHE: OnceLock<Mutex<HashMap<PathBuf, Hsla>>> = OnceLock::new();

fn accent_cache() -> &'static Mutex<HashMap<PathBuf, Hsla>> {
    DOMINANT_ACCENT_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Compute a dominant vibrant non-gray accent color from an image file on disk.
///
/// Downsamples to a 16x16 thumbnail for fast extraction, weights vivid mid-tone
/// pixels using circular hue averaging, and caches results in memory so repeated
/// Inspector renders are O(1).
pub fn extract_dominant_accent(image_path: &Path) -> Option<Hsla> {
    if let Ok(cache) = accent_cache().lock() {
        if let Some(&cached) = cache.get(image_path) {
            return Some(cached);
        }
    }

    let img = image::open(image_path).ok()?;
    let accent = compute_dominant_accent_from_image(&img)?;

    if let Ok(mut cache) = accent_cache().lock() {
        cache.insert(image_path.to_path_buf(), accent);
    }

    Some(accent)
}

fn compute_dominant_accent_from_image(img: &image::DynamicImage) -> Option<Hsla> {
    let thumb = img.thumbnail(16, 16).to_rgba8();

    let mut sin_sum: f64 = 0.0;
    let mut cos_sum: f64 = 0.0;
    let mut sat_sum: f64 = 0.0;
    let mut light_sum: f64 = 0.0;
    let mut vibrant_weight_sum: f64 = 0.0;

    let mut fallback_r: f64 = 0.0;
    let mut fallback_g: f64 = 0.0;
    let mut fallback_b: f64 = 0.0;
    let mut opaque_count: u64 = 0;

    for pixel in thumb.pixels() {
        let [r, g, b, a] = pixel.0;
        if a < 128 {
            continue;
        }
        let rf = r as f32 / 255.0;
        let gf = g as f32 / 255.0;
        let bf = b as f32 / 255.0;

        fallback_r += rf as f64;
        fallback_g += gf as f64;
        fallback_b += bf as f64;
        opaque_count += 1;

        let c: Hsla = Rgba {
            r: rf,
            g: gf,
            b: bf,
            a: 1.0,
        }
        .into();

        // Filter out near-gray, near-black, and washed-out highlight pixels.
        if c.s < 0.16 || c.l < 0.10 || c.l > 0.92 {
            continue;
        }

        let midtone_factor = (1.0 - (2.0 * c.l - 1.0).abs()).max(0.15);
        let weight = (c.s * c.s * midtone_factor) as f64;
        let angle = (c.h as f64) * std::f64::consts::TAU;

        cos_sum += angle.cos() * weight;
        sin_sum += angle.sin() * weight;
        sat_sum += (c.s as f64) * weight;
        light_sum += (c.l as f64) * weight;
        vibrant_weight_sum += weight;
    }

    if vibrant_weight_sum > 1e-6 {
        let avg_angle = sin_sum.atan2(cos_sum).rem_euclid(std::f64::consts::TAU);
        let h = (avg_angle / std::f64::consts::TAU) as f32;
        let s = ((sat_sum / vibrant_weight_sum) as f32).clamp(0.45, 0.85);
        let l = ((light_sum / vibrant_weight_sum) as f32).clamp(0.48, 0.65);
        return Some(hsla(h, s, l, 1.0));
    }

    if opaque_count == 0 {
        return None;
    }

    let inv = 1.0 / opaque_count as f64;
    let avg_rgb = Rgba {
        r: (fallback_r * inv) as f32,
        g: (fallback_g * inv) as f32,
        b: (fallback_b * inv) as f32,
        a: 1.0,
    };
    Some(avg_rgb.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba as ImgRgba};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_png(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "gamevault_theme_test_{tag}_{}_{nanos}.png",
            std::process::id()
        ))
    }

    #[test]
    fn theme_swatches_are_distinct_and_match_polarity() {
        let mut seen = Vec::new();
        for preset in ThemePreset::ALL {
            let (bg, accent) = theme_swatch_color(preset);
            assert!((bg.a - 1.0).abs() < 1e-5);
            assert!((accent.a - 1.0).abs() < 1e-5);
            if preset.is_dark() {
                assert!(
                    bg.l < 0.30,
                    "dark preset {:?} background should be dark, got l={}",
                    preset,
                    bg.l
                );
                assert!(
                    accent.l > bg.l + 0.25,
                    "dark preset {:?} accent should contrast against background",
                    preset
                );
            } else {
                assert!(bg.l > 0.85, "light preset background should be light");
                assert!(
                    accent.l < 0.60,
                    "light preset accent should contrast cleanly against light canvas"
                );
            }
            assert!(
                !seen.contains(&(bg, accent)),
                "duplicate swatch for {:?}",
                preset
            );
            seen.push((bg, accent));
        }
    }

    #[test]
    fn preset_palettes_populate_exact_curated_tokens_and_derived_shades() {
        let mut studio_dark = *ThemeColor::dark();
        apply_palette_to_colors(
            &mut studio_dark,
            palette_spec(ThemePreset::DefaultDark, StudioAccent::Emerald).unwrap(),
            true,
        );
        assert_eq!(studio_dark.sidebar, hex(0x0d0f14));
        assert_eq!(studio_dark.background, hex(0x13161d));
        assert_eq!(studio_dark.group_box, hex(0x1a1e28));
        assert_eq!(studio_dark.secondary, hex(0x232937));
        assert_eq!(studio_dark.primary, hex(0x22d36b));
        assert_eq!(studio_dark.sidebar_accent, hex(0x232937));

        let mut mocha = *ThemeColor::dark();
        apply_palette_to_colors(
            &mut mocha,
            palette_spec(ThemePreset::CatppuccinMocha, StudioAccent::Emerald).unwrap(),
            true,
        );
        assert_eq!(mocha.background, hex(0x1e1e2e));
        assert_eq!(mocha.sidebar, hex(0x181825));
        assert_eq!(mocha.group_box, hex(0x313244));
        assert_eq!(mocha.secondary, hex(0x313244));
        assert_eq!(mocha.foreground, hex(0xcdd6f4));
        assert_eq!(mocha.primary, hex(0xcba6f7));
        assert_eq!(mocha.success, hex(0xa6e3a1));
        assert_eq!(mocha.warning, hex(0xf9e2af));
        assert_eq!(mocha.danger, hex(0xf38ba8));
        assert_eq!(mocha.info, hex(0x89b4fa));
        assert_eq!(mocha.border, hex(0x45475a));
        assert_ne!(mocha.button_hover, mocha.button);
        assert_ne!(mocha.primary_hover, mocha.primary);
        assert_ne!(mocha.sidebar_accent, mocha.sidebar);
        assert!(mocha.list_active.a > 0.0 && mocha.list_active.a <= 0.3);

        let mut studio_light = *ThemeColor::light();
        apply_palette_to_colors(
            &mut studio_light,
            palette_spec(ThemePreset::DefaultLight, StudioAccent::Emerald).unwrap(),
            false,
        );
        assert_eq!(studio_light.background, hex(0xf3f5f9));
        assert_eq!(studio_light.sidebar, hex(0xe7ebf2));
        assert_eq!(studio_light.group_box, hex(0xffffff));
        assert_eq!(studio_light.primary, hex(0x10a852));
        assert_eq!(studio_light.sidebar_accent, hex(0xe9edf5));

        let mut matcha_night = *ThemeColor::dark();
        apply_palette_to_colors(
            &mut matcha_night,
            palette_spec(ThemePreset::MatchaNight, StudioAccent::Emerald).unwrap(),
            true,
        );
        assert_eq!(matcha_night.background, hex(0x1c2421));
        assert_eq!(matcha_night.sidebar, hex(0x151c19));
        assert_eq!(matcha_night.group_box, hex(0x25302c));
        assert_eq!(matcha_night.primary, hex(0x86d4ac));
        assert_eq!(matcha_night.info, hex(0x93c8f2));
        assert_eq!(matcha_night.success, hex(0x9be0a8));
        assert_eq!(matcha_night.warning, hex(0xf3d499));

        let mut sakura = *ThemeColor::dark();
        apply_palette_to_colors(
            &mut sakura,
            palette_spec(ThemePreset::SakuraDusk, StudioAccent::Emerald).unwrap(),
            true,
        );
        assert_eq!(sakura.background, hex(0x221c24));
        assert_eq!(sakura.sidebar, hex(0x1a151c));
        assert_eq!(sakura.group_box, hex(0x2d2530));
        assert_eq!(sakura.border, hex(0x443849));
        assert_eq!(sakura.primary, hex(0xf4a7bb));
        assert!(sakura.button_hover.l > sakura.button.l);

        // Verify legacy theme aliases deserialize cleanly into the new pastel presets
        assert_eq!(
            serde_json::from_str::<ThemePreset>("\"LinearPaper\"").unwrap(),
            ThemePreset::MatchaMilk
        );
        assert_eq!(
            serde_json::from_str::<ThemePreset>("\"NordSnow\"").unwrap(),
            ThemePreset::SkyCloud
        );
        assert_eq!(
            serde_json::from_str::<ThemePreset>("\"MidnightIndigo\"").unwrap(),
            ThemePreset::MatchaNight
        );
        assert_eq!(
            serde_json::from_str::<ThemePreset>("\"OledBlack\"").unwrap(),
            ThemePreset::SakuraDusk
        );

        let mut nord = *ThemeColor::dark();
        apply_palette_to_colors(
            &mut nord,
            palette_spec(ThemePreset::Nord, StudioAccent::Emerald).unwrap(),
            true,
        );
        assert_eq!(nord.background, hex(0x2e3440));
        assert_eq!(nord.sidebar, hex(0x272c36));
        assert_eq!(nord.group_box, hex(0x3b4252));
        assert_eq!(nord.foreground, hex(0xeceff4));
        assert_eq!(nord.primary, hex(0x88c0d0));
        assert_eq!(nord.success, hex(0xa3be8c));
        assert_eq!(nord.warning, hex(0xebcb8b));
        assert_eq!(nord.danger, hex(0xbf616a));

        // Verify balanced 5 Light + 5 Dark themes and paired toggle counterparts
        assert_eq!(ThemePreset::LIGHT.len(), 5);
        assert_eq!(ThemePreset::DARK.len(), 5);
        for preset in ThemePreset::ALL {
            assert!(palette_spec(preset, StudioAccent::Emerald).is_some());
            assert_ne!(preset.is_dark(), preset.toggled_counterpart().is_dark());
            assert_eq!(preset.toggled_counterpart().toggled_counterpart(), preset);
        }
        // Verify curated UI fonts (FM27 Studio Plus Jakarta Sans default + Inter + system fonts)
        assert_eq!(UiFont::default(), UiFont::PlusJakartaSans);
        assert_eq!(UiFont::PlusJakartaSans.family_name(), "Plus Jakarta Sans");
        assert_eq!(UiFont::Inter.family_name(), "Inter");
        assert_eq!(STUDIO_MONO_FONT, "JetBrains Mono");
        assert_eq!(BUNDLED_FONTS.len(), 13);
        for bytes in BUNDLED_FONTS {
            assert!(bytes.len() > 16_000, "bundled font payload looks truncated");
            assert_eq!(&bytes[0..4], &[0x00, 0x01, 0x00, 0x00], "expected TrueType sfnt header");
        }
        assert!(APP_LOGO_PNG_BYTES.len() > 4_000, "bundled app logo looks truncated");
        assert_eq!(
            &APP_LOGO_PNG_BYTES[0..8],
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A],
            "expected valid PNG magic header for embedded GameVault logo"
        );
        let mut font_names = std::collections::HashSet::new();
        for f in UiFont::ALL {
            assert!(!f.family_name().is_empty());
            assert!(font_names.insert(f.family_name()));
        }
        assert_eq!(clamp_ui_font_size(8.0), crate::models::UI_FONT_SIZE_MIN);
        assert_eq!(clamp_ui_font_size(32.0), crate::models::UI_FONT_SIZE_MAX);
        assert_eq!(clamp_ui_font_size(f32::NAN), crate::models::UI_FONT_SIZE_DEFAULT);
        assert_eq!(clamp_ui_font_size(15.0), 15.0);
        // Legacy font aliases deserialize cleanly
        let legacy_var: UiFont = serde_json::from_str("\"SegoeVariable\"").unwrap();
        assert_eq!(legacy_var, UiFont::System);
        let legacy_mont: UiFont = serde_json::from_str("\"Montserrat\"").unwrap();
        assert_eq!(legacy_mont, UiFont::BahnschriftCompact);
    }

    #[test]
    fn extracts_vibrant_dominant_accent_ignoring_gray_background_and_caches_result() {
        // Build a 64x64 PNG: mostly neutral dark gray with a vivid cyan-blue emblem in the middle.
        let mut img = ImageBuffer::from_pixel(64, 64, ImgRgba([28u8, 28u8, 28u8, 255u8]));
        for y in 20..44 {
            for x in 20..44 {
                img.put_pixel(x, y, ImgRgba([20u8, 190u8, 245u8, 255u8]));
            }
        }
        let path = unique_temp_png("vibrant_cyan");
        img.save(&path).expect("save test png");

        let accent = extract_dominant_accent(&path).expect("should extract dominant accent");
        // Cyan hue sits near ~0.54 (195 deg / 360 deg).
        assert!(
            (accent.h - 0.54).abs() < 0.08,
            "expected cyan hue near 0.54, got h={}",
            accent.h
        );
        assert!(accent.s >= 0.45, "expected vibrant saturation, got {}", accent.s);
        assert!(
            (0.45..=0.70).contains(&accent.l),
            "expected readable midtone lightness, got {}",
            accent.l
        );

        // Remove the file on disk and verify the O(1) memory cache returns the exact same color.
        let _ = std::fs::remove_file(&path);
        let cached = extract_dominant_accent(&path).expect("should hit memory cache");
        assert_eq!(cached, accent);
    }

    #[test]
    fn handles_grayscale_and_missing_images_gracefully() {
        let gray_img = ImageBuffer::from_pixel(32, 32, ImgRgba([120u8, 120u8, 120u8, 255u8]));
        let path = unique_temp_png("gray");
        gray_img.save(&path).expect("save gray png");

        let accent = extract_dominant_accent(&path).expect("grayscale image should fall back safely");
        let _ = std::fs::remove_file(&path);
        assert!(!accent.h.is_nan() && !accent.s.is_nan() && !accent.l.is_nan());
        assert!(accent.s < 0.05);

        let missing = unique_temp_png("does_not_exist");
        assert_eq!(extract_dominant_accent(&missing), None);
    }
}
