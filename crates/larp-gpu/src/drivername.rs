//! Card memory the CPU maps, on AMD's driver under Windows 10 (`LARP_REBAR=1`).
//!
//! With a large BAR the CPU can write all of the card's memory, but D3D12 gives an application that
//! only from Windows 11 24H2 on (`GPU_UPLOAD` heaps). AMD's driver has a way of its own, of 2021: for
//! games it knows by their program's name it places upload memory in the card's (gpuopen.com, "How to
//! get the most out of Smart Access Memory"). Measured on an RX 6650 XT, Windows 10, driver 26.12.1
//! (2026-12-23): under its own name 64 buffers of 1 MB took 0 MB of the card's memory and the card
//! read them at 14 GB/s, over the bus; under a name the driver knows 64 MB, at 75 to 100. The CPU
//! wrote them at 11 GB/s in place of 25. Write-back memory (a custom heap) stays in the PC's under
//! either, so each buffer can be put where it should be.
//!
//! The driver asks the loader for the program's name while a device is made, and not again: the name
//! is another only for that call ([`Named`]). What else the driver does for that game it does for us
//! too; so this is asked for, and whether the memory is where it should be is measured, not assumed
//! (`Host::uploads_on_card`).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// A game of the driver's list that draws with D3D12 and traces no rays: nothing of its own to be
/// done to our ray tracing.
const KNOWN: &str = "HorizonForbiddenWest.exe";

/// The name to give, if any: `LARP_REBAR=1` for [`KNOWN`], or a program's name.
fn asked() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(|| {
        let v = std::env::var("LARP_REBAR").ok()?;
        match v.trim() {
            "" | "0" | "off" => None,
            name if name.to_ascii_lowercase().ends_with(".exe") && !name.contains(['\\', '/']) => Some(name.to_owned()),
            _ => Some(KNOWN.to_owned()),
        }
    })
    .as_deref()
}

/// The device was made under such a name.
static NAMED: AtomicBool = AtomicBool::new(false);

/// Whether upload memory may lie in the card's now: what should be in the PC's asks for write-back.
pub(crate) fn uploads_moved() -> bool {
    NAMED.load(Relaxed)
}

/// `UNICODE_STRING`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Text {
    len: u16,
    room: u16,
    at: *const u16,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn LdrLockLoaderLock(flags: u32, disposition: *mut u32, cookie: *mut usize) -> i32;
    fn LdrUnlockLoaderLock(flags: u32, cookie: usize) -> i32;
}

/// The program's own entry in the loader's list: its full path and its name (at 0x48 and 0x58).
fn entry() -> Option<*mut [Text; 2]> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    // SAFETY: this process's environment block, its loader data and the first entry in load order,
    // which is the program; compared with its handle before it is taken for that.
    unsafe {
        let peb: *const *const u8;
        std::arch::asm!("mov {}, gs:[0x60]", out(reg) peb, options(nostack, readonly, preserves_flags));
        let loader = peb.byte_add(0x18).read();
        let first = loader.byte_add(0x10).cast::<*mut u8>().read();
        if first.is_null() || first.byte_add(0x30).cast::<usize>().read() != GetModuleHandleW(std::ptr::null()) as usize {
            return None;
        }
        Some(first.byte_add(0x48).cast())
    }
}

/// Writes the entry's two texts with the loader kept out.
fn write(entry: *mut [Text; 2], texts: [Text; 2]) -> bool {
    let mut cookie = 0usize;
    // SAFETY: the loader's own lock, held for the two writes only; the texts live for good.
    unsafe {
        if LdrLockLoaderLock(0, std::ptr::null_mut(), &mut cookie) < 0 {
            return false;
        }
        entry.write_volatile(texts);
        LdrUnlockLoaderLock(0, cookie);
    }
    true
}

/// While it lives the program has the name asked for; its own again after.
pub(crate) struct Named(Option<(*mut [Text; 2], [Text; 2])>);

impl Named {
    /// For the making of a device of `vendor`'s: AMD's only, and only if asked for.
    pub(crate) fn for_device(vendor: u32) -> Named {
        if vendor != 0x1002 {
            return Named(None);
        }
        let Some(name) = asked() else { return Named(None) };
        let named = Self::as_program(name);
        NAMED.store(named.0.is_some(), Relaxed);
        named
    }

    fn as_program(name: &str) -> Named {
        let Some(entry) = entry() else { return Named(None) };
        // SAFETY: the program's entry; its texts are the loader's, for the process's life.
        let own = unsafe { entry.read_volatile() };
        // SAFETY: as above, `len` bytes of it.
        let path = unsafe { std::slice::from_raw_parts(own[0].at, usize::from(own[0].len) / 2) };
        let folder = path.iter().rposition(|&c| c == u16::from(b'\\')).map_or(0, |i| i + 1);
        // (Kept for good: whoever read the entry meanwhile may still read the text.)
        let full: &'static [u16] =
            path[..folder].iter().copied().chain(name.encode_utf16()).chain([0]).collect::<Vec<u16>>().leak();
        let text = |t: &'static [u16]| Text { len: (t.len() as u16 - 1) * 2, room: t.len() as u16 * 2, at: t.as_ptr() };
        if full.len() > 0x7000 || !write(entry, [text(full), text(&full[folder..])]) {
            return Named(None);
        }
        Named(Some((entry, own)))
    }
}

impl Drop for Named {
    fn drop(&mut self) {
        if let Some((entry, own)) = self.0.take() {
            write(entry, own);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program() -> String {
        use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
        let mut path = [0u16; 1024];
        // SAFETY: a buffer of that length.
        let n = unsafe { GetModuleFileNameW(std::ptr::null_mut(), path.as_mut_ptr(), 1024) };
        String::from_utf16_lossy(&path[..n as usize])
    }

    #[test]
    #[ignore = "alone: other tests start this program again by its name"]
    fn the_name_is_another_only_while_asked_for() {
        let own = program();
        {
            let named = Named::as_program(KNOWN);
            assert!(named.0.is_some());
            let now = program();
            assert!(now.ends_with(KNOWN), "{now}");
            assert_eq!(now.rsplit_once('\\').unwrap().0, own.rsplit_once('\\').unwrap().0, "the folder stays");
        }
        assert_eq!(program(), own);
        assert!(Named::for_device(0x10de).0.is_none(), "another maker's driver is told nothing");
        assert_eq!(program(), own);
    }

    /// With `LARP_REBAR=1` on an AMD card with a large BAR: mapped card memory is the card's, upload
    /// buffers stay the PC's, and the card reads what the CPU wrote.
    #[test]
    #[ignore = "LARP_REBAR=1, an AMD card with a large BAR and nothing else at work on it"]
    fn buffers_lie_where_they_should() {
        let host = crate::host::host().expect("a device");
        assert!(uploads_moved(), "LARP_REBAR=1");
        let used = || host.video_memory_groups().expect("the system's counts").map(|g| g[1] >> 20);
        const SIZE: u64 = 64 << 20;
        let before = used();
        let (card, data) = host.card_mapped_buffer(crate::hostmem::Pool::Bind, SIZE).expect("card memory the CPU maps");
        let mapped = used();
        let (_pc, pc) = host.upload_buffer(crate::hostmem::Pool::Upload, SIZE).expect("an upload buffer");
        let uploaded = used();
        println!("in use, MB [card, PC]: {before:?}, with 64 mapped {mapped:?}, with 64 of upload {uploaded:?}");
        assert!(mapped[0] >= before[0] + 60, "mapped memory is not the card's");
        assert!(uploaded[0] <= mapped[0] + 4 && uploaded[1] >= mapped[1] + 60, "upload memory is not the PC's");
        let wrote = |to: *mut u8| {
            let from = vec![0x5au8; SIZE as usize];
            let began = std::time::Instant::now();
            // SAFETY: a mapping of that length.
            unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), to, from.len()) };
            SIZE as f64 / 1e9 / began.elapsed().as_secs_f64()
        };
        println!("the CPU writes: mapped {:.1} GB/s, upload {:.1}", wrote(data), wrote(pc));
        let _ = card;
    }
}
