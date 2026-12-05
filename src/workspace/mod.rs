mod buffer;
mod chrome;
mod color_swatches;
mod compare;
mod disk_watch;
mod editing;
mod files;
mod find_bar;
mod find_in_files;
mod folders;
mod format_menus;
mod go_to_line;
mod links;
mod minimap;
mod palette;
mod preview;
mod prefs;
mod quick_open;
mod session;
mod settings_panel;
mod tab_menu;
mod tab_strip;
mod unsaved;
mod word_complete;

#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wrap_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod palette_tests;
#[cfg(test)]
mod disk_tests;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod minimap_tests;
#[cfg(test)]
mod editing_tests;
#[cfg(test)]
mod color_swatch_tests;
#[cfg(test)]
mod file_action_tests;
#[cfg(test)]
mod navigation_tests;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::command::CommandState;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::input::{
    Editor, Input, InputState, Position, MoveToEnd, MoveToStart, SelectToEnd, SelectToStart,
};
use gpui_kit::component::resizable::ResizableState;
use gpui_kit::*;

use crate::document::Document;
use crate::sidebar::Sidebar;
use crate::storage::{AppState, Settings, Storage};
use crate::theme::{ThemeCatalog, ThemeWatcher};
use buffer::{Buffer, BufferId, BufferParams};
use disk_watch::FileWatcher;
use find_bar::FindBar;
pub use find_in_files::FindInFiles;
use find_in_files::FindInFilesState;
pub use go_to_line::GoToLine;
pub use minimap::ToggleMinimap;
use minimap::MinimapDrag;
pub use palette::ToggleCommandPalette;
pub use preview::TogglePreview;
pub use quick_open::QuickOpen;
use quick_open::QuickOpenState;
use settings_panel::FontPickers;

actions!(
    slate,
    [
        NewFile,
        Open,
        Save,
        SaveAs,
        CloseTab,
        ReopenClosedTab,
        NextTab,
        PreviousTab,
        Quit,
        ToggleWhitespace,
        ToggleWordWrap,
        ToggleSidebar,
        OpenFolder,
        OpenSettings,
        FindNext,
        FindPrevious,
        Build,
    ]
);

pub use editing::{DuplicateLine, JoinLines, MoveLineDown, MoveLineUp, ToggleComment};

const KEY_CONTEXT: &str = "Workspace";
/// How many closed files Ctrl+Shift+T can bring back.
const CLOSED_TABS_LIMIT: usize = 20;
/// How long typing has to pause before the word count is recounted.
const WORD_COUNT_DELAY: Duration = Duration::from_millis(200);
/// How long typing has to pause before the Markdown preview rebuilds. `sync_preview`
/// is called on every text change and materializes the whole document, so a burst of
/// keystrokes should cost one preview, not one per keystroke.
const PREVIEW_SYNC_DELAY: Duration = Duration::from_millis(200);

pub fn init(cx: &mut App) {
    // gpui-base binds ctrl-home/ctrl-end (and the shift variants) only off
    // macOS, and never binds the cmd- spellings. Bind them here so the
    // chords resolve on macOS too; on other platforms the ctrl- chords
    // already exist there.
    cx.bind_keys([
        KeyBinding::new("cmd-home", MoveToStart, Some("Input")),
        KeyBinding::new("cmd-end", MoveToEnd, Some("Input")),
        KeyBinding::new("cmd-shift-home", SelectToStart, Some("Input")),
        KeyBinding::new("cmd-shift-end", SelectToEnd, Some("Input")),
    ]);
    cx.bind_keys([
        KeyBinding::new("secondary-n", NewFile, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-o", Open, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-s", Save, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-shift-s", SaveAs, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-w", CloseTab, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-shift-t", ReopenClosedTab, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-tab", NextTab, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-pagedown", NextTab, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-pageup", PreviousTab, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-q", Quit, Some(KEY_CONTEXT)),
        KeyBinding::new("alt-z", ToggleWordWrap, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-b", Build, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-shift-o", OpenFolder, Some(KEY_CONTEXT)),
        KeyBinding::new("secondary-,", OpenSettings, Some(KEY_CONTEXT)),
    ]);
    find_bar::init(cx);
    palette::init(cx);
    preview::init(cx);
    minimap::init(cx);
    editing::init(cx);
    go_to_line::init(cx);
    quick_open::init(cx);
    find_in_files::init(cx);
}

/// What to do once a buffer's unsaved changes have been saved or discarded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingAction {
    CloseBuffer(BufferId),
    CloseWindow,
}

enum BuildEvent {
    Output(String),
    Exit(Option<i32>),
}

pub(super) struct BuildOutput {
    label: String,
    command: String,
    #[allow(dead_code)]
    cwd: PathBuf,
    running: bool,
    exit_code: Option<i32>,
    output: String,
    stdin: Option<std::sync::Arc<std::sync::Mutex<std::process::ChildStdin>>>,
}

/// The editor window: title bar, tab strip, the active buffer's editor, and status bar.
pub struct Workspace {
    focus_handle: FocusHandle,
    window: AnyWindowHandle,
    buffers: Vec<Buffer>,
    active: usize,
    next_buffer_id: u64,
    storage: Storage,
    settings: Settings,
    state: AppState,
    show_whitespace: bool,
    tab_scroll: ScrollHandle,
    /// Files closed this run, newest last, for Reopen Closed Tab.
    closed_tabs: Vec<PathBuf>,
    sidebar: Entity<Sidebar>,
    sidebar_open: bool,
    /// The sidebar and editor split, kept here so its sizes outlive the panel.
    body_layout: Entity<ResizableState>,
    font_pickers: Option<FontPickers>,
    find: FindBar,
    build_output: Option<BuildOutput>,
    build_input: Entity<InputState>,
    palette: Entity<CommandState>,
    go_to_line: Entity<InputState>,
    quick_open: QuickOpenState,
    find_in_files: FindInFilesState,
    /// A Find in Files match waiting for its file to load, to put the cursor on it.
    pending_jump: Option<(PathBuf, Position)>,
    file_watcher: Option<FileWatcher>,
    /// Where the minimap was last painted, for its mouse handlers.
    minimap_bounds: Rc<Cell<Bounds<Pixels>>>,
    minimap_drag: Option<MinimapDrag>,
    /// This window restores and saves the session: launched without
    /// arguments, with `restore_session` on.
    session_active: bool,
    pending_session_save: Option<Task<()>>,
    /// Serializes and writes session snapshots off the UI thread.
    session_writer: Option<session::SessionWriter>,
    _theme_watcher: Option<ThemeWatcher>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(storage: Storage, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Window-manager closes (Alt+F4, taskbar) ask first when there are unsaved edits.
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |workspace, cx| workspace.should_close(window, cx))
                .unwrap_or(true)
        });

        let settings = storage.load_settings();
        crate::theme::apply(&settings, cx);
        let themes_dir = ThemeCatalog::global(cx).custom_dir().to_path_buf();
        let theme_watcher = ThemeWatcher::new(&themes_dir, window, cx, Self::on_themes_changed)
            .inspect_err(|err| eprintln!("slate: theme hot reload is off: {err}"))
            .ok();
        let sidebar = cx.new(|cx| Sidebar::new(settings.show_hidden_files, cx));
        let body_layout = cx.new(|_| ResizableState::default());
        let mut subscriptions = vec![
            cx.subscribe_in(&sidebar, window, Self::on_sidebar_event),
            cx.subscribe(&body_layout, Self::on_body_resized),
        ];
        let (find, find_subscriptions) = FindBar::new(window, cx);
        subscriptions.extend(find_subscriptions);
        let go_to_line = go_to_line::new_input(window, cx);

        let build_input = cx.new(|cx| InputState::new(window, cx).placeholder("Input to program (Enter to send)"));
        subscriptions.push(cx.subscribe_in(&build_input, window, |this, _, event: &gpui_kit::component::input::InputEvent, window, cx| {
            if let gpui_kit::component::input::InputEvent::PressEnter { .. } = event {
                this.send_build_input(window, cx);
            }
        }));

        let mut workspace = Self {
            focus_handle: cx.focus_handle(),
            window: window.window_handle(),
            buffers: Vec::new(),
            active: 0,
            next_buffer_id: 0,
            settings,
            state: storage.load_state(),
            storage,
            show_whitespace: false,
            tab_scroll: ScrollHandle::new(),
            closed_tabs: Vec::new(),
            sidebar,
            sidebar_open: false,
            body_layout,
            font_pickers: None,
            find,
            build_output: None,
            build_input,
            palette: cx.new(|cx| CommandState::new(window, cx)),
            go_to_line,
            quick_open: QuickOpenState::new(window, cx),
            find_in_files: FindInFilesState::new(window, cx),
            pending_jump: None,
            // Tests drive `on_files_changed` directly: real inotify events would
            // wake GPUI's deterministic test scheduler from another thread.
            file_watcher: if cfg!(test) {
                None
            } else {
                FileWatcher::new(window, cx)
                    .inspect_err(|err| eprintln!("slate: not watching open files for changes: {err}"))
                    .ok()
            },
            minimap_bounds: Rc::default(),
            minimap_drag: None,
            session_active: false,
            pending_session_save: None,
            session_writer: None,
            _theme_watcher: theme_watcher,
            _subscriptions: subscriptions,
        };
        workspace.new_untitled(window, cx);
        workspace
    }

    fn active_buffer(&self) -> &Buffer {
        &self.buffers[self.active]
    }

    fn index_of(&self, id: BufferId) -> Option<usize> {
        self.buffers.iter().position(|buffer| buffer.id == id)
    }

    fn buffer_mut(&mut self, id: BufferId) -> Option<&mut Buffer> {
        self.buffers.iter_mut().find(|buffer| buffer.id == id)
    }

    /// Adds a buffer after the active one and switches to it.
    fn push_buffer(&mut self, document: Document, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let id = BufferId(self.next_buffer_id);
        self.next_buffer_id += 1;
        let buffer = Buffer::new(
            id,
            BufferParams {
                document,
                text,
                default_indent_width: self.settings.indent_width,
                show_whitespace: self.show_whitespace,
                word_wrap: self.settings.word_wrap,
            },
            window,
            cx,
        );
        let index = if self.buffers.is_empty() { 0 } else { self.active + 1 };
        self.buffers.insert(index, buffer);
        self.recount_words(id, cx);
        self.refresh_colors(id, cx);
        self.sync_file_watches();
        self.activate(index, window, cx);
    }

    fn new_untitled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let taken: Vec<usize> = self
            .buffers
            .iter()
            .filter_map(|buffer| buffer.document.untitled_number())
            .collect();
        let number = (1..).find(|n| !taken.contains(n)).unwrap_or(1);
        self.push_buffer(Document::untitled(number), String::new(), window, cx);
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let previous = self.active;
        let previous_id = if previous != index {
            self.buffers.get(previous).map(|buffer| buffer.id)
        } else {
            None
        };
        if let Some(id) = previous_id {
            self.cancel_minimap_refresh(id);
        }
        let Some(buffer) = self.buffers.get(index) else {
            return;
        };
        self.active = index;
        buffer.editor.update(cx, |state, cx| state.focus(window, cx));
        self.tab_scroll.scroll_to_item(index);
        self.sync_window_title(window);
        self.sync_find(window, cx);
        self.ensure_minimap(cx);
        self.schedule_session_save(cx);
        cx.notify();
    }

    /// Removes a buffer without asking. The window always keeps at least one tab.
    fn remove_buffer(&mut self, id: BufferId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let buffer = self.buffers.remove(index);
        if let Some(path) = buffer.document.path() {
            self.closed_tabs.retain(|closed| closed != path);
            self.closed_tabs.push(path.to_path_buf());
            if self.closed_tabs.len() > CLOSED_TABS_LIMIT {
                self.closed_tabs.remove(0);
            }
        }
        if self.buffers.is_empty() {
            self.active = 0;
            self.new_untitled(window, cx);
            return;
        }
        if index < self.active || self.active >= self.buffers.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.sync_file_watches();
        self.activate(self.active, window, cx);
    }

    /// Moves a dragged tab so it lands at `target`.
    fn move_buffer(&mut self, id: BufferId, target: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.index_of(id) else {
            return;
        };
        let active_id = self.active_buffer().id;
        let buffer = self.buffers.remove(from);
        let target = target.min(self.buffers.len());
        self.buffers.insert(target, buffer);
        let active = self.index_of(active_id).unwrap_or(0);
        self.activate(active, window, cx);
    }

    /// The tab's text changed, by an edit or by loading new text: update what mirrors it.
    fn text_changed(&mut self, id: BufferId, cx: &mut Context<Self>) {
        self.recount_words(id, cx);
        self.sync_preview(id, cx);
        self.mark_minimap_stale(id, cx);
        self.refresh_colors(id, cx);
        cx.notify();
    }

    /// Counts a prose tab's words off the UI thread, once typing pauses. Each
    /// edit replaces the previous task, so only the newest text is converted
    /// to a string.
    fn recount_words(&mut self, id: BufferId, cx: &mut Context<Self>) {
        let Some(buffer) = self.buffer_mut(id) else {
            return;
        };
        let prose = matches!(buffer.document.language().id, "markdown" | "text");
        if !prose {
            buffer.word_count_task = None;
            return;
        }
        buffer.word_count.set(None);
        let text = buffer.editor.read(cx).text().clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WORD_COUNT_DELAY).await;
            let count = cx
                .background_spawn(async move { text.to_string().split_whitespace().count() })
                .await;
            _ = this.update(cx, |workspace, cx| {
                if let Some(buffer) = workspace.buffer_mut(id) {
                    buffer.word_count.set(Some(count));
                    cx.notify();
                }
            });
        });
        if let Some(buffer) = self.buffer_mut(id) {
            buffer.word_count_task = Some(task);
        }
    }

    fn sync_window_title(&self, window: &mut Window) {
        let document = &self.active_buffer().document;
        let marker = if document.is_dirty() { "• " } else { "" };
        window.set_window_title(&format!("{marker}{} - Slate", document.display_name()));
    }

    fn new_file(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        self.new_untitled(window, cx);
    }

    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.active_buffer().id;
        self.close_buffer(id, window, cx);
    }

    /// Opens the most recently closed file that isn't open already and still exists.
    fn reopen_closed_tab(&mut self, _: &ReopenClosedTab, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(path) = self.closed_tabs.pop() {
            let open = self.buffers.iter().any(|buffer| buffer.document.path() == Some(&path));
            if !open && path.is_file() {
                self.open_path(path, false, window, cx);
                return;
            }
        }
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        let index = (self.active + 1) % self.buffers.len();
        self.activate(index, window, cx);
    }

    fn previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        let index = (self.active + self.buffers.len() - 1) % self.buffers.len();
        self.activate(index, window, cx);
    }

    fn toggle_whitespace(&mut self, _: &ToggleWhitespace, window: &mut Window, cx: &mut Context<Self>) {
        self.show_whitespace = !self.show_whitespace;
        let show = self.show_whitespace;
        for buffer in &self.buffers {
            buffer
                .editor
                .update(cx, |state, cx| state.set_show_whitespaces(show, window, cx));
        }
        cx.notify();
    }

    fn quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.close_window(window, cx);
    }

    fn build(&mut self, _: &Build, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::notification::Notification;
        let active_path = self.active_buffer().document.path().map(|p| p.to_path_buf());
        let root = self.sidebar.read(cx).root().map(|p| p.to_path_buf());
        let cwd = root
            .clone()
            .or_else(|| active_path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf())))
            .or_else(|| std::env::current_dir().ok());
        let Some(cwd) = cwd else {
            window.push_notification(Notification::warning("Build: couldn't determine working directory"), cx);
            return;
        };

        let ext = active_path
            .as_ref()
            .and_then(|p| p.extension().and_then(|e| e.to_str()));
        let single_file_rs = active_path
            .as_ref()
            .filter(|_| ext == Some("rs"))
            .filter(|_| root.is_none() && !cwd.join("Cargo.toml").is_file());
        let single_file_py = active_path
            .as_ref()
            .filter(|_| ext == Some("py"));
        let (cmd, label) = if let Some(path) = single_file_rs {
            let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("main.rs");
            let out = path.file_stem().and_then(|n| n.to_str()).unwrap_or("a.out");
            // Build the standalone file in its own directory, without assuming a Cargo project.
            (format!("rustc {file:?} -o {out:?}"), "rustc")
        } else if cwd.join("Cargo.toml").is_file() {
            ("cargo build".to_string(), "Cargo build")
        } else if cwd.join("package.json").is_file() {
            ("npm run build --if-present".to_string(), "npm build")
        } else if cwd.join("Makefile").is_file() || cwd.join("makefile").is_file() {
            ("make".to_string(), "make")
        } else if let Some(path) = single_file_py {
            let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("script.py");
            (format!("python3 {file:?}"), "Python")
        } else if let Some(path) = active_path.as_ref() {
            match path.extension().and_then(|e| e.to_str()) {
                Some("rs") => ("cargo build".to_string(), "Cargo build"),
                Some("py") => {
                    let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("script.py");
                    (format!("python3 {file:?}"), "Python")
                }
                _ => {
                    window.push_notification(Notification::info("Build: no build command detected for this project/file"), cx);
                    return;
                }
            }
        } else {
            window.push_notification(Notification::info("Build: no build command detected"), cx);
            return;
        };

        use std::io::Read;
        use std::process::{Command, Stdio};
        use std::sync::{Arc, Mutex};

        let mut child = match Command::new("sh")
            .arg("-lc")
            .arg(&cmd)
            .current_dir(&cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(child) => child,
            Err(err) => {
                window.push_notification(Notification::error(format!("{label} failed to start: {err}")), cx);
                return;
            }
        };

        let stdin = child.stdin.take().map(|s| Arc::new(Mutex::new(s)));
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        self.build_output = Some(BuildOutput {
            label: label.to_string(),
            command: cmd.clone(),
            cwd: cwd.clone(),
            running: true,
            exit_code: None,
            output: String::new(),
            stdin: stdin.clone(),
        });
        self.build_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        cx.notify();
        window.push_notification(Notification::info(format!("{label}: running in {}", cwd.display())), cx);

        let (tx, rx) = futures::channel::mpsc::unbounded::<BuildEvent>();
        if let Some(mut out) = stdout {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    match out.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => { let _ = tx.unbounded_send(BuildEvent::Output(String::from_utf8_lossy(&buf[..n]).into_owned())); }
                        Err(_) => break,
                    }
                }
            });
        }
        if let Some(mut err) = stderr {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    match err.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => { let _ = tx.unbounded_send(BuildEvent::Output(String::from_utf8_lossy(&buf[..n]).into_owned())); }
                        Err(_) => break,
                    }
                }
            });
        }
        {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let status = child.wait();
                let _ = tx.unbounded_send(BuildEvent::Exit(status.ok().and_then(|s| s.code())));
            });
        }
        drop(tx);

        let label_owned = label.to_string();
        let cmd_for_check = cmd.clone();
        cx.spawn_in(window, async move |this, cx| {
            use futures::StreamExt as _;
            let mut rx = rx;
            while let Some(event) = rx.next().await {
                let update = this.update_in(cx, |workspace, window, cx| {
                    let Some(build) = workspace.build_output.as_mut() else { return; };
                    if build.command != cmd_for_check { return; }
                    match event {
                        BuildEvent::Output(chunk) => {
                            build.output.push_str(&chunk);
                            // keep output bounded
                            const MAX: usize = 200_000;
                            if build.output.len() > MAX {
                                let start = build.output.len() - MAX;
                                build.output = build.output[start..].to_string();
                            }
                        }
                        BuildEvent::Exit(code) => {
                            build.running = false;
                            build.exit_code = code;
                            build.stdin = None;
                            if build.output.trim().is_empty() {
                                build.output = "(no output)".to_string();
                            }
                            let ok = code == Some(0);
                            if ok {
                                window.push_notification(Notification::success(format!("{label_owned} succeeded")), cx);
                            } else {
                                let code_s = code.map(|c| c.to_string()).unwrap_or_else(|| "signal".to_string());
                                window.push_notification(Notification::error(format!("{label_owned} failed (exit {code_s})")), cx);
                            }
                        }
                    }
                    cx.notify();
                });
                if update.is_err() { break; }
            }
        })
        .detach();
    }
}



impl Workspace {

    fn send_build_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use std::io::Write as IoWrite;
        let Some(build) = self.build_output.as_mut() else { return; };
        let Some(stdin) = build.stdin.clone() else { return; };
        let text = self.build_input.read(cx).value().to_string();
        if text.is_empty() { return; }
        let mut payload = text.clone();
        payload.push('\n');
        let write_res = {
            let mut guard = match stdin.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            guard.write_all(payload.as_bytes()).and_then(|_| guard.flush())
        };
        match write_res {
            Ok(()) => {
                build.output.push_str(&text);
                build.output.push('\n');
                self.build_input.update(cx, |input, cx| input.set_value("", window, cx));
                cx.notify();
            }
            Err(err) => {
                build.output.push_str(&format!("\n[stdin error: {err}]\n"));
                cx.notify();
            }
        }
    }

    fn render_build_output(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let build = self.build_output.as_ref()?;
        let theme = cx.theme();
        let status = if build.running {
            "running...".to_string()
        } else if let Some(code) = build.exit_code {
            if code == 0 { "ok".to_string() } else { format!("exit {code}") }
        } else {
            "failed".to_string()
        };
        let header = format!("{} — {} ({})", build.label, build.command, status);
        let max_lines = 200;
        let mut lines: Vec<&str> = build.output.lines().collect();
        let truncated = lines.len() > max_lines;
        if truncated {
            let start = lines.len() - max_lines;
            lines = lines[start..].to_vec();
        }
        let body = if truncated {
            format!("...\n{}", lines.join("\n"))
        } else {
            lines.join("\n")
        };

        let input = self.build_input.clone();
        let can_send = build.running && build.stdin.is_some();
        Some(
            v_flex()
                .w_full()
                .h(px(260.))
                .border_t_1()
                .border_color(theme.border)
                .bg(theme.title_bar)
                .child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_1()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().min_w_0().truncate().text_xs().text_color(theme.muted_foreground).child(header))
                        .child(
                            Button::new("close-build-output")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Close))
                                .tooltip("Close Build Output")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    // Close panel; running process keeps going until exit.
                                    this.build_output = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .id("build-output-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scrollbar()
                        .px_3()
                        .py_1()
                        .text_xs()
                        .font_family("monospace")
                        .text_color(theme.foreground)
                        .child(body),
                )
                .child(
                    h_flex()
                        .w_full()
                        .px_3()
                        .py_1()
                        .gap_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(div().flex_1().min_w_0().child(Input::new(&input).small().disabled(!can_send)))
                        .child(
                            Button::new("build-send")
                                .ghost()
                                .xsmall()
                                .label("Send")
                                .disabled(!can_send)
                                .on_click(cx.listener(|this, _, window, cx| this.send_build_input(window, cx))),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The tab strip and the active editor.
    fn render_editor_column(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let editor = Editor::new(&self.active_buffer().editor)
            // The element sets this on the state every frame, so it can't live on the state alone.
            .readonly(self.active_buffer().document.is_scratch())
            .h_full()
            .bordered(false)
            .aria_label("Editor")
            .into_any_element();
        let editor = self.render_with_swatches(editor, cx);
        let editor = self.render_with_minimap(editor, cx);
        let editor = self.render_with_zoom_wheel(editor, cx);
        v_flex()
            .size_full()
            .child(self.render_tab_strip(window, cx))
            .children(self.render_disk_bar(cx))
            .children(self.render_find_bar(cx))
            .child(div().flex_1().min_h_0().child(self.render_with_preview(editor, cx)))
            .children(self.render_build_output(cx))
            .into_any_element()
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::new_file))
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::reopen_closed_tab))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::toggle_whitespace))
            .on_action(cx.listener(Self::toggle_word_wrap))
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::build))
            .on_action(cx.listener(Self::open_folder))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::find_replace))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::on_escape))
            .on_action(cx.listener(Self::toggle_command_palette))
            .on_action(cx.listener(Self::toggle_preview))
            .on_action(cx.listener(Self::toggle_minimap))
            .on_action(cx.listener(Self::duplicate_line))
            .on_action(cx.listener(Self::move_line_up))
            .on_action(cx.listener(Self::move_line_down))
            .on_action(cx.listener(Self::toggle_comment))
            .on_action(cx.listener(Self::sort_lines))
            .on_action(cx.listener(Self::join_lines))
            .on_action(cx.listener(Self::upper_case))
            .on_action(cx.listener(Self::lower_case))
            .on_action(cx.listener(Self::title_case))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::reset_zoom))
            .on_action(cx.listener(Self::go_to_line))
            .on_action(cx.listener(Self::quick_open))
            .on_action(cx.listener(Self::find_in_files))
            .on_action(cx.listener(Self::edit_color))
            .on_action(cx.listener(Self::copy_active_path))
            .on_action(cx.listener(Self::reveal_active))
            .on_action(cx.listener(Self::toggle_color_swatches))
            .on_action(cx.listener(Self::compare_with_disk))
            .size_full()
            .bg(cx.theme().background)
            .child(self.render_title_bar(window, cx))
            .child(div().flex_1().min_h_0().child(self.render_body(window, cx)))
            .child(self.render_status_bar(cx))
    }
}
