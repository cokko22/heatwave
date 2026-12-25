//! Every pipeline the title creates, kept on disk as the title described
//! it with the containers of its shaders, so that the next start can make
//! the host pipeline of each before the title creates it (`make::listed`).
//!
//! The title creates its whole set while it loads, the same in every run:
//! some 60,000 in its first seconds, before its menu (54,474 vertex and
//! pixel pipelines, its 2,682 compute, 2,829 with a mesh stage), and some
//! 23,500 after the start is pressed, about 23 s before its world's first
//! frame (21,984 of them with a mesh stage: the world's materials); tens
//! more in minutes of play. It never says which of
//! them a place in the world draws with: its own are precompiled, so it
//! creates every permutation and binds what it needs. Compiled anew the
//! second batch takes minutes (3.5 of them on 32 threads) and
//! the title gives it 23 seconds; with this list they are compiled while
//! the menu shows.
//!
//! A record is one creation: its shaders by stage and container hash, then
//! the subobjects of its stream that the graphics state reads
//! (`GraphicsState::read`), as the title passed them, with an input
//! layout's elements and names written out in place of its pointers. A
//! record replayed goes through the same reading as the title's call, so
//! the list outlives a change to how those subobjects are read, and a
//! change to the translator. A subobject type the reading newly takes is
//! not in the records written before: the runs after such a change list
//! those creations again, and the files are then to be deleted for a run
//! to write anew.
//!
//! Three files beside the pipelines' blobs. [`FILE`]: [`TAG`], then each record
//! behind its length. [`SHADERS_FILE`]: the containers the records name.
//! [`QUADS_FILE`]: the keys of the pipelines a draw asked a quad mask
//! variant of, which the title says only at the draw ([`note_quad`]). A
//! run appends what the files lack; creations are told apart by the key a
//! title pipeline has across runs (`make::key_of`: the title's bytes can
//! differ in their padding). The creating thread only puts its record
//! aside ([`note`]); the files are read and written by whoever saves
//! ([`save`]: the blobs' writer, and the end). A run's first save scans the files
//! and works out every record's key, on the saving thread. A file's
//! reading ends at the first record that does not read (one a kill cut
//! short), and the next append writes over it.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::PCSTR;

use super::Shader;
use super::host::GraphicsState;

const FILE: &str = "created-pipelines.bin";
const TAG: &[u8; 8] = b"VICPSOS1";
/// The containers of the listed creations' shaders, each behind its length.
const SHADERS_FILE: &str = "created-shaders.bin";
const SHADERS_TAG: &[u8; 8] = b"VICPSHD1";
const CATALOG_BUFFER_CAPACITY: usize = 64 * 1024;
/// The keys of the pipelines a draw asked a quad mask variant of, a line each.
const QUADS_FILE: &str = "quad-pipelines.txt";
/// The keys of the graphics pipelines a draw actually used, a line each.
const DRAWN_FILE: &str = "drawn-pipelines.txt";

/// The stages a record names, by their number in it.
const STAGES: [&str; 8] = ["vertex", "pixel", "domain", "hull", "geometry", "compute", "amplification", "mesh"];

/// The input layout's subobject type: the one whose data is pointers.
const INPUT_LAYOUT: u32 = 12;

/// One creation, taken down while the title's description is read.
pub(crate) struct Record {
    /// Per shader: its stage's number, then its container hash.
    shaders: Vec<u8>,
    count: u8,
    /// The subobjects of a stream, each as its type, its length and its
    /// data; `None` for a description that is no stream.
    state: Option<Vec<u8>>,
}

impl Record {
    pub(crate) fn new(stream: bool) -> Record {
        Record { shaders: Vec::new(), count: 0, state: stream.then(Vec::new) }
    }

    pub(crate) fn shader(&mut self, s: &Shader) {
        let (Some(stage), Ok(hash)) = (STAGES.iter().position(|&n| n == s.stage), u64::from_str_radix(&s.hash, 16))
        else {
            return;
        };
        self.shaders.push(stage as u8);
        self.shaders.extend_from_slice(&hash.to_le_bytes());
        self.count += 1;
    }

    /// Takes down a subobject the graphics state read.
    ///
    /// # Safety
    /// `at` points at a whole subobject of type `kind`, `size` bytes long.
    pub(crate) unsafe fn subobject(&mut self, kind: u32, at: *const u8, size: usize) {
        let Some(state) = &mut self.state else { return };
        let mut data = Vec::new();
        if kind == INPUT_LAYOUT {
            // SAFETY: an input layout's description lies at +8; its
            // elements and their names are the title's, alive for the call.
            unsafe {
                let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                if layout.pInputElementDescs.is_null() {
                    return;
                }
                let elements = std::slice::from_raw_parts(layout.pInputElementDescs, layout.NumElements as usize);
                data.extend_from_slice(&layout.NumElements.to_le_bytes());
                for e in elements {
                    let name = CStr::from_ptr(e.SemanticName.0.cast()).to_bytes();
                    data.extend_from_slice(&(name.len() as u32).to_le_bytes());
                    data.extend_from_slice(name);
                    for field in [
                        e.SemanticIndex,
                        e.Format.0 as u32,
                        e.InputSlot,
                        e.AlignedByteOffset,
                        e.InputSlotClass.0 as u32,
                        e.InstanceDataStepRate,
                    ] {
                        data.extend_from_slice(&field.to_le_bytes());
                    }
                }
            }
        } else {
            // SAFETY: the caller's subobject; its data begins at +4.
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(at.add(4), size.saturating_sub(4)) });
        }
        state.extend_from_slice(&kind.to_le_bytes());
        state.extend_from_slice(&(data.len() as u32).to_le_bytes());
        state.extend_from_slice(&data);
    }

    fn body(&self) -> Vec<u8> {
        let mut body = vec![self.count];
        body.extend_from_slice(&self.shaders);
        body.push(u8::from(self.state.is_some()));
        body.extend_from_slice(self.state.as_deref().unwrap_or_default());
        body
    }
}

/// This run's creations: their keys and their shaders' hashes, and what
/// of them is not looked up in the files yet (records by key, containers
/// by hash); and the pipelines a draw asked a quad mask variant of.
#[derive(Default)]
struct Noted {
    keys: HashSet<String>,
    fresh: Vec<(String, Vec<u8>)>,
    shaders: HashSet<String>,
    fresh_shaders: Vec<Arc<Shader>>,
    quads: HashSet<String>,
    fresh_quads: Vec<String>,
    drawn: HashSet<String>,
    fresh_drawn: Vec<String>,
}

impl Noted {
    fn note(&mut self, key: &str, record: &Record, shaders: &[Arc<Shader>]) {
        if self.keys.insert(key.to_owned()) {
            self.fresh.push((key.to_owned(), record.body()));
            for shader in shaders {
                if self.shaders.insert(shader.hash.clone()) {
                    self.fresh_shaders.push(Arc::clone(shader));
                }
            }
        }
    }
}

static NOTED: Mutex<Option<Noted>> = Mutex::new(None);

/// The title created the pipeline with `key`, described by `record`, of
/// `shaders`: put aside for the next save, with the containers of its
/// shaders, if this run has not seen the key. Nothing is kept without a
/// cache folder.
pub(crate) fn note(key: &str, record: &Record, shaders: &[Arc<Shader>]) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    noted.get_or_insert_with(Noted::default).note(key, record, shaders);
}

/// A draw asked for the quad mask variant of the pipeline with `key`.
pub(crate) fn note_quad(key: &str) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    if noted.quads.insert(key.to_owned()) {
        noted.fresh_quads.push(key.to_owned());
    }
}

/// A draw asked for the graphics pipeline with `key` (called at most once per
/// pipeline per run from `make::ready`).
pub(crate) fn note_drawn(key: &str) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    if noted.drawn.insert(key.to_owned()) {
        noted.fresh_drawn.push(key.to_owned());
    }
}

/// The keys of the compute pipelines a dispatch asked for, a line each: those a start keeps on the
/// card ([`dispatched_before`]).
const DISPATCHED_FILE: &str = "dispatched-pipelines.txt";
/// With fewer known, every compute pipeline is kept: no run has reached the world yet.
const DISPATCHED_LEAST: usize = 400;
/// This run's not in the file yet.
static DISPATCHED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn dispatched_known() -> &'static HashSet<String> {
    static KNOWN: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    KNOWN.get_or_init(|| {
        let known = super::blobs::dir().map(|dir| read_key_file(dir, DISPATCHED_FILE)).unwrap_or_default();
        tracing::info!(
            count = known.len(),
            least = DISPATCHED_LEAST,
            "pipelines: compute pipelines dispatches asked for in earlier runs are kept resident, the others left on disk \
             until asked for (all kept while fewer than the least are known; LARP_KEEP_ALL_COMPUTE=1 keeps all)"
        );
        known
    })
}

/// Whether the compute pipeline with `key` is one to keep: a dispatch of an earlier run asked for
/// it, or too little is known.
pub(crate) fn dispatched_before(key: &str) -> bool {
    static ALL: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_KEEP_ALL_COMPUTE").as_deref().map(str::trim) == Ok("1"));
    let known = dispatched_known();
    *ALL || known.len() < DISPATCHED_LEAST || known.contains(key)
}

/// A dispatch asked for the compute pipeline with `key` (called at most once per pipeline per run
/// from `make::ready`).
pub(crate) fn note_dispatched(key: &str) {
    if super::blobs::dir().is_some() && !dispatched_known().contains(key) {
        DISPATCHED.lock().unwrap_or_else(|e| e.into_inner()).push(key.to_owned());
    }
}

/// Writes what [`note_dispatched`] took behind the file's keys.
fn save_dispatched(dir: &Path) -> io::Result<()> {
    let fresh = std::mem::take(&mut *DISPATCHED.lock().unwrap_or_else(|e| e.into_inner()));
    if fresh.is_empty() {
        return Ok(());
    }
    let mut file = OpenOptions::new().create(true).append(true).open(dir.join(DISPATCHED_FILE))?;
    file.write_all(fresh.iter().map(|key| format!("{key}\n")).collect::<String>().as_bytes())
}

/// Whether anything waits for a save.
pub(crate) fn waiting() -> bool {
    if !DISPATCHED.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        return true;
    }
    NOTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|n| {
            !n.fresh.is_empty()
                || !n.fresh_shaders.is_empty()
                || !n.fresh_quads.is_empty()
                || !n.fresh_drawn.is_empty()
        })
}

/// The files as the saves of this run know them: the keys of the list's
/// records, the hashes of the stored containers, each file's length up to
/// its last whole record, the pipelines with a quad mask variant, and the
/// graphics pipelines draws asked for.
struct Disk {
    keys: HashSet<String>,
    whole: u64,
    shaders: HashSet<String>,
    shaders_whole: u64,
    quads: HashSet<String>,
    drawn: HashSet<String>,
    drawn_whole: u64,
}

static DISK: Mutex<Option<Disk>> = Mutex::new(None);

impl Disk {
    fn read(dir: &Path) -> io::Result<Self> {
        let bytes = match std::fs::read(dir.join(FILE)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let mut keys = HashSet::new();
        let whole = visit_listed(&bytes, |record| { keys.insert(record.key()); });
        drop(bytes);
        let (shaders, shaders_whole) = shader_index(&dir.join(SHADERS_FILE))?;
        Ok(Self {
            keys,
            whole,
            shaders,
            shaders_whole,
            quads: read_key_file(dir, QUADS_FILE),
            // Index drawn keys on their first save, independently of the shader catalog.
            drawn: HashSet::new(),
            drawn_whole: 0,
        })
    }

    fn append_drawn(&mut self, path: &Path, pending: &mut Vec<String>) -> io::Result<()> {
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        // A failed write can leave whole keys before a torn one. Re-index on the
        // first nonempty file or a changed length. Normal saves reuse the index.
        if file.metadata()?.len() != self.drawn_whole {
            let bytes = std::fs::read(path)?;
            let (keys, whole) = drawn_index(&bytes);
            let mut end = whole as u64;
            if whole != bytes.len() {
                // Windows append handles cannot truncate. Refuse to trim a file
                // that changed while we were reading it.
                let repair = OpenOptions::new().write(true).open(path)?;
                if repair.metadata()?.len() != bytes.len() as u64 {
                    return Err(io::Error::other("drawn pipeline history changed during recovery"));
                }
                repair.set_len(end)?;
            } else if !bytes.is_empty() && !bytes.ends_with(b"\n") {
                file.write_all(b"\n")?;
                end += 1;
            }
            self.drawn = keys;
            self.drawn_whole = end;
        }
        pending.retain(|key| !self.drawn.contains(key));
        let batch: String = pending.iter().map(|key| format!("{key}\n")).collect();
        file.write_all(batch.as_bytes())?;
        self.drawn_whole += batch.len() as u64;
        Ok(())
    }
}

fn open_at(path: &Path, whole: u64) -> io::Result<File> {
    let mut file = OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    file.set_len(whole)?;
    file.seek(SeekFrom::Start(whole))?;
    Ok(file)
}

fn buffered_writer<W: Write>(file: W) -> BufWriter<W> {
    BufWriter::with_capacity(CATALOG_BUFFER_CAPACITY, file)
}

/// Writes `bodies`, each behind its length, at `whole` of the file at
/// `path` (behind `tag` in a new file); the file's length then.
fn append<'a>(path: &Path, whole: u64, tag: &[u8; 8], bodies: impl Iterator<Item = &'a [u8]>) -> io::Result<u64> {
    let mut out = buffered_writer(open_at(path, whole)?);
    let end = write_records(&mut out, whole, tag, bodies).and_then(|end| {
        out.flush()?;
        Ok(end)
    });
    // Discard any unwritten buffer after an error. The next append starts
    // at the last synced boundary and rewrites the batch from there.
    let (file, _) = out.into_parts();
    let end = end?;
    file.sync_data()?;
    Ok(end)
}

fn write_records<'a>(
    out: &mut impl Write,
    mut whole: u64,
    tag: &[u8; 8],
    bodies: impl Iterator<Item = &'a [u8]>,
) -> io::Result<u64> {
    if whole == 0 {
        out.write_all(tag)?;
        whole = tag.len() as u64;
    }
    for body in bodies {
        let len = u32::try_from(body.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "pipeline catalog record exceeds u32 length"))?;
        out.write_all(&len.to_le_bytes())?;
        out.write_all(body)?;
        whole += 4 + u64::from(len);
    }
    Ok(whole)
}

fn append_shaders(path: &Path, whole: u64, shaders: &[Arc<Shader>]) -> io::Result<u64> {
    append(path, whole, SHADERS_TAG, shaders.iter().map(|shader| &*shader.container))
}

/// Appends what was put aside and the files lack: the containers first,
/// so that the list names no shader the store has not. How many creations
/// it wrote and how many the list holds then; `None` with no cache folder
/// or nothing put aside. What a failed write leaves unwritten is put aside
/// again.
pub(crate) fn save() -> Option<io::Result<(usize, usize)>> {
    if let Some(dir) = super::blobs::dir()
        && let Err(error) = save_dispatched(dir)
    {
        tracing::warn!(%error, "pipelines: the compute pipelines asked for are not kept for the next start");
    }
    let dir = super::blobs::dir()?;
    // Held over the writes: one save at a time.
    let mut disk = DISK.lock().unwrap_or_else(|e| e.into_inner());
    save_to(dir, &mut disk, &NOTED, append_shaders)
}

fn save_to(
    dir: &Path,
    disk: &mut Option<Disk>,
    noted: &Mutex<Option<Noted>>,
    append_shaders: impl FnOnce(&Path, u64, &[Arc<Shader>]) -> io::Result<u64>,
) -> Option<io::Result<(usize, usize)>> {
    let (fresh, fresh_shaders, fresh_quads, fresh_drawn) = {
        let mut noted = noted.lock().unwrap_or_else(|e| e.into_inner());
        let noted = noted.as_mut()?;
        (
            std::mem::take(&mut noted.fresh),
            std::mem::take(&mut noted.fresh_shaders),
            std::mem::take(&mut noted.fresh_quads),
            std::mem::take(&mut noted.fresh_drawn),
        )
    };
    if fresh.is_empty() && fresh_shaders.is_empty() && fresh_quads.is_empty() && fresh_drawn.is_empty() {
        return None;
    }
    let put_back = |new_shaders, new, new_quads: Vec<String>, new_drawn: Vec<String>| {
        if let Some(noted) = noted.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            noted.fresh_shaders.extend::<Vec<_>>(new_shaders);
            noted.fresh.extend::<Vec<_>>(new);
            noted.fresh_quads.extend(new_quads);
            noted.fresh_drawn.extend(new_drawn);
        }
    };
    let disk = match disk {
        Some(disk) => disk,
        slot => match Disk::read(dir) {
            Ok(index) => slot.insert(index),
            Err(error) => {
                put_back(fresh_shaders, fresh, fresh_quads, fresh_drawn);
                return Some(Err(error));
            }
        },
    };
    let new_shaders: Vec<_> = fresh_shaders.into_iter().filter(|s| !disk.shaders.contains(&s.hash)).collect();
    let new: Vec<_> = fresh.into_iter().filter(|(key, _)| !disk.keys.contains(key)).collect();
    let new_quads: Vec<_> = fresh_quads.into_iter().filter(|key| !disk.quads.contains(key)).collect();
    let mut new_drawn = fresh_drawn;
    if !new_shaders.is_empty() {
        match append_shaders(&dir.join(SHADERS_FILE), disk.shaders_whole, &new_shaders) {
            Ok(whole) => {
                disk.shaders_whole = whole;
                disk.shaders.extend(new_shaders.iter().map(|s| s.hash.clone()));
            }
            Err(e) => {
                put_back(new_shaders, new, new_quads, new_drawn);
                return Some(Err(e));
            }
        }
    }
    if !new.is_empty() {
        match append(&dir.join(FILE), disk.whole, TAG, new.iter().map(|(_, body)| body.as_slice())) {
            Ok(whole) => disk.whole = whole,
            Err(e) => {
                put_back(Vec::new(), new, new_quads, new_drawn);
                return Some(Err(e));
            }
        }
    }
    let count = new.len();
    disk.keys.extend(new.into_iter().map(|(key, _)| key));
    if !new_quads.is_empty() {
        let written = OpenOptions::new().create(true).append(true).open(dir.join(QUADS_FILE)).and_then(|mut file| {
            file.write_all(new_quads.iter().map(|key| format!("{key}\n")).collect::<String>().as_bytes())
        });
        match written {
            Ok(()) => disk.quads.extend(new_quads),
            Err(e) => {
                put_back(Vec::new(), Vec::new(), new_quads, new_drawn);
                return Some(Err(e));
            }
        }
    }
    if new_drawn.iter().any(|key| !disk.drawn.contains(key)) {
        if let Err(e) = disk.append_drawn(&dir.join(DRAWN_FILE), &mut new_drawn) {
            put_back(Vec::new(), Vec::new(), Vec::new(), new_drawn);
            return Some(Err(e));
        }
        disk.drawn.extend(new_drawn);
    }
    Some(Ok((count, disk.keys.len())))
}

fn read_complete(input: &mut impl Read, bytes: &mut [u8]) -> io::Result<bool> {
    match input.read_exact(bytes) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

/// Hash the saved containers in place in the read buffer. Only complete
/// records advance the append boundary, even when a length was torn.
fn shader_index(path: &Path) -> io::Result<(HashSet<String>, u64)> {
    let mut shaders = HashSet::new();
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((shaders, 0)),
        Err(error) => return Err(error),
    };
    let mut reader = BufReader::with_capacity(CATALOG_BUFFER_CAPACITY, file);
    let mut tag = [0; SHADERS_TAG.len()];
    if !read_complete(&mut reader, &mut tag)? || &tag != SHADERS_TAG {
        return Ok((shaders, 0));
    }
    let mut whole = SHADERS_TAG.len() as u64;
    let mut length = [0; 4];
    while read_complete(&mut reader, &mut length)? {
        let len = u32::from_le_bytes(length);
        let mut left = len as usize;
        let mut hash = blake3::Hasher::new();
        while left > 0 {
            let bytes = reader.fill_buf()?;
            let count = left.min(bytes.len());
            if count == 0 {
                return Ok((shaders, whole));
            }
            hash.update(&bytes[..count]);
            reader.consume(count);
            left -= count;
        }
        shaders.insert(hash.finalize().to_hex()[..16].to_owned());
        whole += 4 + u64::from(len);
    }
    Ok((shaders, whole))
}

/// Visit only complete records, hashing each container once from its actual bytes.
fn visit_shaders<'a>(bytes: &'a [u8], mut visit: impl FnMut(blake3::Hash, &'a [u8])) -> u64 {
    if !bytes.starts_with(SHADERS_TAG) {
        return 0;
    }
    let mut at = Reader(&bytes[SHADERS_TAG.len()..]);
    let mut whole = SHADERS_TAG.len();
    while let Some(container) = at.u32().and_then(|len| at.bytes(len as usize)) {
        whole += 4 + container.len();
        visit(blake3::hash(container), container);
    }
    whole as u64
}

/// The whole records of a list, as written, and where the next one goes.
fn bodies(bytes: &[u8]) -> (Vec<&[u8]>, u64) {
    let mut found = Vec::new();
    if !bytes.starts_with(TAG) {
        return (found, 0);
    }
    let mut at = Reader(&bytes[TAG.len()..]);
    let mut whole = TAG.len();
    while let Some(body) = at.u32().and_then(|len| at.bytes(len as usize)).filter(|body| listed(body).is_some()) {
        whole += 4 + body.len();
        found.push(body);
    }
    (found, whole as u64)
}

/// Puts the records of `shipped` (the list that comes with the program) that the player's own list in `dir` lacks
/// behind it: who played an earlier version has a list of their own, with only what they met so far, and would meet
/// the rest in play, a second each. Only with no title running from that folder.
pub(crate) fn merge_list(dir: &Path, shipped: &Path) -> io::Result<usize> {
    let path = dir.join(FILE);
    let own = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    let new = std::fs::read(shipped)?;
    let (mine, whole) = bodies(&own);
    let mut known: HashSet<&[u8]> = mine.into_iter().collect();
    let added: Vec<&[u8]> = bodies(&new).0.into_iter().filter(|body| known.insert(body)).collect();
    if !added.is_empty() {
        append(&path, whole, TAG, added.iter().copied())?;
    }
    Ok(added.len())
}

/// The hashes of the containers the list in `dir` names and the store beside it lacks: with a list that came with
/// the program, all of them, until they are taken from the player's own files ([`store_containers`]).
pub(crate) fn wanted_containers(dir: &Path) -> io::Result<HashSet<String>> {
    let bytes = match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HashSet::new()),
        Err(error) => return Err(error),
    };
    let mut wanted = HashSet::new();
    visit_listed(&bytes, |record| wanted.extend(record.shaders.into_iter().map(|(_, hash)| hash)));
    let (stored, _) = shader_index(&dir.join(SHADERS_FILE))?;
    wanted.retain(|hash| !stored.contains(hash));
    Ok(wanted)
}

/// Puts containers behind the store in `dir`. Only with no title running from that folder.
/// (After `vodka-rdna`'s `store_containers`, GPL-3.0.)
pub(crate) fn store_containers(dir: &Path, containers: &[Vec<u8>]) -> io::Result<()> {
    let path = dir.join(SHADERS_FILE);
    let (_, whole) = shader_index(&path)?;
    append(&path, whole, SHADERS_TAG, containers.iter().map(Vec::as_slice)).map(|_| ())
}

pub(crate) fn container_bytes() -> Vec<u8> {
    super::blobs::dir().and_then(|dir| std::fs::read(dir.join(SHADERS_FILE)).ok()).unwrap_or_default()
}

/// The listed thread owns this index. Many recipes name the same shader: a
/// repeat should neither hash its bytes again nor contend with live creations.
pub(crate) struct ListedShaders<'a>(HashMap<String, (blake3::Hash, &'a [u8], Option<Arc<Shader>>)>);

impl<'a> ListedShaders<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        let mut entries = HashMap::new();
        visit_shaders(bytes, |full, container| {
            entries.insert(full.to_hex()[..16].to_owned(), (full, container, None));
        });
        Self(entries)
    }

    pub(crate) fn resolve(&mut self, stage: &'static str, short: &str) -> Option<Arc<Shader>> {
        let (full, bytes, held) = self.0.get_mut(short)?;
        Some(held.get_or_insert_with(|| super::shader_hashed(stage, bytes, *full)).clone())
    }
}

/// The keys of the pipelines a draw of some run asked a quad mask variant
/// of.
pub(crate) fn quads() -> HashSet<String> {
    super::blobs::dir().map_or_else(HashSet::new, |dir| read_key_file(dir, QUADS_FILE))
}

/// The keys of the graphics pipelines draws of earlier runs asked for.
pub(crate) fn drawn() -> HashSet<String> {
    super::blobs::dir()
        .and_then(|dir| std::fs::read(dir.join(DRAWN_FILE)).ok())
        .map_or_else(HashSet::new, |bytes| drawn_index(&bytes).0)
}

/// make::key_of emits 32 hex digits. Only a short hex suffix is a torn key.
/// Preserve complete keys without LF and leave unfamiliar records intact.
fn drawn_index(bytes: &[u8]) -> (HashSet<String>, usize) {
    let start = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let tail = &bytes[start..];
    let partial = !tail.is_empty() && tail.len() < 32 && tail.iter().all(u8::is_ascii_hexdigit);
    let whole = if partial { start } else { bytes.len() };
    let keys = bytes[..whole]
        .split(|&b| b == b'\n')
        .filter_map(|line| std::str::from_utf8(line).ok())
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    (keys, whole)
}

fn read_key_file(dir: &Path, file: &str) -> HashSet<String> {
    let listed = std::fs::read_to_string(dir.join(file)).unwrap_or_default();
    listed.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

/// One creation read back from the file.
pub(crate) struct Listed {
    /// Stage and container hash, as `Shader` has them.
    pub(crate) shaders: Vec<(&'static str, String)>,
    /// A stream's subobjects, type and data; `None` if it was no stream.
    state: Option<Vec<(u32, Vec<u8>)>>,
}

impl Listed {
    /// The graphics state the title's call made of these subobjects.
    pub(crate) fn graphics(&self) -> Option<Box<GraphicsState>> {
        let mut graphics = Box::new(GraphicsState::default());
        for (kind, data) in self.state.as_ref()? {
            if *kind == INPUT_LAYOUT {
                let Some((names, elements)) = input_layout(data) else { continue };
                let layout =
                    D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: elements.as_ptr(), NumElements: elements.len() as u32 };
                let mut subobject = [0u64; 3];
                subobject[0] = u64::from(*kind);
                // SAFETY: the layout fits at +8 of the 24 bytes; the state
                // copies the elements and their names (`names` and
                // `elements` live until after the call).
                unsafe {
                    subobject.as_mut_ptr().cast::<u8>().add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().write_unaligned(layout);
                    graphics.read(*kind, subobject.as_ptr().cast());
                }
                drop(names);
            } else {
                // The type, then the data as the title had it at +4; the
                // room of the largest subobject, so a short record reads
                // zeros.
                let mut subobject = [0u8; 4 + 336];
                subobject[..4].copy_from_slice(&kind.to_le_bytes());
                let len = data.len().min(336);
                subobject[4..4 + len].copy_from_slice(&data[..len]);
                // SAFETY: a whole subobject of any type the state reads.
                unsafe { graphics.read(*kind, subobject.as_ptr()) };
            }
        }
        Some(graphics)
    }

    /// The key the title pipeline has across runs (`make::key_of`).
    pub(crate) fn key(&self) -> String {
        super::make::key_of(self.shaders.iter().map(|(stage, hash)| (*stage, hash.as_str())), self.graphics().as_deref())
    }
}

/// An input layout's names and elements from a record's data.
fn input_layout(data: &[u8]) -> Option<(Vec<CString>, Vec<D3D12_INPUT_ELEMENT_DESC>)> {
    let mut at = Reader(data);
    let count = at.u32()?;
    let mut names = Vec::new();
    let mut fields = Vec::new();
    for _ in 0..count {
        let len = at.u32()? as usize;
        names.push(CString::new(at.bytes(len)?).ok()?);
        fields.push([at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?]);
    }
    let elements = names
        .iter()
        .zip(fields)
        .map(|(name, f)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR(name.as_ptr().cast()),
            SemanticIndex: f[0],
            Format: DXGI_FORMAT(f[1] as i32),
            InputSlot: f[2],
            AlignedByteOffset: f[3],
            InputSlotClass: D3D12_INPUT_CLASSIFICATION(f[4] as i32),
            InstanceDataStepRate: f[5],
        })
        .collect();
    Some((names, elements))
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes(4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.bytes(8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes)
    }
}

/// One record's body.
fn listed(body: &[u8]) -> Option<Listed> {
    let mut at = Reader(body);
    let mut shaders = Vec::new();
    for _ in 0..at.u8()? {
        let stage = *STAGES.get(usize::from(at.u8()?))?;
        shaders.push((stage, format!("{:016x}", at.u64()?)));
    }
    let state = match at.u8()? {
        0 => None,
        _ => {
            let mut state = Vec::new();
            while !at.0.is_empty() {
                let kind = at.u32()?;
                let len = at.u32()? as usize;
                state.push((kind, at.bytes(len)?.to_vec()));
            }
            Some(state)
        }
    };
    Some(Listed { shaders, state })
}

/// Visits each valid recipe in file order, returning the append boundary.
/// Process one at a time so the decoded graphics state of every earlier
/// recipe does not accumulate while the pending pipelines are made.
fn visit_listed(bytes: &[u8], mut visit: impl FnMut(Listed)) -> u64 {
    if !bytes.starts_with(TAG) {
        return 0;
    }
    let mut at = Reader(&bytes[TAG.len()..]);
    let mut whole = TAG.len();
    while let Some(record) = at.u32().and_then(|len| Some((len, at.bytes(len as usize)?))).and_then(|(len, body)| {
        listed(body).map(|l| (len, l))
    }) {
        whole += 4 + record.0 as usize;
        visit(record.1);
    }
    whole as u64
}

#[cfg(test)]
fn parse(bytes: &[u8]) -> (Vec<Listed>, u64) {
    let mut records = Vec::new();
    let whole = visit_listed(bytes, |record| records.push(record));
    (records, whole)
}

/// Visits every saved creation, or nothing without a catalog file.
pub(crate) fn visit_list(visit: impl FnMut(Listed)) {
    if let Some(bytes) = super::blobs::dir().and_then(|dir| std::fs::read(dir.join(FILE)).ok()) {
        visit_listed(&bytes, visit);
    }
}

#[cfg(test)]
#[path = "created/tests.rs"]
mod registration_tests;

#[cfg(test)]
#[path = "created/retry_tests.rs"]
mod retry_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visiting_recipes_stops_at_the_start_of_a_bad_record() {
        let recipe = [0, 0];
        let mut file = TAG.to_vec();
        file.extend_from_slice(&2u32.to_le_bytes());
        file.extend_from_slice(&recipe);
        let whole = file.len() as u64;
        for body in [&[1, 255][..], &recipe] {
            file.extend_from_slice(&(body.len() as u32).to_le_bytes());
            file.extend_from_slice(body);
        }
        let mut visited = 0;
        assert_eq!(visit_listed(&file, |_| visited += 1), whole);
        assert_eq!(visited, 1);
        assert_eq!(visit_listed(b"wrong tag", |_| panic!("unexpected recipe")), 0);
    }

    #[test]
    #[ignore = "offline timing: LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn compare_catalog_peak() {
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let bytes = std::fs::read(dir.join(FILE)).unwrap();
        let capacity = |record: &Listed| {
            record.shaders.capacity() * std::mem::size_of::<(&str, String)>()
                + record.shaders.iter().map(|(_, hash)| hash.capacity()).sum::<usize>()
                + record.state.as_ref().map_or(0, |state| {
                    state.capacity() * std::mem::size_of::<(u32, Vec<u8>)>()
                        + state.iter().map(|(_, data)| data.capacity()).sum::<usize>()
                })
        };
        let mut expected = None;
        for visit in [false, true, true, false] {
            let start = std::time::Instant::now();
            let mut count = 0;
            let mut hash = blake3::Hasher::new();
            let mut largest = 0;
            let mut total = 0;
            let mut consume = |record: &Listed| {
                count += 1;
                hash.update(record.key().as_bytes());
                let bytes = capacity(record);
                total += bytes;
                largest = largest.max(bytes);
            };
            let (whole, slots) = if visit {
                (visit_listed(&bytes, |record| consume(&record)), 1)
            } else {
                let (records, whole) = parse(&bytes);
                records.iter().for_each(consume);
                (whole, records.capacity())
            };
            let peak = slots * std::mem::size_of::<Listed>() + if visit { largest } else { total };
            assert!(count > 0);
            let result = (count, whole, hash.finalize());
            assert_eq!(*expected.get_or_insert(result), result);
            println!("catalog visit={visit}: {count} recipes, {peak} recipe bytes live, {} ms", start.elapsed().as_millis());
        }
    }

    #[test]
    fn listed_shaders_share_live_creations_and_ignore_a_torn_last_record() {
        let data = b"synthetic listed shader";
        let mut file = SHADERS_TAG.to_vec();
        file.extend_from_slice(&(data.len() as u32).to_le_bytes());
        file.extend_from_slice(data);
        let whole = file.len();
        file.extend_from_slice(&12u32.to_le_bytes());
        file.push(9);
        let mut count = 0;
        assert_eq!(visit_shaders(&file, |_, _| count += 1), whole as u64);
        assert_eq!(count, 1);
        let live = super::super::shader("pixel", data);
        let mut stored = ListedShaders::new(&file);
        assert!(stored.resolve("pixel", "not in the file").is_none());
        for _ in 0..2 { assert!(Arc::ptr_eq(&live, &stored.resolve("pixel", &live.hash).unwrap())); }
    }

    /// Every listed pixel program with a kill whose killed lanes go on with their quad, in
    /// both forms (`LARP_NO_LIVE_QUADS`): as the translator makes it by default, where the
    /// kill asks the quad's four lanes (`isHelperLane`, `QuadReadLaneAt`) or every lane
    /// goes on, and with the lanes leaving at the kill, where no kill does either and the
    /// program still translates. Names the two programs of issue #353 if the list has them.
    #[test]
    #[ignore = "offline: LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn listed_pixel_programs_translate_without_live_quads() {
        use larp_shader::emit::{live_quad_kills, live_quads_lowered, translate, translate_leaving_at_kills};
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
        let stored = ListedShaders::new(&bytes);
        let [mut programs, mut kills, mut asked, mut went_on, mut changed, mut failed] = [0usize; 6];
        let mut named = Vec::new();
        for (short, (_, container, _)) in &stored.0 {
            let n = live_quad_kills(container);
            if n == 0 {
                continue;
            }
            let Ok(live) = translate(container) else { continue };
            let [quads, all] = live_quads_lowered();
            // (One that fell back by itself is in the other form already.)
            if quads + all == 0 {
                continue;
            }
            programs += 1;
            kills += n;
            asked += quads as usize;
            went_on += all as usize;
            match translate_leaving_at_kills(container) {
                Ok(left) => {
                    assert_eq!(live_quads_lowered(), [0, 0], "{short}: a kill still asks its quad");
                    changed += usize::from(left.dxil != live.dxil);
                    if ["c10e7d95d8266d2a", "43fc2af1f70920f1"].contains(&short.as_str()) {
                        named.push(format!("{short}: {quads} kills ask their quad, {} -> {} bytes", live.dxil.len(), left.dxil.len()));
                    }
                }
                Err(e) => {
                    failed += 1;
                    println!("{short}: does not translate with its killed lanes leaving at the kill: {e}");
                }
            }
        }
        println!(
            "containers={} pixel programs in the live-quads form={programs} (kills {kills}: {asked} ask their quad, \
             {went_on} have every lane go on); with the lanes leaving at the kill: {changed} differ, {failed} do not translate",
            stored.0.len()
        );
        for line in &named {
            println!("{line}");
        }
        assert!(programs > 0, "the list has no pixel program in the live-quads form");
        assert_eq!(failed, 0);
        assert_eq!(changed, programs, "a program is the same in both forms");
    }

    /// How many of the listed programs do not translate for a host whose widest waves are 64
    /// lanes (AMD), and which: a program that does not translate is not drawn or dispatched
    /// with. Run alone (it sets the host's wave size for the process).
    #[test]
    #[ignore = "offline: LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn listed_programs_translate_for_a_wave64_host() {
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
        let stored = ListedShaders::new(&bytes);
        larp_shader::emit::set_host_max_wave(64);
        let mut failed: Vec<(String, String)> = stored
            .0
            .iter()
            .filter_map(|(short, (_, container, _))| {
                larp_shader::emit::translate(container).err().map(|e| (short.clone(), e.to_string()))
            })
            .collect();
        failed.sort();
        println!("wave64 host: containers={} do not translate={}", stored.0.len(), failed.len());
        for (short, why) in &failed {
            println!("  {short}: {why}");
        }
        let limit: usize = std::env::var("LARP_LIST_BENCH_MAX_FAILED").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
        assert!(failed.len() <= limit, "{} programs do not translate for a 64-lane host", failed.len());
    }

    #[test]
    fn drawn_pipeline_keys_save_deduplicate_and_reload() {
        let dir = std::env::temp_dir().join(format!(
            "larp-drawn-keys-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let noted = Mutex::new(Some(Noted {
            drawn: HashSet::from(["aaa".to_owned(), "bbb".to_owned()]),
            fresh_drawn: vec!["aaa".to_owned(), "bbb".to_owned()],
            ..Noted::default()
        }));
        let mut disk = None;
        assert!(matches!(save_to(&dir, &mut disk, &noted, append_shaders), Some(Ok((0, 0)))));
        assert_eq!(
            read_key_file(&dir, DRAWN_FILE),
            HashSet::from(["aaa".to_owned(), "bbb".to_owned()])
        );
        // Re-noting an existing key and a new key appends only the new key on disk.
        {
            let mut guard = noted.lock().unwrap();
            let n = guard.as_mut().unwrap();
            n.fresh_drawn.push("aaa".to_owned());
            n.fresh_drawn.push("ccc".to_owned());
        }
        assert!(matches!(save_to(&dir, &mut disk, &noted, append_shaders), Some(Ok((0, 0)))));
        let raw = std::fs::read_to_string(dir.join(DRAWN_FILE)).unwrap();
        let lines: Vec<&str> = raw.lines().collect();
        assert_eq!(lines, vec!["aaa", "bbb", "ccc"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "offline timing: LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn compare_listed_shader_resolution() {
        use std::time::Instant;
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let recipes = parse(&std::fs::read(dir.join(FILE)).unwrap()).0;
        let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
        let mut expected = None;
        for fast in [false, true, true, false] {
            let began = Instant::now();
            let mut stored = ListedShaders::new(&bytes);
            let mut used = 0;
            let mut fingerprint = blake3::Hasher::new();
            for r in &recipes {
                for (stage, short) in &r.shaders {
                    let s = if fast { stored.resolve(stage, short).unwrap() }
                        else { super::super::shader(stage, stored.0.get(short).unwrap().1) };
                    fingerprint.update(s.stage.as_bytes());
                    fingerprint.update(s.hash.as_bytes());
                    used += 1;
                }
            }
            let digest = fingerprint.finalize();
            assert_eq!(expected.get_or_insert(digest), &digest);
            println!("listed resolver cached={fast} records={} references={used} containers={} ms={:.2}", recipes.len(), stored.0.len(), began.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// Every listed program's hash and the name its container holds, a line each: what the timings
    /// and the log name by hash.
    #[test]
    #[ignore = "LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn listed_programs_are_named() {
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
        visit_shaders(&bytes, |full, container| {
            let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
            let name = container
                .split(|b| !word(b))
                .filter(|w| w.len() > 12 && w[w.len() - 8..] == *b"_Wrapped" || w.len() > 6 && w[2] == b'_' && b"CPVMHDG".contains(&w[0]) && w[1] == b'S')
                .next_back();
            println!("NAME {} {}", &full.to_hex()[..16], name.map_or("?".into(), |n| String::from_utf8_lossy(n).into_owned()));
        });
    }

    /// The programs of the pipelines dispatches and draws asked for in earlier runs, a line each.
    #[test]
    #[ignore = "LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn used_programs_are_listed() {
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let (dispatched, drawn) = (read_key_file(&dir, DISPATCHED_FILE), read_key_file(&dir, DRAWN_FILE));
        let bytes = std::fs::read(dir.join(FILE)).unwrap();
        visit_listed(&bytes, |record| {
            let key = record.key();
            if dispatched.contains(&key) || drawn.contains(&key) {
                for (stage, hash) in &record.shaders {
                    println!("USED {key} {stage} {hash}");
                }
            }
        });
    }

    /// Makes the title's own pipelines that have a program of `LARP_MAKE_HASHES` on the card, new
    /// (no blob is read), one line before each: a driver's compiler crash ends the test's process and
    /// names the pipeline. The test program needs the Agility SDK (docs/setup: `D3D12\\` and its two
    /// exports), or Windows 10's runtime refuses shader model 6.6.
    #[test]
    #[ignore = "needs a card; LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn listed_pipelines_are_made_on_the_card() {
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        crate::shader_replace::open().unwrap();
        let asked = std::env::var("LARP_MAKE_HASHES").unwrap_or_default();
        let asked: Vec<&str> = asked.split(',').collect();
        let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
        let mut stored = ListedShaders::new(&bytes);
        let (mut failed, mut had) = (0, HashSet::new());
        visit_listed(&std::fs::read(dir.join(FILE)).unwrap(), |l| {
            if !l.shaders.iter().any(|(_, h)| asked.contains(&h.as_str())) {
                return;
            }
            // With `LARP_ISA_OUT` one pipeline of each program is enough.
            if std::env::var_os("LARP_ISA_OUT").is_some()
                && !l.shaders.iter().any(|(_, h)| asked.contains(&h.as_str()) && had.insert(h.clone()))
            {
                return;
            }
            let shaders: Option<Vec<_>> = l.shaders.iter().map(|(stage, h)| stored.resolve(stage, h)).collect();
            let Some(shaders) = shaders else { return };
            eprintln!("making {} {:?}", l.key(), l.shaders);
            // `LARP_ISA_OUT`: the title's own code of each stage, to hold against the driver's.
            if let Some(out) = std::env::var_os("LARP_ISA_OUT").map(std::path::PathBuf::from) {
                for ((stage, h), s) in l.shaders.iter().zip(&shaders) {
                    // (Whole, for `larp translate`.)
                    std::fs::write(out.join(format!("{h}.{stage}.dxbc")), &s.container[..]).unwrap();
                    let c = larp_shader::dxbc::Container::parse(&s.container).unwrap();
                    let part = c.part(larp_shader::dxbc::FourCC(*b"DXIL")).unwrap();
                    for (i, n) in larp_shader::native::native_programs(part.data).unwrap().iter().enumerate() {
                        let wave = if n.wave64 { 64 } else { 32 };
                        std::fs::write(out.join(format!("{h}.{stage}{i}.w{wave}.v{}.title", n.vgprs)), &n.code).unwrap();
                    }
                }
            }
            let began = std::time::Instant::now();
            let made = super::super::host::HostPipeline::new(&shaders, l.graphics().as_deref(), false).is_some();
            eprintln!("  made={made} {:.0} ms", began.elapsed().as_secs_f64() * 1e3);
            failed += usize::from(!made);
        });
        assert_eq!(failed, 0);
    }

    /// Of the pipelines a run drew (`LARP_DRAWN_PAIRS`: a line each, programs, targets, times), what keeps
    /// their draws in the title's order.
    #[test]
    #[ignore = "LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn what_keeps_draws_in_order() {
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let drawn = std::fs::read_to_string(std::env::var_os("LARP_DRAWN_PAIRS").expect("LARP_DRAWN_PAIRS")).unwrap();
        let mut by: HashMap<String, HashSet<(bool, String)>> = HashMap::new();
        visit_listed(&std::fs::read(dir.join(FILE)).unwrap(), |l| {
            let key: Vec<&str> = l.shaders.iter().map(|s| s.1.as_str()).collect();
            if let Some(g) = l.graphics() {
                by.entry(key.join(" ")).or_default().insert((g.any_order().is_some(), g.kept_in_order_by()));
            }
        });
        for line in drawn.lines() {
            let [pair, targets, times] = line.split('\t').collect::<Vec<_>>()[..] else { continue };
            for (free, why) in by.get(pair).into_iter().flatten() {
                println!("WHY\t{targets}\t{times}\t{free}\t{why}\t{pair}");
            }
        }
    }

    /// The translations of the programs `LARP_MAKE_HASHES` names, as this host's and the environment's
    /// switches make them, into the folder `LARP_ISA_OUT`: files `LARP_SHADER_REPLACE` takes, to hold a
    /// form of some programs against the installed one in the game without a build. With the number of
    /// listed pipelines that name them.
    #[test]
    #[ignore = "needs a card; LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn translations_are_written_out() {
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let out = std::path::PathBuf::from(std::env::var_os("LARP_ISA_OUT").expect("LARP_ISA_OUT"));
        let asked = std::env::var("LARP_MAKE_HASHES").unwrap_or_default();
        let asked: HashSet<&str> = asked.split(',').collect();
        crate::host::host().expect("a device");
        // (The bounds a translation holds a view's index to are the host's.)
        crate::descriptor::host::probe_view_limit();
        let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
        let mut stored = ListedShaders::new(&bytes);
        let mut had = HashMap::<(String, String), u32>::new();
        let mut pipelines = 0;
        visit_listed(&std::fs::read(dir.join(FILE)).unwrap(), |l| {
            let mut named = false;
            for (stage, h) in l.shaders.iter().filter(|(_, h)| asked.contains(h.as_str())) {
                named = true;
                let n = had.entry((h.to_string(), stage.to_string())).or_insert(0);
                *n += 1;
                if *n > 1 {
                    continue;
                }
                let Some(s) = stored.resolve(stage, h) else { continue };
                // (The title's own program, as the translator's own runs of real programs take it.)
                std::fs::write(out.join(format!("{h}.{stage}.dxbc")), &s.container).unwrap();
                match larp_shader::emit::translate(&s.container) {
                    Ok(t) => {
                        std::fs::write(out.join(format!("{h}.{stage}.dxil")), &t.dxil).unwrap();
                        // What the layer binds for it: a replacement gets the installed translation's, so
                        // only a program whose two texts are the same may stand in for it.
                        let bound = larp_shader::emit::HostShader { dxil: Vec::new(), ..t };
                        std::fs::write(out.join(format!("{h}.{stage}.bound")), format!("{bound:#?}")).unwrap();
                    }
                    Err(e) => println!("{h} {stage}: {e}"),
                }
            }
            pipelines += u32::from(named);
        });
        println!("{} programs in {pipelines} pipelines, null slot {}", had.len(), larp_shader::emit::view_heap_limit());
        let mut had: Vec<_> = had.into_iter().collect();
        had.sort_by_key(|h| std::cmp::Reverse(h.1));
        had.iter().take(25).for_each(|((h, stage), n)| println!("{n} {h} {stage}"));
    }

    /// One pipeline of each pixel program whose killed lanes go on with their quad
    /// (`larp_shader::emit::live_quad_kills`), made new on the card by eight threads: whether the
    /// form this run translates them to (`LARP_KILLS_GO_ON`) is one the driver's compiler takes.
    /// Each is said before it is made, so a crash names its eight.
    #[test]
    #[ignore = "needs a card; LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn every_live_quad_program_is_made_on_the_card() {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        crate::shader_replace::open().unwrap();
        crate::host::host().expect("a device");
        let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
        let mut stored = ListedShaders::new(&bytes);
        let mut known = HashMap::<String, bool>::new();
        let (mut jobs, mut pixels) = (Vec::new(), 0);
        let (drawn, mut in_play) = (read_key_file(&dir, DRAWN_FILE), HashSet::new());
        visit_listed(&std::fs::read(dir.join(FILE)).unwrap(), |l| {
            let Some((_, h)) = l.shaders.iter().find(|s| s.0 == "pixel") else { return };
            let fresh = !known.contains_key(h);
            let live = *known.entry(h.clone()).or_insert_with(|| {
                pixels += 1;
                stored.resolve("pixel", h).is_some_and(|s| larp_shader::emit::live_quad_kills(&s.container) > 0)
            });
            if live && drawn.contains(&l.key()) {
                in_play.insert(h.clone());
            }
            if live && fresh && let Some(shaders) = l.shaders.iter().map(|(s, h)| stored.resolve(s, h)).collect::<Option<Vec<_>>>() {
                jobs.push((shaders, l));
            }
        });
        println!("{pixels} pixel programs, {} with live quads, {} of them drawn in play", jobs.len(), in_play.len());
        let (next, made, refused, began) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0), std::time::Instant::now());
        // SAFETY of sharing: the jobs are only read; `Pending` shares the same state so.
        struct Shared<T>(T);
        unsafe impl<T> Sync for Shared<T> {}
        let jobs = &Shared(jobs);
        std::thread::scope(|t| {
            for _ in 0..8 {
                t.spawn(|| {
                    let jobs = jobs;
                    while let Some((shaders, l)) = jobs.0.get(next.fetch_add(1, Relaxed)) {
                        eprintln!("making {:?}", l.shaders);
                        let ok = super::super::host::HostPipeline::new(shaders, l.graphics().as_deref(), false).is_some();
                        if ok { &made } else { &refused }.fetch_add(1, Relaxed);
                        if !ok {
                            println!("REFUSED {:?}", l.shaders);
                        }
                    }
                });
            }
        });
        println!("made {} refused {} in {:.0} s", made.load(Relaxed), refused.load(Relaxed), began.elapsed().as_secs_f64());
        assert_eq!(refused.load(Relaxed), 0);
    }
}

#[cfg(test)]
mod shipped_list_tests {
    use super::*;

    /// A record with one shader and no state.
    fn record(hash: u64) -> Vec<u8> {
        let mut body = vec![1u8, 0];
        body.extend(hash.to_le_bytes());
        body.push(0);
        body
    }

    #[test]
    fn a_shipped_list_adds_only_what_the_own_one_lacks() {
        let dir = std::env::temp_dir().join(format!("larp-merged-list-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shipped = dir.join("shipped.bin");
        let (a, b, c) = (record(1), record(2), record(3));
        append(&shipped, 0, TAG, [&b[..], &c[..]].into_iter()).unwrap();
        // The own list, with a torn record at its end.
        let own = dir.join(FILE);
        append(&own, 0, TAG, [&a[..], &b[..]].into_iter()).unwrap();
        let mut torn = std::fs::read(&own).unwrap();
        torn.extend([40, 0, 0, 0, 1]);
        std::fs::write(&own, torn).unwrap();
        assert_eq!(merge_list(&dir, &shipped).unwrap(), 1);
        assert_eq!(merge_list(&dir, &shipped).unwrap(), 0, "a second time adds nothing");
        let bytes = std::fs::read(&own).unwrap();
        assert_eq!(bodies(&bytes), (vec![&a[..], &b[..], &c[..]], bytes.len() as u64));
        // No list yet: the shipped one whole.
        std::fs::remove_file(&own).unwrap();
        assert_eq!(merge_list(&dir, &shipped).unwrap(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stored_containers_are_found_again_and_no_longer_wanted() {
        let dir = std::env::temp_dir().join(format!("larp-shipped-list-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(wanted_containers(&dir).unwrap().is_empty(), "no list, nothing wanted");
        let (a, b) = (vec![1u8; 40], vec![2u8; 9]);
        store_containers(&dir, std::slice::from_ref(&a)).unwrap();
        store_containers(&dir, std::slice::from_ref(&b)).unwrap();
        let (stored, _) = shader_index(&dir.join(SHADERS_FILE)).unwrap();
        for c in [&a, &b] {
            assert!(stored.contains(&blake3::hash(c).to_hex()[..16]));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
