//! Drawing of the window.

use crate::{
    files::{Entry, count_label, format_date, format_size, plural},
    polka::*,
    sizes,
    theme::*,
};
use gpui::{
    AnyElement, Context, Div, DragMoveEvent, ExternalPaths, Focusable, FontWeight, MouseButton,
    MouseDownEvent, Pixels, Point, SharedString, Stateful, Window, WindowControlArea, anchored,
    container_query, deferred, div, prelude::*, px, relative, rgb, rgba, uniform_list,
};
use std::path::{Path, PathBuf};

const ROW: f32 = 36.;
/// An item that takes this much of the folder and is not tiny stands out in red.
const HEAVY_SHARE: f64 = 0.2;
const HEAVY_BYTES: u64 = 500 * 1024 * 1024;

fn is_heavy(bytes: u64, total: u64) -> bool {
    bytes >= HEAVY_BYTES && bytes as f64 >= total as f64 * HEAVY_SHARE
}

/// A narrow window gives its room to the names: no date column, a shorter bar.
fn is_wide(window: &Window) -> bool {
    window.viewport_size().width > px(1200.)
}

fn size_width(wide: bool) -> f32 {
    if wide { 212. } else { 150. }
}

/// The label that follows the pointer while files are dragged.
struct DragLabel(SharedString);

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(5.))
            .bg(rgb(STICKER))
            .border_1()
            .border_color(rgb(INK))
            .shadow(hard_shadow(2.))
            .font_family(TEXT)
            .text_size(px(13.))
            .child(self.0.clone())
    }
}

impl Render for Polka {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(&title(self.dir()));
        div()
            .key_context("Polka")
            .on_action(cx.listener(Self::go_back))
            .on_action(cx.listener(Self::go_forward))
            .on_action(cx.listener(Self::go_parent))
            .on_action(cx.listener(Self::refresh))
            .on_action(cx.listener(Self::new_folder))
            .on_action(cx.listener(Self::new_tab))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::edit_address))
            .on_action(cx.listener(Self::focus_filter))
            .on_action(cx.listener(Self::toggle_hidden))
            .on_action(cx.listener(Self::toggle_map))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<Dragged>, window, cx| {
                    let dragged = event.drag(cx).clone();
                    this.carry_out(&dragged, window, cx);
                }),
            )
            .on_mouse_down(MouseButton::Navigate(gpui::NavigationDirection::Back), {
                cx.listener(|this, _, window, cx| this.go_back(&GoBack, window, cx))
            })
            .on_mouse_down(MouseButton::Navigate(gpui::NavigationDirection::Forward), {
                cx.listener(|this, _, window, cx| this.go_forward(&GoForward, window, cx))
            })
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BEZEL))
            .text_color(rgb(INK))
            .font_family(TEXT)
            .text_size(px(14.))
            .child(self.title_bar(window, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(8.))
                    .px(px(8.))
                    .pb(px(8.))
                    .child(self.sidebar(cx))
                    .child(self.main(window, cx))
                    .child(self.panel(cx)),
            )
            .children(self.preview.clone())
            .children(self.context_menu(cx))
    }
}

impl Polka {
    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let control = |id: &'static str, icon_name: &'static str, area| {
            div()
                .id(id)
                .window_control_area(area)
                .flex()
                .items_center()
                .justify_center()
                .w(px(44.))
                .h_full()
                .hover(|s| s.bg(rgb(if id == "close" { CORRECTION } else { 0x30332E })))
                .child(icon(icon_name, 16., NIGHT_INK))
        };
        div()
            .flex()
            .flex_none()
            .items_end()
            .h(px(40.))
            .pl(px(8.))
            .children(self.tabs.iter().enumerate().map(|(index, tab)| {
                let active = index == self.active;
                div()
                    .id(("tab", index))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .max_w(px(200.))
                    .pl(px(12.))
                    .pr(px(6.))
                    .mr(px(2.))
                    .bg(rgb(if active { GROUND } else { 0x242524 }))
                    .text_color(rgb(if active { INK } else { NIGHT_MUTED }))
                    .text_size(px(13.))
                    .cursor_pointer()
                    .child(div().truncate().child(title(&tab.dir)))
                    .child(
                        div()
                            .id(("close-tab", index))
                            .p(px(2.))
                            .hover(|s| s.bg(rgb(STICKER)))
                            .child(icon("close", 16., if active { INK } else { NIGHT_MUTED }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab_at(index, window, cx);
                            })),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.show_tab(index, window, cx)),
                    )
                    .on_aux_click(
                        cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                            if event.is_middle_click() {
                                this.close_tab_at(index, window, cx);
                            }
                        }),
                    )
            }))
            .child(
                div()
                    .id("new-tab")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(32.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0x30332E)))
                    .child(icon("plus", 16., NIGHT_INK))
                    .on_click(cx.listener(|this, _, window, cx| this.new_tab(&NewTab, window, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                div()
                    .flex()
                    .h_full()
                    .child(control("minimize", "minimize", WindowControlArea::Min))
                    .child(control(
                        "maximize",
                        if window.is_maximized() {
                            "layers"
                        } else {
                            "maximize"
                        },
                        WindowControlArea::Max,
                    ))
                    .child(control("close", "close", WindowControlArea::Close)),
            )
    }

    /// Lets files be dropped on an element that stands for a folder.
    fn drop_target(
        &self,
        element: Stateful<Div>,
        dir: PathBuf,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let inner = dir.clone();
        let element = element
            .drag_over::<Dragged>(|style, _, _, _| style.bg(rgb(STICKER)))
            .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                let copy = window.modifiers().control;
                this.drop_files(dragged.0.clone(), inner.clone(), copy, window, cx);
            }));
        self.outside_drop_target(element, dir, cx)
    }

    /// The same for files that come from other programs.
    fn outside_drop_target(
        &self,
        element: Stateful<Div>,
        dir: PathBuf,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let here = dir.clone();
        element
            .drag_over::<ExternalPaths>(move |style, paths, _, _| {
                // Our own files that came back lie here already.
                if paths.paths().iter().all(|p| p.parent() == Some(&here)) {
                    return style;
                }
                style.bg(rgb(STICKER))
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                // The other program was told "copy", so the originals stay with it. Our own files
                // that left the window and came back are copied too: that is what Windows shows.
                this.drop_files(paths.paths().to_vec(), dir.clone(), true, window, cx);
            }))
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let caption = |text: &'static str| {
            div()
                .px(px(10.))
                .pt(px(16.))
                .pb(px(4.))
                .font_family(MONO)
                .text_size(px(13.))
                .text_color(rgb(SIDEBAR_MUTED))
                .child(text)
        };
        let place = |id: SharedString,
                     icon_name: &str,
                     color: Option<u32>,
                     name: String,
                     dir: PathBuf,
                     cx: &mut Context<Self>| {
            let active = dir == *self.dir();
            let target = dir.clone();
            let row = div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .px(px(6.))
                .border_1()
                .border_color(rgba(0))
                .when(active, |this| {
                    this.bg(rgb(SHEET))
                        .border_color(rgb(INK))
                        .shadow(hard_shadow(2.))
                })
                .when(!active, |this| this.hover(|s| s.bg(alpha(SHEET, 0x70))))
                .cursor_pointer()
                .child(tile(icon_name, 22., color))
                .child(div().truncate().child(name))
                .on_click(cx.listener(move |this, _, window, cx| this.go(dir.clone(), window, cx)));
            self.drop_target(row, target, cx)
        };

        let mut content = div()
            .id("places")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(12.))
            .pb(px(12.));
        content = content.child(
            div()
                .pt(px(14.))
                .px(px(8.))
                .font_family(DISPLAY)
                .font_weight(FontWeight::BOLD)
                .text_size(px(24.))
                .child("Полка"),
        );
        let pinned: Vec<_> = self
            .marks
            .pinned()
            .map(|(p, m)| (p.clone(), m.clone()))
            .collect();
        if !pinned.is_empty() {
            content = content.child(caption("закреплено"));
            for (path, mark) in pinned {
                let id = SharedString::from(format!("pin-{}", path.display()));
                let icon_name = mark.icon.as_deref().unwrap_or("folder").to_string();
                content = content.child(place(id, &icon_name, mark.color, title(&path), path, cx));
            }
        }
        content = content.child(caption("места"));
        for (name, icon_name, path) in &self.places {
            let color = self.marks.get(path).and_then(|m| m.color);
            content = content.child(place(
                (*name).into(),
                icon_name,
                color,
                name.to_string(),
                path.clone(),
                cx,
            ));
        }
        content = content.child(caption("диски"));
        for drive in &self.drives {
            let used = 1. - drive.free as f64 / drive.total.max(1) as f64;
            let id = SharedString::from(drive.path.display().to_string());
            content = content
                .child(place(
                    id,
                    "drive",
                    None,
                    drive.name.clone(),
                    drive.path.clone(),
                    cx,
                ))
                .child(
                    div()
                        .pl(px(37.))
                        .pb(px(6.))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div().h(px(6.)).w_full().bg(alpha(SHEET, 0x90)).child(
                                div()
                                    .h_full()
                                    .w(relative(used as f32))
                                    .bg(rgb(if used > 0.9 { CORRECTION } else { PENCIL })),
                            ),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(SIDEBAR_MUTED))
                                .child(format!(
                                    "свободно {} из {}",
                                    format_size(drive.free),
                                    format_size(drive.total)
                                )),
                        ),
                );
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(232.))
            .bg(rgb(SIDEBAR))
            .child(content)
    }

    fn main(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .bg(rgb(GROUND))
            .px(px(24.))
            .pt(px(16.))
            .pb(px(22.))
            .gap(px(12.))
            .child(self.heading(window, cx))
            .child(self.path_line(window, cx))
            .children(self.notice.clone().map(|text| {
                div()
                    .id("notice")
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.))
                    .py(px(7.))
                    .bg(rgb(DANGER_SOFT))
                    .text_color(rgb(DANGER))
                    .border_1()
                    .border_color(rgb(DANGER))
                    .cursor_pointer()
                    .child(text)
                    .child(icon("close", 16., DANGER))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.notice = None;
                        cx.notify();
                    }))
            }))
            .child(self.folder_window(window, cx))
    }

    fn heading(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (back, forward, parent) = self.can_go();
        let arrow = |id: &'static str, icon_name, enabled: bool| {
            button(id)
                .w(px(30.))
                .px(px(0.))
                .when(!enabled, |this| {
                    this.shadow(vec![])
                        .border_color(rgb(BORDER))
                        .bg(rgb(GROUND))
                        .cursor_default()
                })
                .child(icon(icon_name, 16., if enabled { INK } else { BORDER }))
        };
        let filtering = self.filter.focus_handle(cx).is_focused(window);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(
                arrow("back", "left", back)
                    .on_click(cx.listener(|this, _, window, cx| this.go_back(&GoBack, window, cx))),
            )
            .child(arrow("forward", "right", forward).on_click(
                cx.listener(|this, _, window, cx| this.go_forward(&GoForward, window, cx)),
            ))
            .child(
                arrow("parent", "up", parent).on_click(
                    cx.listener(|this, _, window, cx| this.go_parent(&GoParent, window, cx)),
                ),
            )
            .child(
                div().flex().flex_1().min_w_0().px(px(8.)).child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .font_family(DISPLAY)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(30.))
                                .line_height(px(36.))
                                .child(title(self.dir())),
                        )
                        .child(pencil_stroke()),
                ),
            )
            .child(
                div()
                    .id("filter")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .w(px(if is_wide(window) { 190. } else { 130. }))
                    .h(px(32.))
                    .px(px(8.))
                    .bg(rgb(SHEET))
                    .border_1()
                    .border_color(rgb(if filtering { PENCIL } else { CONTROL_BORDER }))
                    .child(icon("search", 16., MUTED))
                    .child(self.filter.clone()),
            )
            .child(
                tinted_button("new-folder", STICKER, SHEET)
                    .child(icon("plus", 16., INK))
                    .child("Папка")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.new_folder(&NewFolder, window, cx)),
                    ),
            )
    }

    fn path_line(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = div()
            .id("path")
            .flex()
            .flex_none()
            .items_center()
            .h(px(28.))
            .text_size(px(13.))
            .overflow_hidden();
        if let Some(address) = &self.address {
            return line
                .px(px(8.))
                .bg(rgb(SHEET))
                .border_1()
                .border_color(rgb(PENCIL))
                .child(address.clone());
        }
        let mut steps: Vec<&Path> = self.dir().ancestors().collect();
        steps.reverse();
        let count = steps.len();
        // A long path keeps its end; the steps that do not fit are one "…" back to the parent.
        let room = (f32::from(window.viewport_size().width) - 232. - 272. - 110.) / 8.;
        let mut length = 0;
        let shown = steps
            .iter()
            .rev()
            .take_while(|step| {
                length += title(step).chars().count() + 3;
                length as f32 <= room
            })
            .count()
            .max(1);
        let crumbs: Vec<AnyElement> = steps
            .into_iter()
            .enumerate()
            .skip((count - shown).saturating_sub(1))
            .map(|(index, step)| {
                let dir = step.to_path_buf();
                let hidden = index < count - shown;
                let crumb = div()
                    .id(("crumb", index))
                    .flex_none()
                    .px(px(5.))
                    .py(px(2.))
                    .cursor_pointer()
                    .when(index + 1 < count, |this| this.text_color(rgb(MUTED)))
                    .hover(|s| s.bg(rgb(SOFT)))
                    .child(if hidden { "…".into() } else { title(step) })
                    .on_click(cx.listener({
                        let dir = dir.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.go(dir.clone(), window, cx);
                        }
                    }));
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .when(index > 0 && !hidden, |this| {
                        this.child(div().text_color(rgb(CONTROL_BORDER)).child("/"))
                    })
                    .child(self.drop_target(crumb, dir, cx))
                    .into_any_element()
            })
            .collect();
        line.border_1()
            .border_color(rgba(0))
            .cursor_text()
            .hover(|s| s.border_color(rgb(BORDER)))
            .children(crumbs)
            .child(div().flex_1())
            .on_click(
                cx.listener(|this, _, window, cx| this.edit_address(&EditAddress, window, cx)),
            )
    }

    fn folder_window(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let folders = self
            .view
            .iter()
            .filter(|i| self.entries[**i].is_dir())
            .count();
        let shown = self.view.iter().map(|i| self.size_of(&self.entries[*i]).0);
        let mut summary = format_size(shown.sum());
        if self.sizes.running() {
            summary = format!("считаю… {summary}");
        }
        let modes =
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(summary)
                .child(div().flex().children(
                    [(false, "list", "список"), (true, "map", "карта")].map(
                        |(map, icon_name, name)| {
                            let on = self.map == map;
                            div()
                                .id(name)
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .px(px(7.))
                                .h(px(20.))
                                .cursor_pointer()
                                .when(on, |this| this.bg(rgb(STICKER)).text_color(rgb(INK)))
                                .child(icon(icon_name, 16., if on { INK } else { NIGHT_INK }))
                                .child(name)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.map = map;
                                    cx.notify();
                                }))
                        },
                    ),
                ));
        let mut left = count_label(folders, self.view.len() - folders);
        if self.selected.len() > 1 {
            let bytes = self.chosen().map(|e| self.size_of(e).0).sum();
            left = format!("выбрано {} · {}", self.selected.len(), format_size(bytes));
        }
        if self.working > 0 {
            left = "работаю с файлами…".into();
        }

        let body = if self.map {
            self.size_map(cx)
        } else {
            self.list(is_wide(window), cx)
        };
        let area = div()
            .id("list")
            .key_context(if self.renaming.is_some() {
                "Renaming"
            } else {
                "List"
            })
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::open_in_tab))
            .on_action(cx.listener(|this, _: &Up, window, cx| this.step(-1, false, window, cx)))
            .on_action(cx.listener(|this, _: &Down, window, cx| this.step(1, false, window, cx)))
            .on_action(
                cx.listener(|this, _: &ExtendUp, window, cx| this.step(-1, true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ExtendDown, window, cx| this.step(1, true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PageUp, window, cx| this.step(-15, false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PageDown, window, cx| this.step(15, false, window, cx)),
            )
            .on_action(cx.listener(|this, _: &First, window, cx| this.jump(0, false, window, cx)))
            .on_action(cx.listener(|this, _: &Last, window, cx| {
                this.jump(this.view.len().saturating_sub(1), false, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &PreviewLeft, window, cx| this.preview_side(-1, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PreviewRight, window, cx| this.preview_side(1, window, cx)),
            )
            .on_action(cx.listener(Self::toggle_preview))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::copy_files))
            .on_action(cx.listener(Self::cut_files))
            .on_action(cx.listener(Self::paste_files))
            .on_action(cx.listener(Self::copy_path))
            .on_action(cx.listener(Self::recycle))
            .on_action(cx.listener(Self::erase))
            .on_action(cx.listener(Self::rename))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.clear_selection(cx);
                    this.focus.focus(window, cx);
                    this.menu = Some(event.position);
                }),
            )
            .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx)))
            .child(body);
        framed()
            .flex_1()
            .min_h_0()
            .child(title_strip(left, modes))
            .child(self.outside_drop_target(area, self.dir().clone(), cx))
            .children(self.concealed_note(cx))
    }

    /// Hidden items take space too, so their size is told even while they are not shown.
    fn concealed_note(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (count, bytes) = self.concealed();
        (count > 0).then(|| {
            let items = plural(
                count,
                ["скрытый объект", "скрытых объекта", "скрытых объектов"],
            );
            div()
                .id("concealed")
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .h(px(28.))
                .px(px(10.))
                .border_t_1()
                .border_color(rgb(BORDER))
                .text_size(px(12.))
                .text_color(rgb(MUTED))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(STICKER)).text_color(rgb(INK)))
                .child(format!("Ещё {items} · {}", format_size(bytes)))
                .child("показать")
                .on_click(
                    cx.listener(|this, _, window, cx| {
                        this.toggle_hidden(&ToggleHidden, window, cx)
                    }),
                )
        })
    }

    fn list(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        if self.view.is_empty() {
            let text = self.error.clone().unwrap_or_else(|| {
                if self.entries.is_empty() {
                    "Здесь пусто"
                } else {
                    "Ничего не нашлось"
                }
                .into()
            });
            return div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_color(rgb(MUTED))
                .child(text)
                .into_any_element();
        }
        let column = |id: &'static str, name: &'static str, by: SortBy| {
            let (current, descending) = self.sort;
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(4.))
                .cursor_pointer()
                .text_color(rgb(if current == by { INK } else { MUTED }))
                .hover(|s| s.text_color(rgb(INK)))
                .child(name)
                .when(current == by, |this| {
                    this.child(div().text_size(px(9.)).child(if descending {
                        "▼"
                    } else {
                        "▲"
                    }))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.sort_by(by, cx);
                }))
        };
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(28.))
            .px(px(10.))
            .gap(px(10.))
            .text_size(px(12.))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(column("by-color", "Цвет", SortBy::Color).w(px(38.)))
            .child(column("by-name", "Имя", SortBy::Name).flex_1())
            .when(wide, |this| {
                this.child(column("by-date", "Изменён", SortBy::Date).w(px(118.)))
            })
            .child(
                column("by-size", "Размер", SortBy::Size)
                    .w(px(size_width(wide)))
                    .justify_end(),
            );

        let rows = uniform_list(
            "rows",
            self.view.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let total = this.total();
                let largest = this
                    .view
                    .iter()
                    .map(|i| this.size_of(&this.entries[*i]).0)
                    .max();
                range
                    .map(|i| this.row(i, total, largest.unwrap_or(0), wide, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(rows)
            .into_any_element()
    }

    fn row(
        &self,
        index: usize,
        total: u64,
        largest: u64,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entry = &self.entries[self.view[index]];
        let (icon_name, color) = self.look_of(entry);
        let selected = self.selected.contains(&entry.path);
        let (bytes, done) = self.size_of(entry);
        let partial = self.sizes.get(&entry.path).is_some_and(|t| t.partial());
        let heavy = is_heavy(bytes, total);
        let share = if largest > 0 {
            bytes as f64 / largest as f64
        } else {
            0.
        };

        let renaming = self
            .renaming
            .as_ref()
            .filter(|(path, _)| *path == entry.path);
        let name = match renaming {
            Some((_, input)) => div()
                .flex_1()
                .min_w_0()
                .px(px(6.))
                .py(px(2.))
                .bg(rgb(SHEET))
                .border_1()
                .border_color(rgb(PENCIL))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(input.clone()),
            None => div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .truncate()
                        .when(entry.is_dir(), |this| {
                            this.font_weight(FontWeight::SEMIBOLD)
                        })
                        .child(entry.name.clone()),
                )
                .when(entry.rebuildable, |this| {
                    this.child(
                        div()
                            .flex_none()
                            .px(px(6.))
                            .bg(rgb(WARNING_SOFT))
                            .text_color(rgb(WARNING))
                            .text_size(px(12.))
                            .child("можно пересоздать"),
                    )
                }),
        };
        // Sizes that are still growing are grey; a folder that could not be read is a lower bound.
        let size_text = match (done, partial) {
            (true, true) if bytes == 0 => "нет доступа".into(),
            (true, true) => format!("≥ {}", format_size(bytes)),
            _ => format_size(bytes),
        };

        let chosen: Vec<PathBuf> = if selected {
            self.chosen().map(|e| e.path.clone()).collect()
        } else {
            vec![entry.path.clone()]
        };
        let drag_name: SharedString = match chosen.len() {
            1 => entry.name.clone().into(),
            n => plural(n, ["объект", "объекта", "объектов"]).into(),
        };
        let row = div()
            .id(("row", index))
            .flex()
            .items_center()
            .w_full()
            .h(px(ROW))
            .px(px(10.))
            .gap(px(10.))
            .border_b_1()
            .border_color(rgb(SOFT))
            .when_some(color.filter(|_| !selected), |this, color| {
                this.bg(alpha(color, 0x60))
            })
            .when(selected, |this| this.bg(rgb(0xDCD8F6)))
            .when(!selected, |this| this.hover(|s| s.bg(rgb(SOFT))))
            .child(div().w(px(38.)).child(tile(&icon_name, 26., color)))
            .child(name)
            .when(wide, |this| {
                this.child(
                    div()
                        .flex_none()
                        .w(px(118.))
                        .text_size(px(13.))
                        .text_color(rgb(MUTED))
                        .child(format_date(entry.modified)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .w(px(size_width(wide)))
                    .items_center()
                    .justify_end()
                    .gap(px(10.))
                    .child(bar(
                        share,
                        if wide { 16 } else { 7 },
                        if heavy { CORRECTION } else { PENCIL },
                    ))
                    .child(
                        div()
                            .w(px(86.))
                            .text_right()
                            .text_size(px(13.))
                            .whitespace_nowrap()
                            .text_color(rgb(match (done, heavy) {
                                (false, _) => MUTED,
                                (_, true) => CORRECTION,
                                _ => INK,
                            }))
                            .when(heavy, |this| this.font_weight(FontWeight::SEMIBOLD))
                            .child(size_text),
                    ),
            )
            .on_drag(Dragged(chosen), move |_, _, _, cx| {
                let name = drag_name.clone();
                cx.new(|_| DragLabel(name))
            })
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.press(index, event.modifiers(), cx);
                    if event.click_count() == 2 {
                        this.open(&Open, window, cx);
                    }
                }),
            )
            .on_mouse_down(MouseButton::Right, self.open_menu(index, cx));
        if entry.is_dir() {
            self.drop_target(row, entry.path.clone(), cx)
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }

    /// Right click: an item outside the selection becomes the selection.
    fn open_menu(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            let path = &this.entries[this.view[index]].path;
            if !this.selected.contains(path) {
                this.select_index(index, false, cx);
            }
            this.focus.focus(window, cx);
            this.menu = Some(event.position);
            cx.notify();
        })
    }

    /// The folder as a map: the area of a tile is the size of the item.
    fn size_map(&self, cx: &mut Context<Self>) -> AnyElement {
        const TILES: usize = 80;
        let mut order: Vec<(usize, u64)> = (0..self.view.len())
            .map(|i| (i, self.size_of(&self.entries[self.view[i]]).0))
            .filter(|(_, bytes)| *bytes > 0)
            .collect();
        order.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
        order.truncate(TILES);
        let total = self.total();
        let tiles: Vec<_> = order
            .iter()
            .map(|(index, bytes)| {
                let entry = &self.entries[self.view[*index]];
                let (icon_name, color) = self.look_of(entry);
                let share = *bytes as f64 / total.max(1) as f64 * 100.;
                (
                    *index,
                    entry.name.clone(),
                    icon_name,
                    color.unwrap_or(entry.kind.map_color()),
                    self.selected.contains(&entry.path),
                    format!("{} · {share:.0}%", format_size(*bytes)),
                    is_heavy(*bytes, total),
                )
            })
            .collect();
        let values: Vec<f64> = order.iter().map(|(_, bytes)| *bytes as f64).collect();
        let view = cx.entity();
        container_query(move |size, _, cx| {
            let (width, height) = (f32::from(size.width) as f64, f32::from(size.height) as f64);
            let rects = sizes::treemap(&values, width, height);
            let tiles = tiles
                .into_iter()
                .zip(rects)
                .filter(|(_, [_, _, w, h])| *w > 3. && *h > 3.);
            let elements: Vec<_> = tiles
                .map(
                    |((index, name, icon_name, color, selected, size, heavy), [x, y, w, h])| {
                        view.update(cx, |this, cx| {
                            div()
                                .id(("tile", index))
                                .absolute()
                                .left(px(x as f32))
                                .top(px(y as f32))
                                .w(px(w as f32 - 1.))
                                .h(px(h as f32 - 1.))
                                .overflow_hidden()
                                .bg(rgb(if selected { 0xC9C0FF } else { color }))
                                .border_1()
                                .border_color(rgb(if selected { PENCIL } else { INK }))
                                .cursor_pointer()
                                .hover(|s| s.border_color(rgb(PENCIL)).bg(rgb(STICKER)))
                                .when(w > 64. && h > 40., |this| {
                                    this.p(px(7.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .child(icon(&icon_name, 16., INK))
                                                .child(
                                                    div().truncate().text_size(px(13.)).child(name),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(if w > 180. && h > 90. {
                                                    20.
                                                } else {
                                                    12.
                                                }))
                                                .whitespace_nowrap()
                                                .when(heavy, |this| this.text_color(rgb(0xA8240E)))
                                                .child(size),
                                        )
                                })
                                .on_click(cx.listener(
                                    move |this, event: &gpui::ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.press(index, event.modifiers(), cx);
                                        if event.click_count() == 2 {
                                            this.open(&Open, window, cx);
                                        }
                                    },
                                ))
                                .on_mouse_down(MouseButton::Right, this.open_menu(index, cx))
                        })
                    },
                )
                .collect();
            div().relative().size_full().children(elements)
        })
        .into_any_element()
    }

    fn panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let content = div()
            .id("panel")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(272.))
            .overflow_y_scroll()
            .bg(rgb(GROUND))
            .p(px(16.))
            .gap(px(12.));
        if self.selected.is_empty() {
            return content
                .child(
                    div()
                        .font_family(DISPLAY)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(20.))
                        .child("Ничего не выбрано"),
                )
                .child(div().text_color(rgb(MUTED)).text_size(px(13.)).child(
                    "Выбери папку или файл: здесь появятся размер, содержимое, цвет и иконка.",
                ))
                .child(self.key_hints());
        }
        let single = self.single();
        let bytes: u64 = self.chosen().map(|e| self.size_of(e).0).sum();
        let total = self.total();
        let counting = self.chosen().any(|e| !self.size_of(e).1);
        let (icon_name, color, name, about) = match single {
            Some(entry) => {
                let (icon_name, color) = self.look_of(entry);
                let about = format!("{} · {}", entry.kind.label(), format_date(entry.modified));
                (icon_name, color, entry.name.clone(), about)
            }
            None => (
                "layers".into(),
                None,
                plural(self.selected.len(), ["объект", "объекта", "объектов"]),
                "Выбрано вместе".into(),
            ),
        };
        let percent = bytes as f64 / total.max(1) as f64;
        content
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(tile(&icon_name, 48., Some(color.unwrap_or(SHEET))))
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(16.))
                                    .line_clamp(2)
                                    .child(name),
                            )
                            .child(div().text_size(px(12.)).text_color(rgb(MUTED)).child(about)),
                    ),
            )
            .child(
                framed()
                    .shadow(hard_shadow(3.))
                    .p(px(12.))
                    .gap(px(6.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(30.))
                            .line_height(px(34.))
                            .when(is_heavy(bytes, total), |this| {
                                this.text_color(rgb(CORRECTION))
                            })
                            .when(counting, |this| this.text_color(rgb(MUTED)))
                            .child(format_size(bytes)),
                    )
                    .child(bar(
                        percent,
                        29,
                        if is_heavy(bytes, total) {
                            CORRECTION
                        } else {
                            PENCIL
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child(if counting {
                                "считаю…".to_string()
                            } else {
                                format!("{:.0}% от «{}»", percent * 100., title(self.dir()))
                            }),
                    ),
            )
            .child(self.color_picker(color, cx))
            .child(self.icon_picker(cx))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        button("pin")
                            .child(icon("pin", 16., INK))
                            .child(
                                if self
                                    .chosen()
                                    .all(|e| self.marks.get(&e.path).is_some_and(|m| m.pinned))
                                {
                                    "Открепить"
                                } else {
                                    "Закрепить"
                                },
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_pin(&TogglePin, window, cx)
                            })),
                    )
                    .child(
                        tinted_button("recycle", SHEET, DANGER_SOFT)
                            .text_color(rgb(DANGER))
                            .child(icon("trash", 16., DANGER))
                            .child("В корзину")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.recycle(&Recycle, window, cx)
                            })),
                    ),
            )
            // Last, because it appears a moment later and would move what is below it.
            .children(single.and_then(|entry| self.inside_section(entry, cx)))
    }

    fn key_hints(&self) -> impl IntoElement {
        let hints = [
            ("Пробел", "предпросмотр"),
            ("Enter", "открыть"),
            ("Backspace", "папка выше"),
            ("F2", "переименовать"),
            ("Ctrl F", "фильтр"),
            ("Ctrl L", "путь"),
            ("Ctrl T", "новая вкладка"),
            ("Ctrl M", "карта размеров"),
            ("Ctrl H", "скрытые файлы"),
            ("F5", "пересчитать"),
        ];
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(px(13.))
            .children(hints.map(|(key, action)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().w(px(82.)).child(
                            div().flex().child(
                                div()
                                    .px(px(6.))
                                    .bg(rgb(SHEET))
                                    .border_1()
                                    .border_color(rgb(CONTROL_BORDER))
                                    .font_family(MONO)
                                    .text_size(px(12.))
                                    .child(key),
                            ),
                        ),
                    )
                    .child(div().text_color(rgb(MUTED)).child(action))
            }))
    }

    fn inside_section(&self, entry: &Entry, cx: &mut Context<Self>) -> Option<Div> {
        let (_, inside) = self
            .inside
            .as_ref()
            .filter(|(path, _)| *path == entry.path)?;
        let largest = inside.largest.first().map_or(0, |(_, bytes)| *bytes);
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(section_title("Внутри"))
                .child(count_label(inside.folders, inside.files))
                .children(
                    inside
                        .largest
                        .iter()
                        .filter(|(_, bytes)| *bytes > 0)
                        .enumerate()
                        .map(|(index, (item, bytes))| {
                            let share = *bytes as f32 / largest.max(1) as f32;
                            let (path, is_dir) = (item.path.clone(), item.is_dir());
                            let (icon_name, _) = self.look_of(item);
                            div()
                                .id(("inside", index))
                                .relative()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .h(px(26.))
                                .px(px(4.))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(SOFT)))
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .bottom_0()
                                        .h(px(2.))
                                        .w(relative(share))
                                        .bg(rgb(PENCIL)),
                                )
                                .child(icon(&icon_name, 16., INK))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .child(item.name.clone()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(12.))
                                        .text_color(rgb(MUTED))
                                        .child(format_size(*bytes)),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.reveal(path.clone(), is_dir, window, cx)
                                }))
                        }),
                ),
        )
    }

    fn color_picker(&self, current: Option<u32>, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(section_title("Цвет"))
            .child(self.swatches(current, cx))
    }

    fn swatches(&self, current: Option<u32>, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap(px(5.))
            .children(MARK_COLORS.iter().map(|color| {
                let color = *color;
                div()
                    .id(("color", color as usize))
                    .size(px(22.))
                    .bg(rgb(color))
                    .border_1()
                    .border_color(rgb(INK))
                    .when(current == Some(color), |this| {
                        this.shadow(hard_shadow(2.)).border_2()
                    })
                    .cursor_pointer()
                    .hover(|s| s.shadow(hard_shadow(2.)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.menu = None;
                        this.mark(|mark| mark.color = Some(color), cx);
                    }))
            }))
            .child(
                div()
                    .id("no-color")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(22.))
                    .border_1()
                    .border_color(rgb(CONTROL_BORDER))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(SOFT)))
                    .child(icon("close", 16., MUTED))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu = None;
                        this.mark(|mark| mark.color = None, cx);
                    })),
            )
    }

    fn icon_picker(&self, cx: &mut Context<Self>) -> Div {
        let current = self
            .single()
            .and_then(|e| self.marks.get(&e.path)?.icon.clone());
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(section_title("Иконка"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(3.))
                    .children(MARK_ICONS.iter().map(|name| {
                        let name = *name;
                        let on = current.as_deref() == Some(name);
                        div()
                            .id(name)
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(31.))
                            .border_1()
                            .border_color(rgb(if on { INK } else { BORDER }))
                            .when(on, |this| this.bg(rgb(STICKER)))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(SHEET)).border_color(rgb(INK)))
                            .child(icon(name, 16., INK))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                // A second click on the chosen icon returns the usual one.
                                let icon = (!on).then(|| name.to_string());
                                this.mark(|mark| mark.icon = icon.clone(), cx);
                            }))
                    })),
            )
    }

    fn context_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let position: Point<Pixels> = self.menu?;
        let line = || div().h(px(1.)).my(px(4.)).bg(rgb(BORDER));
        let menu = framed()
            .id("menu")
            .occlude()
            .w(px(290.))
            .py(px(5.))
            .text_size(px(13.))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }));
        let menu = if self.selected.is_empty() {
            menu.child(menu_item(
                "Новая папка",
                "Ctrl Shift N",
                cx,
                |t, w, cx| t.new_folder(&NewFolder, w, cx),
            ))
            .child(menu_item("Вставить", "Ctrl V", cx, |t, w, cx| {
                t.paste_files(&PasteFiles, w, cx)
            }))
            .child(menu_item(
                "Копировать путь",
                "Ctrl Shift C",
                cx,
                |t, w, cx| t.copy_path(&CopyPath, w, cx),
            ))
            .child(line())
            .child(menu_item(
                "Показать в Проводнике",
                "",
                cx,
                |t, w, cx| t.show_in_explorer(&ShowInExplorer, w, cx),
            ))
        } else {
            let folder = self.single().is_some_and(|e| e.is_dir());
            let color = self.single().and_then(|e| self.marks.get(&e.path)?.color);
            menu.child(
                div()
                    .px(px(12.))
                    .pt(px(5.))
                    .pb(px(9.))
                    .child(self.swatches(color, cx)),
            )
            .child(line().mt(px(0.)))
            .child(menu_item("Открыть", "Enter", cx, |t, w, cx| {
                t.open(&Open, w, cx)
            }))
            .when(folder, |this| {
                this.child(menu_item(
                    "Открыть в новой вкладке",
                    "Ctrl Enter",
                    cx,
                    |t, w, cx| t.open_in_tab(&OpenInTab, w, cx),
                ))
            })
            .child(menu_item(
                "Предпросмотр",
                "Пробел",
                cx,
                |t, w, cx| t.toggle_preview(&TogglePreview, w, cx),
            ))
            .child(line())
            .child(menu_item("Вырезать", "Ctrl X", cx, |t, w, cx| {
                t.cut_files(&CutFiles, w, cx)
            }))
            .child(menu_item(
                "Копировать",
                "Ctrl C",
                cx,
                |t, w, cx| t.copy_files(&CopyFiles, w, cx),
            ))
            .child(menu_item(
                "Копировать путь",
                "Ctrl Shift C",
                cx,
                |t, w, cx| t.copy_path(&CopyPath, w, cx),
            ))
            .child(menu_item(
                "Переименовать",
                "F2",
                cx,
                |t, w, cx| t.rename(&Rename, w, cx),
            ))
            .child(menu_item(
                "Закрепить или открепить",
                "",
                cx,
                |t, w, cx| t.toggle_pin(&TogglePin, w, cx),
            ))
            .child(menu_item("В корзину", "Del", cx, |t, w, cx| {
                t.recycle(&Recycle, w, cx)
            }))
            .child(line())
            .child(menu_item(
                "Показать в Проводнике",
                "",
                cx,
                |t, w, cx| t.show_in_explorer(&ShowInExplorer, w, cx),
            ))
            .child(menu_item("Свойства Windows", "", cx, |t, w, cx| {
                t.properties(&WindowsProperties, w, cx)
            }))
        };
        Some(
            deferred(
                anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(10.))
                    .child(menu),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}

fn section_title(text: &'static str) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(13.))
        .child(text)
}

fn menu_item(
    name: &'static str,
    keys: &'static str,
    cx: &mut Context<Polka>,
    action: impl Fn(&mut Polka, &mut Window, &mut Context<Polka>) + 'static,
) -> impl IntoElement {
    div()
        .id(name)
        .flex()
        .justify_between()
        .px(px(12.))
        .py(px(4.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(STICKER)))
        .child(name)
        .child(
            div()
                .font_family(MONO)
                .text_size(px(12.))
                .text_color(rgb(MUTED))
                .child(keys),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.menu = None;
            action(this, window, cx);
            cx.notify();
        }))
}
