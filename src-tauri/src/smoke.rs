// Debug builds only. Observe the real grid after the normal launch path.
// No webview command, injected fixture data or arbitrary script input.
use std::time::Duration;
use tauri::Manager;

pub(crate) fn observe(window: tauri::Webview) {
    std::thread::spawn(move || {
        let (send, receive) = std::sync::mpsc::channel();
        loop {
            let tx = send.clone();
            let result = window.eval_with_callback(
                r#"(() => {
                    const cells = Array.from(document.querySelectorAll(".data-cell"),
                        cell => cell.textContent.trim());
                    if (!cells.length || cells.some(cell => !cell)) return null;
                    return { cells, path: document.querySelector(".file-path")?.textContent.trim() };
                })()"#,
                move |json| { let _ = tx.send(json); },
            );
            if result.is_err() {
                eprintln!("[FAIL] Webview evaluation failed");
                break;
            }
            let Ok(json) = receive.recv_timeout(Duration::from_secs(10)) else {
                eprintln!("[FAIL] No webview response");
                break;
            };
            if json.starts_with('{') {
                println!("[GRID] {json}");
                window.app_handle().exit(0);
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        window.app_handle().exit(1);
    });
}
