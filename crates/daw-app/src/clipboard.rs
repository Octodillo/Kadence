//! Cut, Copy and Paste between the app's clipboard
//! ([`daw_frontend::clipboard`]) and the system's.
//!
//! The system clipboard tells its listeners of a change while it is being
//! set, and that listener is [`system_changed`], which needs the state: so
//! the state is never held while the system clipboard is given something.

use daw_frontend::clipboard::ClipboardPage;
use daw_frontend::state;
use daw_model::clipboard::MIME_TYPE;

use crate::ffi;

/// Copies the selection of `page`, to the system clipboard too.
pub fn copy(page: ClipboardPage) {
    offer(state::with(|s| s.copy(page)));
}

/// Cuts the selection of `page`, to the system clipboard too.
pub fn cut(page: ClipboardPage) {
    offer(state::with(|s| s.cut(page)));
}

/// Pastes at the playhead of `page`.
pub fn paste(page: ClipboardPage) {
    state::with(|s| s.paste(page));
}

fn offer(text: Option<String>) {
    if let Some(text) = text {
        ffi::set_clipboard(MIME_TYPE, &text);
    }
}

/// The system clipboard now holds `text` under Kadence's type, or nothing
/// of that type.
pub fn system_changed(text: Option<&[u8]>) {
    // Data that is not text is nothing Kadence wrote.
    let text = text.map(|bytes| std::str::from_utf8(bytes).unwrap_or_default());
    state::with(|s| s.system_clipboard_changed(text));
}
