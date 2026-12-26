//! Runs a translated program for one lane on made-up inputs, on the processor: what two translations
//! of one program write is held against each other without a card (made-up inputs have hung one).
//!
//! Buffers and textures give numbers that follow from which view and which place is asked; a lane is
//! alone in its wave. What is written is kept by view and place.

use super::*;
use std::collections::{BTreeMap, HashMap as Map};

thread_local! {
    /// The lanes to run each module for as it is written, and what each wrote.
    pub(crate) static LANES: std::cell::RefCell<Option<u32>> = const { std::cell::RefCell::new(None) };
    /// The console's thread group of the program being translated.
    pub(crate) static GROUP: std::cell::Cell<[u32; 3]> = const { std::cell::Cell::new([8, 8, 1]) };
    #[allow(clippy::type_complexity)]
    pub(crate) static WROTE: std::cell::RefCell<Vec<(BTreeMap<String, u32>, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug)]
enum X {
    I(u64),
    S(Vec<X>),
}

impl X {
    fn u(&self) -> u32 {
        match self {
            X::I(x) => *x as u32,
            X::S(_) => 0,
        }
    }
    fn f(&self) -> f32 {
        f32::from_bits(self.u())
    }
}

fn mix(words: &[u32]) -> u32 {
    let mut h = 0x9e37_79b9_7f4a_7c15u64;
    for &w in words {
        h = (h ^ u64::from(w)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 29;
    }
    (h >> 7) as u32
}

/// A dword of memory: a third small counts, the others numbers up to 2.
fn number(h: u32) -> u32 {
    if h % 3 == 0 { h / 3 % 5 } else { (0.03 + (h / 3 % 4096) as f32 / 2048.0).to_bits() }
}

/// `LARP_REAL_SALT=1`: a third of what textures give is zeros, infinities and no numbers. Without them
/// two forms of a multiplication that part only there wrote the same, and one made a car's
/// reflections flicker in the game (`crate::emit::legacy_held`, 2026-12-24).
fn salted() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("LARP_REAL_SALT").is_ok_and(|v| v == "1"));
    *ON
}

fn half(h: u32) -> f32 {
    let (s, e, m) = (h >> 15 & 1, h >> 10 & 31, h & 1023);
    let v = match e {
        0 => m as f32 * 2f32.powi(-24),
        31 if m == 0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + m as f32 / 1024.0) * 2f32.powi(e as i32 - 15),
    };
    if s != 0 { -v } else { v }
}

/// Toward zero, as the card's own conversion.
fn nearest_half(f: f32) -> u32 {
    let (sign, a) = (f.to_bits() >> 16 & 0x8000, f.abs());
    if a.is_nan() {
        return sign | 0x7E00 | f.to_bits() >> 13 & 0x3FF;
    }
    if a >= 65520.0 {
        return sign | 0x7C00;
    }
    let below = to_half(a);
    let (d, u) = (a - half(below), if below == 0x7BFF { 65536.0 } else { half(below + 1) } - a);
    sign | if d < u || d == u && below & 1 == 0 { below } else { below + 1 }
}

fn to_half(f: f32) -> u32 {
    let b = f.to_bits();
    let (s, a) = (b >> 16 & 0x8000, b & 0x7fff_ffff);
    s | match a {
        _ if a > 0x7f80_0000 => 0x7e00,
        0x7f80_0000 => 0x7c00,
        _ if a >= 0x4780_0000 => 0x7bff,
        _ if a < 0x3880_0000 => (f.abs() * 2f32.powi(24)) as u32,
        _ => (a >> 13) - 0x1c000,
    }
}

struct Lane<'a> {
    m: &'a Module,
    seed: u32,
    vals: Map<u32, X>,
    /// Properties of each view, by which it is.
    kinds: Map<u32, u32>,
    wrote: BTreeMap<String, u32>,
    memory: Map<(u32, u32), u32>,
    texels: Map<(u32, [u32; 3], u32), u32>,
    shared: Map<(u32, Vec<u32>), u32>,
    calls: Map<u32, u32>,
    shifts: std::collections::HashSet<u32>,
    lists: std::collections::HashSet<u32>,
}

impl Lane<'_> {
    fn ty(&self, t: Ty) -> &TypeDef {
        &self.m.types[t.0 as usize]
    }

    fn zero(&self, t: Ty) -> X {
        match self.ty(t) {
            TypeDef::Struct(_, f) => X::S(f.iter().map(|&t| self.zero(t)).collect()),
            TypeDef::Array(n, t) => X::S(vec![self.zero(*t); *n as usize]),
            _ => X::I(0),
        }
    }

    fn get(&self, v: V) -> X {
        match v {
            V::Inst(i) => self.vals.get(&i).cloned().unwrap_or(X::I(0)),
            V::Const(i) => {
                let (t, c) = &self.m.consts[i as usize];
                match c {
                    Const::Int(x) => X::I(*x as u64),
                    Const::Float(b) => X::I(u64::from(*b)),
                    Const::Undef => self.zero(*t),
                    Const::Aggregate(xs) => X::S(xs.iter().map(|&x| self.get(V::Const(x))).collect()),
                }
            }
            V::Global(i) => X::S(vec![X::I(u64::from(i))]),
            V::Func(_) => X::I(0),
        }
    }

    fn load(&mut self, view: u32, byte: u32) -> u32 {
        // No view shows more than this: past its end a read gives zero, and a write goes nowhere.
        if u64::from(byte) >= super::super::CONSTANTS_REACH {
            return 0;
        }
        // The bytes a host view begins early by.
        if self.shifts.contains(&view) {
            // (A slot's number says it, `descriptor::stage::class`.)
            return byte / 4 % 4 * 4;
        }
        // The words of the stage's lists: a slot of the heap below the heap view's second place, or an
        // offset in the heap view.
        if self.lists.contains(&view) {
            let w = mix(&[byte, self.seed, 252]);
            return if w >> 31 != 0 { w & (super::super::CONSTANTS_IN_HEAP | 0x07FF_0000) } else { w % 999_998 };
        }
        self.memory.get(&(view, byte / 4)).copied().unwrap_or_else(|| number(mix(&[view, byte / 4, self.seed])))
    }

    fn store(&mut self, view: u32, byte: u32, x: u32) {
        if u64::from(byte) >= super::super::CONSTANTS_REACH {
            return;
        }
        self.memory.insert((view, byte / 4), x);
        self.wrote.insert(format!("b{view:x}:{byte:x}"), x);
    }

    /// A texture is smooth in its coordinates.
    fn texel(&self, view: u32, at: [f32; 4], c: u32) -> f32 {
        if salted() {
            let place = at.map(|x| if x.is_finite() { (x * 7.0) as i32 as u32 } else { 7 });
            match mix(&[view, c, self.seed, place[0], place[1], place[2], place[3]]) % 24 {
                0..4 => return 0.0,
                4 => return -0.0,
                5 | 6 => return f32::NAN,
                7 => return f32::INFINITY,
                8 => return f32::NEG_INFINITY,
                _ => {}
            }
        }
        let k = (mix(&[view, c, self.seed]) % 97) as f32 * 0.07;
        let p = at[0] * 3.1 + at[1] * 2.3 + at[2] * 1.7 + at[3] * 0.9 + k;
        (p.sin() * 0.6 + 0.62).max(0.02)
    }

    /// A cube's coordinates: the face and the place on it.
    fn cube(d: [f32; 3]) -> [f32; 3] {
        let [x, y, z] = d;
        let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
        let (f, s, t, m) = if az >= ax && az >= ay {
            (if z < 0.0 { 5.0 } else { 4.0 }, if z < 0.0 { -x } else { x }, -y, az)
        } else if ay >= ax {
            (if y < 0.0 { 3.0 } else { 2.0 }, x, if y < 0.0 { -z } else { z }, ay)
        } else {
            (if x < 0.0 { 1.0 } else { 0.0 }, if x < 0.0 { z } else { -z }, -y, ax)
        };
        [s / m, t / m, f]
    }

    fn call(&mut self, name: &str, ret: Ty, args: &[X]) -> X {
        let op = args.first().map_or(u32::MAX, X::u);
        let u = |k: usize| args.get(k).map_or(0, X::u);
        let f = |k: usize| args.get(k).map_or(0.0, X::f);
        let i = |x: u32| X::I(u64::from(x));
        let fl = |x: f32| X::I(u64::from(x.to_bits()));
        let four = |x: [u32; 4]| X::S(x.iter().map(|&x| i(x)).chain([i(1)]).collect());
        let n = { let c = self.calls.entry(op).or_default(); *c += 1; *c };
        let is16 = name.ends_with(".f16");
        // Halves are kept as f32 bits in a `half` value.
        let _ = is16;
        match op {
            6 => fl(f(1).abs()),
            7 => fl(if f(1).is_nan() { 0.0 } else { f(1).clamp(0.0, 1.0) }),
            8 => i(f(1).is_nan().into()),
            9 => i(f(1).is_infinite().into()),
            10 => i(f(1).is_finite().into()),
            12 => fl(f(1).cos()),
            13 => fl(f(1).sin()),
            14 => fl(f(1).tan()),
            15 => fl(f(1).acos()),
            16 => fl(f(1).asin()),
            17 => fl(f(1).atan()),
            21 => fl(f(1).exp2()),
            // (Below 1 as an AMD card's own is, for which `crate::emit::card_fract` leaves it: on the
            // card `the_cards_fraction_is_the_consoles`.)
            22 => fl(if crate::emit::card_fract() { (f(1) - f(1).floor()).min(f32::from_bits(0x3F7F_FFFF)) } else { f(1) - f(1).floor() }),
            23 => fl(f(1).log2()),
            24 => fl(f(1).sqrt()),
            25 => fl(1.0 / f(1).sqrt()),
            26 => fl(f(1).round_ties_even()),
            27 => fl(f(1).floor()),
            28 => fl(f(1).ceil()),
            29 => fl(f(1).trunc()),
            30 => i(u(1).reverse_bits()),
            31 => i(u(1).count_ones()),
            32 => i(if u(1) == 0 { u32::MAX } else { u(1).trailing_zeros() }),
            33 => i(if u(1) == 0 { u32::MAX } else { u(1).leading_zeros() }),
            34 => { let x = u(1) as i32; let y = if x < 0 { !x } else { x } as u32; i(if y == 0 { u32::MAX } else { y.leading_zeros() }) }
            35 => fl(f(1).max(f(2))),
            36 => fl(f(1).min(f(2))),
            37 => i((u(1) as i32).max(u(2) as i32) as u32),
            38 => i((u(1) as i32).min(u(2) as i32) as u32),
            39 => i(u(1).max(u(2))),
            40 => i(u(1).min(u(2))),
            41 => { let p = i64::from(u(1) as i32) * i64::from(u(2) as i32); X::S(vec![i((p >> 32) as u32), i(p as u32)]) }
            42 => { let p = u64::from(u(1)) * u64::from(u(2)); X::S(vec![i((p >> 32) as u32), i(p as u32)]) }
            43 => X::S(vec![i(u(1).checked_div(u(2)).unwrap_or(u32::MAX)), i(u(1).checked_rem(u(2)).unwrap_or(u32::MAX))]),
            44 => { let (r, c) = u(1).overflowing_add(u(2)); X::S(vec![i(r), i(c.into())]) }
            45 => { let (r, c) = u(1).overflowing_sub(u(2)); X::S(vec![i(r), i(c.into())]) }
            46 => fl(f(1).mul_add(f(2), f(3))),
            48 | 49 => i(u(1).wrapping_mul(u(2)).wrapping_add(u(3))),
            51 | 52 => {
                let (w, o, x) = (u(1) & 31, u(2) & 31, u(3));
                i(if w == 0 { 0 } else if op == 51 {
                    if w + o < 32 { ((x << (32 - w - o)) as i32 >> (32 - w)) as u32 } else { (x as i32 >> o) as u32 }
                } else if w + o < 32 { x << (32 - w - o) >> (32 - w) } else { x >> o })
            }
            53 => { let (w, o) = (u(1) & 31, u(2) & 31); let k = ((1u32 << w) - 1) << o; i(u(3) << o & k | u(4) & !k) }
            54 => fl(f(1) * f(3) + f(2) * f(4)),
            55 => fl(f(1) * f(4) + f(2) * f(5) + f(3) * f(6)),
            56 => fl(f(1) * f(5) + f(2) * f(6) + f(3) * f(7) + f(4) * f(8)),
            57 | 217 => { let w: Vec<u32> = args.iter().flat_map(|a| match a { X::I(x) => vec![*x as u32], X::S(s) => s.iter().map(X::u).collect() }).collect(); { let h = mix(&w); if w.get(1) == Some(&u32::from(super::super::SLOT_SHIFTS)) && w.get(4) == Some(&0) { self.shifts.insert(h); } if w.get(1) == Some(&u32::from(super::super::shader::SLOT_TABLES)) && w.get(4) == Some(&0) { self.lists.insert(h); } i(h) } }
            // (The heap view has two places.)
            218 => i(mix(&[if u(2) == 0 && u(1) == 999_998 { 606_783 } else { u(1) }, 218 + u(2)])),
            216 => {
                if let Some(X::S(p)) = args.get(2) {
                    self.kinds.insert(u(1), p[0].u());
                }
                args[1].clone()
            }
            58 | 59 => {
                let from = if op == 59 { u(2).wrapping_mul(16) } else { u(2) };
                let r = [0, 1, 2, 3].map(|k| self.load(u(1), from.wrapping_add(4 * k)));
                if op == 58 { i(r[0]) } else { X::S(r.iter().map(|&x| i(x)).collect()) }
            }
            68 | 139 => {
                let from = if op == 68 { u(2).wrapping_mul(16) } else { u(2).wrapping_add(if self.kinds.get(&u(1)).is_some_and(|k| k & 0xff == 12) { u(3).wrapping_add(u(2).wrapping_mul(63)) } else { 0 }) };
                four([0, 1, 2, 3].map(|k| self.load(u(1), from.wrapping_add(4 * k))))
            }
            69 | 140 => {
                let from = if op == 69 { u(2).wrapping_mul(16) } else { u(2).wrapping_add(if self.kinds.get(&u(1)).is_some_and(|k| k & 0xff == 12) { u(3).wrapping_add(u(2).wrapping_mul(63)) } else { 0 }) };
                (0..4).filter(|k| u(8) >> k & 1 != 0).for_each(|k| self.store(u(1), from.wrapping_add(4 * k), u(4 + k as usize)));
                X::I(0)
            }
            60..=65 | 73 | 74 => {
                let kind = self.kinds.get(&u(1)).map_or(2, |k| k & 0xff);
                let mut at = [f(3), f(4), f(5), f(6)];
                match kind {
                    5 | 9 => { let c = Self::cube([at[0], at[1], at[2]]); at = [c[0], c[1], c[2], if kind == 9 { at[3].round() } else { 0.0 }]; }
                    4 => at[3] = 0.0,
                    7 => { at[2] = at[2].round(); at[3] = 0.0; }
                    _ => { at[2] = 0.0; at[3] = 0.0; }
                }
                at[0] += (u(7) as i32) as f32 / 256.0;
                at[1] += (u(8) as i32) as f32 / 256.0;
                if op == 62 { at[3] += f(10).clamp(0.0, 9.0) * 0.1; }
                let int = name.ends_with(".i32");
                let r: Vec<f32> = (0..4).map(|c| self.texel(u(1), at, c)).collect();
                if matches!(op, 64 | 65) {
                    let r = if r[0] >= f(10) { 1.0f32 } else { 0.0 };
                    return four([r.to_bits(); 4]);
                }
                // (A `half` is held as the f32 of its value.)
                let halves = name.ends_with(".f16");
                four([0, 1, 2, 3].map(|c: usize| match r[c] {
                    v if int => (v * 7.0) as u32,
                    v if halves => half(nearest_half(v)).to_bits(),
                    v => v.to_bits(),
                }))
            }
            66 => {
                let kind = self.kinds.get(&u(1)).map_or(2, |k| k & 0xff);
                let at = [u(3).wrapping_add(u(6)), u(4).wrapping_add(u(7)), if matches!(kind, 4 | 7 | 9) { u(5) } else { 0 }];
                let p = at.map(|x| (x as i32).clamp(-9999, 9999) as f32 * 0.05);
                let int = name.ends_with(".i32");
                let r = [0u32, 1, 2, 3].map(|c| {
                    self.texels.get(&(u(1), at, c)).copied().unwrap_or_else(|| {
                        let v = self.texel(u(1), [p[0], p[1], p[2], 0.0], c);
                        if int { (v * 7.0) as u32 } else { v.to_bits() }
                    })
                });
                let r = if name.ends_with(".f16") { r.map(|v| half(nearest_half(f32::from_bits(v))).to_bits()) } else { r };
                four(r)
            }
            67 => {
                let at = [u(2), u(3), if matches!(self.kinds.get(&u(1)).map_or(2, |k| k & 0xff), 4 | 7 | 9) { u(4) } else { 0 }];
                for c in (0..4u32).filter(|c| u(9) >> c & 1 != 0) {
                    self.texels.insert((u(1), at, c), u(5 + c as usize));
                    self.wrote.insert(format!("t{:x}:{},{},{}.{c}", u(1), at[0] as i32, at[1] as i32, at[2] as i32), u(5 + c as usize));
                }
                X::I(0)
            }
            72 => X::S(vec![i(1280), i(720), i(8), i(6)]),
            78 | 79 => {
                let (view, byte) = (u(1), if op == 78 { u(3) } else { u(2) });
                let old = self.load(view, byte);
                let new = if op == 79 { if old == u(5) { u(6) } else { old } } else {
                    let x = u(6);
                    match u(2) {
                        0 => old.wrapping_add(x), 1 => old & x, 2 => old | x, 3 => old ^ x,
                        4 => (old as i32).min(x as i32) as u32, 5 => (old as i32).max(x as i32) as u32,
                        6 => old.min(x), 7 => old.max(x), _ => x,
                    }
                };
                self.store(view, byte, new);
                i(old)
            }
            80 => X::I(0),
            81 => fl(1.25),
            82 => { self.wrote.insert(format!("kill{n}"), u(1)); X::I(0) }
            83..=86 => fl(0.0),
            4 | 88..=91 => fl(0.1 + (mix(&[self.seed, u(1), u(2), u(3)]) % 1000) as f32 / 700.0),
            5 => { self.wrote.insert(format!("o{}.{}.{}", u(1), u(2), u(3)), u(4)); X::I(0) }
            93..=96 => {
                // (A thread's place in its group and its flat index agree, by the program's own group.)
                let [w, h, d] = GROUP.get().map(|n| n.max(1));
                let (id, k) = ([self.seed * 37 % 1280, self.seed * 91 % 720, self.seed * 5 % d], u(1).min(2) as usize);
                i(match op {
                    93 => id[k],
                    94 => [id[0] / w, id[1] / h, 0][k],
                    95 => [id[0] % w, id[1] % h, id[2]][k],
                    _ => (id[2] * h + id[1] % h) * w + id[0] % w,
                })
            }
            101 => X::I(u64::from(u(2)) << 32 | u64::from(u(1))),
            102 => { let X::I(d) = args[1] else { return self.zero(ret) }; X::S(vec![i(d as u32), i((d >> 32) as u32)]) }
            110 => i(1),
            111 => i(0),
            112 => i(32),
            113 | 114 | 117 | 118 | 119 | 120 | 122 | 123 => args[1].clone(),
            115 => i(1),
            116 => X::S(vec![i(u(1) & 1), i(0), i(0), i(0)]),
            121 | 136 => i(0),
            135 => i(u(1) & 1),
            130 => i(to_half(f(1))),
            131 => fl(half(u(1) & 0xffff)),
            // Ray queries end after a few steps; whatever else is asked follows from the asking.
            180 => i(u32::from(n % 4 != 0)),
            _ => {
                if matches!(self.ty(ret), TypeDef::Void) {
                    let w: Vec<u32> = args.iter().map(X::u).collect();
                    self.wrote.insert(format!("c{op}.{n}"), mix(&w));
                    return X::I(0);
                }
                let h = mix(&[op, u(1), n]);
                match self.ty(ret) {
                    TypeDef::Int(1) => i(h & 1),
                    TypeDef::Int(_) => i(h % 9),
                    TypeDef::Struct(_, t) => X::S((0..t.len() as u32).map(|k| i(number(mix(&[h, k])))).collect()),
                    _ => fl(0.05 + (h % 1000) as f32 / 600.0),
                }
            }
        }
    }

    fn step(&mut self, k: u32) {
        let inst = &self.m.insts[k as usize];
        let w = |t: &TypeDef| match t { TypeDef::Int(b) => *b, TypeDef::Half => 32, TypeDef::Double => 64, _ => 32 };
        let bits = w(self.ty(inst.ty));
        let mask = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
        let raw = |x: &X| match x { X::I(x) => *x, X::S(_) => 0 };
        let signed = |x: u64, b: u32| ((x << (64 - b)) as i64) >> (64 - b);
        let from = |l: &Self, v: V| w(l.ty(l.m.type_of(v)));
        let r = match &inst.op {
            Op::Bin(op, a, b) => {
                let (x, y) = (self.get(*a), self.get(*b));
                match self.ty(inst.ty) {
                    t @ (TypeDef::Float | TypeDef::Half) => {
                        let (x, y) = (x.f(), y.f());
                        let r = match op { Bin::Add => x + y, Bin::Sub => x - y, Bin::Mul => x * y, _ => x / y };
                        X::I(u64::from(if matches!(t, TypeDef::Half) { half(nearest_half(r)) } else { r }.to_bits()))
                    }
                    TypeDef::Double => {
                        let (x, y) = (f64::from_bits(raw(&x)), f64::from_bits(raw(&y)));
                        X::I(match op { Bin::Add => x + y, Bin::Sub => x - y, Bin::Mul => x * y, _ => x / y }.to_bits())
                    }
                    _ => {
                        let (x, y) = (raw(&x) & mask, raw(&y) & mask);
                        let s = (y as u32) & (bits - 1).max(1);
                        X::I(match op {
                            Bin::Add => x.wrapping_add(y), Bin::Sub => x.wrapping_sub(y), Bin::Mul => x.wrapping_mul(y),
                            Bin::UDiv => x.checked_div(y).unwrap_or(mask), Bin::URem => x.checked_rem(y).unwrap_or(mask),
                            Bin::SDiv => signed(x, bits).checked_div(signed(y, bits)).unwrap_or(-1) as u64,
                            Bin::Shl => x << s, Bin::LShr => x >> s, Bin::AShr => (signed(x, bits) >> s) as u64,
                            Bin::And => x & y, Bin::Or => x | y, Bin::Xor => x ^ y,
                        } & mask)
                    }
                }
            }
            Op::Cast(c, v) => {
                let (x, b) = (raw(&self.get(*v)), from(self, *v));
                let small = if b >= 64 { x } else { x & ((1 << b) - 1) };
                // (A half is kept as its f32's bits.)
                let halves = (matches!(self.ty(self.m.type_of(*v)), TypeDef::Half), matches!(self.ty(inst.ty), TypeDef::Half));
                X::I(match c {
                    Cast::Bitcast if halves == (true, false) => u64::from(to_half(f32::from_bits(x as u32))),
                    Cast::Bitcast if halves == (false, true) => u64::from(half(x as u32 & 0xffff).to_bits()),
                    Cast::Trunc | Cast::Bitcast => x,
                    Cast::ZExt => small,
                    Cast::SExt => signed(small, b) as u64,
                    Cast::FpToUi => u64::from(f32::from_bits(x as u32) as u32),
                    Cast::FpToSi => (f32::from_bits(x as u32) as i32) as u32 as u64,
                    Cast::UiToFp => u64::from((small as f32).to_bits()),
                    Cast::SiToFp => u64::from((signed(small, b) as f32).to_bits()),
                } & mask)
            }
            Op::Cmp(p, a, b) => {
                let (x, y, n) = (raw(&self.get(*a)), raw(&self.get(*b)), from(self, *a));
                let r = if *p < 16 {
                    use std::cmp::Ordering::*;
                    let o = if n == 64 { f64::from_bits(x).partial_cmp(&f64::from_bits(y)) } else { f32::from_bits(x as u32).partial_cmp(&f32::from_bits(y as u32)) };
                    match o { Some(Equal) => p & 1 != 0, Some(Greater) => p & 2 != 0, Some(Less) => p & 4 != 0, None => p & 8 != 0 }
                } else {
                    let k = if n >= 64 { u64::MAX } else { (1 << n) - 1 };
                    let (x, y) = (x & k, y & k);
                    let (s, t) = (signed(x, n), signed(y, n));
                    match *p { 32 => x == y, 33 => x != y, 34 => x > y, 35 => x >= y, 36 => x < y, 37 => x <= y, 38 => s > t, 39 => s >= t, 40 => s < t, _ => s <= t }
                };
                X::I(r.into())
            }
            Op::Select(c, a, b) => if raw(&self.get(*c)) & 1 != 0 { self.get(*a) } else { self.get(*b) },
            Op::Extract(a, k) => match self.get(*a) { X::S(s) => s.get(*k as usize).cloned().unwrap_or(X::I(0)), x => x },
            Op::Call(f, args) => {
                let args: Vec<X> = args.iter().map(|&a| self.get(a)).collect();
                self.call(&self.m.funcs[*f as usize].name, inst.ty, &args)
            }
            Op::Gep(_, p, ix) => {
                let mut at = match self.get(*p) { X::S(s) => s, x => vec![x] };
                at.extend(ix.iter().map(|&x| self.get(x)));
                X::S(at)
            }
            Op::Load(p) => { let at = self.place(*p); if let Some(Some(t)) = self.m.globals.get(at.0 as usize).map(|g| g.init) {
                let mut x = self.get(V::Const(t));
                for &k in at.1.iter().skip(1) {
                    x = match x { X::S(s) => s.get(k as usize).cloned().unwrap_or(X::I(0)), x => x };
                }
                self.vals.insert(k, x);
                return;
            }
            X::I(u64::from(self.shared.get(&at).copied().unwrap_or_else(|| number(mix(&at.1)) % 5))) }
            Op::Store(p, v) => { let (at, x) = (self.place(*p), self.get(*v).u()); self.shared.insert(at, x); X::I(0) }
            Op::AtomicRmw(op, p, v) => {
                let (at, x) = (self.place(*p), self.get(*v).u());
                let o = self.shared.get(&at).copied().unwrap_or(0);
                self.shared.insert(at, match op {
                    Rmw::Xchg => x, Rmw::Add => o.wrapping_add(x), Rmw::Sub => o.wrapping_sub(x), Rmw::And => o & x, Rmw::Or => o | x, Rmw::Xor => o ^ x,
                    Rmw::Max => (o as i32).max(x as i32) as u32, Rmw::Min => (o as i32).min(x as i32) as u32, Rmw::UMax => o.max(x), Rmw::UMin => o.min(x),
                });
                X::I(o.into())
            }
            Op::CmpXchg(p, e, v) => {
                let (at, e, x) = (self.place(*p), self.get(*e).u(), self.get(*v).u());
                let o = self.shared.get(&at).copied().unwrap_or(0);
                if o == e { self.shared.insert(at, x); }
                X::S(vec![X::I(o.into()), X::I((o == e).into())])
            }
            Op::Phi(_) => return,
        };
        self.vals.insert(k, r);
    }

    fn place(&self, p: V) -> (u32, Vec<u32>) {
        match self.get(p) { X::S(s) => (s[0].u(), s[1..].iter().map(X::u).collect()), x => (x.u(), Vec::new()) }
    }

    fn run(&mut self) -> String {
        let (mut b, mut from, mut steps) = (0usize, usize::MAX, 0u64);
        loop {
            let block = &self.m.blocks[b];
            let joined: Vec<(u32, X)> = block.phis.iter().map(|&k| {
                let Op::Phi(ins) = &self.m.insts[k as usize].op else { unreachable!() };
                (k, ins.iter().find(|x| x.1 == from).map_or(X::I(0), |x| self.get(x.0)))
            }).collect();
            self.vals.extend(joined);
            for &k in &block.body {
                self.step(k);
            }
            steps += block.body.len() as u64 + 1;
            if steps > 6_000_000 {
                return "too long".into();
            }
            from = b;
            b = match block.term { Some(Term::Br(x)) => x, Some(Term::CondBr(c, x, y)) => if self.get(c).u() & 1 != 0 { x } else { y }, _ => return format!("{steps}") };
        }
    }
}

pub(super) fn each_lane(m: &Module) {
    let Some(lanes) = LANES.with(|l| *l.borrow()) else { return };
    for seed in 1..=lanes {
        let mut l = Lane { m, seed, vals: Map::new(), kinds: Map::new(), wrote: BTreeMap::new(), memory: Map::new(), texels: Map::new(), shared: Map::new(), calls: Map::new(), shifts: Default::default(), lists: Default::default() };
        // (Each lane its own memory, so that lanes take different ways.)
        l.memory.reserve(64);
        let end = l.run();
        WROTE.with(|w| w.borrow_mut().push((l.wrote, end)));
    }
}
