//! Exercise the real binary entry point in child processes. Replace only
//! Tauri's run() with an observer so the test needs no desktop or database.

use std::{fs, process::Command};

#[test]
fn webview_settings_reach_only_debug_checks() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.rs");
    let exe = dir
        .path()
        .join(format!("startup{}", std::env::consts::EXE_SUFFIX));
    fs::copy("src/webview_env.rs", dir.path().join("webview_env.rs")).unwrap();
    let mut source = fs::read_to_string("src/main.rs").unwrap();
    source.push_str(r#"
mod dblitz_lib {
    pub fn run() {
        let keep = std::env::var("EXPECT_SETTINGS").unwrap() == "yes";
        for name in ["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "webview2_user_data_folder", "WebView2_Future"] {
            assert_eq!(std::env::var_os(name).is_some(), keep, "{name}");
        }
        assert_eq!(std::env::var("COREWEBVIEW2_MAX_INSTANCES").unwrap(), "control");
        std::fs::write("observed", "started").unwrap();
    }
}
"#);
    fs::write(&main, source).unwrap();

    for (debug, checks) in [(true, true), (true, false), (false, false), (false, true)] {
        let mut rustc = Command::new("rustc");
        rustc.arg(&main).arg("--edition=2021").arg("-o").arg(&exe);
        // This entry point uses only portable std APIs. Select its Windows
        // branch on other hosts too. Windows CI uses the native cfg.
        if !cfg!(windows) {
            rustc.args(["-Aexplicit_builtin_cfgs_in_flags", "--cfg", "windows"]);
        }
        if checks {
            rustc.args(["--cfg", "feature=\"checks\""]);
        }
        rustc.arg(if debug {
            "-Cdebug-assertions=yes"
        } else {
            "-Cdebug-assertions=no"
        });
        assert!(rustc.status().unwrap().success());
        let status = Command::new(&exe)
            .current_dir(dir.path())
            .env("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "test")
            .env("webview2_user_data_folder", "test")
            .env("WebView2_Future", "test")
            .env("COREWEBVIEW2_MAX_INSTANCES", "control")
            .env(
                "EXPECT_SETTINGS",
                if checks && debug { "yes" } else { "no" },
            )
            .status()
            .unwrap();
        assert!(status.success(), "debug={debug}, checks={checks}");
        // No call to run() must fail too, even if the child exits successfully.
        fs::remove_file(dir.path().join("observed")).unwrap();
    }
}
