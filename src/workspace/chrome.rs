use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName as CatalogIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
// `Rope` is ropey's own type, re-exported verbatim by gpui-base. Slate does not depend on
// ropey directly: gpui-base and gpui-component both pin `=2.0.0-beta.1` by exact version,
// and `RopeExt` is gpui-base's trait layered on top of ropey, not ropey's. Bumping gpui-kit
// is the only thing that can move any of this. See MAINTAINER_NOTES.md.
use gpui_kit::component::input::{Rope, RopeExt as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, TitleBar, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{
    CloseTab, DuplicateLine, FindInFiles, FindNext, FindPrevious, GoToLine, JoinLines, KEY_CONTEXT, MoveLineDown,
    MoveLineUp, NewFile, NextTab, Open, OpenFolder, OpenSettings, PreviousTab, QuickOpen, Quit, ReopenClosedTab, Save,
    SaveAs, ToggleCommandPalette, ToggleComment, ToggleMinimap, TogglePreview, ToggleSidebar, ToggleWhitespace, Build,
    ToggleWordWrap, Workspace,
};
use crate::storage::MenuStyle;
use crate::theme::{DEFAULT_THEME_NAME, ThemeCatalog};

/// Title bar height; gpui-kit's default is 34px.
const TITLE_BAR_HEIGHT: f32 = 42.;
/// Title bar icon buttons. gpui-kit draws the icon at 75% of this.
const TITLE_BUTTON_SIZE: f32 = 24.;
/// The small "Open Recent" chevron next to Open.
const RECENT_BUTTON_SIZE: f32 = 16.;

impl Workspace {
    pub(super) fn render_title_bar(&self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let folder = self
            .active_buffer()
            .document
            .path()
            .and_then(Path::parent)
            .map(display_dir);

        let left = match self.settings.menu_style {
            MenuStyle::Icons => self.render_icon_title_left(folder.clone(), cx).into_any_element(),
            MenuStyle::Text => self.render_text_title_left(folder.clone(), cx).into_any_element(),
        };

        TitleBar::new()
            .h(px(TITLE_BAR_HEIGHT))
            .on_close_window(move |_, window, cx| {
                let close_now = this
                    .update(cx, |workspace, cx| workspace.should_close(window, cx))
                    .unwrap_or(true);
                if close_now {
                    window.remove_window();
                }
            })
            .child(left)
    }

    fn render_icon_title_left(&self, folder: Option<String>, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_1()
            .items_center()
            .min_w_0()
            // The title bar marks its whole strip as a window drag area, which
            // makes Windows treat anything inside it as the caption: a
            // double-click maximizes the window and presses can start a window
            // move instead of reaching the button. Occluding the menu removes
            // its buttons from that drag region, and stopping mouse-down keeps
            // the title bar's move handler from arming while pressing one.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Button::new("toggle-sidebar")
                    .ghost()
                    .with_size(px(TITLE_BUTTON_SIZE))
                    .icon(IconName::PanelLeft)
                    .selected(self.sidebar_open)
                    .accessibility_label("Toggle Sidebar")
                    .tooltip_with_action("Toggle Sidebar", &ToggleSidebar, Some(KEY_CONTEXT))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx)),
            )
            .child(
                Button::new("new-file")
                    .ghost()
                    .with_size(px(TITLE_BUTTON_SIZE))
                    .icon(Icon::new(CatalogIcon::FilePlus))
                    .accessibility_label("New File")
                    .tooltip_with_action("New File", &NewFile, Some(KEY_CONTEXT))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(NewFile), cx)),
            )
            .child(
                Button::new("open")
                    .ghost()
                    .with_size(px(TITLE_BUTTON_SIZE))
                    .icon(Icon::new(CatalogIcon::FolderOpen))
                    .accessibility_label("Open")
                    .tooltip_with_action("Open", &Open, Some(KEY_CONTEXT))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Open), cx)),
            )
            .child(self.render_recent_button(cx))
            .child(
                Button::new("save")
                    .ghost()
                    .with_size(px(TITLE_BUTTON_SIZE))
                    .icon(Icon::new(CatalogIcon::Save))
                    .accessibility_label("Save")
                    .tooltip_with_action("Save", &Save, Some(KEY_CONTEXT))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Save), cx)),
            )
            .child(self.render_theme_button(cx))
            .child(
                Button::new("settings")
                    .ghost()
                    .with_size(px(TITLE_BUTTON_SIZE))
                    .icon(IconName::Settings)
                    .accessibility_label("Settings")
                    .tooltip_with_action("Settings", &OpenSettings, Some(KEY_CONTEXT))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx)),
            )
            .when_some(folder, |this, folder| {
                this.child(
                    div()
                        .ml_2()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(folder),
                )
            })
    }

    fn render_text_title_left(&self, folder: Option<String>, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_0()
            .items_center()
            .min_w_0()
            // See `render_icon_title_left`: keep the menus out of the title
            // bar's OS drag region so they aren't treated as the caption.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.render_text_menu("File", "file-menu", file_menu, cx))
            .child(self.render_text_menu("Edit", "edit-menu", edit_menu, cx))
            .child(self.render_text_menu("Selection", "selection-menu", selection_menu, cx))
            .child(self.render_text_menu("Find", "find-menu", find_menu, cx))
            .child(self.render_text_menu("View", "view-menu", view_menu, cx))
            .child(self.render_text_menu("Goto", "goto-menu", goto_menu, cx))
            .child(self.render_text_menu("Preferences", "preferences-menu", preferences_menu, cx))
            .when_some(folder, |this, folder| {
                this.child(
                    h_flex()
                        .ml_4()
                        .min_w_0()
                        .gap_1()
                        .items_center()
                        .px_2()
                        .py_0p5()
                        .rounded(px(4.))
                        .bg(cx.theme().muted.opacity(0.35))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(CatalogIcon::Folder).xsmall())
                        .child(div().min_w_0().truncate().child(folder)),
                )
            })
    }

    fn render_text_menu(
        &self,
        label: &str,
        id: impl Into<ElementId>,
        build: fn(PopupMenu, &mut Window, &mut Context<PopupMenu>, &FocusHandle) -> PopupMenu,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let editor_focus = self.active_buffer().editor.read(cx).focus_handle(cx);
        Button::new(id)
            .ghost()
            .small()
            .label(label.to_string())
            .dropdown_menu(move |menu, window, cx| build(menu, window, cx, &editor_focus))
    }

    fn render_recent_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let recent: Vec<PathBuf> = self.state.recent_files.clone();

        Button::new("recent")
            .ghost()
            .with_size(px(RECENT_BUTTON_SIZE))
            .icon(IconName::ChevronDown)
            .accessibility_label("Open Recent")
            .tooltip("Open Recent")
            .dropdown_menu(move |mut menu, _, _| {
                if recent.is_empty() {
                    return menu.item(PopupMenuItem::new("No Recent Files").disabled(true));
                }
                for path in &recent {
                    let open = this.clone();
                    let target = path.clone();
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    let dir = path.parent().map(display_dir).unwrap_or_default();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            h_flex()
                                .gap_3()
                                .justify_between()
                                .w_full()
                                .child(name.clone())
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(dir.clone()),
                                )
                        })
                        .on_click(move |_, window, cx| {
                            let path = target.clone();
                            _ = open.update(cx, |workspace, cx| workspace.open_path(path, false, window, cx));
                        }),
                    );
                }
                let clear = this.clone();
                menu.separator().item(PopupMenuItem::new("Clear Recent").on_click(move |_, _, cx| {
                    _ = clear.update(cx, |workspace, cx| workspace.clear_recent(cx));
                }))
            })
    }

    /// A quick theme switcher; the full list also lives in Settings.
    fn render_theme_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let active = self.settings.theme.clone().unwrap_or_else(|| DEFAULT_THEME_NAME.into());
        let themes = ThemeCatalog::global(cx).names();

        Button::new("theme")
            .ghost()
            .with_size(px(TITLE_BUTTON_SIZE))
            .icon(IconName::Palette)
            .accessibility_label("Theme")
            .tooltip("Theme")
            .dropdown_menu(move |mut menu, _, _| {
                for name in &themes {
                    let pick = this.clone();
                    let theme = name.to_string();
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(*name == active)
                            .on_click(move |_, _, cx| {
                                let theme = theme.clone();
                                _ = pick.update(cx, |workspace, cx| {
                                    workspace.update_appearance(cx, |settings| settings.theme = Some(theme));
                                });
                            }),
                    );
                }
                menu.scrollable(true)
            })
    }

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let buffer = self.active_buffer();
        let state = buffer.editor.read(cx);
        let position = state.cursor_position();
        let mut cursor = format!("Ln {}, Col {}", position.line + 1, position.character + 1);
        if let Some(summary) = selection_summary(state.text(), state.selected_range()) {
            cursor.push_str(&format!(" ({summary})"));
        }

        let language = buffer.document.language();
        let prose = language.id == "markdown" || language.id == "text";
        let words = buffer.words();

        StatusBar::new()
            .text_color(cx.theme().muted_foreground)
            .left(language.label)
            .when(prose, |bar| match words {
                Some(words) => bar.left(word_label(words)),
                None => bar,
            })
            .when(buffer.document.language().id == "markdown" || buffer.preview.is_some(), |bar| {
                bar.right(
                    Button::new("toggle-preview")
                        .ghost()
                        .xsmall()
                        .icon(IconName::BookOpen)
                        .selected(buffer.preview.is_some())
                        .accessibility_label("Markdown Preview")
                        .tooltip_with_action("Markdown Preview", &TogglePreview, Some(KEY_CONTEXT))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(TogglePreview), cx)),
                )
            })
            .right(
                Button::new("toggle-word-wrap")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(CatalogIcon::TextWrap))
                    .selected(self.settings.word_wrap)
                    .accessibility_label("Word Wrap")
                    .tooltip_with_action("Word Wrap", &ToggleWordWrap, Some(KEY_CONTEXT))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleWordWrap), cx)),
            )
            .right(
                Button::new("toggle-whitespace")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(CatalogIcon::Pilcrow))
                    .selected(self.show_whitespace)
                    .accessibility_label("Show Whitespace")
                    .tooltip("Show Whitespace")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleWhitespace), cx)),
            )
            .right(cursor)
            .right(self.render_indent_button(cx))
            .right(self.render_line_ending_button(cx))
            .right("UTF-8")
    }
}


fn action_item<A: Action>(menu: PopupMenu, label: &str, action: A) -> PopupMenu {
    menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
        window.dispatch_action(action.boxed_clone(), cx);
    }))
}

fn editor_action_item<A: Action>(menu: PopupMenu, label: &str, action: A, focus: &FocusHandle) -> PopupMenu {
    let focus = focus.clone();
    menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
        // Restore editor focus so text-edit actions hit the editor, not the menu button.
        window.focus(&focus, cx);
        window.dispatch_action(action.boxed_clone(), cx);
    }))
}

fn file_menu(mut menu: PopupMenu, _window: &mut Window, _cx: &mut Context<PopupMenu>, _focus: &FocusHandle) -> PopupMenu {
    menu = action_item(menu, "New File", NewFile);
    menu = action_item(menu, "Open File...", Open);
    menu = action_item(menu, "Open Folder...", OpenFolder);
    menu = menu.separator();
    menu = action_item(menu, "Save", Save);
    menu = action_item(menu, "Save As...", SaveAs);
    menu = menu.separator();
    menu = action_item(menu, "Close Tab", CloseTab);
    menu = action_item(menu, "Reopen Closed Tab", ReopenClosedTab);
    menu = menu.separator();
    action_item(menu, "Quit", Quit)
}

fn edit_menu(mut menu: PopupMenu, _window: &mut Window, _cx: &mut Context<PopupMenu>, focus: &FocusHandle) -> PopupMenu {
    use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
    menu = editor_action_item(menu, "Undo", Undo, focus);
    menu = editor_action_item(menu, "Redo", Redo, focus);
    menu = menu.separator();
    menu = editor_action_item(menu, "Cut", Cut, focus);
    menu = editor_action_item(menu, "Copy", Copy, focus);
    menu = editor_action_item(menu, "Paste", Paste, focus);
    menu = menu.separator();
    editor_action_item(menu, "Select All", SelectAll, focus)
}

fn selection_menu(mut menu: PopupMenu, _window: &mut Window, _cx: &mut Context<PopupMenu>, focus: &FocusHandle) -> PopupMenu {
    use gpui_kit::component::input::SelectAll;
    menu = editor_action_item(menu, "Select All", SelectAll, focus);
    menu = menu.separator();
    menu = editor_action_item(menu, "Duplicate Line", DuplicateLine, focus);
    menu = editor_action_item(menu, "Move Line Up", MoveLineUp, focus);
    menu = editor_action_item(menu, "Move Line Down", MoveLineDown, focus);
    menu = menu.separator();
    menu = editor_action_item(menu, "Toggle Comment", ToggleComment, focus);
    editor_action_item(menu, "Join Lines", JoinLines, focus)
}

fn find_menu(mut menu: PopupMenu, _window: &mut Window, _cx: &mut Context<PopupMenu>, _focus: &FocusHandle) -> PopupMenu {
    use gpui_kit::component::input::{Replace, Search};
    menu = action_item(menu, "Find...", Search);
    menu = action_item(menu, "Find Next", FindNext);
    menu = action_item(menu, "Find Previous", FindPrevious);
    menu = menu.separator();
    menu = action_item(menu, "Replace...", Replace);
    menu = menu.separator();
    action_item(menu, "Find in Files...", FindInFiles)
}

fn view_menu(mut menu: PopupMenu, _window: &mut Window, _cx: &mut Context<PopupMenu>, _focus: &FocusHandle) -> PopupMenu {
    menu = action_item(menu, "Command Palette...", ToggleCommandPalette);
    menu = menu.separator();
    menu = action_item(menu, "Build", Build);
    menu = action_item(menu, "Toggle Sidebar", ToggleSidebar);
    menu = action_item(menu, "Toggle Minimap", ToggleMinimap);
    menu = action_item(menu, "Toggle Word Wrap", ToggleWordWrap);
    menu = action_item(menu, "Toggle Whitespace", ToggleWhitespace);
    menu = action_item(menu, "Toggle Markdown Preview", TogglePreview);
    menu = menu.separator();
    menu = action_item(menu, "Next Tab", NextTab);
    action_item(menu, "Previous Tab", PreviousTab)
}

fn goto_menu(mut menu: PopupMenu, _window: &mut Window, _cx: &mut Context<PopupMenu>, _focus: &FocusHandle) -> PopupMenu {
    menu = action_item(menu, "Quick Open...", QuickOpen);
    menu = action_item(menu, "Go to Line...", GoToLine);
    menu = menu.separator();
    menu = action_item(menu, "Next Tab", NextTab);
    menu = action_item(menu, "Previous Tab", PreviousTab);
    action_item(menu, "Reopen Closed Tab", ReopenClosedTab)
}

fn preferences_menu(menu: PopupMenu, _window: &mut Window, _cx: &mut Context<PopupMenu>, _focus: &FocusHandle) -> PopupMenu {
    action_item(menu, "Settings...", OpenSettings)
}
/// "12 selected", or "40 selected, 3 lines" when the selection spans lines.
/// Counted on the rope, so a big select-all doesn't copy the text on every redraw.
fn selection_summary(text: &Rope, selected: std::ops::Range<usize>) -> Option<String> {
    if selected.is_empty() {
        return None;
    }
    let chars = text.byte_to_char_idx(selected.end) - text.byte_to_char_idx(selected.start);
    let lines = text.offset_to_point(selected.end).row - text.offset_to_point(selected.start).row + 1;
    Some(match lines {
        1 => format!("{chars} selected"),
        _ => format!("{chars} selected, {lines} lines"),
    })
}

fn word_label(words: usize) -> String {
    match words {
        1 => "1 word".into(),
        _ => format!("{words} words"),
    }
}

/// A folder path for display as a full absolute path.
pub(super) fn display_dir(dir: &Path) -> String {
    dir.display().to_string()
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::Rope;

    use super::selection_summary;

    #[test]
    fn selection_summary_counts_characters_and_lines() {
        let text = Rope::from_str("héllo\nworld\n");
        assert_eq!(selection_summary(&text, 3..3), None);
        assert_eq!(selection_summary(&text, 0..6).as_deref(), Some("5 selected"), "é is one character");
        assert_eq!(selection_summary(&text, 0..12).as_deref(), Some("11 selected, 2 lines"));
    }
}
