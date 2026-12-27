//! Small reusable visual building blocks used across views.

use gpui::{
    AnyElement, Bounds, Hsla, IntoElement, PathBuilder, Svg, canvas, div, fill, point, prelude::*,
    px, size, svg,
};

use crate::theme;

pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .text_color(color)
        .flex_shrink_0()
}

/// Rounded square with a tinted icon, used for processes, groups and metrics.
pub fn icon_tile(icon_name: &str, color: Hsla, box_size: f32, icon_size: f32) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(box_size))
        .h(px(box_size))
        .rounded(px(box_size * 0.3))
        .bg(color.opacity(0.13))
        .border_1()
        .border_color(color.opacity(0.22))
        .child(icon(icon_name, icon_size, color))
}

pub fn dot(color: Hsla, size: f32) -> gpui::Div {
    div()
        .w(px(size))
        .h(px(size))
        .rounded_full()
        .bg(color)
        .flex_shrink_0()
}

/// Thin rounded progress track.
pub fn meter(ratio: f32, color: Hsla, width: f32, height: f32) -> gpui::Div {
    let ratio = ratio.clamp(0.0, 1.0);
    div()
        .w(px(width))
        .h(px(height))
        .rounded_full()
        .bg(theme::surface_hi())
        .overflow_hidden()
        .flex()
        .child(div().h_full().w(px(width * ratio)).rounded_full().bg(color))
}

/// Canvas line chart (CPU history, load trend, network throughput...).
/// `max_value` fixes the Y scale; otherwise it auto-scales to the data max.
pub fn line_chart(
    data: Vec<f32>,
    max_value: Option<f32>,
    color: Hsla,
    fill_area: bool,
    show_dot: bool,
) -> impl IntoElement {
    let point_count = data.len();
    canvas(
        |_bounds, _window, _cx| {},
        move |bounds, (), window, _cx| {
            if point_count < 2 {
                // Baseline for the empty state.
                let y = bounds.bottom() - px(1.);
                let mut builder = PathBuilder::stroke(px(1.2));
                builder.move_to(point(bounds.left(), y));
                builder.line_to(point(bounds.right(), y));
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color.opacity(0.25));
                }
                return;
            }
            let w = bounds.size.width.as_f32();
            let h = bounds.size.height.as_f32();
            if w <= 1.0 || h <= 1.0 {
                return;
            }
            let max = max_value
                .unwrap_or_else(|| data.iter().copied().fold(0.0f32, f32::max) * 1.18)
                .max(0.0001);
            let pts: Vec<gpui::Point<gpui::Pixels>> = data
                .iter()
                .enumerate()
                .map(|(i, value)| {
                    let x = bounds.left() + px(w * i as f32 / (point_count - 1) as f32);
                    let norm = (value.max(0.0) / max).clamp(0.0, 1.0);
                    let y = bounds.bottom() - px(1.0 + norm * (h - 2.0));
                    point(x, y)
                })
                .collect();

            if fill_area {
                let mut builder = PathBuilder::fill();
                builder.move_to(point(bounds.left(), bounds.bottom()));
                for p in &pts {
                    builder.line_to(*p);
                }
                builder.line_to(point(bounds.right(), bounds.bottom()));
                builder.close();
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color.opacity(0.13));
                }
            }

            let mut builder = PathBuilder::stroke(px(1.8));
            builder.move_to(pts[0]);
            for p in &pts[1..] {
                builder.line_to(*p);
            }
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }

            if show_dot {
                if let Some(last) = pts.last() {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(last.x - px(2.4), last.y - px(2.4)),
                            size(px(4.8), px(4.8)),
                        ),
                        color,
                    ));
                }
            }
        },
    )
    .size_full()
}

/// Two-series line chart for network receive / transmit history.
pub fn dual_line_chart(
    rx: Vec<f32>,
    tx: Vec<f32>,
    rx_color: Hsla,
    tx_color: Hsla,
) -> impl IntoElement {
    canvas(
        |_bounds, _window, _cx| {},
        move |bounds, (), window, _cx| {
            let w = bounds.size.width.as_f32();
            let h = bounds.size.height.as_f32();
            if w <= 1.0 || h <= 1.0 {
                return;
            }
            let count = rx.len().max(tx.len());
            if count < 2 {
                let y = bounds.bottom() - px(1.);
                for color in [rx_color, tx_color] {
                    let mut builder = PathBuilder::stroke(px(1.2));
                    builder.move_to(point(bounds.left(), y));
                    builder.line_to(point(bounds.right(), y));
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, color.opacity(0.25));
                    }
                }
                return;
            }
            let max = rx
                .iter()
                .chain(tx.iter())
                .copied()
                .fold(0.0f32, f32::max)
                .max(1.0)
                * 1.18;
            let build_points = |series: &[f32]| -> Vec<gpui::Point<gpui::Pixels>> {
                let n = series.len();
                series
                    .iter()
                    .enumerate()
                    .map(|(i, value)| {
                        let x = if n <= 1 {
                            bounds.left()
                        } else {
                            bounds.left() + px(w * i as f32 / (n - 1) as f32)
                        };
                        let norm = (value.max(0.0) / max).clamp(0.0, 1.0);
                        let y = bounds.bottom() - px(1.0 + norm * (h - 2.0));
                        point(x, y)
                    })
                    .collect()
            };
            for (series, color) in [(&rx, rx_color), (&tx, tx_color)] {
                let pts = build_points(series);
                if pts.len() < 2 {
                    continue;
                }
                let mut builder = PathBuilder::stroke(px(1.7));
                builder.move_to(pts[0]);
                for p in &pts[1..] {
                    builder.line_to(*p);
                }
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size_full()
}

/// CPU core activity strip: one tiny vertical bar per logical core.
pub fn core_bars(usages: &[f32], width: f32, height: f32, color: Hsla) -> AnyElement {
    let usages = usages.to_vec();
    let count = usages.len().max(1);
    div()
        .flex()
        .items_end()
        .gap(px(2.))
        .h(px(height))
        .w(px(width))
        .children((0..count).map(|i| {
            let value = usages.get(i).copied().unwrap_or(0.0).clamp(0.0, 100.0);
            let bar_h = (height * (0.16 + 0.84 * value / 100.0)).max(2.0);
            let bar_color = if value >= 85.0 {
                theme::rose()
            } else if value >= 55.0 {
                theme::amber()
            } else {
                color
            };
            div()
                .w(px(3.))
                .h(px(bar_h))
                .rounded_full()
                .bg(bar_color.opacity(0.88))
        }))
        .into_any_element()
}

/// A soft vertical accent line used to mark active navigation rows.
pub fn gradient_bg(from: Hsla, to: Hsla) -> gpui::Background {
    use gpui::{linear_color_stop, linear_gradient};
    linear_gradient(135., linear_color_stop(from, 0.), linear_color_stop(to, 1.)).into()
}
