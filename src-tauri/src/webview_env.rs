//! WebView2 environment overrides can redirect the runtime and profile or
//! enable a debugger. Registry policy belongs to the administrator and stays.

pub(super) fn remove_inherited() {
    const PREFIX: &[u8] = b"WEBVIEW2_";
    for (name, _) in std::env::vars_os() {
        // Windows names are case insensitive. Match only the ASCII prefix,
        // even if the rest of the name is not valid Unicode.
        if name
            .as_encoded_bytes()
            .get(..PREFIX.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(PREFIX))
        {
            std::env::remove_var(name);
        }
    }
}
