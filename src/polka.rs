//! The state of the window and what the user can do with it. Drawing is in `view.rs`.

use crate::{
    files::{self, Entry, Kind},
    input::{InputEvent, TextInput},
    marks::{Mark, Marks},
    preview::{self, Preview},
    shell::{self, Drive, FileOp, Watch},
    sizes::{self, Sizes},
};
use gpui::{
    App, ClipboardItem, Context, Entity, FocusHandle, Focusable, KeyBinding, Modifiers, Pixels,
    Point, ScrollStrategy, SharedString, UniformListScrollHandle, Window, actions, prelude::*,
};
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures, FOLDERID_Profile,
    FOLDERID_Videos,
};

actions!(
    polka,
    [
        Open,
        OpenInTab,
        Up,
        Down,
        PageUp,
        PageDown,
        First,
        Last,
        ExtendUp,
        ExtendDown,
        SelectAll,
        PreviewLeft,
        PreviewRight,
        TogglePreview,
        GoBack,
        GoForward,
        GoParent,
        Refresh,
        Rename,
        Recycle,
        Erase,
        CopyFiles,
        CutFiles,
        PasteFiles,
        CopyPath,
        NewFolder,
        NewTab,
        CloseTab,
        NextTab,
        PreviousTab,
        EditAddress,
        FocusFilter,
        ToggleHidden,
        ToggleMap,
        Escape,
        ShowInExplorer,
        WindowsProperties,
        TogglePin,
    ]
);

pub fn bind_keys(cx: &mut App) {
    let list = Some("List");
    let anywhere = Some("Polka");
    cx.bind_keys([
        KeyBinding::new("enter", Open, list),
        KeyBinding::new("ctrl-enter", OpenInTab, list),
        KeyBinding::new("up", Up, list),
        KeyBinding::new("down", Down, list),
        KeyBinding::new("shift-up", ExtendUp, list),
        KeyBinding::new("shift-down", ExtendDown, list),
        KeyBinding::new("pageup", PageUp, list),
        KeyBinding::new("pagedown", PageDown, list),
        KeyBinding::new("home", First, list),
        KeyBinding::new("end", Last, list),
        KeyBinding::new("left", PreviewLeft, list),
        KeyBinding::new("right", PreviewRight, list),
        KeyBinding::new("space", TogglePreview, list),
        KeyBinding::new("backspace", GoParent, list),
        KeyBinding::new("ctrl-a", SelectAll, list),
        KeyBinding::new("ctrl-c", CopyFiles, list),
        KeyBinding::new("ctrl-x", CutFiles, list),
        KeyBinding::new("ctrl-v", PasteFiles, list),
        KeyBinding::new("ctrl-shift-c", CopyPath, list),
        KeyBinding::new("delete", Recycle, list),
        KeyBinding::new("shift-delete", Erase, list),
        KeyBinding::new("f2", Rename, list),
        KeyBinding::new("escape", Escape, list),
        KeyBinding::new("alt-left", GoBack, anywhere),
        KeyBinding::new("alt-right", GoForward, anywhere),
        KeyBinding::new("alt-up", GoParent, anywhere),
        KeyBinding::new("f5", Refresh, anywhere),
        KeyBinding::new("ctrl-shift-n", NewFolder, anywhere),
        KeyBinding::new("ctrl-t", NewTab, anywhere),
        KeyBinding::new("ctrl-w", CloseTab, anywhere),
        KeyBinding::new("ctrl-tab", NextTab, anywhere),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, anywhere),
        KeyBinding::new("ctrl-l", EditAddress, anywhere),
        KeyBinding::new("ctrl-f", FocusFilter, anywhere),
        KeyBinding::new("ctrl-h", ToggleHidden, anywhere),
        KeyBinding::new("ctrl-m", ToggleMap, anywhere),
    ]);
}

pub struct Tab {
    pub dir: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
}

impl Tab {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            back: Vec::new(),
            forward: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Color,
    Name,
    Date,
    Size,
}

/// What the panel on the right tells about one folder: its first level only.
pub struct Inside {
    pub folders: usize,
    pub files: usize,
    /// The largest items, sizes known so far.
    pub largest: Vec<(Entry, u64)>,
}

/// Files on their way to another folder of this window. Outside it Windows carries them.
#[derive(Clone)]
pub struct Dragged(pub Vec<PathBuf>);

pub struct Polka {
    pub focus: FocusHandle,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub entries: Vec<Entry>,
    /// Indices into `entries`: filtered and sorted.
    pub view: Vec<usize>,
    pub error: Option<SharedString>,
    pub notice: Option<SharedString>,
    pub selected: HashSet<PathBuf>,
    pub cursor: Option<PathBuf>,
    anchor: Option<PathBuf>,
    pub sort: (SortBy, bool),
    pub show_hidden: bool,
    pub map: bool,
    pub sizes: Sizes,
    pub marks: Marks,
    pub drives: Vec<Drive>,
    pub places: Vec<(&'static str, &'static str, PathBuf)>,
    pub filter: Entity<TextInput>,
    filter_text: String,
    pub address: Option<Entity<TextInput>>,
    pub renaming: Option<(PathBuf, Entity<TextInput>)>,
    pub menu: Option<Point<Pixels>>,
    pub preview: Option<Entity<Preview>>,
    pub inside: Option<(PathBuf, Inside)>,
    inside_wanted: Option<(PathBuf, bool)>,
    pub scroll: UniformListScrollHandle,
    pub working: usize,
    watch: Option<Watch>,
    load: usize,
    /// The folder `entries` belong to; differs from the tab while a new folder is being read.
    listed: PathBuf,
    sizes_were_running: bool,
    sorted_at: Instant,
}

impl Focusable for Polka {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Polka {
    pub fn new(start: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        shell::stay_behind_while_dragging(window_id(window));
        let home = shell::known_folder(&FOLDERID_Profile).unwrap_or_else(|| r"C:\".into());
        let places = [
            ("Home", "profile", &FOLDERID_Profile),
            ("Desktop", "desktop", &FOLDERID_Desktop),
            ("Downloads", "downloads", &FOLDERID_Downloads),
            ("Documents", "document", &FOLDERID_Documents),
            ("Pictures", "image", &FOLDERID_Pictures),
            ("Videos", "video-clip", &FOLDERID_Videos),
        ]
        .into_iter()
        .filter_map(|(name, icon, id)| Some((name, icon, shell::known_folder(id)?)))
        .collect();

        let data = std::env::var_os("POLKA_DATA")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Polka")))
            .unwrap_or_else(|| home.join(".polka"));
        let (marks, notice) = Marks::load(data.join("marks.json"));

        let filter = cx.new(|cx| TextInput::new("", "Filter", cx));
        cx.subscribe_in(&filter, window, |this, _, event, window, cx| match event {
            InputEvent::Change => {
                this.filter_text = this.filter.read(cx).text().to_lowercase();
                this.rebuild_view();
                cx.notify();
            }
            InputEvent::Submit => {
                this.focus.focus(window, cx);
                if this.cursor_index().is_none() {
                    this.select_index(0, false, cx);
                }
            }
            InputEvent::Cancel => {
                this.clear_filter(cx);
                this.rebuild_view();
                this.focus.focus(window, cx);
                cx.notify();
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let start = start.unwrap_or(home);
        let (dir, select) = if start.is_file() {
            (
                start.parent().map(Path::to_path_buf).unwrap_or_default(),
                Some(start),
            )
        } else {
            (start, None)
        };
        let mut this = Self {
            focus: cx.focus_handle(),
            tabs: vec![Tab::new(dir)],
            active: 0,
            entries: Vec::new(),
            view: Vec::new(),
            error: None,
            notice: notice.map(Into::into),
            selected: HashSet::new(),
            cursor: None,
            anchor: None,
            sort: (SortBy::Name, false),
            show_hidden: false,
            map: false,
            sizes: Sizes::default(),
            marks,
            drives: Vec::new(),
            places,
            filter,
            filter_text: String::new(),
            address: None,
            renaming: None,
            menu: None,
            preview: None,
            inside: None,
            inside_wanted: None,
            scroll: UniformListScrollHandle::new(),
            working: 0,
            watch: None,
            load: 0,
            listed: PathBuf::new(),
            sizes_were_running: false,
            sorted_at: Instant::now(),
        };
        this.load(select, cx);
        this
    }

    pub fn dir(&self) -> &PathBuf {
        &self.tabs[self.active].dir
    }

    // Reading the folder

    /// Reads the current folder again and keeps what is already known about it.
    pub fn load(&mut self, select: Option<PathBuf>, cx: &mut Context<Self>) {
        self.load += 1;
        let (load, dir) = (self.load, self.dir().clone());
        if self.listed != dir {
            // Starts before the reading, so a change in between is not missed.
            self.watch = Watch::start(&dir);
        }
        let read = cx.background_executor().spawn({
            let dir = dir.clone();
            async move { files::list(&dir) }
        });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.load == load {
                    this.loaded(dir, result, select, cx);
                }
            });
        })
        .detach();

        let drives = cx.background_executor().spawn(async { shell::drives() });
        cx.spawn(async move |this, cx| {
            let drives = drives.await;
            let _ = this.update(cx, |this, cx| {
                this.drives = drives;
                cx.notify();
            });
        })
        .detach();
    }

    fn loaded(
        &mut self,
        dir: PathBuf,
        result: std::io::Result<Vec<Entry>>,
        select: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let entries = match result {
            Ok(entries) => {
                self.error = None;
                entries
            }
            Err(error) => {
                self.error = Some(match error.kind() {
                    std::io::ErrorKind::NotFound => "This folder does not exist".into(),
                    std::io::ErrorKind::PermissionDenied => {
                        "Windows does not let this folder be opened".into()
                    }
                    _ => error.to_string().into(),
                });
                Vec::new()
            }
        };
        if self.listed == dir {
            let before: HashMap<_, _> =
                self.entries.iter().map(|e| (&e.path, e.modified)).collect();
            for entry in entries.iter().filter(|e| e.is_dir()) {
                if before
                    .get(&entry.path)
                    .is_some_and(|time| *time != entry.modified)
                {
                    sizes::invalidate(&entry.path);
                    self.sizes.forget(&entry.path);
                }
            }
        } else {
            self.sizes = Sizes::default();
            self.scroll = UniformListScrollHandle::new();
            self.listed = dir;
        }
        self.sizes.add(
            entries
                .iter()
                .filter(|e| e.is_dir())
                .map(|e| e.path.clone()),
        );
        self.entries = entries;

        let present: HashSet<_> = self.entries.iter().map(|e| e.path.clone()).collect();
        self.selected.retain(|path| present.contains(path));
        self.cursor.take_if(|path| !present.contains(path));
        if let Some(path) = select.filter(|path| present.contains(path)) {
            self.selected = [path.clone()].into();
            self.anchor = Some(path.clone());
            self.cursor = Some(path);
        }
        self.inside_wanted = None;
        self.rebuild_view();
        self.reveal_cursor();
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if self
            .watch
            .as_ref()
            .is_some_and(|w| w.changed.swap(false, Relaxed))
            && self.renaming.is_none()
        {
            self.load(None, cx);
        }
        let running = self.sizes.running();
        if running || self.sizes_were_running {
            // Rows that jump under the pointer are worse than an order that is a second late.
            if self.sort.0 == SortBy::Size
                && (!running || self.sorted_at.elapsed() > Duration::from_secs(1))
            {
                self.rebuild_view();
            }
            cx.notify();
        }
        self.sizes_were_running = running;
        self.look_inside(cx);
    }

    /// Fills the right panel for the selected folder.
    fn look_inside(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.single().filter(|e| e.is_dir()) else {
            self.inside = None;
            self.inside_wanted = None;
            return;
        };
        let path = entry.path.clone();
        let done = self.sizes.get(&path).is_some_and(|t| t.done());
        let wanted = Some((path.clone(), done));
        if self.inside_wanted == wanted {
            return;
        }
        self.inside_wanted = wanted;
        let read = cx.background_executor().spawn(async move {
            let entries = files::list(&path).ok()?;
            let folders = entries.iter().filter(|e| e.is_dir()).count();
            let files = entries.len() - folders;
            let mut largest: Vec<_> = entries
                .into_iter()
                .filter_map(|e| {
                    let bytes = if e.is_dir() {
                        sizes::cached(&e.path)?
                    } else {
                        e.len
                    };
                    Some((e, bytes))
                })
                .collect();
            largest.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
            largest.truncate(5);
            Some((
                path,
                Inside {
                    folders,
                    files,
                    largest,
                },
            ))
        });
        cx.spawn(async move |this, cx| {
            let inside = read.await;
            let _ = this.update(cx, |this, cx| {
                this.inside = inside;
                cx.notify();
            });
        })
        .detach();
    }

    /// The size to show and whether it is final.
    pub fn size_of(&self, entry: &Entry) -> (u64, bool) {
        if !entry.is_dir() {
            return (entry.len, true);
        }
        self.sizes
            .get(&entry.path)
            .map_or((0, false), |t| (t.bytes(), t.done()))
    }

    /// The size of the whole folder, with what is hidden or filtered out: shares are of this.
    pub fn total(&self) -> u64 {
        self.entries.iter().map(|e| self.size_of(e).0).sum()
    }

    /// How many hidden items are not shown, and their size.
    pub fn concealed(&self) -> (usize, u64) {
        let concealed = || {
            self.entries
                .iter()
                .filter(|e| e.hidden && !self.show_hidden)
        };
        (
            concealed().count(),
            concealed().map(|e| self.size_of(e).0).sum(),
        )
    }

    pub fn rebuild_view(&mut self) {
        let needle = &self.filter_text;
        let mut view: Vec<usize> = (0..self.entries.len())
            .filter(|i| self.show_hidden || !self.entries[*i].hidden)
            .filter(|i| {
                needle.is_empty()
                    || self.entries[*i]
                        .name
                        .to_lowercase()
                        .contains(needle.as_str())
            })
            .collect();
        let (by, descending) = self.sort;
        let color = |e: &Entry| {
            self.marks
                .get(&e.path)
                .and_then(|m| m.color)
                .unwrap_or(u32::MAX)
        };
        view.sort_by(|a, b| {
            let (a, b) = (&self.entries[*a], &self.entries[*b]);
            let order = match by {
                SortBy::Name => a.cmp_name(b),
                SortBy::Date => a.modified.cmp(&b.modified),
                SortBy::Size => self.size_of(a).0.cmp(&self.size_of(b).0),
                SortBy::Color => color(a).cmp(&color(b)),
            };
            let order = if descending { order.reverse() } else { order };
            let folders_first = match by {
                SortBy::Name | SortBy::Color => b.is_dir().cmp(&a.is_dir()),
                SortBy::Date | SortBy::Size => Ordering::Equal,
            };
            let colored_first = if by == SortBy::Color {
                order
            } else {
                Ordering::Equal
            };
            colored_first
                .then(folders_first)
                .then(order)
                .then_with(|| a.cmp_name(b))
        });
        self.view = view;
        self.sorted_at = Instant::now();
    }

    pub fn sort_by(&mut self, by: SortBy, cx: &mut Context<Self>) {
        self.sort = if self.sort.0 == by {
            (by, !self.sort.1)
        } else {
            // The largest and the newest are what one looks for first.
            (by, matches!(by, SortBy::Size | SortBy::Date))
        };
        self.rebuild_view();
        cx.notify();
    }

    // Moving around

    pub fn go(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if dir != *self.dir() {
            let tab = &mut self.tabs[self.active];
            tab.back.push(std::mem::replace(&mut tab.dir, dir));
            tab.forward.clear();
        }
        self.arrive(None, window, cx);
    }

    fn arrive(&mut self, select: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        self.renaming = None;
        self.address = None;
        self.menu = None;
        self.close_preview(window, cx);
        self.clear_filter(cx);
        self.focus.focus(window, cx);
        self.load(select, cx);
        cx.notify();
    }

    fn clear_filter(&mut self, cx: &mut Context<Self>) {
        self.filter_text.clear();
        self.filter.update(cx, |filter, cx| filter.clear(cx));
    }

    pub fn go_back(&mut self, _: &GoBack, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        if let Some(dir) = tab.back.pop() {
            let from = std::mem::replace(&mut tab.dir, dir);
            tab.forward.push(from.clone());
            self.arrive(Some(from), window, cx);
        }
    }

    pub fn go_forward(&mut self, _: &GoForward, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        if let Some(dir) = tab.forward.pop() {
            let from = std::mem::replace(&mut tab.dir, dir);
            tab.back.push(from);
            self.arrive(None, window, cx);
        }
    }

    pub fn go_parent(&mut self, _: &GoParent, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.dir().clone();
        if let Some(parent) = from.parent().map(Path::to_path_buf) {
            let tab = &mut self.tabs[self.active];
            tab.back.push(std::mem::replace(&mut tab.dir, parent));
            tab.forward.clear();
            self.arrive(Some(from), window, cx);
        }
    }

    pub fn can_go(&self) -> (bool, bool, bool) {
        let tab = &self.tabs[self.active];
        (
            !tab.back.is_empty(),
            !tab.forward.is_empty(),
            tab.dir.parent().is_some(),
        )
    }

    pub fn refresh(&mut self, _: &Refresh, _: &mut Window, cx: &mut Context<Self>) {
        sizes::invalidate(self.dir());
        self.sizes = Sizes::default();
        self.load(None, cx);
    }

    pub fn open_tab(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.insert(self.active + 1, Tab::new(dir));
        self.show_tab(self.active + 1, window, cx);
    }

    pub fn show_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = index;
        self.arrive(None, window, cx);
    }

    pub fn close_tab_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() == 1 {
            window.remove_window();
            return;
        }
        self.tabs.remove(index);
        let was_active = index == self.active;
        if index < self.active || self.active == self.tabs.len() {
            self.active -= 1;
        }
        if was_active {
            self.arrive(None, window, cx);
        }
        cx.notify();
    }

    pub fn new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(self.dir().clone(), window, cx);
    }

    pub fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tab_at(self.active, window, cx);
    }

    pub fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tab((self.active + 1) % self.tabs.len(), window, cx);
    }

    pub fn previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tab(
            (self.active + self.tabs.len() - 1) % self.tabs.len(),
            window,
            cx,
        );
    }

    pub fn edit_address(&mut self, _: &EditAddress, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.dir().display().to_string();
        let input = cx.new(|cx| TextInput::new(text, "Folder path", cx));
        cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::Change => {}
                InputEvent::Submit => {
                    let text = input.read(cx).text();
                    let path = PathBuf::from(text.trim().trim_matches('"'));
                    this.address = None;
                    if path.is_absolute() {
                        let path = files::tidy(&path);
                        let is_dir = !path.is_file();
                        this.reveal(path, is_dir, window, cx);
                    } else {
                        this.say("A full path is needed, for example D:\\Games", cx);
                        this.focus.focus(window, cx);
                    }
                }
                InputEvent::Cancel => {
                    this.address = None;
                    this.focus.focus(window, cx);
                    cx.notify();
                }
            },
        )
        .detach();
        input.focus_handle(cx).focus(window, cx);
        self.address = Some(input);
        cx.notify();
    }

    pub fn focus_filter(&mut self, _: &FocusFilter, window: &mut Window, cx: &mut Context<Self>) {
        self.close_preview(window, cx);
        self.filter.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn toggle_hidden(&mut self, _: &ToggleHidden, _: &mut Window, cx: &mut Context<Self>) {
        self.show_hidden = !self.show_hidden;
        self.rebuild_view();
        cx.notify();
    }

    pub fn toggle_map(&mut self, _: &ToggleMap, _: &mut Window, cx: &mut Context<Self>) {
        self.map = !self.map;
        cx.notify();
    }

    // Selection

    pub fn cursor_index(&self) -> Option<usize> {
        let cursor = self.cursor.as_ref()?;
        self.view
            .iter()
            .position(|i| self.entries[*i].path == *cursor)
    }

    /// The selected entries in the order they are shown.
    pub fn chosen(&self) -> impl Iterator<Item = &Entry> {
        self.view
            .iter()
            .map(|i| &self.entries[*i])
            .filter(|e| self.selected.contains(&e.path))
    }

    fn chosen_paths(&self) -> Vec<PathBuf> {
        self.chosen().map(|e| e.path.clone()).collect()
    }

    pub fn single(&self) -> Option<&Entry> {
        let mut chosen = self.chosen();
        let first = chosen.next()?;
        chosen.next().is_none().then_some(first)
    }

    pub fn select_index(&mut self, index: usize, extend: bool, cx: &mut Context<Self>) {
        let Some(path) = self.view.get(index).map(|i| self.entries[*i].path.clone()) else {
            return;
        };
        let anchor = self
            .anchor
            .as_ref()
            .filter(|_| extend)
            .and_then(|a| self.view.iter().position(|i| self.entries[*i].path == *a));
        if let Some(anchor) = anchor {
            let range = anchor.min(index)..=anchor.max(index);
            self.selected = self.view[range]
                .iter()
                .map(|i| self.entries[*i].path.clone())
                .collect();
        } else {
            self.selected = [path.clone()].into();
            self.anchor = Some(path.clone());
        }
        self.cursor = Some(path);
        self.reveal_cursor();
        self.look_inside(cx);
        cx.notify();
    }

    pub fn press(&mut self, index: usize, keys: Modifiers, cx: &mut Context<Self>) {
        if keys.control && !keys.shift {
            let path = self.entries[self.view[index]].path.clone();
            if !self.selected.remove(&path) {
                self.selected.insert(path.clone());
            }
            self.anchor = Some(path.clone());
            self.cursor = Some(path);
            self.look_inside(cx);
            cx.notify();
        } else {
            self.select_index(index, keys.shift, cx);
        }
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        cx.notify();
    }

    fn reveal_cursor(&self) {
        if let Some(index) = self.cursor_index() {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    pub fn step(&mut self, by: isize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(last) = self.view.len().checked_sub(1) else {
            return;
        };
        let index = match self.cursor_index() {
            Some(index) => index.saturating_add_signed(by).min(last),
            None if by < 0 => last,
            None => 0,
        };
        self.jump(index, extend, window, cx);
    }

    pub fn jump(
        &mut self,
        index: usize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_index(index, extend, cx);
        if self.preview.is_some() {
            self.show_preview(window, cx);
        }
    }

    pub fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self
            .view
            .iter()
            .map(|i| self.entries[*i].path.clone())
            .collect();
        cx.notify();
    }

    pub fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.is_some() {
            self.close_preview(window, cx);
        } else if self.menu.take().is_none() && self.notice.take().is_none() {
            self.clear_selection(cx);
        }
        cx.notify();
    }

    /// Opens a folder, or shows a file selected in its folder.
    pub fn reveal(
        &mut self,
        path: PathBuf,
        is_dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_dir {
            self.go(path, window, cx);
        } else if let Some(dir) = path.parent().map(Path::to_path_buf) {
            self.go(dir, window, cx);
            self.load(Some(path), cx);
        }
    }

    // Preview

    pub fn toggle_preview(
        &mut self,
        _: &TogglePreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preview.is_some() {
            self.close_preview(window, cx);
        } else {
            self.show_preview(window, cx);
        }
    }

    fn show_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.cursor_index() else {
            return;
        };
        let entry = self.entries[self.view[index]].clone();
        if self
            .preview
            .as_ref()
            .is_some_and(|p| *p.read(cx).path() == entry.path)
        {
            return;
        }
        self.close_preview(window, cx);
        let (icon, color) = self.look_of(&entry);
        let note = preview::note(&entry, self.size_of(&entry).0);
        let preview = cx.new(|cx| Preview::new(&entry, note, icon, color, cx));
        cx.subscribe_in(
            &preview,
            window,
            |this, _, _: &preview::Close, window, cx| this.close_preview(window, cx),
        )
        .detach();
        self.preview = Some(preview);
        cx.notify();
    }

    pub fn close_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(preview) = self.preview.take() {
            preview.update(cx, |preview, _| preview.release(window));
            cx.notify();
        }
    }

    pub fn preview_side(&mut self, side: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = &self.preview else { return };
        if preview.read(cx).is_media() {
            preview.read(cx).seek_by(side as f64 * 5.);
        } else {
            self.step(side, false, window, cx);
        }
    }

    // Marks

    /// The icon and the colour of an item, with the user's choice first.
    pub fn look_of(&self, entry: &Entry) -> (SharedString, Option<u32>) {
        let mark = self.marks.get(&entry.path);
        let icon = mark
            .and_then(|m| m.icon.clone())
            .unwrap_or_else(|| entry.kind.icon().into());
        (icon.into(), mark.and_then(|m| m.color))
    }

    pub fn mark(&mut self, change: impl Fn(&mut Mark), cx: &mut Context<Self>) {
        for path in self.chosen_paths() {
            self.marks.edit(&path, &change);
        }
        self.save_marks(cx);
        self.rebuild_view();
        cx.notify();
    }

    fn save_marks(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.marks.save() {
            self.say(format!("Marks were not saved: {error}"), cx);
        }
    }

    pub fn toggle_pin(&mut self, _: &TogglePin, _: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let pinned = self
            .chosen()
            .all(|e| self.marks.get(&e.path).is_some_and(|m| m.pinned));
        self.mark(|mark| mark.pinned = !pinned, cx);
    }

    // Files

    fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice = Some(text.into());
        cx.notify();
    }

    /// Asks Windows to do something with a file, away from the window's thread.
    fn ask_shell(
        &self,
        path: PathBuf,
        ask: fn(&Path) -> windows::core::Result<()>,
        cx: &mut Context<Self>,
    ) {
        let (report, result) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = report.send(ask(&path));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Err(error)) = result.await {
                let _ = this.update(cx, |this, cx| this.say(error.message(), cx));
            }
        })
        .detach();
    }

    pub fn open(&mut self, _: &Open, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if let Some(entry) = self.single().filter(|e| e.is_dir()) {
            let dir = entry.path.clone();
            self.go(dir, window, cx);
            return;
        }
        for path in self
            .chosen()
            .filter(|e| !e.is_dir())
            .map(|e| e.path.clone())
            .collect::<Vec<_>>()
        {
            self.ask_shell(path, shell::open, cx);
        }
        cx.notify();
    }

    pub fn open_in_tab(&mut self, _: &OpenInTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dir) = self.single().filter(|e| e.is_dir()).map(|e| e.path.clone()) {
            self.open_tab(dir, window, cx);
        }
    }

    pub fn show_in_explorer(&mut self, _: &ShowInExplorer, _: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let path = self.cursor.clone().unwrap_or_else(|| self.dir().clone());
        self.ask_shell(path, shell::show_in_explorer, cx);
        cx.notify();
    }

    pub fn properties(&mut self, _: &WindowsProperties, _: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let path = self.cursor.clone().unwrap_or_else(|| self.dir().clone());
        self.ask_shell(path, shell::properties, cx);
        cx.notify();
    }

    pub fn copy_path(&mut self, _: &CopyPath, _: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let mut paths = self.chosen_paths();
        if paths.is_empty() {
            paths.push(self.dir().clone());
        }
        let text = paths
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        cx.notify();
    }

    pub fn copy_files(&mut self, _: &CopyFiles, _: &mut Window, cx: &mut Context<Self>) {
        self.put_on_clipboard(false, cx);
    }

    pub fn cut_files(&mut self, _: &CutFiles, _: &mut Window, cx: &mut Context<Self>) {
        self.put_on_clipboard(true, cx);
    }

    fn put_on_clipboard(&mut self, cut: bool, cx: &mut Context<Self>) {
        self.menu = None;
        let paths = self.chosen_paths();
        if !paths.is_empty()
            && let Err(error) = shell::put_files(&paths, cut)
        {
            self.say(error.message(), cx);
        }
        cx.notify();
    }

    pub fn paste_files(&mut self, _: &PasteFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
        let Some((from, cut)) = shell::take_files() else {
            return;
        };
        let to = self.dir().clone();
        if cut {
            shell::clear_clipboard();
            self.run(FileOp::Move { from, to }, window, cx);
        } else {
            self.run(FileOp::Copy { from, to }, window, cx);
        }
    }

    /// Files dropped on a folder: moved inside one drive, copied to another one.
    pub fn drop_files(
        &mut self,
        mut from: Vec<PathBuf>,
        to: PathBuf,
        copy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A folder cannot go into itself, and nothing changes for an item that is already there.
        from.retain(|path| !to.starts_with(path) && path.parent() != Some(&to));
        if from.is_empty() {
            return;
        }
        let same_drive = from
            .iter()
            .all(|p| p.components().next() == to.components().next());
        if copy || !same_drive {
            self.run(FileOp::Copy { from, to }, window, cx);
        } else {
            self.run(FileOp::Move { from, to }, window, cx);
        }
    }

    /// Lets dragged files go on to other programs once the mouse is over one of them.
    ///
    /// It looks where the mouse is by itself: Windows stops reporting moves over other programs
    /// when this window is not in front.
    pub fn follow_drag(&mut self, dragged: &Dragged, window: &mut Window, cx: &mut Context<Self>) {
        let owner = window_id(window);
        let paths = dragged.0.clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(15))
                    .await;
                if !cx.update(|_, cx| cx.has_active_drag())? {
                    return gpui::Result::<()>::Ok(());
                }
                if shell::mouse_left(owner) {
                    break;
                }
            }
            cx.update(|window, cx| cx.stop_active_drag(window))?;
            if let Ok(Err(error)) = shell::carry(paths, owner).await {
                this.update(cx, |this, cx| this.say(error.message(), cx))?;
            }
            Ok(())
        })
        .detach();
    }

    pub fn recycle(&mut self, _: &Recycle, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let paths = self.chosen_paths();
        if !paths.is_empty() {
            self.close_preview(window, cx);
            self.run(FileOp::Recycle(paths), window, cx);
        }
    }

    pub fn erase(&mut self, _: &Erase, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.chosen_paths();
        if !paths.is_empty() {
            self.close_preview(window, cx);
            self.run(FileOp::Erase(paths), window, cx);
        }
    }

    pub fn new_folder(&mut self, _: &NewFolder, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let path = (1..)
            .map(|n| match n {
                1 => self.dir().join("New folder"),
                n => self.dir().join(format!("New folder ({n})")),
            })
            .find(|p| !p.exists())
            .expect("a free name");
        if let Err(error) = std::fs::create_dir(&path) {
            self.say(format!("The folder was not created: {error}"), cx);
            return;
        }
        // The folder is on disk already, so it can be shown and renamed without waiting.
        self.clear_filter(cx);
        if let Ok(entries) = files::list(self.dir()) {
            self.loaded(self.dir().clone(), Ok(entries), Some(path), cx);
            self.rename(&Rename, window, cx);
        }
    }

    pub fn rename(&mut self, _: &Rename, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let Some(entry) = self.single() else { return };
        let (path, name, is_dir) = (entry.path.clone(), entry.name.clone(), entry.is_dir());
        self.close_preview(window, cx);
        self.map = false;
        let stem = match path.file_stem() {
            Some(stem) if !is_dir => stem.to_string_lossy().len(),
            _ => name.len(),
        };
        let input = cx.new(|cx| {
            let mut input = TextInput::new(name, "Name", cx);
            input.select(0..stem);
            input
        });
        cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Change => {}
            InputEvent::Submit => this.finish_rename(true, window, cx),
            InputEvent::Cancel => this.finish_rename(false, window, cx),
        })
        .detach();
        let handle = input.focus_handle(cx);
        handle.focus(window, cx);
        cx.on_blur(&handle, window, |this, window, cx| {
            this.finish_rename(true, window, cx)
        })
        .detach();
        self.renaming = Some((path, input));
        cx.notify();
    }

    fn finish_rename(&mut self, apply: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Taking it first makes the blur that follows a no-op.
        let Some((path, input)) = self.renaming.take() else {
            return;
        };
        cx.notify();
        if input.focus_handle(cx).is_focused(window) {
            self.focus.focus(window, cx);
        }
        let name = input.read(cx).text().trim().to_string();
        if !apply || name.is_empty() || path.file_name().is_some_and(|old| *old == *name) {
            return;
        }
        if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            self.say("A name cannot contain \\ / : * ? \" < > |", cx);
            return;
        }
        self.run(FileOp::Rename { path, name }, window, cx);
    }

    fn run(&mut self, op: FileOp, window: &mut Window, cx: &mut Context<Self>) {
        let owner = window_id(window);
        // Where each item goes, to carry its marks along.
        let moves: Vec<(PathBuf, PathBuf)> = match &op {
            FileOp::Move { from, to } => from
                .iter()
                .filter_map(|p| Some((p.clone(), to.join(p.file_name()?))))
                .collect(),
            FileOp::Rename { path, name } => vec![(path.clone(), path.with_file_name(name))],
            _ => Vec::new(),
        };
        let touched: Vec<PathBuf> = match &op {
            FileOp::Copy { to, .. } => vec![to.clone()],
            FileOp::Recycle(paths) | FileOp::Erase(paths) => paths.clone(),
            _ => moves
                .iter()
                .flat_map(|(from, to)| [from.clone(), to.clone()])
                .collect(),
        };
        // An item with the target name already there would make the result ambiguous.
        let moves: Vec<_> = moves.into_iter().filter(|(_, to)| !to.exists()).collect();

        // The shell needs a thread of its own: it shows windows and waits for answers.
        let (report, result) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = report.send(shell::run(&op, owner));
        });
        self.working += 1;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = result.await;
            let _ = this.update(cx, |this, cx| {
                this.working -= 1;
                for path in &touched {
                    sizes::invalidate(path);
                    let known: Vec<_> = this
                        .entries
                        .iter()
                        .filter(|e| path.starts_with(&e.path))
                        .map(|e| e.path.clone())
                        .collect();
                    known.iter().for_each(|path| this.sizes.forget(path));
                }
                let mut select = None;
                for (from, to) in &moves {
                    if to.exists() && !from.exists() {
                        this.marks.moved(from, to);
                        select = Some(to.clone());
                    }
                }
                if select.is_some() {
                    this.save_marks(cx);
                }
                if let Ok(Err(error)) = result {
                    this.say(error.message(), cx);
                }
                this.load(select, cx);
            });
        })
        .detach();
    }
}

fn window_id(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}

/// The caption of a folder: its name, or the drive for a root.
pub fn title(dir: &Path) -> String {
    match dir.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => format!(
            "Drive {}",
            dir.display().to_string().trim_end_matches(['\\', ':'])
        ),
    }
}

impl Kind {
    /// Tiles on the size map without a colour of their own.
    pub fn map_color(self) -> u32 {
        match self {
            Self::Folder => 0xEAECE6,
            Self::Image => 0xFFE3F1,
            Self::Video => 0xE4DFFF,
            Self::Audio => 0xDDF3E4,
            Self::Archive => 0xFFE1CF,
            Self::Document => 0xFFF1BF,
            Self::Code => 0xDCE8FA,
            Self::App | Self::Other => 0xF7F4E9,
        }
    }
}
