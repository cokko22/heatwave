//! Draws of one pipeline together (`LARP_GATHER_DRAWS=2`, or `1` without indirect ones; off: the title's order).
//!
//! Off: 1,700 changes of the pipeline a frame became 635 and the card's frame no shorter (21.3 ms for 21.1), but
//! the submitting thread waited 7.7 to 8.4 ms a frame for the translating ones, for 6.4 to 7.1 without
//! (fifteen starts, 2026-12-25): keeping the calls costs them more than the card saves.
//!
//! Why: the card's front end takes some 0.4-0.8 us to change the program of a draw and 0.02 for the
//! draw (`crate::listbench` `what_a_draw_costs_by_what_is_set_before_it`; it holds eight draw states at
//! a time), and the title changes it 2,000 times a frame where, list by list, 800 would do: its G-buffer
//! goes back to one pair of programs up to 92 times (2026-12-24).
//!
//! What: in a list written down ([`super::thin`]) the calls that set a draw's state are kept, not made,
//! and a draw that may stand anywhere among its neighbours is kept with the state it would have had
//! ([`Snapshot`]). At the first call that is neither, the kept draws are made pipeline by pipeline, in the
//! order the pipelines first came and each pipeline's in the title's, each with its own state; then the
//! state is the title's and the call is made in its place.
//!
//! Which draws may: those whose pipeline lets the nearest win and nothing else
//! (`crate::pipeline::host::GraphicsState::any_order`): no blending, the depth written and tested, no store
//! from the pixel program; and only among those that write the same channels and stencil bits. Two of them at the very same depth in one pixel
//! may come out the other way round.
//!
//! Indirect draws too (with `2`), which were calls like any other and made the kept ones
//! each time: of 6,406 draws a frame 615 were gathered, 104 changes made 93 (2026-12-25), where by their
//! pipelines six in ten may move; and draws behind a depth pass, which test for its very depth and write
//! none. The log says which calls had the kept draws made, and why others were not kept.

use super::thin::{Kind, kind_of};

/// Draws kept before they are made.
const MOST: usize = 256;
/// Words kept before what no draw needs any more is let go.
const MOST_WORDS: usize = 1 << 15;
/// The state of a draw by place: the fixed ones, then its root parameters.
pub(super) const PLACES: usize = 40;

/// By place, which of [`Gather::values`] a draw has (0: never set).
type Snapshot = [u32; PLACES];

/// The kept calls of one list.
#[derive(Default)]
pub(crate) struct Gather {
    /// The kept calls' words, each with its header.
    words: Vec<u64>,
    /// What a place was set to: the calls that made it, by where they lie in `words`, in order.
    values: Vec<Vec<u32>>,
    /// The title's state now, and the state the list has.
    now: Option<Box<Snapshot>>,
    made: Option<Box<Snapshot>>,
    /// The kept draws: the pipeline, where the call lies, its state.
    draws: Vec<(u64, u32, Box<Snapshot>)>,
    /// The pipeline set last; a quad mask set since holds until the next, so nothing is kept then.
    pipeline: u64,
    masked: bool,
    /// Which draws the kept ones may change places with ([`crate::pipeline::host::HostPipeline::any_order`]).
    among: u64,
    /// Indirect draws are kept too ([`more`]).
    pub(super) more: bool,
    /// Changes of the pipeline among the kept draws, as the title had them and as made, since the last
    /// line ([`line`]).
    counted: [u64; 3],
    /// By call: how often it had kept draws made, and how many; behind them, draws not kept, by why.
    why: Vec<[u32; 2]>,
}

/// Behind the calls' numbers in [`Gather::why`]: draws not kept for a quad mask, for no pipeline, for one
/// whose order matters, and indirect ones that are kept only with [`more`]; kept draws made as there were
/// [`MOST`] of them, and as the next may not change places with them.
const CALLS: usize = 64;
const MASKED: usize = CALLS;
const NO_PIPELINE: usize = CALLS + 1;
const IN_ORDER: usize = CALLS + 2;
const NOT_ASKED: usize = CALLS + 3;
const FULL: usize = CALLS + 4;
const OTHERS: usize = CALLS + 5;
const WHYS: usize = CALLS + 6;

impl Gather {
    fn keep(&mut self, op: u64, args: &[u64]) -> u32 {
        let at = self.words.len() as u32;
        self.words.push(op | (args.len() as u64) << 16);
        self.words.extend_from_slice(args);
        at
    }

    /// Call `op` of the list: made, or kept. `run` makes a call; `free` says among which others, by a
    /// number, a draw with a pipeline may stand anywhere (none: in its place only).
    pub(crate) fn call(&mut self, op: u64, args: &[u64], run: &mut dyn FnMut(u64, &[u64]), free: &mut dyn FnMut(u64) -> Option<u64>) {
        match kind_of(op, args) {
            // (Of a dispatch, or of memory: no draw's.)
            Kind::Apart => run(op, args),
            Kind::Sets { place, piece } if place < PLACES => {
                let whole = piece.is_none();
                let at = self.keep(op, args);
                if self.values.is_empty() {
                    self.values.push(Vec::new());
                }
                let now = self.now.get_or_insert_with(|| Box::new([0; PLACES]));
                let mut value = if whole { Vec::new() } else { self.values[now[place] as usize].clone() };
                // A piece set again as it was takes its place among the later ones.
                if !whole {
                    let same = |&k: &u32| {
                        let k = k as usize;
                        let header = self.words[k];
                        matches!(kind_of(header & 0xffff, &self.words[k + 1..k + 1 + (header >> 16) as usize]), Kind::Sets { piece: q, .. } if q == piece)
                    };
                    value.retain(|k| !same(k));
                }
                value.push(at);
                now[place] = self.values.len() as u32;
                self.values.push(value);
                if place == super::thin::PIPELINE_PLACE {
                    (self.pipeline, self.masked) = (args[0], false);
                }
            }
            kind @ (Kind::Draw | Kind::Indirect)
                if (kind == Kind::Draw || self.more) && !self.masked && self.pipeline != 0 && let Some(among) = free(self.pipeline) =>
            {
                if among != self.among && !self.draws.is_empty() {
                    self.note(OTHERS, self.draws.len());
                    self.flush(run);
                }
                self.among = among;
                let at = self.keep(op, args);
                let now = self.now.get_or_insert_with(|| Box::new([0; PLACES])).clone();
                self.draws.push((self.pipeline, at, now));
                if self.draws.len() >= MOST {
                    self.note(FULL, MOST);
                    self.flush(run);
                }
            }
            kind => {
                if !self.draws.is_empty() {
                    self.note((op as usize).min(CALLS - 1), self.draws.len());
                }
                if matches!(kind, Kind::Draw | Kind::Indirect) {
                    let why = match kind {
                        _ if self.masked => MASKED,
                        _ if self.pipeline == 0 => NO_PIPELINE,
                        Kind::Indirect if !self.more => NOT_ASKED,
                        _ => IN_ORDER,
                    };
                    self.note(why, 1);
                }
                self.flush(run);
                self.masked |= matches!(kind, Kind::Masks);
                run(op, args);
                if matches!(kind, Kind::Starts) {
                    *self = Gather { counted: self.counted, why: std::mem::take(&mut self.why), more: self.more, ..Gather::default() };
                }
            }
        }
        if self.words.len() > MOST_WORDS && self.draws.is_empty() {
            self.shrink();
        }
    }

    /// The state of `want` on the list, from what it has.
    fn apply(&mut self, want: &Snapshot, run: &mut dyn FnMut(u64, &[u64])) {
        let made = self.made.get_or_insert_with(|| Box::new([0; PLACES]));
        for (&value, had) in want.iter().zip(made.iter_mut()) {
            if value == *had || value == 0 {
                continue;
            }
            *had = value;
            for &at in &self.values[value as usize] {
                let at = at as usize;
                let header = self.words[at];
                run(header & 0xffff, &self.words[at + 1..at + 1 + (header >> 16) as usize]);
            }
        }
    }

    /// The kept draws, made; and the title's state on the list.
    pub(crate) fn flush(&mut self, run: &mut dyn FnMut(u64, &[u64])) {
        let mut draws = std::mem::take(&mut self.draws);
        if draws.len() > 1 {
            let changes = |d: &[(u64, u32, Box<Snapshot>)]| 1 + d.windows(2).filter(|w| w[0].0 != w[1].0).count() as u64;
            let before = changes(&draws);
            let mut first: Vec<u64> = Vec::new();
            for d in &draws {
                if !first.contains(&d.0) {
                    first.push(d.0);
                }
            }
            // (Those the list has the pipeline of already come first.)
            draws.sort_by_key(|d| first.iter().position(|&p| p == d.0));
            self.counted[0] += before;
            self.counted[1] += first.len() as u64;
            self.counted[2] += draws.len() as u64;
        }
        for (_, at, state) in draws.drain(..) {
            self.apply(&state, run);
            let at = at as usize;
            let header = self.words[at];
            run(header & 0xffff, &self.words[at + 1..at + 1 + (header >> 16) as usize]);
        }
        self.draws = draws;
        if let Some(now) = self.now.clone() {
            self.apply(&now, run);
        }
        if self.words.len() > MOST_WORDS {
            self.shrink();
        }
    }

    /// Lets go of the words and values no place has now. (No draw is kept, and the list has the title's
    /// state or is given it at the next flush.)
    fn shrink(&mut self) {
        let (words, values) = (std::mem::take(&mut self.words), std::mem::take(&mut self.values));
        self.values.push(Vec::new());
        let Some(now) = self.now.as_mut() else { return };
        for place in 0..PLACES {
            let had = now[place];
            if had == 0 {
                continue;
            }
            let value = values[had as usize]
                .iter()
                .map(|&at| {
                    let at = at as usize;
                    let to = self.words.len() as u32;
                    self.words.extend_from_slice(&words[at..at + 1 + (words[at] >> 16) as usize]);
                    to
                })
                .collect();
            now[place] = self.values.len() as u32;
            // (What the list had is known only where it is the same value.)
            if let Some(made) = self.made.as_mut() {
                made[place] = if made[place] == had { now[place] } else { u32::MAX };
            }
            self.values.push(value);
        }
    }

    fn note(&mut self, why: usize, draws: usize) {
        if self.why.is_empty() {
            self.why.resize(WHYS, [0; 2]);
        }
        let w = &mut self.why[why];
        *w = [w[0] + 1, w[1] + draws as u32];
    }

    /// Adds why draws were made or not kept to all lists' counts.
    pub(super) fn said_why(&mut self) {
        for (all, w) in WHY.iter().zip(&mut self.why) {
            for (all, n) in all.iter().zip(std::mem::take(w)) {
                if n != 0 {
                    all.fetch_add(u64::from(n), std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
    }

    /// Changes of the pipeline as the title had them, as made, and the draws among them, since asked last.
    pub(crate) fn counts(&mut self) -> [u64; 3] {
        std::mem::take(&mut self.counted)
    }
}

/// Whether draws are gathered (`LARP_GATHER_DRAWS=1` or `2`).
pub(crate) fn on() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| matches!(std::env::var("LARP_GATHER_DRAWS").as_deref().map(str::trim), Ok("1" | "2")));
    *ON
}

/// Whether indirect draws and those behind a depth pass are gathered too (`LARP_GATHER_DRAWS=2`).
pub(crate) fn more() -> bool {
    static MORE: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("LARP_GATHER_DRAWS").as_deref().map(str::trim) == Ok("2"));
    *MORE
}

/// [`Gather::why`] of all lists since the last line.
static WHY: [[std::sync::atomic::AtomicU64; 2]; WHYS] = [const { [const { std::sync::atomic::AtomicU64::new(0) }; 2] }; WHYS];

/// What had the kept draws made, and what kept others from being kept, the most first: times and draws a frame.
fn whys(frames: f64) -> String {
    let mut all: Vec<(String, f64, f64)> = Vec::new();
    for (i, w) in WHY.iter().enumerate() {
        let [times, draws] = w.each_ref().map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames.max(1.0));
        if times < 0.5 {
            continue;
        }
        let name = match i {
            MASKED => "not kept: a quad mask".to_owned(),
            NO_PIPELINE => "not kept: no pipeline".to_owned(),
            IN_ORDER => "not kept: their order matters".to_owned(),
            NOT_ASKED => "not kept: indirect".to_owned(),
            FULL => "made: enough kept".to_owned(),
            OTHERS => "made: the next is of another kind".to_owned(),
            _ => format!("made: {}", super::thin::op_name(i as u64)),
        };
        all.push((name, times, draws));
    }
    all.sort_by(|a, b| b.2.total_cmp(&a.2));
    all.iter().take(12).map(|(n, t, d)| format!("{n} {t:.0}x {d:.0}")).collect::<Vec<_>>().join("; ")
}

/// Counts of all lists since the last line.
pub(super) static COUNTED: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// The log's line, of `frames` frames.
pub(crate) fn line(frames: f64) -> Option<String> {
    let [before, after, draws] = COUNTED.each_ref().map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames.max(1.0));
    (draws > 0.0).then(|| {
        format!("draws of one pipeline together, a frame: {draws:.0} draws with {after:.0} changes of the pipeline for the title's {before:.0} (LARP_GATHER_DRAWS=0: as the title has them). Times and draws: {}", whys(frames))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::thin::test_ops as ops;
    use std::collections::BTreeMap;

    type Found = BTreeMap<(usize, u64), Vec<u64>>;

    /// What a list was asked, by a reader that keeps state as a list does: each draw with all it reads.
    #[derive(Default)]
    struct List {
        state: BTreeMap<(usize, u64), Vec<u64>>,
        pipeline: u64,
        mask: u64,
        /// Draws and other calls, with the state they found.
        seen: Vec<(u64, Vec<u64>, BTreeMap<(usize, u64), Vec<u64>>, u64)>,
    }

    impl List {
        fn call(&mut self, op: u64, args: &[u64]) {
            match kind_of(op, args) {
                Kind::Sets { place, piece } => {
                    if piece.is_none() {
                        self.state.retain(|k, _| k.0 != place);
                    }
                    self.state.insert((place, piece.unwrap_or(0)), args.to_vec());
                    if place == crate::list::thin::PIPELINE_PLACE {
                        (self.pipeline, self.mask) = (args[0], 0);
                    }
                }
                Kind::Masks => self.mask = args[0],
                Kind::Starts => {
                    self.state.clear();
                    (self.pipeline, self.mask) = (0, 0);
                    self.seen.push((op, args.to_vec(), BTreeMap::new(), 0));
                }
                _ => self.seen.push((op, args.to_vec(), self.state.clone(), self.mask)),
            }
        }
    }

    /// Draw `b` is `a` and finds all that `a` had. (What was never set in the list before `a` it may find
    /// set by a later one: nothing reads that.)
    fn same(a: &(u64, Vec<u64>, Found, u64), b: &(u64, Vec<u64>, Found, u64), round: u64) {
        assert_eq!((a.0, &a.1, a.3), (b.0, &b.1, b.3), "round {round}");
        for (k, v) in &a.2 {
            assert_eq!(b.2.get(k), Some(v), "round {round}, {k:?} of draw {:?}", a.1);
        }
        // Of what it had, nothing was set over behind it: a whole value of a place stands alone.
        for (k, _) in a.2.iter().filter(|(k, _)| k.1 == 0) {
            assert_eq!(b.2.keys().filter(|q| q.0 == k.0).count(), a.2.keys().filter(|q| q.0 == k.0).count(), "round {round}, {k:?}");
        }
    }

    /// Random lists: every draw is made once with the state it had in the title's order, a call that is no
    /// free draw stands behind exactly the calls it stood behind, one pipeline's draws keep their order,
    /// and no pipeline comes twice between two such calls.
    #[test]
    fn every_draw_keeps_its_state_and_every_other_call_its_place() {
        let mut x = 7u64;
        let mut next = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 11) % n
        };
        let mut fewer = 0;
        for round in 0..3000 {
            let calls: Vec<(u64, Vec<u64>)> = (0..next(400) + 5).map(|n| ops::random(n, round, &mut next)).collect();
            // (Programs in two kinds that may not mix, and some that keep their place.)
            let among = |p: u64| [Some(1), Some(1), Some(2), None][(p % 4) as usize];
            let mut plain = List::default();
            calls.iter().for_each(|(op, args)| plain.call(*op, args));
            let mut gathered = List::default();
            // (Every other list with indirect draws kept too.)
            let more = round % 2 == 0;
            let mut g = Gather { more, ..Gather::default() };
            for (op, args) in &calls {
                g.call(*op, args, &mut |op, args| gathered.call(op, args), &mut |p| among(p));
            }
            g.flush(&mut |op, args| gathered.call(op, args));
            assert_eq!(plain.state, gathered.state, "round {round}: the state at the end");
            assert_eq!(plain.seen.len(), gathered.seen.len(), "round {round}");
            let movable = |c: &(u64, Vec<u64>, BTreeMap<(usize, u64), Vec<u64>>, u64)| {
                let draw = match kind_of(c.0, &c.1) {
                    Kind::Draw => true,
                    Kind::Indirect => more,
                    _ => false,
                };
                let p = c.2.get(&(crate::list::thin::PIPELINE_PLACE, 0)).filter(|_| draw && c.3 == 0);
                p.and_then(|p| among(p[0]))
            };
            let mut at = 0;
            while at < plain.seen.len() {
                let Some(kind) = movable(&plain.seen[at]) else {
                    assert_eq!(plain.seen[at], gathered.seen[at], "round {round}, call {at}");
                    at += 1;
                    continue;
                };
                let end = at + plain.seen[at..].iter().take_while(|c| movable(c) == Some(kind)).count();
                let (mut a, mut b) = (plain.seen[at..end].to_vec(), gathered.seen[at..end].to_vec());
                let of = |c: &(u64, Vec<u64>, BTreeMap<(usize, u64), Vec<u64>>, u64)| c.2[&(crate::list::thin::PIPELINE_PLACE, 0)][0];
                let turns = |v: &[(u64, Vec<u64>, BTreeMap<(usize, u64), Vec<u64>>, u64)]| v.windows(2).filter(|w| of(&w[0]) != of(&w[1])).count();
                fewer += turns(&a) - turns(&b).min(turns(&a));
                // One pipeline's in their order: a stable sort of both is the same.
                a.sort_by_key(|c| of(c));
                b.sort_by_key(|c| of(c));
                a.iter().zip(&b).for_each(|(a, b)| same(a, b, round));
                at = end;
            }
        }
        assert!(fewer > 1_000, "{fewer} changes fewer: hardly anything was gathered");
    }

    /// The words are let go as the list goes on, and nothing is lost with them.
    #[test]
    fn a_long_list_keeps_few_words() {
        let mut g = Gather::default();
        let mut list = List::default();
        let mut plain = List::default();
        for n in 0..60_000u64 {
            for (op, args) in [ops::pipeline(8 + n % 5 * 4), ops::table(n % 7, n), ops::draw(n)] {
                plain.call(op, &args);
                g.call(op, &args, &mut |op, args| list.call(op, args), &mut |_| Some(1));
            }
            assert!(g.words.len() < MOST_WORDS + 4096, "{} words at {n}", g.words.len());
        }
        g.flush(&mut |op, args| list.call(op, args));
        assert_eq!(plain.state, list.state);
        let (mut a, mut b) = (plain.seen, list.seen);
        a.sort_by(|x, y| x.1.cmp(&y.1));
        b.sort_by(|x, y| x.1.cmp(&y.1));
        a.iter().zip(&b).for_each(|(a, b)| same(a, b, 0));
        assert_eq!(a.len(), b.len());
    }
}
