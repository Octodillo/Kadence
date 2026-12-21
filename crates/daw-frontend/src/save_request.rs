//! Saving on a signal, so that whoever restarts Kadence for a new build
//! can save the open project first. Off unless Kadence is started with
//! `KADENCE_SAVE_ON_SIGUSR1` set.

use std::sync::atomic::{AtomicBool, Ordering};

static REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn request(_: libc::c_int) {
    // Storing a flag is all a signal handler may safely do.
    REQUESTED.store(true, Ordering::Relaxed);
}

/// Listens for `SIGUSR1`, if asked to by the environment.
pub fn install() {
    if std::env::var_os("KADENCE_SAVE_ON_SIGUSR1").is_none() {
        return;
    }
    let handler = request as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        libc::signal(libc::SIGUSR1, handler);
    }
}

/// Whether a save was asked for since the last call.
pub(crate) fn take() -> bool {
    REQUESTED.swap(false, Ordering::Relaxed)
}
