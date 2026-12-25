//! Quick look at the selected file: opens and closes with Space.

use crate::{
    files::{self, Entry, Kind},
    player::{self, Player},
    theme::{self, *},
};
use gpui::{
    Bounds, Context, EventEmitter, MouseButton, MouseDownEvent, ObjectFit, Pixels, RenderImage,
    SharedString, Task, Window, canvas, div, img, prelude::*, px, relative, rgb, rgba,
};
use std::{cell::Cell, io::Read, path::PathBuf, rc::Rc, sync::Arc};

enum Content {
    Loading,
    Picture(Arc<RenderImage>),
    /// GIF and SVG, which GPUI plays and draws itself.
    Drawn,
    Media(Player, Option<Arc<RenderImage>>),
    Text(SharedString),
    Card(&'static str),
}

pub struct Close;

pub struct Preview {
    path: PathBuf,
    name: SharedString,
    kind: Kind,
    note: SharedString,
    icon: SharedString,
    color: Option<u32>,
    content: Content,
    seek_area: Rc<Cell<Bounds<Pixels>>>,
    _load: Option<Task<()>>,
}

impl EventEmitter<Close> for Preview {}

impl Preview {
    pub fn new(
        entry: &Entry,
        size: String,
        icon: SharedString,
        color: Option<u32>,
        cx: &mut Context<Self>,
    ) -> Self {
        let path = entry.path.clone();
        let extension = path
            .extension()
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let mut load = None;
        let content = match entry.kind {
            Kind::Image if extension == "gif" || extension == "svg" => Content::Drawn,
            Kind::Image => {
                let path = path.clone();
                let work = cx
                    .background_executor()
                    .spawn(async move { player::load_picture(&path, 2560) });
                load = Some(cx.spawn(async move |this, cx| {
                    let result = work.await;
                    let _ = this.update(cx, |this, cx| {
                        this.content = match result {
                            Ok((image, (width, height))) => {
                                this.note = format!("{width} × {height} · {}", this.note).into();
                                Content::Picture(image)
                            }
                            Err(_) => Content::Card("Windows не смогла открыть это изображение"),
                        };
                        cx.notify();
                    });
                }));
                Content::Loading
            }
            Kind::Video | Kind::Audio => Content::Media(Player::open(path.clone()), None),
            Kind::Code => match read_text(&path) {
                Ok(text) => Content::Text(text.into()),
                Err(_) => Content::Card("Не удалось прочитать файл"),
            },
            _ => Content::Card(""),
        };
        Self {
            path,
            name: entry.name.clone().into(),
            kind: entry.kind,
            note: size.into(),
            icon,
            color,
            content,
            seek_area: Default::default(),
            _load: load,
        }
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn is_media(&self) -> bool {
        matches!(self.content, Content::Media(..))
    }

    pub fn seek_by(&self, seconds: f64) {
        if let Content::Media(player, _) = &self.content {
            let end = player.state.duration();
            player.seek((player.state.time() + seconds).clamp(0., end.max(0.)));
        }
    }

    /// Frees the picture on the graphics card.
    pub fn release(&mut self, window: &mut Window) {
        let image = match std::mem::replace(&mut self.content, Content::Loading) {
            Content::Picture(image) | Content::Media(_, Some(image)) => image,
            _ => return,
        };
        let _ = window.drop_image(image);
    }

    fn seek_to(&self, x: Pixels) {
        let area = self.seek_area.get();
        if let Content::Media(player, _) = &self.content
            && area.size.width > px(0.)
        {
            let share = ((x - area.left()) / area.size.width).clamp(0., 1.);
            player.seek(share as f64 * player.state.duration());
        }
    }

    fn controls(&self, player: &Player, cx: &mut Context<Self>) -> impl IntoElement {
        let (time, duration) = (player.state.time(), player.state.duration());
        let share = if duration > 0. {
            (time / duration).clamp(0., 1.)
        } else {
            0.
        };
        let area = self.seek_area.clone();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(44.))
            .px(px(12.))
            .border_t_1()
            .border_color(rgb(INK))
            .child(
                button("play")
                    .w(px(30.))
                    .px(px(0.))
                    .child(icon(
                        if player.state.paused() {
                            "play"
                        } else {
                            "pause"
                        },
                        16.,
                        INK,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("seek")
                    .relative()
                    .flex_1()
                    .h(px(20.))
                    .cursor_pointer()
                    .child(
                        canvas(move |bounds, _, _| area.set(bounds), |_, _, _, _| {})
                            .absolute()
                            .inset_0(),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .h(px(8.))
                            .w_full()
                            .bg(rgb(TRACK)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .h(px(8.))
                            .w(relative(share as f32))
                            .bg(rgb(PENCIL)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, _| {
                            this.seek_to(event.position.x)
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, _| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.seek_to(event.position.x);
                        }
                    })),
            )
            .child(div().font_family(MONO).text_size(px(13.)).child(format!(
                "{} / {}",
                clock(time),
                clock(duration)
            )))
    }

    fn toggle(&self) {
        if let Content::Media(player, _) = &self.content {
            player.toggle();
        }
    }

    fn card(&self, note: &'static str) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .w(px(420.))
            .py(px(48.))
            .px(px(24.))
            .child(tile(&self.icon, 72., self.color))
            .child(self.kind.label())
            .child(div().text_size(px(24.)).child(self.note.clone()))
            .when(!note.is_empty(), |this| {
                this.child(div().text_color(rgb(MUTED)).text_size(px(13.)).child(note))
            })
    }
}

fn clock(seconds: f64) -> String {
    let seconds = if seconds.is_finite() {
        seconds as u64
    } else {
        0
    };
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The beginning of a file, enough to recognise it.
fn read_text(path: &PathBuf) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(64 * 1024)
        .read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text
        .lines()
        .take(400)
        .collect::<Vec<_>>()
        .join("\n")
        .replace('\t', "    "))
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Content::Media(player, frame) = &mut self.content {
            if player.state.failed() {
                self.content = Content::Card("Windows не может проиграть этот формат");
            } else {
                if let Some(new) = player.state.take_frame()
                    && let Some(old) = frame.replace(new)
                {
                    let _ = window.drop_image(old);
                }
                window.request_animation_frame();
            }
        }
        let viewport = window.viewport_size();
        let max = (
            f32::from(viewport.width) - 96.,
            f32::from(viewport.height) - 150.,
        );
        let picture = |image: &Arc<RenderImage>| {
            let size = image.size(0);
            let (width, height) = (size.width.0 as f32, size.height.0 as f32);
            let scale = (max.0 / width).min(max.1 / height).min(1.);
            img(image.clone())
                .w(px(width * scale))
                .h(px(height * scale))
        };
        let body = match &self.content {
            Content::Loading => div()
                .p(px(48.))
                .text_color(rgb(MUTED))
                .child("Открываю…")
                .into_any_element(),
            Content::Picture(image) => picture(image).into_any_element(),
            Content::Drawn => img(self.path.clone())
                .id("drawn")
                .max_w(px(max.0))
                .max_h(px(max.1))
                .min_w(px(240.))
                .min_h(px(160.))
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            Content::Media(player, frame) => div()
                .flex()
                .flex_col()
                .child(match frame {
                    Some(frame) => div()
                        .id("frame")
                        .flex()
                        .justify_center()
                        .min_w(px(360.))
                        .bg(rgb(BEZEL))
                        .child(picture(frame))
                        .on_click(cx.listener(|this, _, _, _| this.toggle()))
                        .into_any_element(),
                    None => self.card("").into_any_element(),
                })
                .child(self.controls(player, cx))
                .into_any_element(),
            Content::Text(text) => div()
                .id("text")
                .w(px(max.0.min(860.)))
                .max_h(px(max.1))
                .overflow_y_scroll()
                .p(px(16.))
                .font_family(MONO)
                .text_size(px(13.))
                .line_height(px(19.))
                .child(text.clone())
                .into_any_element(),
            Content::Card(note) => self.card(note).into_any_element(),
        };
        div()
            .id("preview")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x20202061))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Close)))
            .child(
                framed()
                    .id("preview-window")
                    .occlude()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(theme::title_strip(
                        div()
                            .max_w(px(max.0 * 0.6))
                            .truncate()
                            .child(self.name.clone()),
                        self.note.clone(),
                    ))
                    .child(body),
            )
    }
}

pub fn note(entry: &Entry, bytes: u64) -> String {
    format!(
        "{} · {}",
        files::format_size(bytes),
        files::format_date(entry.modified)
    )
}
