use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::component::input::{EditorState, InputEvent, TabSize};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;

use super::Workspace;
use super::links;
use super::minimap::MinimapState;
use super::word_complete;
use crate::color_values::ColorLine;
use crate::document::Document;
use crate::tab_color::TabColor;
use crate::text_format::Indent;

/// Stable identity for an open tab, so async work can find it after tabs move or close.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BufferId(pub u64);

/// The editor state the workspace's chrome and overlays actually read. The
/// cursor blink notifies the editor twice a second, but changes none of this,
/// so the observer can skip the whole-window repaint.
#[derive(PartialEq)]
struct RenderKey {
    cursor: usize,
    selection: (usize, usize),
    text_len: usize,
    scroll: (u32, u32),
    visible: Option<(usize, usize)>,
}

impl RenderKey {
    fn of(state: &EditorState) -> Self {
        let selection = state.selected_range();
        let scroll = state.scroll_offset();
        let visible = state.visible_row_range();
        Self {
            cursor: state.cursor(),
            selection: (selection.start, selection.end),
            text_len: state.text().len(),
            scroll: (
                f32::from(scroll.x).to_bits(),
                f32::from(scroll.y).to_bits(),
            ),
            visible: visible.map(|rows| (rows.start, rows.end)),
        }
    }
}

/// Where a tab's indentation came from. A changed default width follows only
/// the tabs that haven't established their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IndentSource {
    /// The preference, because the file showed no indentation.
    Default,
    /// The file's own leading whitespace.
    Detected,
    /// Picked for this tab from the status bar.
    Chosen,
}

/// One open tab: its editor state, the file behind it, and its accent color.
pub struct Buffer {
    pub id: BufferId,
    pub editor: Entity<EditorState>,
    pub document: Document,
    /// A hand-picked color. In "color by language" mode this still wins.
    pub color: Option<TabColor>,
    /// Cached tab-strip strings: they only change on Save As, not per frame.
    pub label: SharedString,
    pub path_label: Option<SharedString>,
    pub drag_group: SharedString,
    /// The accessibility label the tab strip would show for the current
    /// `label` and dirty state, rebuilt only when either changes. Building it
    /// in `render_tab` would allocate a `String` per tab per frame.
    aria_label: RefCell<Option<(SharedString, bool)>>,
    /// The file changed on disk while this tab had unsaved edits.
    pub disk_conflict: bool,
    /// Saves still writing. Disk checks wait for them, so our own writes
    /// don't look like outside changes.
    pub saves_in_flight: u32,
    /// The rendered Markdown shown next to the editor, while it's open.
    pub preview: Option<Entity<TextViewState>>,
    /// The background mirror of the text into the preview.
    pub(super) preview_sync_task: Option<Task<()>>,
    pub minimap: MinimapState,
    /// The color values in the text, for the swatches after each line.
    pub colors: Rc<Vec<ColorLine>>,
    /// The background scan for the current text, replaced on each edit.
    pub(super) color_scan_task: Option<Task<()>>,
    /// What Tab inserts, guessed from the file and changeable from the status bar.
    pub indent: Indent,
    /// Where `indent` came from, so a changed default width only touches the
    /// tabs that follow it.
    indent_source: IndentSource,
    /// Words in the text, counted in the background after an edit.
    pub word_count: Cell<Option<usize>>,
    /// The background count for the current text, replaced on each edit.
    pub(super) word_count_task: Option<Task<()>>,
    /// The last editor state we redrew for, to ignore blink-only notifies.
    render_key: RefCell<Option<RenderKey>>,
    _subscriptions: Vec<Subscription>,
}

/// The per-buffer construction inputs, grouped so `Buffer::new` doesn't take
/// eight arguments.
pub struct BufferParams {
    pub document: Document,
    pub text: String,
    pub default_indent_width: usize,
    pub show_whitespace: bool,
    pub word_wrap: bool,
}

impl Buffer {
    pub fn new(
        id: BufferId,
        params: BufferParams,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let BufferParams {
            document,
            text,
            default_indent_width,
            show_whitespace,
            word_wrap,
        } = params;
        let language = document.language().id;
        let detected = Indent::detect_with(&text, default_indent_width);
        let indent_source = if detected.is_some() {
            IndentSource::Detected
        } else {
            IndentSource::Default
        };
        let indent = detected.unwrap_or_else(|| Indent::spaces(default_indent_width));
        let label: SharedString = document.display_name().into();
        let path_label: Option<SharedString> = document
            .path()
            .map(|path| path.display().to_string().into());
        let drag_group: SharedString = format!("tab-{}", id.0).into();
        let aria_label = RefCell::new(None);
        let workspace = cx.entity().downgrade();
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .folding(true)
                .soft_wrap(word_wrap)
                // Slate draws its own find bar (`find_bar.rs`), so Ctrl+F goes up to the workspace.
                .searchable(false)
                .show_whitespaces(show_whitespace)
                .tab_size(tab_size(indent));
            links::enable(&mut state, id, workspace.clone());
            word_complete::enable(&mut state, id, workspace);
            state
        });
        if !text.is_empty() {
            // `set_value` doesn't emit change events, so loading isn't an edit.
            editor.update(cx, |state, cx| state.set_value(text, window, cx));
        }

        let subscriptions = vec![
            // The status bar reads the cursor position, so redraw when anything
            // it shows changes, but not for the cursor blink.
            cx.observe(&editor, move |workspace, editor, cx| {
                let key = RenderKey::of(editor.read(cx));
                let Some(buffer) = workspace.buffers.iter().find(|buffer| buffer.id == id) else {
                    return;
                };
                let changed = buffer.render_key.borrow().as_ref() != Some(&key);
                if changed {
                    *buffer.render_key.borrow_mut() = Some(key);
                    cx.notify();
                }
            }),
            cx.subscribe_in(&editor, window, move |this, _, event, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let Some(buffer) = this.buffer_mut(id) else {
                    return;
                };
                let was_dirty = buffer.document.is_dirty();
                buffer.document.mark_edited();
                this.schedule_session_save(cx);
                this.text_changed(id, cx);
                if !was_dirty {
                    this.sync_window_title(window);
                    cx.notify();
                }
            }),
        ];

        Self {
            id,
            editor,
            document,
            color: None,
            label,
            path_label,
            drag_group,
            aria_label,
            disk_conflict: false,
            saves_in_flight: 0,
            preview: None,
            preview_sync_task: None,
            minimap: MinimapState::default(),
            colors: Rc::new(Vec::new()),
            color_scan_task: None,
            indent,
            indent_source,
            word_count: Cell::new(None),
            word_count_task: None,
            render_key: RefCell::new(None),
            _subscriptions: subscriptions,
        }
    }

    /// Refreshes the tab-strip strings after the document's path changes.
    pub fn refresh_labels(&mut self) {
        self.label = self.document.display_name().into();
        self.path_label = self
            .document
            .path()
            .map(|path| path.display().to_string().into());
        self.drag_group = format!("tab-{}", self.id.0).into();
        // The label changed, so the cached accessibility label is stale.
        *self.aria_label.borrow_mut() = None;
    }

    /// The tab's accessibility label, cached against the label and dirty flag
    /// it was built from. The tab strip asks for this every frame; without the
    /// cache that is one `String` allocation per tab per frame.
    pub(super) fn aria_label(&self) -> SharedString {
        let dirty = self.document.is_dirty();
        let mut cached = self.aria_label.borrow_mut();
        if cached.as_ref().is_none_or(|(_, was_dirty)| *was_dirty != dirty) {
            let text: SharedString = aria_label_for(&self.label, dirty).into();
            *cached = Some((text.clone(), dirty));
            return text;
        }
        cached
            .as_ref()
            .map(|(text, _)| text.clone())
            .unwrap_or_else(|| self.label.clone())
    }

    pub fn set_indent(&mut self, indent: Indent, cx: &mut App) {
        self.apply_indent(indent, IndentSource::Chosen, cx);
    }

    /// Picks up the indentation of newly loaded text, or falls back to the
    /// preferred width when the file has none.
    pub fn detect_indent(&mut self, text: &str, default_width: usize, cx: &mut App) {
        match Indent::detect_with(text, default_width) {
            Some(indent) => self.apply_indent(indent, IndentSource::Detected, cx),
            None => self.apply_indent(Indent::spaces(default_width), IndentSource::Default, cx),
        }
    }

    /// Follows a changed default width unless this tab's indentation came from
    /// the file or was picked by hand.
    pub fn apply_default_indent_width(&mut self, width: usize, cx: &mut App) {
        match self.indent_source {
            IndentSource::Default => {
                self.apply_indent(Indent::spaces(width), IndentSource::Default, cx)
            }
            IndentSource::Detected if self.indent.hard_tabs => {
                self.apply_indent(Indent::tabs(width), IndentSource::Detected, cx)
            }
            _ => {}
        }
    }

    fn apply_indent(&mut self, indent: Indent, source: IndentSource, cx: &mut App) {
        self.indent = indent;
        self.indent_source = source;
        self.editor.update(cx, |state, cx| state.set_tab_size(tab_size(indent), cx));
    }

    /// Words in the text, once the background count for the current text is
    /// ready. `None` means "not counted yet", not "empty".
    pub fn words(&self) -> Option<usize> {
        self.word_count.get()
    }

    /// An empty, untouched untitled tab that opening a file can reuse.
    pub fn is_pristine(&self, cx: &App) -> bool {
        self.document.path().is_none()
            && !self.document.is_dirty()
            && self.editor.read(cx).text().len() == 0
    }
}

fn tab_size(indent: Indent) -> TabSize {
    TabSize {
        tab_size: indent.width,
        hard_tabs: indent.hard_tabs,
    }
}

/// The tab's accessibility label. Unsaved tabs say so, so the state isn't only
/// conveyed by the dot.
fn aria_label_for(label: &SharedString, dirty: bool) -> String {
    if dirty {
        format!("{label}, unsaved")
    } else {
        label.to_string()
    }
}
