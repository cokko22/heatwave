//! A recording build (`RUSTFLAGS="-C profile-generate --cfg larp_record"`): how often each piece of
//! the program ran, kept while the game is played, for the compiler to lay out the next build by
//! (`-C profile-use`). No other build has this file in it.
//!
//! The compiler's own way writes the counts as the process exits; ours ends by `TerminateProcess`,
//! as the console ends a title, and nothing would be written. So they are written while it runs, to
//! two files in turn: one that was cut off leaves the one before.

use std::ffi::CString;
use std::time::Duration;

unsafe extern "C" {
    fn __llvm_profile_set_filename(name: *const std::ffi::c_char);
    fn __llvm_profile_write_file() -> i32;
}

/// Starts the writing, into the folder `LARP_RECORD_TO` every `LARP_RECORD_EVERY` seconds (20).
pub fn start() {
    let Ok(folder) = std::env::var("LARP_RECORD_TO") else {
        eprintln!("larp: a recording build without LARP_RECORD_TO: nothing is kept");
        return;
    };
    let every = std::env::var("LARP_RECORD_EVERY").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(20u64).max(1);
    let files = ["a", "b"].map(|n| {
        let path = std::path::Path::new(&folder).join(format!("record-{}-{n}.profraw", std::process::id()));
        CString::new(path.to_string_lossy().into_owned()).unwrap_or_default()
    });
    let made = std::thread::Builder::new().name("larp-record".into()).spawn(move || {
        for turn in 0usize.. {
            std::thread::sleep(Duration::from_secs(every));
            let file = &files[turn % 2];
            // SAFETY: the profiler's own functions, called by this thread only; the name lives as long
            // as the thread, which does not end.
            let failed = unsafe {
                __llvm_profile_set_filename(file.as_ptr());
                __llvm_profile_write_file()
            };
            if failed != 0 {
                tracing::warn!(?file, failed, "recording: not written");
            } else if turn == 0 {
                tracing::info!(?file, every, "recording: how often the program's pieces run, written again and again");
            }
        }
    });
    if let Err(e) = made {
        eprintln!("larp: no recording thread: {e}");
    }
}
