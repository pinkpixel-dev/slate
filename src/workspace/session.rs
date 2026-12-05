use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::channel::mpsc;
use futures::StreamExt as _;
use gpui_kit::component::input::Rope;
use gpui_kit::*;

use super::Workspace;
use super::buffer::BufferId;
use super::files::notify_error;
use crate::document::{self, Document};
use crate::session::{Session, SessionTab};
use crate::storage;

/// How long typing has to pause before the session is written.
const SAVE_DELAY: Duration = Duration::from_secs(1);

/// A cheap UI-thread copy of [`Session`]. Dirty text stays as a rope clone,
/// which is only a reference-count bump, so taking a snapshot never
/// materializes a document on the UI thread.
struct SessionSnapshot {
    tabs: Vec<SessionTabSnapshot>,
    active: usize,
    folder: Option<PathBuf>,
    sidebar_open: bool,
}

struct SessionTabSnapshot {
    path: Option<PathBuf>,
    untitled_number: usize,
    text: Option<Rope>,
    disk_modified: Option<std::time::SystemTime>,
    color: Option<crate::tab_color::TabColor>,
    cursor: usize,
    preview: bool,
    line_ending: crate::text_format::LineEnding,
}

impl SessionSnapshot {
    fn into_session(self) -> Session {
        Session {
            tabs: self
                .tabs
                .into_iter()
                .map(|tab| SessionTab {
                    path: tab.path,
                    untitled_number: tab.untitled_number,
                    text: tab.text.map(|text| text.to_string()),
                    disk_modified: tab.disk_modified,
                    color: tab.color,
                    cursor: tab.cursor,
                    preview: tab.preview,
                    line_ending: tab.line_ending,
                })
                .collect(),
            active: self.active,
            folder: self.folder,
            sidebar_open: self.sidebar_open,
        }
    }
}

struct QueuedSnapshot {
    seq: u64,
    snapshot: SessionSnapshot,
}

/// Owns the background task that serializes and writes session snapshots.
/// Keeps only the latest queued snapshot (coalescing) to avoid unbounded work.
pub(super) struct SessionWriter {
    tx: mpsc::Sender<QueuedSnapshot>,
    next_seq: AtomicU64,
    written: Arc<Mutex<u64>>,
    _task: Task<()>,
}

impl SessionWriter {
    fn new(path: PathBuf, cx: &App) -> Self {
        let (tx, mut rx) = mpsc::channel::<QueuedSnapshot>(1);
        let written = Arc::new(Mutex::new(0));
        let worker_written = written.clone();
        let task = cx.background_spawn(async move {
            while let Some(mut latest) = rx.next().await {
                // `try_recv` yields the item directly and reports emptiness as an
                // Err, unlike `try_next`, which yielded an Option.
                while let Ok(next) = rx.try_recv() {
                    latest = next;
                }
                let json = storage::to_json(&latest.snapshot.into_session());
                let mut last = worker_written.lock().unwrap();
                if latest.seq <= *last {
                    continue;
                }
                if let Err(err) = storage::write_atomic(&path, &json) {
                    eprintln!("slate: couldn't write {}: {err}", path.display());
                }
                *last = latest.seq;
            }
        });
        Self {
            tx,
            next_seq: AtomicU64::new(0),
            written,
            _task: task,
        }
    }

    fn next_seq(&self) -> u64 {
        self.next_seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn send(&mut self, snapshot: SessionSnapshot) {
        let seq = self.next_seq();
        let queued = QueuedSnapshot { seq, snapshot };
        let _ = self.tx.try_send(queued);
    }

    /// Writes on the calling thread, superseding any snapshot queued earlier.
    fn write_now(&self, path: &Path, json: &str) {
        let seq = self.next_seq();
        let mut last = self.written.lock().unwrap();
        if let Err(err) = storage::write_atomic(path, json) {
            eprintln!("slate: couldn't write {}: {err}", path.display());
        }
        *last = seq;
    }
}

impl Workspace {
    /// Reopens the last session and starts keeping it up to date, if
    /// `restore_session` is on. Only called when Slate starts without arguments.
    pub fn restore_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings.restore_session {
            return;
        }
        self.session_active = true;
        let session = self.storage.load_session();

        if let Some(folder) = session.folder.filter(|folder| folder.is_dir()) {
            self.sidebar.update(cx, |sidebar, cx| sidebar.open_folder(folder, cx));
            self.sidebar_open = session.sidebar_open;
        }

        let placeholder = self.active_buffer().id;
        let mut restored = 0;
        let mut active = 0;
        for (index, tab) in session.tabs.iter().enumerate() {
            if self.restore_tab(tab, window, cx) {
                if index == session.active {
                    active = restored;
                }
                restored += 1;
            }
        }
        if restored > 0 {
            // Restored tabs were pushed after the placeholder, in order.
            self.buffers.retain(|buffer| buffer.id != placeholder);
            self.activate(active, window, cx);
        }
        cx.notify();
    }

    /// Adds one saved tab. Returns `false` when there was nothing to bring back.
    fn restore_tab(&mut self, tab: &SessionTab, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let document = match &tab.path {
            Some(path) => Document::from_path(path.clone()),
            None if tab.text.as_deref().is_some_and(|text| !text.is_empty()) => {
                Document::untitled(tab.untitled_number.max(1))
            }
            None => return false,
        };
        let color = tab
            .color
            .clone()
            .or_else(|| tab.path.as_ref().and_then(|path| self.state.tab_colors.get(path).cloned()));

        match (&tab.path, &tab.text) {
            // Unsaved edits come back as they were, still unsaved.
            (path, Some(text)) => {
                self.push_buffer(document, text.clone(), window, cx);
                let buffer = &mut self.buffers[self.active];
                buffer.document.mark_edited();
                buffer.document.set_disk_modified(tab.disk_modified);
                buffer.document.set_line_ending(tab.line_ending);
                buffer.color = color;
                // The file moved on while these edits were stashed: ask Reload / Keep Mine.
                buffer.disk_conflict = path.is_some() && tab.disk_changed();
                self.restore_cursor(self.buffers[self.active].id, tab.cursor, cx);
            }
            // A clean file reloads from disk, in the background.
            (Some(path), None) => {
                if !path.is_file() {
                    notify_error(format!("Couldn't reopen {}: it's gone", path.display()), window, cx);
                    return false;
                }
                self.push_buffer(document, String::new(), window, cx);
                self.buffers[self.active].color = color;
                let id = self.buffers[self.active].id;
                self.reload_tab(id, path.clone(), tab.cursor, window, cx);
            }
            (None, None) => return false,
        }
        if tab.preview {
            let id = self.buffers[self.active].id;
            self.set_preview(id, true, cx);
        }
        true
    }

    fn reload_tab(&mut self, id: BufferId, path: PathBuf, cursor: usize, window: &mut Window, cx: &mut Context<Self>) {
        let read = cx.background_spawn({
            let path = path.clone();
            async move { document::load(&path) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            _ = this.update_in(cx, |workspace, window, cx| match result {
                Ok(loaded) => {
                    let indent_width = workspace.settings.indent_width;
                    let Some(buffer) = workspace.buffer_mut(id) else {
                        return;
                    };
                    buffer.document.set_disk_modified(loaded.modified);
                    buffer.document.set_line_ending(loaded.line_ending);
                    buffer.detect_indent(&loaded.text, indent_width, cx);
                    let editor = buffer.editor.clone();
                    editor.update(cx, |state, cx| state.set_value(loaded.text, window, cx));
                    workspace.restore_cursor(id, cursor, cx);
                    workspace.text_changed(id, cx);
                }
                Err(err) => {
                    notify_error(format!("Couldn't reopen {}: {err}", path.display()), window, cx);
                    workspace.remove_buffer(id, window, cx);
                }
            });
        })
        .detach();
    }

    fn restore_cursor(&mut self, id: BufferId, cursor: usize, cx: &mut Context<Self>) {
        if let Some(buffer) = self.buffer_mut(id) {
            buffer
                .editor
                .update(cx, |state, cx| state.set_selected_range(cursor..cursor, cx));
        }
    }

    /// The tabs worth keeping: files, plus untitled tabs that have text.
    /// Only cheap metadata and rope clones are read here; the text is turned
    /// into a string later, on the background writer.
    fn collect_session(&self, cx: &App) -> SessionSnapshot {
        let mut tabs = Vec::new();
        let mut active = 0;
        for (index, buffer) in self.buffers.iter().enumerate() {
            let dirty = buffer.document.is_dirty();
            let path = buffer.document.path().map(PathBuf::from);
            let keep_text = dirty || path.is_none();

            if buffer.document.is_scratch() {
                continue;
            }
            if path.is_none() && buffer.editor.read(cx).text().len_chars() == 0 {
                continue;
            }
            if index == self.active {
                active = tabs.len();
            }
            tabs.push(SessionTabSnapshot {
                untitled_number: buffer.document.untitled_number().unwrap_or(0),
                text: keep_text.then(|| buffer.editor.read(cx).text().clone()),
                disk_modified: buffer.document.disk_modified(),
                color: buffer.color.clone(),
                cursor: buffer.editor.read(cx).selected_range().start,
                line_ending: buffer.document.line_ending(),
                preview: buffer.preview.is_some(),
                path,
            });
        }
        SessionSnapshot {
            tabs,
            active,
            folder: self.sidebar.read(cx).root().map(PathBuf::from),
            sidebar_open: self.sidebar_open,
        }
    }

    /// Writes the session now, on this thread. Used when quitting, so the file
    /// is on disk before the process can exit.
    pub(super) fn write_session(&mut self, cx: &App) {
        self.pending_session_save = None;
        if !self.session_active {
            return;
        }
        let json = storage::to_json(&self.collect_session(cx).into_session());
        let path = self.storage.session_path();
        match &self.session_writer {
            Some(writer) => writer.write_now(&path, &json),
            None => {
                if let Err(err) = storage::write_atomic(&path, &json) {
                    eprintln!("slate: couldn't write {}: {err}", path.display());
                }
            }
        }
    }

    /// Writes the session once things have been quiet for a second. Each call
    /// replaces the previous timer, so typing doesn't write on every key.
    pub(super) fn schedule_session_save(&mut self, cx: &mut Context<Self>) {
        if !self.session_active {
            return;
        }
        self.pending_session_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            _ = this.update(cx, |workspace, cx| workspace.save_session_in_background(cx));
        }));
    }

    /// Snapshots the session on the UI thread and hands the write to the
    /// background writer. The snapshot is cheap: unsaved text is a rope clone.
    fn save_session_in_background(&mut self, cx: &App) {
        if !self.session_active {
            return;
        }
        let snapshot = self.collect_session(cx);
        let path = self.storage.session_path();
        self.session_writer
            .get_or_insert_with(|| SessionWriter::new(path, cx))
            .send(snapshot);
    }

    /// With session restore on, closing keeps unsaved edits for next time
    /// instead of asking about them.
    pub(super) fn close_keeps_edits(&mut self, cx: &App) -> bool {
        if self.session_active {
            self.write_session(cx);
        }
        self.session_active
    }

    /// Turning restore off forgets the saved session (its tabs are all open
    /// right now anyway). Turning it on starts saving this window's tabs.
    pub(super) fn set_restore_session(&mut self, restore: bool, cx: &mut Context<Self>) {
        if self.settings.restore_session == restore {
            return;
        }
        self.settings.restore_session = restore;
        self.save_settings();
        self.session_active = restore;
        if restore {
            self.write_session(cx);
        } else {
            self.pending_session_save = None;
            self.session_writer = None;
            let path = self.storage.session_path();
            if let Err(err) = std::fs::remove_file(&path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!("slate: couldn't remove {}: {err}", path.display());
            }
        }
        cx.notify();
    }
}
