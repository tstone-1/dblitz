// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(all(windows, not(all(debug_assertions, feature = "checks"))))]
mod webview_env;

fn main() {
    // Before Tauri starts threads or creates the first webview. Even an
    // --all-features release must ignore the launcher's WebView2 settings.
    #[cfg(all(windows, not(all(debug_assertions, feature = "checks"))))]
    webview_env::remove_inherited();

    dblitz_lib::run()
}
