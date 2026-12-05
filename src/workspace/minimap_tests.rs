use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};

use super::Workspace;
use super::tests::{open_file, open_workspace, press, test_dir};
use crate::storage::Storage;

fn settle(cx: &mut TestAppContext, handle: AnyWindowHandle, workspace: &Entity<Workspace>) {
    // The refresh task waits out the debounce, then parses off the UI thread.
    // Poll for the result instead of trusting a fixed clock advance: on some
    // platforms the background parse lands after run_until_parked returns.
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx)).unwrap();
        cx.run_until_parked();
        let built = cx.update(|cx| workspace.read(cx).active_buffer().minimap.lines().len());
        if built > 0 {
            return;
        }
    }
}

fn long_rust_file(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = test_dir(name);
    let path = dir.join("main.rs");
    let body: String = (0..300).map(|i| format!("fn f{i}() {{ let x = {i}; }}\n")).collect();
    std::fs::write(&path, body).unwrap();
    (dir, path)
}

#[gpui_kit::test]
fn the_minimap_draws_every_line_with_syntax_colors(cx: &mut TestAppContext) {
    let (dir, path) = long_rust_file("minimap-lines");
    let (handle, workspace) = open_workspace(cx, &dir);
    open_file(cx, handle, &workspace, &path);
    settle(cx, handle, &workspace);

    cx.update(|cx| {
        let workspace = workspace.read(cx);
        let lines = &workspace.active_buffer().minimap.lines();
        assert_eq!(lines.len(), 301, "300 lines plus the empty one after the last newline");
        let plain = cx.theme().foreground.opacity(0.55);
        assert!(
            lines[0].iter().any(|run| run.color != plain),
            "keywords get their syntax color"
        );
    });
}

#[gpui_kit::test]
fn the_minimap_builds_with_word_wrap_on(cx: &mut TestAppContext) {
    let (dir, path) = long_rust_file("minimap-wrap");
    let storage = Storage::in_dir(&dir);
    let settings = crate::storage::Settings {
        word_wrap: true,
        ..Default::default()
    };
    crate::storage::write_atomic(&storage.settings_path(), &crate::storage::to_json(&settings)).unwrap();

    let (handle, workspace) = open_workspace(cx, &dir);
    open_file(cx, handle, &workspace, &path);
    settle(cx, handle, &workspace);

    cx.update(|cx| {
        let workspace = workspace.read(cx);
        assert!(workspace.minimap_visible(), "word wrap does not hide it");
        assert!(!workspace.active_buffer().minimap.lines().is_empty(), "it still builds its lines");
    });
}

#[gpui_kit::test]
fn clicking_the_minimap_scrolls_the_editor(cx: &mut TestAppContext) {
    let (dir, path) = long_rust_file("minimap-click");
    let (handle, workspace) = open_workspace(cx, &dir);
    open_file(cx, handle, &workspace, &path);
    settle(cx, handle, &workspace);

    let scrolled = |cx: &mut TestAppContext| {
        cx.update(|cx| workspace.read(cx).active_buffer().editor.read(cx).scroll_offset().y)
    };
    assert_eq!(scrolled(cx), gpui_kit::px(0.));
    // Kit's test `click` only finds its own components, so press the
    // minimap's handler directly, in the middle of where it was painted.
    cx.update(|cx| {
        workspace.update(cx, |workspace, cx| {
            let bounds = workspace.minimap_bounds.get();
            let event = gpui_kit::MouseDownEvent {
                button: gpui_kit::MouseButton::Left,
                position: bounds.center(),
                ..Default::default()
            };
            workspace.on_minimap_down(&event, cx);
        })
    });
    settle(cx, handle, &workspace);
    assert!(scrolled(cx) < gpui_kit::px(0.), "clicking below the box scrolls down");
}

#[gpui_kit::test]
fn ctrl_shift_m_toggles_it_and_word_wrap_leaves_it_visible(cx: &mut TestAppContext) {
    let dir = test_dir("minimap-toggle");
    let (handle, workspace) = open_workspace(cx, &dir);
    let visible = |cx: &mut TestAppContext, workspace: &Entity<Workspace>| {
        cx.update(|cx| workspace.read(cx).minimap_visible())
    };
    assert!(visible(cx, &workspace), "on by default");

    press(cx, handle, "alt-z");
    assert!(visible(cx, &workspace), "word wrap leaves it visible");
    press(cx, handle, "alt-z");
    assert!(visible(cx, &workspace));

    press(cx, handle, "secondary-shift-m");
    assert!(!visible(cx, &workspace));
    assert!(!Storage::in_dir(&dir).load_settings().show_minimap);
}
