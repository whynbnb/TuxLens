//! Embedded SVG icon set.  Icons use `currentColor` so GPUI inherits the
//! element's text color, which makes them trivial to tint with our palette.

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

pub struct Assets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        impl AssetSource for Assets {
            fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
                let bytes: Option<&'static [u8]> = match path {
                    "tuxlens.png" => Some(include_bytes!("../assets/tuxlens.png").as_slice()),
                    $(concat!("icons/", $name, ".svg") => Some(include_bytes!(concat!("../assets/icons/", $name, ".svg")).as_slice()),)*
                    _ => None,
                };
                Ok(bytes.map(Cow::Borrowed))
            }

            fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
                Ok(Vec::new())
            }
        }
    };
}

icons!(
    "tuxlens",
    "list",
    "layers",
    "monitor",
    "server",
    "box",
    "book",
    "sliders",
    "plus",
    "chevron-right",
    "chevron-down",
    "edit",
    "trash",
    "search",
    "pause",
    "play",
    "refresh",
    "x",
    "arrow-up",
    "arrow-down",
    "check",
    "lock",
    "cpu",
    "memory",
    "activity",
    "network",
    "disk",
    "bolt",
    "code",
    "globe",
    "cube",
    "terminal",
    "leaf",
    "star",
    "info",
    "sparkles",
    "folder",
    "tag",
    "clock",
    "filter",
    "alert",
    "sun",
    "moon",
    "language",
    "palette",
    "fan",
);
