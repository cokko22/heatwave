//! The lighting at the console's own rate (`LARP_TURNS=1`; off unless asked).
//!
//! The Series S draws 30 frames a second, so it traces its rays, fills its light caches and its sky
//! 30 times a second. Here the same work ran in every frame, 45 to 60 times a second: about 5 of the
//! 22 ms a frame of the card's time (whole frame in order, 2026-12-25). With this on it is done for
//! two frames and left out for two, in two groups that take opposite turns, so that every frame has
//! about the same to do:
//! - [`Group::Rays`]: the screen's probes, the rays of reflections, what they hit;
//! - [`Group::Caches`]: the irradiance cache, the clouds and the sky, the rays behind glass.
//!
//! What a group leaves out keeps its results of the frame before. The title's own passes behind them
//! run in every frame as ever (`CS_FinalGather_*`, `CS_*TemporalResolve*`, the spatial filters): they
//! carry the light along with what moves, by each frame's own motion.
//!
//! Two frames and not one: the title keeps many of these textures twice, writes one and reads the
//! other, and changes them over each frame. After two frames done the newest is where the next one
//! done looks for it, also behind two left out; and what a pass does in halves by the frame's number
//! (checkerboards) is done whole.
//!
//! **Which frame** a list belongs to is not said by the presents (the title posts them, and may record
//! the next frame before one is counted). It is counted here, from the lists themselves: the title
//! records a frame's lists on several threads, but no list of the next frame before the last of this
//! one, and each list that holds such work begins with a program no other list of the frame begins
//! with. So the first of those that comes a second time begins the next frame ([`Frames::of`]).
//!
//! **Where**: the title's calls are written down first (`crate::list::thin`); a dispatch left out is not
//! written down. So this needs `LARP_DEFER_LISTS=1`, and nothing of the translation knows of it.
//!
//! **What is kept** must still be there two frames later: the title's passes share memory in its alias
//! pool, and it lets every texture go at a frame's end and takes it again with its contents given up. So
//! each has memory of its own while this is on (`crate::cardmem::share_pool`, some 700 MB), and one that
//! only shaders write is not given up ([`Kept`], in `crate::barriers`).
//!
//! Work that is started by counts a left out pass makes needs nothing: the title clears the counts in
//! every frame (`CS_ClearShaderBins`), so its hundreds of `CS_RaytracingResolve` find nothing to do.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Work that is done and left out together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Group {
    Rays,
    Caches,
}

/// What a program is to the turns.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Part {
    /// Nothing: runs in every frame.
    #[default]
    None,
    /// Of a group.
    Of(Group),
    /// Used by both: of the group whose program the list ran last.
    ByPlace,
}

/// What the program named `name` is (with its group and hash, as its container has it).
fn part_of(name: &str) -> Part {
    let n = name.rsplit(':').next().unwrap_or(name);
    let starts = |of: &[&str]| of.iter().any(|s| n.starts_with(s));
    // Carry the light from frame to frame by each frame's motion, or are the view's own: always.
    if n.contains("TemporalResolve") || starts(&["CS_ScreenProbes_Upscale", "CS_SkyRadianceCache_Camera"]) {
        return Part::None;
    }
    if starts(&[
        "CS_ScreenProbes_",
        "CS_ScreenProbe_RayMiss",
        "CS_Primary_",
        "CS_RayPrePass_Opaque",
        "CS_RayPrePass_Water",
        "CS_Alpha_",
        "CS_GatherAlphaVBuffer",
        "CS_ShadeAlpha",
        "CS_VarianceFilterAlpha",
        "CS_SpatialFilterAlpha",
    ]) {
        return Part::Of(Group::Rays);
    }
    if starts(&[
        "CS_IrradianceCache_",
        "CS_CloudDensityField",
        "CS_CloudMap",
        "CS_CloudMultiScatteringCache",
        "CS_DensityMap",
        "CS_DensityShadow",
        "CS_MultipleScattering",
        "CS_SkyView",
        "CS_SkyRadianceCache",
        "CS_AmbientCubeIBR",
        "CS_SkyAtmosphereLUT",
        "CS_RayPrePass_Alpha",
    ]) {
        return Part::Of(Group::Caches);
    }
    if starts(&[
        "CS_RaytraceVBuffer",
        "CS_GenerateRayBins",
        "CS_GenerateRayBinOffsets",
        "CS_RayBudgeting_Accumulate",
        "CS_RayBudgeting_Cull",
        "CS_GenerateShaderBins_Tiled",
        "CS_VirtualTable_",
        "CS_RayMiss",
        "CS_ResolveScreenSpace",
    ]) {
        return Part::ByPlace;
    }
    Part::None
}

/// What the `stage` shader with `container` is ([`part_of`]); nothing while this is off.
pub(crate) fn of_container(stage: &str, container: &[u8]) -> Part {
    if stage != "compute" || !on() {
        return Part::None;
    }
    crate::cullfirst::program_name(container).map_or(Part::None, part_of)
}

/// Which groups take turns (`LARP_TURNS`: `1` both, `rays` or `caches` one of them): Rays, Caches.
fn asked() -> [bool; 2] {
    static ASKED: std::sync::OnceLock<[bool; 2]> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| {
        let value = std::env::var("LARP_TURNS").unwrap_or_default().trim().to_ascii_lowercase();
        let which = parse(&value);
        if which != [false; 2] {
            tracing::info!(rays = which[0], caches = which[1], "lighting in turns: two frames done, two left out (LARP_TURNS)");
        }
        which
    })
}

fn parse(value: &str) -> [bool; 2] {
    match value {
        "1" | "on" | "true" | "yes" | "both" => [true; 2],
        "rays" => [true, false],
        "caches" => [false, true],
        _ => [false; 2],
    }
}

/// Whether anything takes turns.
pub(crate) fn on() -> bool {
    asked() != [false; 2]
}

/// The frames after which the turns begin anew.
const ROUND: u64 = 34;
/// Frames done whole behind a stop of this work (a load, a menu).
const FRESH: u64 = 8;
/// A stop: longer than any frame of play.
const STOP: std::time::Duration = std::time::Duration::from_millis(250);

/// Whether `group` is left out in frame `frame`. Two and two, the groups opposite; the last two frames of
/// a round are done by both, which moves the turns on by two: else the same numbers modulo 4 were done
/// for good, and what the title picks by the frame's number (the places of samples) half used.
fn rests(group: Group, frame: u64) -> bool {
    let at = frame % ROUND;
    if at >= ROUND - 2 {
        return false;
    }
    let turn = (at >> 1 & 1) as usize;
    turn != group as usize
}

/// The frames as the lists tell them (the module's notes).
struct Frames {
    now: u64,
    /// The first frame that takes turns again.
    from: u64,
    begun: Option<std::time::Instant>,
    /// The lists of this frame so far; and since the last line: frames, those with other lists than
    /// the one before, and the frame before's lists.
    lists: u32,
    before: u32,
    other: u32,
}

static FRAMES: Mutex<Frames> = Mutex::new(Frames { now: 0, from: FRESH, begun: None, lists: 0, before: 0, other: 0 });
/// Dispatches left out since the last line.
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

impl Frames {
    /// The frame of a list whose first such program was last seen in frame `seen` (0: never).
    fn of(&mut self, seen: u64, at: std::time::Instant) -> u64 {
        if seen == self.now {
            self.now += 1;
            if self.begun.is_none_or(|b| at.saturating_duration_since(b) > STOP) {
                self.from = self.now + FRESH;
            }
            self.begun = Some(at);
            self.other += u32::from(self.lists != self.before);
            self.before = std::mem::take(&mut self.lists);
        }
        self.lists += 1;
        self.now
    }
}

/// What a pipeline keeps for this: what its program is, and the frame it last began a list in.
#[derive(Default)]
pub(crate) struct Seen {
    pub(crate) part: Part,
    frame: AtomicU64,
}

impl Seen {
    pub(crate) fn new(part: Part) -> Seen {
        Seen { part, frame: AtomicU64::new(0) }
    }
}

/// Where a list being written down is: its frame, once known, and the group of the last program.
#[derive(Default, Clone, Copy)]
pub(crate) struct Place {
    /// (frame, whether frames take turns yet)
    frame: Option<(u64, bool)>,
    group: Option<Group>,
    /// The program bound now is left out.
    pub(crate) resting: bool,
}

impl Place {
    /// The title binds a pipeline (`seen`: its; none for one that has none).
    pub(crate) fn bound(&mut self, seen: Option<&Seen>) {
        let group = match seen.map_or(Part::None, |s| s.part) {
            Part::None => None,
            Part::Of(group) => {
                self.group = Some(group);
                Some(group)
            }
            Part::ByPlace => self.group,
        };
        let (Some(group), Some(seen)) = (group, seen) else {
            self.resting = false;
            return;
        };
        let (frame, turns) = *self.frame.get_or_insert_with(|| {
            let mut frames = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
            let frame = frames.of(seen.frame.load(Relaxed), std::time::Instant::now());
            seen.frame.store(frame, Relaxed);
            if frame.is_multiple_of(300) && frames.lists == 1 {
                let (lists, other) = (frames.before, std::mem::take(&mut frames.other));
                tracing::info!(
                    "lighting in turns: {:.1} dispatches left out a frame; {} lists a frame, {} of 300 frames had other numbers than the \
                     one before",
                    LEFT_OUT.swap(0, Relaxed) as f64 / 300.0,
                    lists,
                    other,
                );
            }
            (frame, frame >= frames.from)
        });
        self.resting = turns && asked()[group as usize] && rests(group, frame);
    }

    /// A dispatch that is not written down.
    pub(crate) fn left_out(&self) {
        LEFT_OUT.fetch_add(1, Relaxed);
    }
}

/// How a texture that only shaders write keeps what it holds from frame to frame: the title lets it go at
/// a frame's end (into the undefined layout) and takes it again with its contents given up. With memory
/// of its own it can stay in the layout shaders write in meanwhile.
#[derive(Default)]
pub(crate) struct Kept {
    /// It was let go into the shaders' layout, as from then on every time.
    stays: AtomicBool,
    /// Its last taking into use was for shaders to write.
    shaders: AtomicBool,
    /// Taken into use for something else once: left as the title has it, for good.
    other: AtomicBool,
}

impl Kept {
    /// The layouts and flags to give the host for the title's entry with `layout` and `flags`.
    pub(crate) fn entry(&self, layout: [u32; 2], flags: u32) -> ([u32; 2], u32) {
        use crate::barriers::{LAYOUT_UNDEFINED as UNDEFINED, LAYOUT_UNORDERED_ACCESS as SHADERS};
        let as_it_is = (layout, flags);
        match layout {
            [UNDEFINED, UNDEFINED] => as_it_is,
            [UNDEFINED, to] => {
                if to != SHADERS {
                    self.other.store(true, Relaxed);
                }
                self.shaders.store(to == SHADERS, Relaxed);
                if self.other.load(Relaxed) || !self.stays.load(Relaxed) { as_it_is } else { ([SHADERS, to], 0) }
            }
            [from, UNDEFINED] if self.shaders.load(Relaxed) && !self.other.load(Relaxed) => {
                self.stays.store(true, Relaxed);
                ([from, SHADERS], 0)
            }
            _ => as_it_is,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn programs_are_told_by_name() {
        for (name, part) in [
            ("g:CS_ScreenProbes_ActivateRays_0123abcd", Part::Of(Group::Rays)),
            ("CS_ScreenProbes_TemporalResolve_ReflectiveCaustics_0123abcd", Part::None),
            ("CS_TemporalResolve2_Opaque_FrameStatistics_0123abcd", Part::None),
            ("CS_FinalGather_0_1_1_0_0123abcd", Part::None),
            ("CS_IrradianceCache_Shade_0123abcd", Part::Of(Group::Caches)),
            ("CS_SkyRadianceCache_0123abcd", Part::Of(Group::Caches)),
            ("CS_SkyRadianceCache_Camera_Gather_0123abcd", Part::None),
            ("CS_RayPrePass_Alpha_0123abcd", Part::Of(Group::Caches)),
            ("CS_RayPrePass_Opaque_SSR_0123abcd", Part::Of(Group::Rays)),
            ("CS_RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar_0123abcd", Part::ByPlace),
            ("CS_RaytracingResolve_0123abcd", Part::None),
            ("CS_ClearShaderBins_0123abcd", Part::None),
            ("CS_BatchCullMeshlets_445ed429", Part::None),
        ] {
            assert_eq!(part_of(name), part, "{name}");
        }
        assert_eq!(parse("1"), [true; 2]);
        assert_eq!(parse("caches"), [false, true]);
        assert_eq!(parse(""), [false; 2]);
        assert_eq!(parse("0"), [false; 2]);
    }

    /// One group at least works in every frame, each about half of them, always two whole frames that
    /// begin with an even one (the title's pairs of textures), and never more than four are left out.
    #[test]
    fn the_groups_take_opposite_turns_two_frames_at_a_time() {
        for group in [Group::Rays, Group::Caches] {
            let done: Vec<bool> = (0..ROUND * 8).map(|f| !rests(group, f)).collect();
            assert!(done.chunks(2).all(|p| p[0] == p[1]));
            let half = done.iter().filter(|d| **d).count() as f64 / done.len() as f64;
            assert!((0.5..0.54).contains(&half), "{group:?} {half}");
            let longest = done.split(|d| *d).map(<[bool]>::len).max();
            assert!(longest <= Some(4), "{group:?} left out for {longest:?}");
            for m in [2u64, 4, 8, 16] {
                let of: std::collections::HashSet<u64> = (0..ROUND * 8).filter(|&f| !rests(group, f)).map(|f| f % m).collect();
                assert_eq!(of.len() as u64, m, "{group:?}: every number modulo {m} is done");
            }
        }
        assert!((0..ROUND * 8).all(|f| !(rests(Group::Rays, f) && rests(Group::Caches, f))));
    }

    /// The first program that comes again begins the next frame, whichever list is recorded first; one
    /// that was not in the frame before does not.
    #[test]
    fn frames_are_told_by_the_lists() {
        let mut frames = Frames { now: 0, from: FRESH, begun: None, lists: 0, before: 0, other: 0 };
        let t = Instant::now();
        let mut seen = [0u64; 4];
        let mut list = |i: usize, at: u64, frames: &mut Frames| {
            seen[i] = frames.of(seen[i], t + Duration::from_millis(at));
            seen[i]
        };
        assert_eq!([0, 1, 2].map(|i| list(i, 0, &mut frames)), [1; 3]);
        assert_eq!([2, 0, 1].map(|i| list(i, 16, &mut frames)), [2; 3]);
        assert_eq!([1, 3, 2, 0].map(|i| list(i, 32, &mut frames)), [3; 4], "a new list in the middle");
        assert_eq!([3, 0, 1, 2].map(|i| list(i, 48, &mut frames)), [4; 4]);
        assert_eq!(frames.from, 1 + FRESH);
        assert_eq!(list(0, 2_000, &mut frames), 5);
        assert_eq!(frames.from, 5 + FRESH, "whole frames behind a stop");
    }

    #[test]
    fn a_texture_shaders_write_stays_and_others_go_as_the_title_says() {
        const U: u32 = u32::MAX;
        let kept = Kept::default();
        assert_eq!(kept.entry([U, 3], 1), ([U, 3], 1), "the first time its contents are nobody's");
        assert_eq!(kept.entry([3, 6], 0), ([3, 6], 0));
        assert_eq!(kept.entry([6, U], 0), ([6, 3], 0));
        for _ in 0..3 {
            assert_eq!(kept.entry([U, 3], 1), ([3, 3], 0));
            assert_eq!(kept.entry([6, U], 0), ([6, 3], 0));
        }
        let drawn = Kept::default();
        for _ in 0..2 {
            assert_eq!(drawn.entry([U, 2], 1), ([U, 2], 1));
            assert_eq!(drawn.entry([6, U], 0), ([6, U], 0));
        }
        assert_eq!(drawn.entry([U, 3], 1), ([U, 3], 1), "drawn into once: never kept");
        assert_eq!(drawn.entry([6, U], 0), ([6, U], 0));
    }
}
