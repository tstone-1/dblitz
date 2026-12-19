# Strategic recommendations

## Ignore inherited `WEBVIEW2_*` variables on Windows (added 2026-12-19)

WebView2 reads `WEBVIEW2_*` environment variables from the process that starts dblitz, so a
release build started with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`
opens a CDP port although devtools are off in release. Any local process can then read the open
database through the page, run script in the webview and call every exposed Tauri command. The
same variables also pick the user data folder (`WEBVIEW2_USER_DATA_FOLDER`), the runtime
(`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER`, `WEBVIEW2_RELEASE_CHANNEL_PREFERENCE`) and the debugger
(`WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER`). No port is open in normal use; the hole is the unchecked
inheritance. Group Policy settings are not environment variables and stay in force.

tpdf already removes them: `src-tauri/src/webview_env.rs` (tpdf commit `89b28460`), called as
the first statement of `main` under `#[cfg(all(windows, not(feature = "checks")))]`, with a
`checks` Cargo feature that keeps the variables for its window checks.

To do:

- Port `webview_env.rs` and call it first in `main`, before any thread starts.
- Decide the exemption: dblitz uses these variables on purpose today, in
  `scripts/readme-screenshots.py` and in the agent note "Inspecting a shipped build's webview
  (Windows)", both against a release build. Either a feature-gated build for both, or they stop
  working on a shipped build.
- A test that fails when the call or the module is removed from a release build.
- Update `docs/agent-notes.md` and the screenshot script's header to match.
