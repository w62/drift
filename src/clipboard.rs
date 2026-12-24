//! Native OS clipboard integration for the desktop TUI.
//!
//! Uses [`arboard::Clipboard`] across platforms, with a `pbcopy` pipe fallback
//! on macOS when the GUI pasteboard is inaccessible.

/// Copy `text` to the system clipboard.
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    if let Ok(mut cb) = arboard::Clipboard::new()
        && cb.set_text(text.to_string()).is_ok()
    {
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("pbcopy")
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Clipboard unavailable: {e}"))?;
        if let Some(stdin) = child.stdin.as_mut() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("Clipboard write failed: {e}"))?;
        }
        let status = child
            .wait()
            .map_err(|e| format!("Clipboard wait failed: {e}"))?;
        if status.success() {
            return Ok(());
        }
    }

    Err("Clipboard unavailable".to_string())
}
