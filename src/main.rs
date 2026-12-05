mod activation;
mod assets;
mod color_values;
mod diff;
mod document;
mod file_index;
mod file_search;
mod file_tree;
mod language;
mod line_ops;
mod links;
mod minimap;
mod session;
mod sidebar;
mod single_instance;
mod storage;
mod tab_color;
mod text_format;
mod theme;
mod word_complete;
mod workspace;

use std::ffi::OsString;
use std::path::PathBuf;

use futures::StreamExt as _;
use gpui_kit::component::TitleBar;
use gpui_kit::*;

use crate::single_instance::{Claim, Request};
use crate::storage::Storage;
use crate::workspace::{
    CloseTab, FindInFiles, FindNext, FindPrevious, GoToLine, NewFile, NextTab, Open, OpenFolder,
    OpenSettings, PreviousTab, QuickOpen, Quit, ReopenClosedTab, Save, SaveAs, ToggleCommandPalette,
    ToggleMinimap, TogglePreview, ToggleSidebar, ToggleWhitespace, ToggleWordWrap, Workspace, Build,
    DuplicateLine, JoinLines, MoveLineDown, MoveLineUp, ToggleComment,
};

const APP_ID: &str = "dev.pinkpixel.Slate";

const HELP: &str = "\
Slate — a fast, minimal text editor

Usage: slate [OPTION]... [FILE|DIR]...

Each file opens in a tab and a folder opens in the sidebar. With no
arguments, the last session comes back.

Options:
  -h, --help     Show this help and exit
  -V, --version  Show the version and exit
  --             Treat the remaining arguments as paths

A path that starts with a dash can follow --, or be written as ./name.
";

enum Command {
    Run(Vec<PathBuf>),
    Help,
    Version,
}

/// Split the command line into files to open and flags to act on. Anything
/// that isn't a recognized flag is a path, but an unknown flag is an error
/// rather than a file, so a typo doesn't silently open the wrong thing.
fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Command, OsString> {
    let mut paths = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--") => {
                paths.extend(args.map(PathBuf::from));
                break;
            }
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("-V" | "--version") => return Ok(Command::Version),
            _ if arg.as_encoded_bytes().starts_with(b"-") && arg.as_encoded_bytes().len() > 1 => {
                return Err(arg);
            }
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    Ok(Command::Run(paths))
}

fn main() {
    let file_args = match parse_args(std::env::args_os().skip(1)) {
        Ok(Command::Run(paths)) => paths,
        Ok(Command::Help) => {
            print!("{HELP}");
            return;
        }
        Ok(Command::Version) => {
            println!("slate {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Err(arg) => {
            let arg = arg.to_string_lossy();
            eprintln!(
                "slate: unknown option {arg:?}\n\
                 Try 'slate --help' for more information, or 'slate -- {arg}' to open a file with that name."
            );
            std::process::exit(2);
        }
    };

    // Absolute, because a running Slate may get them and its folder isn't ours.
    let file_args: Vec<PathBuf> = file_args
        .into_iter()
        .map(|path| std::path::absolute(&path).unwrap_or(path))
        .collect();

    // A Slate that's already running opens the files (or just comes forward) instead.
    // The activation token from the launcher lets it come forward under Wayland.
    let request = Request {
        paths: file_args.clone(),
        token: activation_token(),
    };
    let mut incoming = match single_instance::claim(&single_instance::socket_path(), &request) {
        Ok(Claim::Forwarded) => return,
        Ok(Claim::Primary(incoming)) => Some(incoming),
        Err(err) => {
            eprintln!("slate: can't share one window between launches: {err}");
            None
        }
    };

    let storage = Storage::from_env();

    application().with_assets(assets::AppAssets).run(move |cx| {
        init(cx);
        theme::init(storage.themes_dir(), cx);
        sidebar::init(cx);
        workspace::init(cx);
        cx.set_menus(build_menus());

        // Closing the last window ends the process, like any desktop editor.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(480.), px(320.))),
            window_decorations: Some(window_decorations()),
            app_id: Some(APP_ID.into()),
            ..TitleBar::window_options()
        };

        let opened = open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(storage, window, cx)));
        let (window, workspace) = match opened {
            Ok(opened) => opened,
            Err(err) => {
                eprintln!("{}", window_error_message(&err.to_string()));
                // Nothing has opened yet, so there's nothing to save or close.
                // (`cx.quit()` here leaves GPUI's loop running with no window.)
                std::process::exit(1);
            }
        };

        // `slate a.md b.rs` opens each file in a tab, and a folder opens in the
        // sidebar. A path that doesn't exist yet opens empty and is created on save.
        // With no arguments, the last session comes back instead.
        _ = window.update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                if file_args.is_empty() {
                    workspace.restore_session(window, cx);
                }
                for path in file_args {
                    workspace.open_path(path, true, window, cx);
                }
            });
        });

        if let Some(mut incoming) = incoming.take() {
            cx.spawn(async move |cx| {
                let mut activator: Option<activation::Activator> = None;
                while let Some(Request { paths, token }) = incoming.next().await {
                    let opened = window.update(cx, |_, window, cx| {
                        workspace.update(cx, |workspace, cx| {
                            for path in paths {
                                workspace.open_path(path, true, window, cx);
                            }
                        });
                        if activator.is_none() {
                            activator = activation::Activator::new(window);
                        }
                        match (token, &activator) {
                            (Some(token), Some(activator)) => activator.activate(window, token),
                            // X11, macOS, Windows, or no token: GPUI's own request.
                            _ => window.activate_window(),
                        }
                    });
                    if opened.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.activate(true);
    });
}

fn build_menus() -> Vec<Menu> {
    use gpui_kit::component::input::{Copy, Cut, Paste, Redo, Replace, Search, SelectAll, Undo};

    vec![
        Menu::new("File").items([
            MenuItem::action("New File", NewFile),
            MenuItem::action("Open File...", Open),
            MenuItem::action("Open Folder...", OpenFolder),
            MenuItem::separator(),
            MenuItem::action("Save", Save),
            MenuItem::action("Save As...", SaveAs),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab),
            MenuItem::action("Reopen Closed Tab", ReopenClosedTab),
            MenuItem::separator(),
            MenuItem::action("Quit", Quit),
        ]),
        Menu::new("Edit").items([
            MenuItem::action("Undo", Undo),
            MenuItem::action("Redo", Redo),
            MenuItem::separator(),
            MenuItem::action("Cut", Cut),
            MenuItem::action("Copy", Copy),
            MenuItem::action("Paste", Paste),
            MenuItem::separator(),
            MenuItem::action("Select All", SelectAll),
        ]),
        Menu::new("Selection").items([
            MenuItem::action("Select All", SelectAll),
            MenuItem::separator(),
            MenuItem::action("Duplicate Line", DuplicateLine),
            MenuItem::action("Move Line Up", MoveLineUp),
            MenuItem::action("Move Line Down", MoveLineDown),
            MenuItem::separator(),
            MenuItem::action("Toggle Comment", ToggleComment),
            MenuItem::action("Join Lines", JoinLines),
        ]),
        Menu::new("Find").items([
            MenuItem::action("Find...", Search),
            MenuItem::action("Find Next", FindNext),
            MenuItem::action("Find Previous", FindPrevious),
            MenuItem::separator(),
            MenuItem::action("Replace...", Replace),
            MenuItem::separator(),
            MenuItem::action("Find in Files...", FindInFiles),
        ]),
        Menu::new("View").items([
            MenuItem::action("Command Palette...", ToggleCommandPalette),
            MenuItem::separator(),
            MenuItem::action("Build", Build),
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::action("Toggle Minimap", ToggleMinimap),
            MenuItem::action("Toggle Word Wrap", ToggleWordWrap),
            MenuItem::action("Toggle Whitespace", ToggleWhitespace),
            MenuItem::action("Toggle Markdown Preview", TogglePreview),
            MenuItem::separator(),
            MenuItem::action("Next Tab", NextTab),
            MenuItem::action("Previous Tab", PreviousTab),
        ]),
        Menu::new("Goto").items([
            MenuItem::action("Quick Open...", QuickOpen),
            MenuItem::action("Go to Line...", GoToLine),
            MenuItem::separator(),
            MenuItem::action("Next Tab", NextTab),
            MenuItem::action("Previous Tab", PreviousTab),
            MenuItem::action("Reopen Closed Tab", ReopenClosedTab),
        ]),
        Menu::new("Preferences").items([
            MenuItem::action("Settings...", OpenSettings),
        ]),
    ]
}
fn activation_token() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        std::env::var("XDG_ACTIVATION_TOKEN")
            .ok()
            .filter(|token| !token.is_empty())
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

fn window_decorations() -> WindowDecorations {
    #[cfg(target_os = "linux")]
    {
        WindowDecorations::Client
    }
    #[cfg(not(target_os = "linux"))]
    {
        WindowDecorations::Server
    }
}

/// Where the user home directory is, when the platform can tell us.
pub(crate) fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// What to print when the window can't open. On Linux this is often a Vulkan
/// driver issue, so point at the usual causes instead of a backtrace.
fn window_error_message(err: &str) -> String {
    #[cfg(target_os = "linux")]
    {
        let mut message = format!(
            "slate: couldn't open a window: {err}\n\n\
             Slate draws with Vulkan, so this usually means no Vulkan driver is available.\n\
             Run `vulkaninfo --summary` to see what your system has, and install the driver\n\
             for your GPU (vulkan-radeon, vulkan-intel, or nvidia-utils on Arch)."
        );
        if let Some(filter) = std::env::var_os("VK_LOADER_DRIVERS_SELECT") {
            message.push_str(&format!(
                "\n\nVK_LOADER_DRIVERS_SELECT is set to {:?}, which hides every Vulkan driver\n\
                 that doesn't match it. Try running Slate with it unset.",
                filter.to_string_lossy()
            ));
        }
        message
    }
    #[cfg(not(target_os = "linux"))]
    {
        format!("slate: couldn't open a window: {err}")
    }
}


#[cfg(test)]
mod tests {
    // Import explicitly: the crate-root `use gpui_kit::*` brings GPUI's `test`
    // attribute macro into scope under `test-support`, which would shadow `#[test]`.
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::{Command, parse_args};

    fn parse(args: &[&str]) -> Result<Command, OsString> {
        parse_args(args.iter().map(OsString::from))
    }

    #[test]
    fn version_and_help_flags() {
        assert!(matches!(parse(&["--version"]), Ok(Command::Version)));
        assert!(matches!(parse(&["-V"]), Ok(Command::Version)));
        assert!(matches!(parse(&["--help"]), Ok(Command::Help)));
        assert!(matches!(parse(&["-h"]), Ok(Command::Help)));
    }

    #[test]
    fn paths_are_opened_in_order() {
        match parse(&["notes.md", "src/main.rs"]) {
            Ok(Command::Run(paths)) => {
                assert_eq!(paths, vec![PathBuf::from("notes.md"), PathBuf::from("src/main.rs")]);
            }
            _ => panic!("expected paths"),
        }
    }

    #[test]
    fn double_dash_ends_options() {
        match parse(&["--", "--version", "-h"]) {
            Ok(Command::Run(paths)) => {
                assert_eq!(paths, vec![PathBuf::from("--version"), PathBuf::from("-h")]);
            }
            _ => panic!("expected paths"),
        }
    }

    #[test]
    fn dash_prefixed_path_works_without_double_dash() {
        match parse(&["./-weird-name"]) {
            Ok(Command::Run(paths)) => assert_eq!(paths, vec![PathBuf::from("./-weird-name")]),
            _ => panic!("expected paths"),
        }
    }

    #[test]
    fn unknown_option_is_an_error() {
        assert_eq!(parse(&["--versoin"]).err(), Some(OsString::from("--versoin")));
    }
}
