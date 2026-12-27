//! Visual language for TuxLens. The original deep ink surfaces stay the
//! default; a bright, low-contrast light palette mirrors every semantic token
//! so widgets never need to know which theme is active.
//!
//! The active appearance is a process-wide setting updated by the settings
//! controller before windows are notified, so every `theme::*()` call during
//! the next frame resolves against the new palette.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use gpui::{Hsla, rgb, rgba};

use crate::model::{ProcessCategory, ProcessKind};

pub const FONT_SANS: &str = "Noto Sans CJK SC";
pub const FONT_MONO: &str = "JetBrains Mono";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Appearance {
    Dark,
    Light,
}

static APPEARANCE: AtomicU8 = AtomicU8::new(0);

pub fn appearance() -> Appearance {
    if APPEARANCE.load(Ordering::Relaxed) == 1 {
        Appearance::Light
    } else {
        Appearance::Dark
    }
}

pub fn set_appearance(appearance: Appearance) {
    APPEARANCE.store(
        match appearance {
            Appearance::Dark => 0,
            Appearance::Light => 1,
        },
        Ordering::Relaxed,
    );
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn overlay_color(hex: u32) -> Hsla {
    rgba(hex).into()
}

struct Palette {
    bg: u32,
    sidebar: u32,
    panel: u32,
    surface: u32,
    surface_hi: u32,
    raised: u32,
    input: u32,
    border: u32,
    border_soft: u32,
    border_strong: u32,
    text: u32,
    text_dim: u32,
    text_muted: u32,
    text_faint: u32,
    accent: u32,
    accent_hi: u32,
    on_accent: u32,
    blue: u32,
    amber: u32,
    rose: u32,
    violet: u32,
    sky: u32,
    lime: u32,
    danger: u32,
    warning: u32,
    cpu: u32,
    mem: u32,
    net_rx: u32,
    net_tx: u32,
    cat_system: u32,
    cat_desktop: u32,
    cat_service: u32,
    cat_other: u32,
    leaf: u32,
    overlay: u32,
    overlay_strong: u32,
    row_alt: u32,
}

const DARK: Palette = Palette {
    bg: 0x080c11,
    sidebar: 0x0b1017,
    panel: 0x0f161f,
    surface: 0x141d28,
    surface_hi: 0x1a2634,
    raised: 0x1f2d3d,
    input: 0x0b121a,
    border: 0x1e2c3a,
    border_soft: 0x16212c,
    border_strong: 0x2c4054,
    text: 0xe9f1f8,
    text_dim: 0xa7b8c9,
    text_muted: 0x6c8196,
    text_faint: 0x4a5c6f,
    accent: 0x2dd4bf,
    accent_hi: 0x7ff3e3,
    on_accent: 0x080c11,
    blue: 0x60a5fa,
    amber: 0xf5b84b,
    rose: 0xfb7185,
    violet: 0xa78bfa,
    sky: 0x7dd3fc,
    lime: 0xa3e635,
    danger: 0xf87171,
    warning: 0xfbbf24,
    cpu: 0x5eead4,
    mem: 0xf5b84b,
    net_rx: 0x60a5fa,
    net_tx: 0xf472b6,
    cat_system: 0x7dd3fc,
    cat_desktop: 0x5eead4,
    cat_service: 0xfbbf24,
    cat_other: 0xa78bfa,
    leaf: 0x34d399,
    overlay: 0x03070bd9,
    overlay_strong: 0x03070be0,
    row_alt: 0xffffff05,
};

const LIGHT: Palette = Palette {
    bg: 0xf3f5f8,
    sidebar: 0xedf1f5,
    panel: 0xffffff,
    surface: 0xf4f7fa,
    surface_hi: 0xe9eef4,
    raised: 0xdde6ee,
    input: 0xfbfcfd,
    border: 0xd3dce5,
    border_soft: 0xe2e8ee,
    border_strong: 0xb7c5d3,
    text: 0x14212d,
    text_dim: 0x405466,
    text_muted: 0x5f7385,
    text_faint: 0x8a99a8,
    accent: 0x0d9488,
    accent_hi: 0x0b756d,
    on_accent: 0xffffff,
    blue: 0x2563eb,
    amber: 0xb45309,
    rose: 0xdb2777,
    violet: 0x7c3aed,
    sky: 0x0369a1,
    lime: 0x4d7c0f,
    danger: 0xdc2626,
    warning: 0xc2740a,
    cpu: 0x0f8f83,
    mem: 0xb45309,
    net_rx: 0x2563eb,
    net_tx: 0xd61f70,
    cat_system: 0x0369a1,
    cat_desktop: 0x0f766e,
    cat_service: 0xb45309,
    cat_other: 0x6d28d9,
    leaf: 0x059669,
    overlay: 0x0f172a80,
    overlay_strong: 0x0f172a99,
    row_alt: 0x0f172a06,
};

fn palette() -> &'static Palette {
    static DARK_PALETTE: OnceLock<Palette> = OnceLock::new();
    static LIGHT_PALETTE: OnceLock<Palette> = OnceLock::new();
    match appearance() {
        Appearance::Dark => DARK_PALETTE.get_or_init(|| Palette { ..DARK }),
        Appearance::Light => LIGHT_PALETTE.get_or_init(|| Palette { ..LIGHT }),
    }
}

// ---------------------------------------------------------------------------
// Semantic color tokens
// ---------------------------------------------------------------------------

pub fn bg() -> Hsla {
    c(palette().bg)
}
pub fn sidebar() -> Hsla {
    c(palette().sidebar)
}
pub fn panel() -> Hsla {
    c(palette().panel)
}
pub fn surface() -> Hsla {
    c(palette().surface)
}
pub fn surface_hi() -> Hsla {
    c(palette().surface_hi)
}
pub fn raised() -> Hsla {
    c(palette().raised)
}
pub fn input() -> Hsla {
    c(palette().input)
}
pub fn border() -> Hsla {
    c(palette().border)
}
pub fn border_soft() -> Hsla {
    c(palette().border_soft)
}
pub fn border_strong() -> Hsla {
    c(palette().border_strong)
}
pub fn text() -> Hsla {
    c(palette().text)
}
pub fn text_dim() -> Hsla {
    c(palette().text_dim)
}
pub fn text_muted() -> Hsla {
    c(palette().text_muted)
}
pub fn text_faint() -> Hsla {
    c(palette().text_faint)
}
pub fn accent() -> Hsla {
    c(palette().accent)
}
/// Stronger accent for accent-colored text and hover fills.
pub fn accent_hi() -> Hsla {
    c(palette().accent_hi)
}
/// Foreground for content placed on top of `accent()` or `danger()` fills.
pub fn on_accent() -> Hsla {
    c(palette().on_accent)
}
pub fn blue() -> Hsla {
    c(palette().blue)
}
pub fn amber() -> Hsla {
    c(palette().amber)
}
pub fn rose() -> Hsla {
    c(palette().rose)
}
pub fn violet() -> Hsla {
    c(palette().violet)
}
pub fn sky() -> Hsla {
    c(palette().sky)
}
pub fn lime() -> Hsla {
    c(palette().lime)
}
pub fn danger() -> Hsla {
    c(palette().danger)
}
pub fn warning() -> Hsla {
    c(palette().warning)
}
pub fn cpu() -> Hsla {
    c(palette().cpu)
}
pub fn mem() -> Hsla {
    c(palette().mem)
}
pub fn net_rx() -> Hsla {
    c(palette().net_rx)
}
pub fn net_tx() -> Hsla {
    c(palette().net_tx)
}
/// Dimmed backdrop behind modal cards and pickers.
pub fn overlay() -> Hsla {
    overlay_color(palette().overlay)
}
/// Slightly denser backdrop used behind the full-height picker sheet.
pub fn overlay_strong() -> Hsla {
    overlay_color(palette().overlay_strong)
}
/// Subtle zebra stripe for alternating table rows.
pub fn row_alt() -> Hsla {
    overlay_color(palette().row_alt)
}

pub fn cat_system() -> Hsla {
    c(palette().cat_system)
}
pub fn cat_desktop() -> Hsla {
    c(palette().cat_desktop)
}
pub fn cat_service() -> Hsla {
    c(palette().cat_service)
}
pub fn cat_other() -> Hsla {
    c(palette().cat_other)
}

pub fn category_color(category: ProcessCategory) -> Hsla {
    match category {
        ProcessCategory::System => cat_system(),
        ProcessCategory::Desktop => cat_desktop(),
        ProcessCategory::Service => cat_service(),
        ProcessCategory::Other => cat_other(),
    }
}

pub fn kind_color(kind: ProcessKind) -> Hsla {
    category_color(kind.category())
}

pub fn group_icon_color(icon: &str) -> Hsla {
    match icon {
        "bolt" => amber(),
        "code" => blue(),
        "globe" => accent(),
        "cube" => violet(),
        "terminal" => lime(),
        "leaf" => c(palette().leaf),
        "star" => rose(),
        _ => sky(),
    }
}

pub fn category_icon(category: ProcessCategory) -> &'static str {
    match category {
        ProcessCategory::System => "layers",
        ProcessCategory::Desktop => "monitor",
        ProcessCategory::Service => "server",
        ProcessCategory::Other => "box",
    }
}

pub fn kind_icon(kind: ProcessKind) -> &'static str {
    match kind {
        ProcessKind::Kernel => "cpu",
        ProcessKind::System => "layers",
        ProcessKind::Desktop => "monitor",
        ProcessKind::Service => "server",
        ProcessKind::Other => "box",
    }
}

/// Colors for the miniature window previews on the settings page.
pub struct PreviewPalette {
    pub bg: Hsla,
    pub sidebar: Hsla,
    pub panel: Hsla,
    pub border: Hsla,
    pub accent: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub ok: Hsla,
}

pub fn preview_palette(appearance: Appearance) -> PreviewPalette {
    let p = match appearance {
        Appearance::Dark => &DARK,
        Appearance::Light => &LIGHT,
    };
    PreviewPalette {
        bg: c(p.bg),
        sidebar: c(p.sidebar),
        panel: c(p.panel),
        border: c(p.border),
        accent: c(p.accent),
        text: c(p.text),
        muted: c(p.text_muted),
        ok: c(p.cat_desktop),
    }
}
