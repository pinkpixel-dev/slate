use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::session::Session;
use crate::tab_color::TabColor;

const RECENT_LIMIT: usize = 10;

/// User preferences, saved to `~/.config/slate/settings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub tab_color_mode: TabColorMode,
    /// Show dotfiles and folders like `node_modules` in the sidebar.
    pub show_hidden_files: bool,
    /// Soft-wrap long lines in every editor.
    pub word_wrap: bool,
    /// Reopen the last tabs (unsaved edits included) and folder when launched without arguments.
    pub restore_session: bool,
    /// Show the minimap along the editor's right edge (hidden while word wrap is on).
    pub show_minimap: bool,
    /// Show a clickable square after lines with color values in them.
    pub color_swatches: bool,
    /// Strip trailing whitespace (not in Markdown) and add a final newline when saving.
    pub trim_whitespace_on_save: bool,
    /// Suggest the rest of a word from open tabs as ghost text that Tab accepts.
    pub word_complete: bool,
    /// How the title bar shows commands: icon buttons or a text menu bar.
    pub menu_style: MenuStyle,
    /// Theme name; `None` means Slate Dark.
    pub theme: Option<String>,
    /// Font overrides; `None` keeps the theme's (or Kit's) default.
    pub ui_font: Option<String>,
    pub ui_font_size: Option<f32>,
    pub editor_font: Option<String>,
    pub editor_font_size: Option<f32>,
    /// Ctrl+= / Ctrl+- steps added to the editor font size. Never saved, so
    /// each launch starts at the real size.
    #[serde(skip)]
    pub editor_zoom: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tab_color_mode: TabColorMode::default(),
            show_hidden_files: false,
            word_wrap: false,
            restore_session: true,
            show_minimap: true,
            color_swatches: true,
            trim_whitespace_on_save: false,
            word_complete: true,
            menu_style: MenuStyle::default(),
            theme: None,
            ui_font: None,
            ui_font_size: None,
            editor_font: None,
            editor_font_size: None,
            editor_zoom: 0.,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabColorMode {
    /// Tabs cycle through the theme's syntax colors by position.
    #[default]
    Theme,
    /// Each language gets its own preset color.
    Language,
    /// No automatic colors. Older settings files call this "manual".
    #[serde(alias = "manual")]
    Off,
}


#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MenuStyle {
    /// Icon buttons in the title bar.
    #[default]
    Icons,
    /// Text menu bar in the title bar.
    Text,
}
/// Things Slate remembers between runs, saved to `~/.local/state/slate/state.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    pub recent_files: Vec<PathBuf>,
    pub tab_colors: BTreeMap<PathBuf, TabColor>,
    /// The sidebar's width from the last time it was dragged.
    pub sidebar_width: Option<f32>,
}

impl AppState {
    pub fn add_recent(&mut self, path: &Path) {
        self.recent_files.retain(|existing| existing != path);
        self.recent_files.insert(0, path.to_path_buf());
        self.recent_files.truncate(RECENT_LIMIT);
    }

    pub fn set_tab_color(&mut self, path: &Path, color: Option<TabColor>) {
        match color {
            Some(color) => self.tab_colors.insert(path.to_path_buf(), color),
            None => self.tab_colors.remove(path),
        };
    }
}

/// Where settings and state live on disk.
#[derive(Debug, Clone)]
pub struct Storage {
    config_dir: PathBuf,
    state_dir: PathBuf,
}

impl Storage {
    /// The XDG locations, e.g. `~/.config/slate` and `~/.local/state/slate`.
    pub fn from_env() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let xdg = |var: &str, fallback: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join(fallback))
                .join("slate")
        };
        Self {
            config_dir: xdg("XDG_CONFIG_HOME", ".config"),
            state_dir: xdg("XDG_STATE_HOME", ".local/state"),
        }
    }

    /// Keeps everything under one folder; used by tests.
    #[cfg(test)]
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            config_dir: dir.join("config"),
            state_dir: dir.join("state"),
        }
    }

    pub fn settings_path(&self) -> PathBuf {
        self.config_dir.join("settings.json")
    }

    /// Custom theme files, hot-reloaded while Slate runs.
    pub fn themes_dir(&self) -> PathBuf {
        self.config_dir.join("themes")
    }

    pub fn state_path(&self) -> PathBuf {
        self.state_dir.join("state.json")
    }

    /// Open tabs, including unsaved text, for session restore.
    pub fn session_path(&self) -> PathBuf {
        self.state_dir.join("session.json")
    }

    pub fn load_session(&self) -> Session {
        load_json(&self.session_path())
    }

    pub fn load_settings(&self) -> Settings {
        load_json(&self.settings_path())
    }

    pub fn load_state(&self) -> AppState {
        load_json(&self.state_path())
    }
}

/// Reads a JSON file, falling back to defaults when it's missing or unreadable.
fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|err| {
            eprintln!("slate: ignoring {}: {err}", path.display());
            T::default()
        }),
        Err(err) if err.kind() == io::ErrorKind::NotFound => T::default(),
        Err(err) => {
            eprintln!("slate: couldn't read {}: {err}", path.display());
            T::default()
        }
    }
}

/// Serializes `value` now, so the write itself can run off the UI thread.
pub fn to_json<T: Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value).expect("settings and state always serialize")
}

/// Writes through a temporary file and a rename, so a crash never leaves a half-written file.
pub fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("slate-storage-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn missing_files_load_as_defaults() {
        let storage = Storage::in_dir(&temp_dir("missing"));
        assert_eq!(storage.load_settings(), Settings::default());
        assert_eq!(storage.load_state(), AppState::default());
    }

    #[test]
    fn state_round_trips_through_disk() {
        let storage = Storage::in_dir(&temp_dir("round-trip"));
        let mut state = AppState::default();
        state.add_recent(Path::new("/tmp/a.md"));
        state.set_tab_color(Path::new("/tmp/a.md"), Some(TabColor::Green));

        write_atomic(&storage.state_path(), &to_json(&state)).unwrap();
        assert_eq!(storage.load_state(), state);
    }

    #[test]
    fn settings_keep_defaults_for_unknown_or_missing_keys() {
        let dir = temp_dir("partial");
        let storage = Storage::in_dir(&dir);
        write_atomic(&storage.settings_path(), r#"{"something_new": 1}"#).unwrap();
        assert_eq!(storage.load_settings().tab_color_mode, TabColorMode::Theme);
        assert!(storage.load_settings().restore_session, "session restore is on unless turned off");

        write_atomic(&storage.settings_path(), r#"{"tab_color_mode": "language"}"#).unwrap();
        assert_eq!(storage.load_settings().tab_color_mode, TabColorMode::Language);

        write_atomic(&storage.settings_path(), r#"{"tab_color_mode": "manual"}"#).unwrap();
        assert_eq!(storage.load_settings().tab_color_mode, TabColorMode::Off);
    }

    #[test]
    fn appearance_settings_round_trip() {
        let storage = Storage::in_dir(&temp_dir("appearance"));
        let settings = Settings {
            theme: Some("Gruvbox Dark".into()),
            editor_font: Some("JetBrains Mono".into()),
            editor_font_size: Some(15.0),
            ..Settings::default()
        };
        write_atomic(&storage.settings_path(), &to_json(&settings)).unwrap();
        assert_eq!(storage.load_settings(), settings);
    }

    #[test]
    fn zoom_is_never_saved() {
        let settings = Settings {
            editor_zoom: 3.,
            ..Settings::default()
        };
        assert!(!to_json(&settings).contains("zoom"));
    }

    #[test]
    fn recent_files_are_deduplicated_newest_first_and_capped() {
        let mut state = AppState::default();
        for i in 0..12 {
            state.add_recent(Path::new(&format!("/tmp/{i}.txt")));
        }
        state.add_recent(Path::new("/tmp/5.txt"));
        assert_eq!(state.recent_files.len(), RECENT_LIMIT);
        assert_eq!(state.recent_files[0], Path::new("/tmp/5.txt"));
        assert_eq!(state.recent_files.iter().filter(|p| p.ends_with("5.txt")).count(), 1);
    }
}
