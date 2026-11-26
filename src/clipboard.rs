use arboard::Clipboard;

/// Copies `text` to the system clipboard without ever panicking on headless environments.
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let mut clipboard =
        Clipboard::new().map_err(|e| format!("Clipboard unavailable on this display: {e}"))?;
    clipboard
        .set_text(text.to_owned())
        .map_err(|e| format!("Failed to write clipboard text: {e}"))?;
    Ok(())
}
