//! What a start need not check again. A start that created every listed pipeline from its blob
//! ([`super::verify_blobs`]) leaves a note of the driver's own cache beside the entries; while each
//! file of that cache is there and no smaller, a later start creates one eighth of the pipelines
//! nothing keeps resident, another eighth each time, and passes over the rest: 100,036 creations for
//! 7,496 kept held the title 76 s at every start (2026-12-24). An entry written since the note is
//! always checked, and one refused, damaged or compiled by the driver in place of loaded has the
//! note gone: the rest of that start and all of the next are checked. `LARP_BLOB_PROOF=0`: every one
//! at every start, as before.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime};

/// The parts the entries are checked in, one a start.
const PARTS: u8 = 8;
/// A load this long was a compile; so many of them are no chance.
const COMPILED: Duration = Duration::from_millis(400);
const COMPILED_MOST: u64 = 12;
/// Files of the driver's cache smaller than this are other programs' (it rewrites those).
const FILE_LEAST: u64 = 16 << 20;
const FIRST: &str = "larp blob proof 1";

pub(super) struct Proof {
    path: PathBuf,
    cache: Vec<PathBuf>,
    /// When the note was made and the part this start checks; `None`: no note holds.
    held: Option<(SystemTime, u8)>,
    doubted: AtomicBool,
    long: AtomicU64,
}

/// The driver's cache files by name, with their sizes.
fn files(cache: &[PathBuf]) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for dir in cache {
        for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if let Ok(m) = file.metadata()
                && m.is_file()
                && m.len() >= FILE_LEAST
            {
                out.insert(file.file_name().to_string_lossy().into_owned(), m.len());
            }
        }
    }
    out
}

impl Proof {
    /// The note beside `entries`, held against the driver's cache as it is now.
    pub(super) fn open(entries: &Path, cache: Vec<PathBuf>) -> Proof {
        let path = entries.with_extension("checked");
        let held = (|| {
            let text = std::fs::read_to_string(&path).ok()?;
            let at = std::fs::metadata(&path).ok()?.modified().ok()?;
            let mut lines = text.lines();
            (lines.next()? == FIRST).then_some(())?;
            let part = lines.next()?.strip_prefix("part ")?.parse::<u8>().ok()?;
            let now = files(&cache);
            let (mut any, mut ended) = (false, false);
            for line in lines {
                if line == "end" {
                    ended = true;
                    break;
                }
                let (size, name) = line.split_once(' ')?;
                (*now.get(name)? >= size.parse().ok()?).then_some(())?;
                any = true;
            }
            (any && ended).then_some((at, part % PARTS))
        })();
        Proof { path, cache, held, doubted: AtomicBool::new(false), long: AtomicU64::new(0) }
    }

    /// Whether the entry `name`, last written at `written`, need not be checked by this start.
    pub(super) fn holds_for(&self, name: &str, written: Option<SystemTime>) -> bool {
        let Some((at, part)) = self.held else { return false };
        let Some(first) = name.get(..2).and_then(|n| u8::from_str_radix(n, 16).ok()) else { return false };
        !self.doubted.load(Relaxed) && first % PARTS != part && written.is_some_and(|w| w < at)
    }

    /// An entry was refused or damaged.
    pub(super) fn doubt(&self) {
        if !self.doubted.swap(true, Relaxed) && self.held.is_some() {
            let _ = std::fs::remove_file(&self.path);
            tracing::info!("pipeline blobs: one did not hold, every other is checked from here on and at the next start");
        }
    }

    /// An entry's pipeline took `took` to make from its blob.
    pub(super) fn loaded(&self, took: Duration) {
        if took >= COMPILED && self.long.fetch_add(1, Relaxed) + 1 == COMPILED_MOST {
            self.doubt();
        }
    }

    /// Every listed pipeline was made or passed over: the note for the next start.
    pub(super) fn done(&self) {
        // (Checked in part and doubted: what was passed over before the doubt was not looked at.)
        if self.doubted.load(Relaxed) && self.held.is_some() {
            return;
        }
        let files = files(&self.cache);
        if files.is_empty() {
            return;
        }
        let part = self.held.map_or(0, |(_, part)| (part + 1) % PARTS);
        let mut text = format!("{FIRST}\npart {part}\n");
        for (name, size) in files {
            text.push_str(&format!("{size} {name}\n"));
        }
        text.push_str("end\n");
        // (Whole or not at all: a run may be ended at any time.)
        let fresh = self.path.with_extension("checked-new");
        if std::fs::write(&fresh, text).and_then(|()| std::fs::rename(&fresh, &self.path)).is_err() {
            tracing::debug!("pipeline blobs: no note of what was checked");
        }
    }
}

/// This run's, for the entries in `entries`; `None`: switched off, or no driver whose cache is known.
pub(super) fn proof(entries: &Path) -> Option<&'static Proof> {
    static PROOF: OnceLock<Option<Proof>> = OnceLock::new();
    PROOF
        .get_or_init(|| {
            if cfg!(test) || std::env::var("LARP_BLOB_PROOF").as_deref().map(str::trim) == Ok("0") || crate::host::on_wine() {
                return None;
            }
            let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
            let cache: Vec<PathBuf> =
                ["AMD/DxcCache", "AMD/DxCache"].iter().map(|d| local.join(d)).filter(|d| d.is_dir()).collect();
            if cache.is_empty() {
                return None;
            }
            let proof = Proof::open(entries, cache);
            match proof.held {
                Some((_, part)) => tracing::info!(
                    part,
                    "pipeline blobs: checked at an earlier start and the driver's cache still whole: an eighth of those \
                     not kept is checked, and what is new (LARP_BLOB_PROOF=0: all)"
                ),
                None => tracing::info!("pipeline blobs: no earlier check holds, all are checked (LARP_BLOB_PROOF)"),
            }
            Some(proof)
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_holds_while_the_drivers_cache_does() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/larp-proof-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = dir.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let entries = dir.join("blobs-a-plain");
        let grow = |mb: u64| std::fs::File::create(cache.join("x.parc")).unwrap().set_len(mb << 20).unwrap();
        let open = || Proof::open(&entries, vec![cache.clone()]);
        let old = Some(SystemTime::UNIX_EPOCH);
        // No note, and none written while the driver has no cache.
        assert!(!open().holds_for("01", old));
        open().done();
        assert!(!open().holds_for("01", old));
        grow(20);
        open().done();
        // Part 0 is checked, the others not; an entry written since is.
        let now = open();
        assert!(!now.holds_for("00", old) && !now.holds_for("08", old));
        assert!(now.holds_for("01", old) && now.holds_for("ff", old));
        assert!(!now.holds_for("01", Some(SystemTime::now() + Duration::from_secs(5))) && !now.holds_for("01", None));
        assert!(!now.holds_for("zz", old));
        // The next start takes the next part; a cache that grew holds, one that shrank does not.
        now.done();
        grow(30);
        assert!(open().holds_for("00", old) && !open().holds_for("01", old));
        grow(18);
        assert!(!open().holds_for("00", old));
        grow(30);
        // A few long loads are chance; one refused is not, and the note is gone.
        let now = open();
        (1..COMPILED_MOST).for_each(|_| now.loaded(COMPILED));
        assert!(now.holds_for("00", old));
        now.doubt();
        assert!(!now.holds_for("00", old));
        now.done();
        assert!(!open().holds_for("00", old));
        // All checked, one replaced on the way: that start's note stands.
        let now = open();
        now.doubt();
        now.done();
        assert!(open().holds_for("01", old));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
