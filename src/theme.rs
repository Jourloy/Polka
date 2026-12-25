//! The look of the 00 design system: paper, graphite, square corners, hard shadows, pixel icons.

use gpui::{
    BoxShadow, Div, Hsla, IntoElement, PathBuilder, Rgba, SharedString, Stateful, Svg, canvas, div,
    point, prelude::*, px, rgb, rgba, size, svg,
};

pub const BEZEL: u32 = 0x0E0F0E;
pub const GROUND: u32 = 0xF7F4E9;
pub const SHEET: u32 = 0xFFFEF6;
pub const INK: u32 = 0x181918;
pub const MUTED: u32 = 0x696B66;
pub const SOFT: u32 = 0xEAECE6;
pub const BORDER: u32 = 0xD0D1CB;
pub const CONTROL_BORDER: u32 = 0x82857E;
pub const STICKER: u32 = 0xFFDF54;
pub const PENCIL: u32 = 0x4431C5;
pub const TRACK: u32 = 0xECE9F8;
pub const CORRECTION: u32 = 0xD9361B;
pub const SIDEBAR: u32 = 0xA9CCFF;
pub const SIDEBAR_MUTED: u32 = 0x2F4568;
pub const NIGHT_INK: u32 = 0xF2F1EC;
pub const NIGHT_MUTED: u32 = 0xA3A49E;
pub const WARNING: u32 = 0x795314;
pub const WARNING_SOFT: u32 = 0xF6ECD7;
pub const DANGER: u32 = 0x9A3547;
pub const DANGER_SOFT: u32 = 0xF6E6E9;

/// Colours offered for marking files and folders. Graphite text reads on every one of them.
pub const MARK_COLORS: [u32; 8] = [
    0xFFDF54, 0xFF9F6A, 0xF58A9B, 0xFFB3DA, 0xC9C0FF, 0xA9CCFF, 0xBDEACB, 0xB8EF9A,
];

pub const MARK_ICONS: [&str; 28] = [
    "folder",
    "project",
    "layers",
    "library",
    "document",
    "code",
    "image",
    "camera",
    "video-clip",
    "music",
    "word-game",
    "reactions",
    "archive",
    "downloads",
    "cloud",
    "email",
    "payment",
    "analytics",
    "family",
    "profile",
    "security",
    "settings",
    "automation",
    "live",
    "clock",
    "timer",
    "support",
    "app",
];

pub const TEXT: &str = "Geist";
pub const DISPLAY: &str = "Lora";
pub const MONO: &str = "Consolas";

pub fn icon(name: &str, side: f32, color: u32) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(side))
        .flex_none()
        .text_color(rgb(color))
}

pub fn hard_shadow(offset: f32) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(offset), px(offset), Hsla::from(rgb(INK)))]
}

pub fn alpha(color: u32, alpha: u8) -> Rgba {
    rgba(color << 8 | alpha as u32)
}

pub fn button(id: impl Into<gpui::ElementId>) -> Stateful<Div> {
    tinted_button(id, SHEET, STICKER)
}

pub fn tinted_button(id: impl Into<gpui::ElementId>, fill: u32, hover: u32) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(30.))
        .px(px(10.))
        .bg(rgb(fill))
        .border_1()
        .border_color(rgb(INK))
        .shadow(hard_shadow(2.))
        .text_size(px(13.))
        .cursor_pointer()
        .hover(move |s| s.bg(rgb(hover)))
}

/// A small square with the item's icon, filled with its colour when it has one.
pub fn tile(icon_name: &str, side: f32, color: Option<u32>) -> Div {
    let picture = if side >= 40. { 32. } else { 16. };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(side))
        .border_1()
        .border_color(color.map_or(rgba(0), |_| rgb(INK)))
        .when_some(color, |this, color| this.bg(rgb(color)))
        .child(icon(icon_name, picture, INK))
}

/// The dark title strip of a window, ruled with thin lines between the labels.
pub fn title_strip(left: impl IntoElement, right: impl IntoElement) -> Div {
    let label = || div().flex().items_center().h_full().px(px(8.)).bg(rgb(INK));
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .h(px(28.))
        .px(px(6.))
        .bg(rgb(INK))
        .text_color(rgb(NIGHT_INK))
        .font_family(MONO)
        .text_size(px(13.))
        .child(
            canvas(
                |_, _, _| {},
                |bounds, _, window, _| {
                    let mut y = bounds.top() + px(5.);
                    while y < bounds.bottom() - px(4.) {
                        let line = gpui::Bounds::new(
                            point(bounds.left() + px(6.), y),
                            size(bounds.size.width - px(12.), px(1.)),
                        );
                        window.paint_quad(gpui::fill(line, rgb(0x4A4C48)));
                        y += px(3.);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(label().child(left))
        .child(label().child(right))
}

pub fn framed() -> Div {
    div()
        .flex()
        .flex_col()
        .bg(rgb(SHEET))
        .border_1()
        .border_color(rgb(INK))
        .shadow(hard_shadow(4.))
}

/// The red pencil stroke under the page title.
pub fn pencil_stroke() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds, _, window, _| {
            let at = |x: f32, y: f32| {
                point(
                    bounds.left() + bounds.size.width * x,
                    bounds.top() + bounds.size.height * y,
                )
            };
            let mut path = PathBuilder::fill();
            path.move_to(at(0., 0.75));
            path.curve_to(at(1., 0.1), at(0.45, 0.));
            path.curve_to(at(0.02, 1.), at(0.5, 0.65));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(CORRECTION));
            }
        },
    )
    .w_full()
    .h(px(6.))
}

/// A bar of square segments, `share` from 0 to 1.
pub fn bar(share: f64, segments: usize, color: u32) -> Div {
    let filled = (share * segments as f64).ceil() as usize;
    div()
        .flex()
        .flex_none()
        .gap(px(2.))
        .children((0..segments).map(|i| {
            div()
                .w(px(5.))
                .h(px(9.))
                .bg(rgb(if i < filled { color } else { TRACK }))
        }))
}
