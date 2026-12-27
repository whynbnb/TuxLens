//! Small visual language for TuxLens: deep ink surfaces, teal accent, amber
//! for memory, sky for network.  Kept in one place so every view stays coherent.

use gpui::{Hsla, rgb};

use crate::model::{ProcessCategory, ProcessKind};

pub const FONT_SANS: &str = "Noto Sans CJK SC";
pub const FONT_MONO: &str = "JetBrains Mono";

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub fn bg() -> Hsla {
    c(0x080c11)
}
pub fn sidebar() -> Hsla {
    c(0x0b1017)
}
pub fn panel() -> Hsla {
    c(0x0f161f)
}
pub fn surface() -> Hsla {
    c(0x141d28)
}
pub fn surface_hi() -> Hsla {
    c(0x1a2634)
}
pub fn raised() -> Hsla {
    c(0x1f2d3d)
}
pub fn input() -> Hsla {
    c(0x0b121a)
}
pub fn border() -> Hsla {
    c(0x1e2c3a)
}
pub fn border_soft() -> Hsla {
    c(0x16212c)
}
pub fn border_strong() -> Hsla {
    c(0x2c4054)
}
pub fn text() -> Hsla {
    c(0xe9f1f8)
}
pub fn text_dim() -> Hsla {
    c(0xa7b8c9)
}
pub fn text_muted() -> Hsla {
    c(0x6c8196)
}
pub fn text_faint() -> Hsla {
    c(0x4a5c6f)
}
pub fn accent() -> Hsla {
    c(0x2dd4bf)
}
pub fn accent_hi() -> Hsla {
    c(0x7ff3e3)
}
pub fn blue() -> Hsla {
    c(0x60a5fa)
}
pub fn amber() -> Hsla {
    c(0xf5b84b)
}
pub fn rose() -> Hsla {
    c(0xfb7185)
}
pub fn violet() -> Hsla {
    c(0xa78bfa)
}
pub fn sky() -> Hsla {
    c(0x7dd3fc)
}
pub fn lime() -> Hsla {
    c(0xa3e635)
}
pub fn danger() -> Hsla {
    c(0xf87171)
}
pub fn warning() -> Hsla {
    c(0xfbbf24)
}
pub fn cpu() -> Hsla {
    c(0x5eead4)
}
pub fn mem() -> Hsla {
    c(0xf5b84b)
}
pub fn net_rx() -> Hsla {
    c(0x60a5fa)
}
pub fn net_tx() -> Hsla {
    c(0xf472b6)
}

pub fn cat_system() -> Hsla {
    c(0x7dd3fc)
}
pub fn cat_desktop() -> Hsla {
    c(0x5eead4)
}
pub fn cat_service() -> Hsla {
    c(0xfbbf24)
}
pub fn cat_other() -> Hsla {
    c(0xa78bfa)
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
        "leaf" => c(0x34d399),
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
