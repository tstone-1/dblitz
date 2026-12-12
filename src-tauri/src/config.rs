use crate::db::StrErr;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::{info, warn};

/// Maximum number of recently-opened databases tracked in app config.
const RECENT_FILES_MAX: usize = 10;

#[derive(Debug, Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
pub struct PinnedFilter {
    pub value: String,
    pub is_regex: bool,
}

/// A named set of visible columns, in display order. It stores the VISIBLE
/// list rather than the hidden one so a column added to the table later stays
/// hidden when the preset is applied, instead of appearing in the middle of it.
#[derive(Debug, Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
pub struct ColumnPreset {
    pub name: String,
    pub columns: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
pub struct ViewConfig {
    pub hidden_columns: Vec<String>,
    pub column_colors: HashMap<String, String>,
    pub sort_column: Option<String>,
    pub sort_asc: bool,
    #[serde(default)]
    pub column_order: Vec<String>,
    #[serde(default)]
    pub pinned_filters: HashMap<String, PinnedFilter>,
    #[serde(default)]
    pub pinned_global_filter: Option<String>,
    #[serde(default)]
    pub column_widths: HashMap<String, u32>,
    #[serde(default)]
    pub column_presets: Vec<ColumnPreset>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
pub struct FileConfig {
    /// Per-table view configs, keyed by table name
    pub tables: HashMap<String, ViewConfig>,
    /// Optional CSS color string used to tint the toolbar so multiple
    /// open windows are visually distinguishable (e.g. PROD vs QA).
    #[serde(default)]
    pub tint: Option<String>,
    /// Optional short label shown as a pill next to the file path.
    #[serde(default)]
    pub label: Option<String>,
}

pub const TINT_PRESETS: &[&str] = &[
    "#d94040", "#e0a030", "#4aa84a", "#3080d0", "#8050c0", "#c04090",
];

/// Column-tint colors offered by the frontend's header-context-menu color
/// picker (`colorPresetsForTheme` in `src/lib/components/columnView.ts`).
/// That function returns a different palette per theme (plus a `""` "no
/// color" entry that the frontend deletes the map key for instead of
/// storing — see `setColumnColor` in BrowseData.svelte), so this allowlist
/// is the union of both the light- and dark-theme palettes: a config saved
/// while the app was in one theme must still validate after the user
/// switches to the other.
pub const COLUMN_COLOR_PRESETS: &[&str] = &[
    // Light theme
    "#fde8e8", "#e8fde8", "#e8e8fd", "#fdfde8", "#fde8fd", "#e8fdfd", "#f5eded", "#edf5ed",
    // Dark theme
    "#3b1c1c", "#1c3b1c", "#1c1c3b", "#3b3b1c", "#3b1c3b", "#1c3b3b", "#2d1f1f", "#1f2d1f",
];

/// Defensive backstop on the window-marker label length. The frontend input
/// already caps entry at `maxlength="12"` (see Toolbar.svelte), but a
/// hand-edited `config.json` bypasses that, and the label is rendered inline
/// in the toolbar where an unbounded string would visually break the layout.
/// Deliberately more generous than the UI's 12 chars -- this is a safety net
/// against corrupt/adversarial input, not a UX constraint.
const LABEL_MAX_LEN: usize = 64;

fn sanitize_tint(tint: Option<String>) -> Option<String> {
    tint.filter(|value| TINT_PRESETS.contains(&value.as_str()))
}

/// Drops any per-column tint that isn't one of the frontend's known preset
/// values, mirroring `sanitize_tint` above. Applied on both load and save
/// (via `sanitize_file_config`) so a hand-edited or otherwise adversarial
/// `column_colors` map never reaches the frontend, which uses these values
/// directly in inline `style` attributes.
fn sanitize_column_colors(colors: HashMap<String, String>) -> HashMap<String, String> {
    colors
        .into_iter()
        .filter(|(_, color)| COLUMN_COLOR_PRESETS.contains(&color.as_str()))
        .collect()
}

/// Truncates the window-marker label to [`LABEL_MAX_LEN`] chars (by char, not
/// byte, so this can't split a multi-byte UTF-8 sequence).
fn sanitize_label(label: Option<String>) -> Option<String> {
    label.map(|s| s.chars().take(LABEL_MAX_LEN).collect())
}

/// Drops presets with a blank name or no columns, caps names at
/// [`LABEL_MAX_LEN`] chars, and keeps only the first preset of each name, so a
/// hand-edited file cannot give the UI two entries it cannot tell apart.
fn sanitize_column_presets(presets: Vec<ColumnPreset>) -> Vec<ColumnPreset> {
    let mut seen = std::collections::HashSet::new();
    presets
        .into_iter()
        .filter_map(|preset| {
            let name: String = preset.name.trim().chars().take(LABEL_MAX_LEN).collect();
            if name.is_empty() || preset.columns.is_empty() || !seen.insert(name.clone()) {
                return None;
            }
            Some(ColumnPreset {
                name,
                columns: preset.columns,
            })
        })
        .collect()
}

fn sanitize_file_config(mut config: FileConfig) -> FileConfig {
    config.tint = sanitize_tint(config.tint);
    config.label = sanitize_label(config.label);
    for view in config.tables.values_mut() {
        view.column_colors = sanitize_column_colors(std::mem::take(&mut view.column_colors));
        view.column_presets = sanitize_column_presets(std::mem::take(&mut view.column_presets));
    }
    config
}

fn config_dir() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("DBLITZ_SMOKE_DIR") {
        return PathBuf::from(dir).join("settings");
    }
    let base = dirs::config_dir().unwrap_or_else(|| {
        warn!("OS config directory unavailable, falling back to current working directory");
        PathBuf::from(".")
    });
    base.join("dblitz")
}

/// Writes `contents` to `path` atomically: write to a sibling temp file in the
/// same directory, then `fs::rename` it over the target. A rename within one
/// directory is a single filesystem-metadata operation, so a crash or power
/// loss mid-write can never leave `path` holding a torn/partial JSON file --
/// readers see either the old complete file or the new complete file, never
/// something in between. `fs::rename` replaces an existing destination on
/// both Windows (`MoveFileExW` + `MOVEFILE_REPLACE_EXISTING`) and Unix, so
/// this works whether or not `path` already exists.
///
/// The temp filename embeds the PID and a nanosecond timestamp so concurrent
/// writers (e.g. two dblitz windows saving at the same moment) don't clobber
/// each other's in-flight temp file. The final rename itself is still a
/// plain last-writer-wins race across processes -- that's the existing,
/// accepted, documented best-effort behavior for the unlocked
/// read-modify-write cycle; this helper only removes the "torn file" failure
/// mode, not the race.
fn atomic_write(path: &Path, contents: &str) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or_else(|| format!("config path {} has no parent directory", path.display()))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_name = format!(
        "{}.{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config"),
        std::process::id(),
        nanos
    );
    let tmp_path = dir.join(tmp_name);
    fs::write(&tmp_path, contents).map_err(|e| {
        // A failed write can still have created (and partially filled) the
        // temp file - a disk-full or quota error hits mid-write, not before
        // it. Returning without this cleanup stranded one uniquely-named
        // `.tmp` per attempt in the config dir, with nothing that ever
        // collects them. Same best-effort shape as the rename path below:
        // ignore a secondary failure so the original error is reported.
        let _ = fs::remove_file(&tmp_path);
        e.to_string()
    })?;
    fs::rename(&tmp_path, path).map_err(|e| {
        // Best-effort cleanup of the orphaned temp file; ignore a secondary
        // failure here so the original rename error is what gets reported.
        let _ = fs::remove_file(&tmp_path);
        format!(
            "failed to atomically replace {} via rename: {e}",
            path.display()
        )
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// App-level config (recent files, etc.) — separate from per-DB view config.
// The per-DB view config lives in one SHA-256-named file per database
// (<config_dir>/<hash>.json); the app config is a single shared
// <config_dir>/app.json.
// ─────────────────────────────────────────────────────────────────────────────

/// Every field is `#[serde(default)]` because [`ConfigStore::load_app_config`]
/// falls back to `AppConfig::default()` on *any* parse error — a field added
/// without a default would make every older `app.json` unparseable and silently
/// wipe the user's recent-files list.
///
/// `Default` is written by hand rather than derived: `check_for_updates_on_startup`
/// defaults to `true`, and a derived `Default` would give `false`. That would
/// diverge from the serde default, so a corrupt `app.json` would silently opt
/// the user out of update checks instead of leaving them on.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AppConfig {
    /// Most-recently-opened databases, most recent first. Capped at RECENT_FILES_MAX.
    #[serde(default)]
    pub recent_files: Vec<String>,
    /// Filesystem identities captured when a file was opened. Older configs contain only paths.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    recent_file_keys: HashMap<String, String>,
    /// Directory into which "Open in Excel" exports are written. `None` means
    /// use the application's temporary export directory.
    #[serde(default)]
    pub export_dir: Option<String>,
    /// Whether to check GitHub for a new release shortly after launch. On by
    /// default: an updater nobody opts into never reaches the users who most
    /// need it. The manual check in the toolbar's Settings dropdown works
    /// regardless of this flag.
    #[serde(default = "default_check_for_updates_on_startup")]
    pub check_for_updates_on_startup: bool,
    /// Version of the last build that ran. Written by Rust at startup, not by
    /// the frontend, so the UI can tell "we just updated" from "same build as
    /// before" and confirm the update landed. `None` on a first run.
    #[serde(default)]
    pub last_run_version: Option<String>,
}

fn default_check_for_updates_on_startup() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            recent_files: Vec::new(),
            recent_file_keys: HashMap::new(),
            export_dir: None,
            check_for_updates_on_startup: default_check_for_updates_on_startup(),
            last_run_version: None,
        }
    }
}

/// Public struct for the enriched recents list (path + window marker).
/// `rename_all = "camelCase"` is a no-op today (all fields are single words)
/// but locks in the JS-side field names so adding e.g. `last_opened` later
/// won't silently rename the serialized key.
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RecentFile {
    pub path: String,
    pub tint: Option<String>,
    pub label: Option<String>,
}

/// Normalize a path so two spellings of the same file collapse to one key.
///
/// Existing Windows paths use the filesystem's spelling. The lexical fallback
/// folds case one character at a time when the file is unavailable.
/// Unix paths keep their original bytes.
fn normalize_path_key(p: &str, windows_semantics: bool) -> String {
    if windows_semantics {
        // Ask the filesystem for the actual spelling. Unicode lowercase can
        // expand one character into two and merge distinct Windows files.
        #[cfg(windows)]
        if let Ok(path) = fs::canonicalize(p) {
            return format!("winpath:{}", path.to_string_lossy());
        }
        p.chars()
            .map(|ch| {
                if ch == '\\' {
                    return '/';
                }
                let mut lower = ch.to_lowercase();
                let first = lower.next().unwrap_or(ch);
                if lower.next().is_none() {
                    first
                } else {
                    ch
                }
            })
            .collect()
    } else {
        p.to_string()
    }
}

/// Normalize a path for case-insensitive dedup on Windows. On Unix, paths are
/// case-sensitive so the original is returned.
pub(crate) fn normalize_for_dedup(p: &str) -> String {
    normalize_path_key(p, cfg!(windows))
}

/// All config I/O, rooted at one base directory. Every operation is a method on
/// the store so it can be exercised against any root: production uses
/// [`ConfigStore::os_default`] (the real `<os-config-dir>/dblitz`), while unit
/// tests build one over a `tempfile::TempDir` and never touch the user's real
/// `~/.config/dblitz`. Carrying the base dir as state is exactly why this is a
/// store rather than a set of free functions that hardcode the OS dir — the
/// whole surface becomes testable by swapping one field. The public no-arg
/// wrappers below (the Tauri-command-facing API) delegate to the OS-default
/// store.
pub struct ConfigStore {
    dir: PathBuf,
    /// Whether per-database config keys treat paths the Windows way. Mirrors
    /// the host by default; tests set it explicitly (see `normalize_path_key`).
    windows_path_semantics: bool,
}

impl ConfigStore {
    /// Store rooted at an explicit directory. Used by tests with a `TempDir`.
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            windows_path_semantics: cfg!(windows),
        }
    }

    /// Production store: rooted at the real OS config directory.
    pub fn os_default() -> Self {
        Self::new(config_dir())
    }

    /// Where this database's view config lives.
    ///
    /// Keyed off the NORMALIZED path, so on Windows one file has one config no
    /// matter which spelling opened it. Keying off the raw string gave
    /// `C:\\Users\\Alice\\x.db` and `c:/users/alice/x.db` two separate config
    /// files: the user set a tint and column widths, opened the same file from
    /// a shortcut that spelled the path differently, and got defaults back -
    /// with the settings they had made still on disk under the other key, so
    /// nothing looked broken enough to report. The recents list has always
    /// deduped this way (`normalize_for_dedup`); only the config key did not.
    ///
    /// The path is a lookup key and never a destination: it is hashed, and the
    /// result is a 16-hex-character filename inside `self.dir`, so no value of
    /// `db_path` - traversal, absolute, empty - can direct a write anywhere
    /// else. `config_path_for_db_stays_inside_the_config_dir` pins that.
    #[cfg(test)]
    fn config_path_for_db(&self, db_path: &str) -> PathBuf {
        self.hashed_path(&normalize_path_key(db_path, self.windows_path_semantics))
    }

    /// The pre-normalization key: the hash of the raw path, which is where
    /// every config written before that change still is. Read from when the
    /// normalized key has no file yet, so an upgrade does not silently reset
    /// everyone's saved views; the next save writes the normalized key and
    /// removes this one.
    fn legacy_config_path_for_db(&self, db_path: &str) -> PathBuf {
        self.hashed_path(db_path)
    }

    fn hashed_path(&self, key: &str) -> PathBuf {
        let mut hasher = Sha256::new();
        hasher.update(key.as_bytes());
        let hash = hex::encode(hasher.finalize());
        self.dir.join(format!("{}.json", &hash[..16]))
    }

    pub fn load_config_with_identity(
        &self,
        db_path: &str,
        identity: &str,
    ) -> Result<FileConfig, String> {
        let path = self.hashed_path(identity);
        if let Some(config) = self.read_config_file(&path)? {
            return Ok(config);
        }
        // Prefer the most recently used legacy format. A folded key can
        // belong to two distinct files, so retain it for the other owner.
        if self.windows_path_semantics {
            let folded = self.hashed_path(&db_path.replace('\\', "/").to_lowercase());
            if folded != path {
                if let Some(config) = self.read_config_file(&folded)? {
                    return Ok(config);
                }
            }
        }
        let legacy = self.legacy_config_path_for_db(db_path);
        if legacy != path {
            if let Some(config) = self.read_config_file(&legacy)? {
                return Ok(config);
            }
        }
        Ok(FileConfig::default())
    }

    /// Missing or corrupt JSON falls back to the previous key. An I/O error
    /// must stop an active load before autosave can replace an intact file.
    fn read_config_file(&self, path: &Path) -> Result<Option<FileConfig>, String> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("Reading view settings {}: {e}", path.display())),
        };
        match serde_json::from_slice(&bytes) {
            Ok(config) => Ok(Some(sanitize_file_config(config))),
            Err(e) => {
                warn!(path = %path.display(), error = %e, "Config file corrupted, using defaults");
                Ok(None)
            }
        }
    }

    pub fn save_config_with_identity(
        &self,
        db_path: &str,
        identity: &str,
        config: &FileConfig,
    ) -> Result<(), String> {
        fs::create_dir_all(&self.dir).str_err()?;
        let path = self.hashed_path(identity);
        let json = serde_json::to_string_pretty(&sanitize_file_config(config.clone())).str_err()?;
        atomic_write(&path, &json)?;
        // Migration completes here: the value now lives under the normalized
        // key, so the raw-path file is stale and would only be read again if
        // the normalized one were lost. Best-effort - a failed removal leaves a
        // harmless orphan, and reporting it would fail a save that succeeded.
        let legacy = self.legacy_config_path_for_db(db_path);
        let shared_legacy =
            self.windows_path_semantics && db_path == db_path.replace('\\', "/").to_lowercase();
        if legacy != path && !shared_legacy && legacy.exists() {
            if let Err(e) = fs::remove_file(&legacy) {
                warn!(path = %legacy.display(), error = %e, "Failed to remove the pre-normalization config file");
            }
        }
        info!(path = %path.display(), "Saved view config");
        Ok(())
    }

    fn app_config_path(&self) -> PathBuf {
        self.dir.join("app.json")
    }

    // A read-only caller may use defaults during an I/O failure. A writer
    // must not replace an intact app.json with those defaults.
    fn read_app_config(&self) -> Result<AppConfig, String> {
        let path = self.app_config_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(AppConfig::default()),
            Err(e) => return Err(format!("Reading {}: {e}", path.display())),
        };
        Ok(serde_json::from_str(&text).unwrap_or_else(|e| {
            warn!(path = %path.display(), error = %e, "App config corrupted, using defaults");
            AppConfig::default()
        }))
    }

    fn load_app_config(&self) -> AppConfig {
        self.read_app_config().unwrap_or_else(|e| {
            warn!(error = %e, "Failed to read app config");
            AppConfig::default()
        })
    }

    fn save_app_config(&self, config: &AppConfig) -> Result<(), String> {
        fs::create_dir_all(&self.dir).str_err()?;
        let path = self.app_config_path();
        let json = serde_json::to_string_pretty(config).str_err()?;
        atomic_write(&path, &json)
    }

    /// Push a path to the front of the recent-files list. Dedupes against any
    /// existing entry (case-insensitive on Windows) and caps the list length.
    /// Failures are logged but not propagated — recents are best-effort.
    pub fn push_recent_file(&self, path: &str) {
        let mut config = match self.read_app_config() {
            Ok(config) => config,
            Err(e) => {
                warn!(error = %e, "Skipping recent file update");
                return;
            }
        };
        let normalized = normalize_for_dedup(path);
        let spelling = path.replace('\\', "/").to_lowercase();
        config.recent_files.retain(|p| {
            if p == path {
                return false;
            }
            if let Some(key) = config.recent_file_keys.get(p) {
                return key != &normalized;
            }
            // Pre-upgrade entries have no identity. Resolve only a candidate
            // with the same spelling, never an unrelated (possibly offline) share.
            !(cfg!(windows)
                && p.replace('\\', "/").to_lowercase() == spelling
                && normalize_for_dedup(p) == normalized)
        });
        config.recent_files.insert(0, path.to_string());
        config.recent_files.truncate(RECENT_FILES_MAX);
        config
            .recent_file_keys
            .retain(|p, _| config.recent_files.contains(p));
        config.recent_file_keys.insert(path.to_owned(), normalized);
        if let Err(e) = self.save_app_config(&config) {
            warn!(error = %e, "Failed to save recent files");
        }
    }

    /// Returns the recent-files list, lazily filtering out paths that no longer
    /// exist on disk. Stale entries stay in the saved config until the next push.
    pub fn get_recent_files(&self) -> Vec<String> {
        self.load_app_config()
            .recent_files
            .into_iter()
            // Defensive cap on the read path: enforces the contract even if
            // `app.json` was hand-edited to contain more than RECENT_FILES_MAX
            // entries. Take BEFORE filter so the cap applies to storage order,
            // not to the post-filter (existing-only) list.
            .take(RECENT_FILES_MAX)
            .filter(|p| std::path::Path::new(p).exists())
            .collect()
    }

    /// Wipe the recent-files list.
    pub fn clear_recent_files(&self) -> Result<(), String> {
        let mut config = self.read_app_config()?;
        config.recent_files.clear();
        config.recent_file_keys.clear();
        self.save_app_config(&config)
    }

    /// Returns the configured folder, or `None` for the temporary export directory.
    pub fn get_export_dir(&self) -> Option<String> {
        self.load_app_config().export_dir
    }

    /// Persist the Excel-export directory. Pass `None` (or a blank string) to
    /// clear it back to the temp-dir default.
    pub fn set_export_dir(&self, export_dir: Option<String>) -> Result<(), String> {
        let mut config = self.read_app_config()?;
        // Treat blank/whitespace as "unset" so the UI can clear back to the
        // default by sending an empty string without a separate command.
        config.export_dir = export_dir.filter(|s| !s.trim().is_empty());
        self.save_app_config(&config)
    }

    /// Resolve the directory exports should be written to. Returns the
    /// configured directory when it is set and currently exists as a directory;
    /// otherwise falls back to the temporary export directory. This keeps "Open in
    /// Excel" working if the chosen folder was deleted, renamed, or lives on an
    /// unmounted drive.
    pub fn resolve_export_dir(&self) -> Result<PathBuf, String> {
        if let Some(dir) = self.get_export_dir() {
            let path = PathBuf::from(&dir);
            if path.is_dir() {
                return Ok(path);
            }
            warn!(dir = %dir, "Configured export directory missing, using temp dir");
        }
        match dirs::cache_dir() {
            Some(cache) => crate::db::temporary_export_dir(&cache),
            None => Ok(std::env::temp_dir()), // No per-user cache: write only, without cleanup.
        }
    }

    /// Whether the startup update check is enabled (default `true`).
    pub fn get_check_for_updates_on_startup(&self) -> bool {
        self.load_app_config().check_for_updates_on_startup
    }

    /// Persist the startup-update-check opt-out.
    pub fn set_check_for_updates_on_startup(&self, enabled: bool) -> Result<(), String> {
        let mut config = self.read_app_config()?;
        config.check_for_updates_on_startup = enabled;
        self.save_app_config(&config)
    }

    /// Records `version` as the build that ran, returning the version it
    /// replaced. A `Some(previous)` differing from `version` means the app was
    /// updated since the last launch, which is what drives the one-time
    /// "updated to vX" notice. A first run returns `None`, so callers can tell
    /// a fresh install from an upgrade and stay quiet on the former.
    ///
    /// Must be called exactly once per launch, before anything else can read
    /// the value back — the write is what makes the *next* launch's answer
    /// correct, and it destroys this launch's answer in the process. That is
    /// why the result is cached in app state (see `lib.rs`) instead of being
    /// re-read on demand.
    pub fn record_run_version(&self, version: &str) -> Result<Option<String>, String> {
        let mut config = self.read_app_config()?;
        let previous = config.last_run_version.clone();
        if previous.as_deref() == Some(version) {
            // Unchanged: skip the write so an ordinary relaunch doesn't rewrite
            // app.json for nothing.
            return Ok(previous);
        }
        config.last_run_version = Some(version.to_string());
        self.save_app_config(&config)?;
        Ok(previous)
    }

    /// Same as [`ConfigStore::get_recent_files`], but also reads each file's
    /// per-DB config to attach the window marker (tint + label) so the recents
    /// dropdown can render them. Missing/corrupt per-DB configs silently yield
    /// `None` for both fields — a visible tint is a nice-to-have, not a
    /// correctness concern.
    pub fn get_recent_files_enriched(&self) -> Vec<RecentFile> {
        self.get_recent_files()
            .into_iter()
            .map(|path| {
                let cfg = self
                    .load_config_with_identity(
                        &path,
                        &normalize_path_key(&path, self.windows_path_semantics),
                    )
                    .unwrap_or_else(|error| {
                        warn!(%error, "Could not read recent file settings");
                        FileConfig::default()
                    });
                RecentFile {
                    path,
                    tint: cfg.tint,
                    label: cfg.label,
                }
            })
            .collect()
    }
}

// Thin Tauri-command-facing wrappers over the OS-default store. Their
// signatures are the app's stable config API (called from commands.rs);
// they exist only to bind the OS config dir so callers don't have to.

pub fn load_config(db_path: &str, identity: &str) -> Result<FileConfig, String> {
    ConfigStore::os_default().load_config_with_identity(db_path, identity)
}

pub fn save_config(db_path: &str, identity: &str, config: &FileConfig) -> Result<(), String> {
    ConfigStore::os_default().save_config_with_identity(db_path, identity, config)
}

pub fn push_recent_file(path: &str) {
    ConfigStore::os_default().push_recent_file(path);
}

pub fn clear_recent_files() -> Result<(), String> {
    ConfigStore::os_default().clear_recent_files()
}

pub fn get_export_dir() -> Option<String> {
    ConfigStore::os_default().get_export_dir()
}

pub fn set_export_dir(export_dir: Option<String>) -> Result<(), String> {
    ConfigStore::os_default().set_export_dir(export_dir)
}

pub fn resolve_export_dir() -> Result<PathBuf, String> {
    ConfigStore::os_default().resolve_export_dir()
}

pub fn get_recent_files_enriched() -> Vec<RecentFile> {
    ConfigStore::os_default().get_recent_files_enriched()
}

pub fn get_check_for_updates_on_startup() -> bool {
    ConfigStore::os_default().get_check_for_updates_on_startup()
}

pub fn set_check_for_updates_on_startup(enabled: bool) -> Result<(), String> {
    ConfigStore::os_default().set_check_for_updates_on_startup(enabled)
}

pub fn record_run_version(version: &str) -> Result<Option<String>, String> {
    ConfigStore::os_default().record_run_version(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    #[cfg(windows)]
    fn normalize_for_dedup_is_case_insensitive_on_windows() {
        // Same path written two different ways: backslashes vs slashes,
        // mixed case vs lowercase. Both must collapse to the same key.
        let a = normalize_for_dedup("C:\\Users\\Alice\\foo.db");
        let b = normalize_for_dedup("c:/users/alice/foo.db");
        assert_eq!(a, b, "Windows dedup must be case- and slash-insensitive");
    }

    #[test]
    fn push_recent_file_dedupes_existing_entry() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        store.push_recent_file("c:/foo/a.db");
        // Same path again with different casing.
        store.push_recent_file("C:/Foo/A.db");
        let config = store.load_app_config();
        if cfg!(windows) {
            // Windows: dedup applies, only the most-recent casing survives.
            assert_eq!(config.recent_files.len(), 1);
            assert_eq!(config.recent_files[0], "C:/Foo/A.db");
        } else {
            // Unix: case-sensitive, both entries kept, most-recent first.
            assert_eq!(config.recent_files.len(), 2);
            assert_eq!(config.recent_files[0], "C:/Foo/A.db");
            assert_eq!(config.recent_files[1], "c:/foo/a.db");
        }
    }

    #[cfg(windows)]
    #[test]
    fn pre_upgrade_recents_match_existing_unicode_case_variants() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_owned());
        let path = dir.path().join("Å.db");
        std::fs::write(&path, b"").unwrap();
        let alias = dir.path().join("å.db");
        let same_file = alias.is_file();
        let legacy = AppConfig {
            recent_files: vec![alias.to_str().unwrap().to_owned()],
            ..AppConfig::default()
        };
        store.save_app_config(&legacy).unwrap();
        store.push_recent_file(path.to_str().unwrap());
        let recent = store.load_app_config().recent_files;
        assert_eq!(recent[0], path.to_str().unwrap());
        if same_file {
            assert_eq!(recent.len(), 1);
        } else {
            assert_eq!(recent[1..], [alias.to_str().unwrap()]);
        }
    }

    #[test]
    fn recent_files_deduplicate_using_the_key_saved_at_open() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_owned());
        let path = dir.path().join("local.db");
        std::fs::write(&path, b"").unwrap();
        let path = path.to_str().unwrap();
        let alias = "unavailable-alias.db".to_owned();
        let config = AppConfig {
            recent_files: vec![alias.clone(), "old.db".to_owned()],
            recent_file_keys: HashMap::from([(alias, normalize_for_dedup(path))]),
            ..AppConfig::default()
        };
        store.save_app_config(&config).unwrap();
        store.push_recent_file(path);
        let saved = store.load_app_config();
        assert_eq!(saved.recent_files, [path, "old.db"]);
        assert_eq!(saved.recent_file_keys.len(), 1);
    }

    #[test]
    fn push_recent_file_truncates_at_max() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        for i in 0..15 {
            store.push_recent_file(&format!("/tmp/file{i}.db"));
        }
        let config = store.load_app_config();
        assert_eq!(config.recent_files.len(), RECENT_FILES_MAX);
        // Most-recently-pushed entry sits at the front of the list.
        assert_eq!(config.recent_files[0], "/tmp/file14.db");
        // Pushes 0..=4 dropped off the tail, push 5 is now the oldest.
        assert_eq!(config.recent_files[RECENT_FILES_MAX - 1], "/tmp/file5.db");
    }

    #[test]
    fn get_recent_files_filters_missing_paths_lazily() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        let file_a = dir.path().join("a.db");
        let file_b = dir.path().join("b.db");
        std::fs::write(&file_a, b"").unwrap();
        std::fs::write(&file_b, b"").unwrap();
        store.push_recent_file(file_a.to_str().unwrap());
        store.push_recent_file(file_b.to_str().unwrap());
        // Delete one file out from under the recents list.
        std::fs::remove_file(&file_a).unwrap();
        // Read path filters dead entries — should only see B.
        let visible = store.get_recent_files();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0], file_b.to_str().unwrap());
        // But the saved file still contains both — filtering is lazy and
        // non-destructive, so a temporarily-unmounted drive doesn't wipe
        // the user's history.
        let saved = store.load_app_config();
        assert_eq!(saved.recent_files.len(), 2);
    }

    #[test]
    fn clear_recent_files_wipes_list() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        store.push_recent_file("/tmp/a.db");
        store.push_recent_file("/tmp/b.db");
        store.clear_recent_files().unwrap();
        let config = store.load_app_config();
        assert!(config.recent_files.is_empty());
        assert!(config.recent_file_keys.is_empty());
    }

    #[test]
    fn get_recent_files_caps_at_max_even_if_storage_overflows() {
        let dir = TempDir::new().unwrap();
        // Hand-craft a config with more than RECENT_FILES_MAX entries to
        // simulate someone editing app.json directly. All paths point at
        // a real file so the existence filter doesn't drop them.
        let store = ConfigStore::new(dir.path().to_path_buf());
        let real = dir.path().join("real.db");
        std::fs::write(&real, b"").unwrap();
        let real_str = real.to_str().unwrap().to_string();
        let bloated = AppConfig {
            recent_files: (0..50).map(|_| real_str.clone()).collect(),
            ..AppConfig::default()
        };
        store.save_app_config(&bloated).unwrap();
        // Read path must enforce the cap even though storage overflowed.
        let visible = store.get_recent_files();
        assert_eq!(visible.len(), RECENT_FILES_MAX);
    }

    #[test]
    fn export_dir_round_trips_and_clears() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        // Default is unset.
        assert_eq!(store.get_export_dir(), None);
        // Set, then read back.
        store
            .set_export_dir(Some("C:/Exports".to_string()))
            .unwrap();
        assert_eq!(store.get_export_dir(), Some("C:/Exports".to_string()));
        // Blank string clears it back to the default.
        store.set_export_dir(Some("   ".to_string())).unwrap();
        assert_eq!(store.get_export_dir(), None);
        // Explicit None also clears.
        store
            .set_export_dir(Some("C:/Exports".to_string()))
            .unwrap();
        store.set_export_dir(None).unwrap();
        assert_eq!(store.get_export_dir(), None);
    }

    #[test]
    fn export_dir_does_not_disturb_recent_files() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        store.push_recent_file("/tmp/a.db");
        store
            .set_export_dir(Some("/tmp/exports".to_string()))
            .unwrap();
        let config = store.load_app_config();
        assert_eq!(config.recent_files, vec!["/tmp/a.db".to_string()]);
        assert_eq!(config.export_dir, Some("/tmp/exports".to_string()));
    }

    #[test]
    fn startup_update_check_defaults_on_and_round_trips() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        // Default is on — an updater nobody opts into never reaches anyone.
        assert!(store.get_check_for_updates_on_startup());
        store.set_check_for_updates_on_startup(false).unwrap();
        assert!(!store.get_check_for_updates_on_startup());
        store.set_check_for_updates_on_startup(true).unwrap();
        assert!(store.get_check_for_updates_on_startup());
    }

    #[test]
    fn app_config_default_matches_its_serde_default() {
        // The load path falls back to `AppConfig::default()` on a parse error
        // while a *successful* parse of an older file uses the serde defaults.
        // If those two disagreed, a corrupt app.json would silently flip the
        // user's update-check preference. This is what a derived `Default`
        // would have broken.
        let from_empty_json: AppConfig = serde_json::from_str("{}").unwrap();
        let from_default = AppConfig::default();
        assert_eq!(
            from_empty_json.check_for_updates_on_startup,
            from_default.check_for_updates_on_startup
        );
        assert!(from_default.check_for_updates_on_startup);
    }

    #[test]
    fn pre_updater_app_config_still_parses_and_keeps_recents() {
        // Exactly what an app.json written before the updater shipped looks
        // like. Parsing must succeed: the fallback path would wipe recents.
        let legacy = r#"{"recent_files":["/tmp/a.db"],"export_dir":null}"#;
        let config: AppConfig = serde_json::from_str(legacy).unwrap();
        assert_eq!(config.recent_files, vec!["/tmp/a.db".to_string()]);
        assert!(config.check_for_updates_on_startup);
        assert_eq!(config.last_run_version, None);
    }

    #[test]
    fn unreadable_app_config_is_never_overwritten() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        let path = store.app_config_path();
        // Invalid UTF-8 produces a deterministic read_to_string I/O error even as root.
        fs::write(&path, [0xff]).unwrap();
        assert!(store.record_run_version("26.7.6").is_err());
        assert!(store.clear_recent_files().is_err());
        assert!(store.set_export_dir(None).is_err());
        assert!(store.set_check_for_updates_on_startup(false).is_err());
        store.push_recent_file("example.db");
        assert_eq!(fs::read(path).unwrap(), [0xff]);
    }

    #[test]
    fn record_run_version_reports_none_on_first_run() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        assert_eq!(store.record_run_version("26.7.6").unwrap(), None);
        // ...and persists it for the next launch to compare against.
        assert_eq!(
            store.load_app_config().last_run_version.as_deref(),
            Some("26.7.6")
        );
    }

    #[test]
    fn record_run_version_reports_the_version_it_replaced() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        store.record_run_version("26.7.5").unwrap();
        assert_eq!(
            store.record_run_version("26.7.6").unwrap().as_deref(),
            Some("26.7.5")
        );
    }

    #[test]
    fn record_run_version_is_a_no_op_on_an_unchanged_relaunch() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        store.record_run_version("26.7.6").unwrap();

        // Detect a rewrite by content rather than mtime: filesystem timestamp
        // resolution is coarse enough that two writes microseconds apart can
        // compare equal. Serde drops unknown keys on deserialize and does not
        // re-emit them, so this marker survives if and only if nothing saved.
        let path = store.app_config_path();
        let marked =
            fs::read_to_string(&path)
                .unwrap()
                .replacen('{', "{\n  \"__marker\": true,", 1);
        fs::write(&path, &marked).unwrap();

        // Same version again: reports itself, and must not rewrite the file.
        assert_eq!(
            store.record_run_version("26.7.6").unwrap().as_deref(),
            Some("26.7.6")
        );
        assert!(
            fs::read_to_string(&path).unwrap().contains("__marker"),
            "an unchanged relaunch must not rewrite app.json"
        );
    }

    #[test]
    fn record_run_version_does_not_disturb_other_app_config() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        store.push_recent_file("/tmp/a.db");
        store
            .set_export_dir(Some("/tmp/exports".to_string()))
            .unwrap();
        store.set_check_for_updates_on_startup(false).unwrap();
        store.record_run_version("26.7.6").unwrap();

        let config = store.load_app_config();
        assert_eq!(config.recent_files, vec!["/tmp/a.db".to_string()]);
        assert_eq!(config.export_dir, Some("/tmp/exports".to_string()));
        assert!(!config.check_for_updates_on_startup);
    }

    #[test]
    fn sanitize_file_config_drops_unknown_tint() {
        let config = FileConfig {
            tint: Some("background: red".to_string()),
            ..FileConfig::default()
        };

        assert_eq!(sanitize_file_config(config).tint, None);
    }

    #[test]
    fn sanitize_file_config_keeps_preset_tint() {
        let config = FileConfig {
            tint: Some("#3080d0".to_string()),
            ..FileConfig::default()
        };

        assert_eq!(
            sanitize_file_config(config).tint.as_deref(),
            Some("#3080d0")
        );
    }

    #[test]
    fn tint_presets_match_frontend_toolbar_utils() {
        let frontend = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/lib/components/toolbarUtils.ts"),
        )
        .unwrap();
        let frontend_values: Vec<String> = frontend
            .lines()
            .filter_map(|line| {
                let value = line.split_once("value: \"")?.1.split_once('"')?.0;
                Some(value.to_string())
            })
            .collect();
        assert_eq!(
            TINT_PRESETS,
            frontend_values
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn column_color_presets_match_frontend_column_view() {
        // Deliberately does NOT edit columnView.ts -- just parses it as data,
        // the same lockstep pattern as `tint_presets_match_frontend_toolbar_utils`
        // above. Order doesn't matter here (unlike TINT_PRESETS, which drives an
        // ordered dropdown), so compare as sorted/deduped sets.
        let frontend = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/lib/components/columnView.ts"),
        )
        .unwrap();
        let hex_re = regex::Regex::new(r"#[0-9a-fA-F]{6}").unwrap();
        let mut frontend_values: Vec<String> = hex_re
            .find_iter(&frontend)
            .map(|m| m.as_str().to_string())
            .collect();
        frontend_values.sort();
        frontend_values.dedup();

        let mut expected: Vec<String> =
            COLUMN_COLOR_PRESETS.iter().map(|s| s.to_string()).collect();
        expected.sort();
        expected.dedup();

        assert_eq!(
            expected, frontend_values,
            "COLUMN_COLOR_PRESETS in config.rs must match colorPresetsForTheme in columnView.ts"
        );
    }

    #[test]
    fn sanitize_file_config_drops_unknown_column_colors() {
        let mut view = ViewConfig::default();
        view.column_colors
            .insert("good".to_string(), "#fde8e8".to_string());
        view.column_colors
            .insert("bad".to_string(), "javascript:alert(1)".to_string());
        let mut config = FileConfig::default();
        config.tables.insert("t".to_string(), view);

        let sanitized = sanitize_file_config(config);
        let colors = &sanitized.tables["t"].column_colors;
        assert_eq!(colors.len(), 1);
        assert_eq!(colors.get("good"), Some(&"#fde8e8".to_string()));
    }

    fn preset(name: &str, columns: &[&str]) -> ColumnPreset {
        ColumnPreset {
            name: name.to_string(),
            columns: columns.iter().map(|c| c.to_string()).collect(),
        }
    }

    #[test]
    fn sanitize_file_config_cleans_column_presets() {
        let view = ViewConfig {
            column_presets: vec![
                preset("  Pricing  ", &["price", "currency"]),
                preset("   ", &["a"]),
                preset("Empty", &[]),
                preset("Pricing", &["other"]),
                preset(&"x".repeat(LABEL_MAX_LEN + 10), &["a"]),
            ],
            ..ViewConfig::default()
        };
        let mut config = FileConfig::default();
        config.tables.insert("t".to_string(), view);

        let presets = &sanitize_file_config(config).tables["t"].column_presets;

        assert_eq!(presets.len(), 2, "{presets:?}");
        assert_eq!(presets[0], preset("Pricing", &["price", "currency"]));
        assert_eq!(presets[1].name.chars().count(), LABEL_MAX_LEN);
    }

    #[test]
    fn view_config_without_column_presets_still_parses() {
        // A config written before presets existed has no `column_presets` key.
        let json = r#"{"tables":{"t":{"hidden_columns":["a"],"column_colors":{},
            "sort_column":null,"sort_asc":true}}}"#;
        let config: FileConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.tables["t"].hidden_columns, vec!["a".to_string()]);
        assert!(config.tables["t"].column_presets.is_empty());
    }

    #[test]
    fn sanitize_file_config_caps_label_length() {
        let long_label = "x".repeat(200);
        let config = FileConfig {
            label: Some(long_label),
            ..FileConfig::default()
        };

        let sanitized = sanitize_file_config(config);
        assert_eq!(sanitized.label.unwrap().chars().count(), LABEL_MAX_LEN);
    }

    #[test]
    fn sanitize_file_config_keeps_short_label() {
        let config = FileConfig {
            label: Some("PROD".to_string()),
            ..FileConfig::default()
        };

        assert_eq!(sanitize_file_config(config).label.as_deref(), Some("PROD"));
    }

    // Most store tests use a stable path throughout. The ownership tests below
    // pass the identity separately to exercise a path that changes targets.
    impl ConfigStore {
        fn load_config(&self, db_path: &str) -> FileConfig {
            let identity = normalize_path_key(db_path, self.windows_path_semantics);
            self.load_config_with_identity(db_path, &identity).unwrap()
        }

        fn save_config(&self, db_path: &str, config: &FileConfig) -> Result<(), String> {
            let identity = normalize_path_key(db_path, self.windows_path_semantics);
            self.save_config_with_identity(db_path, &identity, config)
        }
    }

    #[test]
    fn view_config_round_trips() {
        let dir = TempDir::new().unwrap();
        let db_path = "C:/data/prod.db";

        let mut view = ViewConfig::default();
        view.column_widths.insert("id".to_string(), 120);
        view.hidden_columns.push("internal_notes".to_string());
        view.column_colors
            .insert("id".to_string(), "#fde8e8".to_string());
        view.pinned_filters.insert(
            "id".to_string(),
            PinnedFilter {
                value: "42".to_string(),
                is_regex: false,
            },
        );
        view.column_presets
            .push(preset("Pricing", &["price", "id"]));
        let mut config = FileConfig {
            tint: Some("#3080d0".to_string()),
            label: Some("PROD".to_string()),
            ..FileConfig::default()
        };
        config.tables.insert("orders".to_string(), view);

        let store = ConfigStore::new(dir.path().to_path_buf());
        store.save_config(db_path, &config).unwrap();
        let loaded = store.load_config(db_path);

        assert_eq!(loaded, config);
    }

    #[test]
    fn corrupt_view_config_yields_defaults() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        let db_path = "C:/data/corrupt.db";
        fs::create_dir_all(dir.path()).unwrap();
        let path = store.config_path_for_db(db_path);
        fs::write(&path, "{bad json").unwrap();

        // Must not panic, and must fall back to defaults rather than
        // propagating the parse error.
        let loaded = store.load_config(db_path);
        assert_eq!(loaded, FileConfig::default());
    }

    #[test]
    fn saving_through_an_alias_keeps_the_identity_of_the_original_session() {
        let root = TempDir::new().unwrap();
        let store = ConfigStore::new(root.path().join("settings"));
        let original = "target-A";
        let replacement = "target-B";
        let alias = "current/demo.db";
        let config = |label: &str| FileConfig {
            label: Some(label.into()),
            ..Default::default()
        };
        store
            .save_config_with_identity(alias, replacement, &config("B"))
            .unwrap();
        store
            .save_config_with_identity(alias, original, &config("edited A"))
            .unwrap();
        assert_eq!(
            store.load_config_with_identity(alias, replacement).unwrap(),
            config("B")
        );
        assert_eq!(
            store.load_config_with_identity(alias, original).unwrap(),
            config("edited A")
        );
    }

    #[cfg(windows)]
    #[test]
    fn an_unreadable_active_config_does_not_return_defaults() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = TempDir::new().unwrap();
        let store = ConfigStore::new(root.path().into());
        let saved = FileConfig {
            label: Some("saved".into()),
            ..Default::default()
        };
        store
            .save_config_with_identity("file.db", "id", &saved)
            .unwrap();
        let path = store.hashed_path("id");
        let before = fs::read(&path).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(store
            .load_config_with_identity("file.db", "id")
            .unwrap_err()
            .contains("Reading view settings"));
        drop(lock);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            store.load_config_with_identity("file.db", "id").unwrap(),
            saved
        );
    }

    #[test]
    fn config_path_for_db_uses_16_char_sha256_hex_filename() {
        // Pins the hashing scheme: sha256("test.db") truncated to its first
        // 16 hex chars, `.json` extension. Expected hash independently
        // verified via .NET's SHA256 outside this test.
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        let path = store.config_path_for_db("test.db");
        assert_eq!(path, dir.path().join("aec6124094934e4c.json"));
    }

    #[test]
    fn save_config_leaves_no_temp_files_behind() {
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());
        let db_path = "C:/data/atomic.db";
        // Save twice to exercise both the create and the atomic-replace path.
        store.save_config(db_path, &FileConfig::default()).unwrap();
        store.save_config(db_path, &FileConfig::default()).unwrap();

        let entries: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(
            entries.len(),
            1,
            "expected exactly one surviving config file, found: {entries:?}"
        );
        assert!(entries[0].ends_with(".json"));
    }

    #[test]
    fn save_config_keys_strictly_off_the_db_path_it_is_given() {
        // `save_view_config` takes the database path from the request rather
        // than from whatever is currently open, so this is the property that
        // makes that safe: the path is a lookup key, and one database's config
        // cannot reach another's file. A save for A that lands while B is open
        // therefore updates A and leaves B exactly as it was.
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());

        let for_a = FileConfig {
            label: Some("A".to_string()),
            ..Default::default()
        };
        let for_b = FileConfig {
            label: Some("B".to_string()),
            ..Default::default()
        };

        store.save_config("/data/a.db", &for_a).unwrap();
        store.save_config("/data/b.db", &for_b).unwrap();
        // Out-of-session save for A, exactly as the queue can deliver it.
        let for_a_later = FileConfig {
            label: Some("A-later".to_string()),
            ..Default::default()
        };
        store.save_config("/data/a.db", &for_a_later).unwrap();

        assert_eq!(
            store.load_config("/data/a.db").label.as_deref(),
            Some("A-later")
        );
        assert_eq!(store.load_config("/data/b.db").label.as_deref(), Some("B"));
    }

    /// A store that keys config files the way a Windows host would, so the
    /// case-folding behaviour is exercised on every platform's `cargo test`
    /// rather than only on the one machine that could run it.
    fn windows_store(dir: &TempDir) -> ConfigStore {
        ConfigStore {
            dir: dir.path().to_path_buf(),
            windows_path_semantics: true,
        }
    }

    #[test]
    fn view_config_key_folds_windows_path_spellings_together() {
        // The defect: one database, two config files. The user set a tint and
        // column widths, reopened the same file through a shortcut that spelled
        // the path differently, and got defaults - with their settings still on
        // disk under the other key.
        let dir = TempDir::new().unwrap();
        let store = windows_store(&dir);
        let config = FileConfig {
            label: Some("PROD".to_string()),
            ..FileConfig::default()
        };

        store
            .save_config(r"C:\Users\Alice\inventory.db", &config)
            .unwrap();

        assert_eq!(
            store
                .load_config("c:/users/alice/inventory.db")
                .label
                .as_deref(),
            Some("PROD"),
            "the same file spelled differently must resolve to the same config"
        );
        assert_eq!(
            store.config_path_for_db(r"C:\Users\Alice\inventory.db"),
            store.config_path_for_db("c:/users/alice/inventory.db")
        );
    }

    #[test]
    #[cfg(windows)]
    fn distinct_unicode_files_keep_separate_configs_and_recents_keys() {
        let root = TempDir::new().unwrap();
        let store = ConfigStore::new(root.path().join("settings"));
        let a = root.path().join("\u{130}.db");
        let b = root.path().join("i\u{307}.db");
        fs::File::create_new(&a).unwrap();
        fs::File::create_new(&b).unwrap();
        let a = a.to_str().unwrap();
        let b = b.to_str().unwrap();
        assert_ne!(normalize_for_dedup(a), normalize_for_dedup(b));
        assert_eq!(
            normalize_for_dedup(a),
            normalize_for_dedup(&a.replace(".db", ".DB"))
        );
        fs::create_dir_all(&store.dir).unwrap();
        let prior = store.hashed_path(&a.replace('\\', "/").to_lowercase());
        let mut config = FileConfig {
            label: Some("legacy".into()),
            ..FileConfig::default()
        };
        fs::write(prior, serde_json::to_vec(&config).unwrap()).unwrap();
        assert_eq!(store.load_config(a).label, config.label);
        config.label = Some("first".into());
        store.save_config(a, &config).unwrap();
        config.label = Some("second".into());
        store.save_config(b, &config).unwrap();
        assert_eq!(store.load_config(a).label.as_deref(), Some("first"));
        assert_eq!(store.load_config(b).label.as_deref(), Some("second"));
    }

    #[test]
    fn unix_paths_stay_case_sensitive() {
        // The control for the fold above: on Unix these are two different
        // files and must keep two different configs.
        let dir = TempDir::new().unwrap();
        let store = ConfigStore {
            dir: dir.path().to_path_buf(),
            windows_path_semantics: false,
        };
        assert_ne!(
            store.config_path_for_db("/data/Inventory.db"),
            store.config_path_for_db("/data/inventory.db")
        );
    }

    #[test]
    fn load_config_falls_back_to_the_pre_normalization_key_then_migrates() {
        // Everything saved before the key changed lives under the hash of the
        // RAW path. Without the fallback, upgrading would silently hand every
        // existing user default views for every database they had customised.
        let dir = TempDir::new().unwrap();
        let store = windows_store(&dir);
        let db = r"C:\Users\Alice\legacy.db";
        let legacy = store.legacy_config_path_for_db(db);
        let normalized = store.config_path_for_db(db);
        assert_ne!(legacy, normalized, "the test needs the two keys to differ");

        fs::create_dir_all(dir.path()).unwrap();
        fs::write(
            &legacy,
            serde_json::to_string(&FileConfig {
                label: Some("OLD".to_string()),
                ..FileConfig::default()
            })
            .unwrap(),
        )
        .unwrap();

        assert_eq!(
            store.load_config(db).label.as_deref(),
            Some("OLD"),
            "an existing config under the old key must still be found"
        );

        // Migration: the next save writes the new key and drops the old file.
        store
            .save_config(
                db,
                &FileConfig {
                    label: Some("NEW".to_string()),
                    ..FileConfig::default()
                },
            )
            .unwrap();
        assert!(
            normalized.exists(),
            "the save must write the normalized key"
        );
        assert!(
            !legacy.exists(),
            "the pre-normalization file must be removed once its value has moved"
        );
        assert_eq!(store.load_config(db).label.as_deref(), Some("NEW"));
        // And the other spelling now sees it too, which is the point of the
        // whole change.
        assert_eq!(
            store
                .load_config("c:/users/alice/legacy.db")
                .label
                .as_deref(),
            Some("NEW")
        );
    }

    #[test]
    fn config_path_for_db_stays_inside_the_config_dir() {
        // A path that looks like traversal is hashed like any other string, so
        // it cannot escape the config directory. This is what lets the save
        // command accept a caller-supplied path without validating it as a
        // filesystem location.
        let dir = TempDir::new().unwrap();
        let store = ConfigStore::new(dir.path().to_path_buf());

        let windows = windows_store(&dir);
        for db_path in ["../../etc/passwd", "/etc/passwd", r"..\..\windows", ""] {
            // Both keys: the normalization step must not have opened a way out
            // of the directory either, and the legacy reader hashes the raw
            // string the same way.
            for path in [
                store.config_path_for_db(db_path),
                store.legacy_config_path_for_db(db_path),
                windows.config_path_for_db(db_path),
            ] {
                assert_eq!(
                    path.parent(),
                    Some(dir.path()),
                    "{db_path} escaped the config dir: {}",
                    path.display()
                );
                assert_eq!(path.extension().and_then(|e| e.to_str()), Some("json"));
            }
        }
    }
}
