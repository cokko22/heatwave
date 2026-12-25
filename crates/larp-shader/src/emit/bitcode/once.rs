//! Mesh programs write each output once (`LARP_MESH_ONCE=0`: as they come).
//!
//! Why: AMD's compiler lets a mesh program's thread export its vertex and its primitive as they are, as the
//! console's do, but only where each output has one write in the program, at `SV_GroupIndex`. With a second
//! write of any primitive or vertex it keeps every output of the group in the group's memory, waits for the
//! group, reads all back and exports then: 11 to 31 KB a group for 1 (RX 6650 XT, driver 32.0.21045, forms
//! compiled one by one, 2026-12-26). A pair of compute units has 128 KB, so four or five groups of the
//! title's figures and vehicles fill it, a quarter of the waves it could hold: the card stood at 10 to 24%
//! while the world was drawn, 6 ms of a frame of 21.
//!
//! The translation writes a primitive as culled first and as the console exports it later, at each place the
//! console does. Here the writes of one output become one, at the program's end: of the value the last of
//! them on the way there had, or what stands for none (a culled primitive, a vertex at 0).

use super::{Module, Op, Term, V, pred};

/// The writes of one output: where, in order, with the values.
struct Output {
    /// The call's function and type, its operands as the first write has them.
    call: (u32, super::Ty, Vec<V>),
    /// Which operands are values.
    values: std::ops::Range<usize>,
    /// Which operand of the counts' call bounds the thread.
    bound: usize,
    writes: Vec<(usize, u32, Vec<V>)>,
}

impl Module {
    /// Each output of a mesh program that has several writes, all at the thread's own index, is written once,
    /// where the program ends. How many outputs that were.
    pub(crate) fn write_mesh_outputs_once(&mut self) -> usize {
        let mut counts = None;
        let mut found: Vec<((String, Vec<V>), Output)> = Vec::new();
        for (b, block) in self.blocks.iter().enumerate() {
            for &i in &block.body {
                let inst = &self.insts[i as usize];
                let Op::Call(f, args) = &inst.op else { continue };
                let name = self.funcs[*f as usize].name.as_str();
                // (Operands: the index of a primitive and its three vertices; the element, row, column,
                // value and index of a vertex's.)
                let (key, values, bound) = if name == "dx.op.emitIndices" {
                    (vec![args[1]], 2..5, 2)
                } else if name.starts_with("dx.op.storeVertexOutput") {
                    (vec![args[1], args[2], args[3], args[5]], 4..5, 1)
                } else {
                    if name == "dx.op.setMeshOutputCounts" {
                        counts = Some((b, args.clone()));
                    }
                    continue;
                };
                let write = (b, i, args[values.clone()].to_vec());
                let key = (name.to_owned(), key);
                match found.iter_mut().find(|o| o.0 == key) {
                    Some(o) => o.1.writes.push(write),
                    None => found.push((key, Output { call: (*f, inst.ty, args.clone()), values, bound, writes: vec![write] })),
                }
            }
        }
        let Some((at, counts)) = counts else { return 0 };
        let mut outputs: Vec<Output> = found.into_iter().map(|o| o.1).filter(|o| o.writes.len() > 1).collect();
        if outputs.is_empty() {
            return 0;
        }
        let idom_of = |m: &Module| {
            let tree = m.dominator_tree();
            let mut idom = vec![usize::MAX; m.blocks.len()];
            for (b, below) in tree.children.iter().enumerate() {
                for &c in below {
                    idom[c] = b;
                }
            }
            if let Some(&first) = tree.order.first() {
                idom[first] = first;
            }
            (tree, idom)
        };
        // Every way out behind the counts' call leads to one end. (One ahead of it writes nothing.)
        let (tree, idom) = idom_of(self);
        let ends: Vec<usize> =
            tree.order.iter().copied().filter(|&b| matches!(self.blocks[b].term, Some(Term::Ret)) && Self::dominates(&idom, at, b)).collect();
        if ends.is_empty() {
            return 0;
        }
        let end = self.new_block();
        for b in ends {
            self.blocks[b].term = Some(Term::Br(end));
        }
        self.terminate(end, Term::Ret);
        let (tree, idom) = idom_of(self);
        // Where ways with different values may meet, from each block on.
        let mut meets = vec![Vec::new(); self.blocks.len()];
        for &b in &tree.order {
            if tree.preds[b].len() < 2 {
                continue;
            }
            for &p in &tree.preds[b] {
                let mut r = p;
                while r != idom[b] && idom[r] != usize::MAX {
                    if !meets[r].contains(&b) {
                        meets[r].push(b);
                    }
                    if idom[r] == r {
                        break;
                    }
                    r = idom[r];
                }
            }
        }
        for o in &mut outputs {
            // (The block's own order: several writes may share one.)
            let place = |m: &Module, w: &(usize, u32, Vec<V>)| m.blocks[w.0].body.iter().position(|&i| i == w.1);
            o.writes.sort_by_key(|w| (w.0, place(self, w)));
            let types: Vec<_> = o.writes[0].2.iter().map(|&v| self.type_of(v)).collect();
            let f32t = self.float();
            let nothing: Vec<V> = types.iter().map(|&t| if t == f32t { self.f32(0) } else { self.i32(0) }).collect();
            let mut joins = std::collections::BTreeMap::new();
            let mut work: Vec<usize> = o.writes.iter().map(|w| w.0).collect();
            while let Some(b) = work.pop() {
                for &j in &meets[b] {
                    if !joins.contains_key(&j) {
                        let phis: Vec<V> = types.iter().map(|&t| self.phi(j, t)).collect();
                        joins.insert(j, phis);
                        work.push(j);
                    }
                }
            }
            let mut out: Vec<Vec<V>> = vec![nothing.clone(); self.blocks.len()];
            for &b in &tree.order {
                let mut now = match joins.get(&b) {
                    Some(phis) => phis.clone(),
                    None if idom[b] == b => nothing.clone(),
                    None => out[idom[b]].clone(),
                };
                if let Some(w) = o.writes.iter().filter(|w| w.0 == b).next_back() {
                    now = w.2.clone();
                }
                out[b] = now;
            }
            for (&j, phis) in &joins {
                for (k, &phi) in phis.iter().enumerate() {
                    self.set_phi(phi, tree.preds[j].iter().map(|&p| (out[p][k], p)).collect());
                }
            }
            for w in &o.writes {
                self.blocks[w.0].body.retain(|&i| i != w.1);
            }
            o.call.2[o.values.clone()].copy_from_slice(&out[end]);
        }
        let written = outputs.len();
        // The writes, each kind behind one guard: a thread at or past the count writes none.
        let mut cur = end;
        for bound in [1, 2] {
            let of: Vec<&Output> = outputs.iter().filter(|o| o.bound == bound).collect();
            let Some(first) = of.first() else { continue };
            let index = if bound == 2 { first.call.2[1] } else { first.call.2[5] };
            let (then, next) = (self.new_block(), self.new_block());
            let inside = self.cmp(cur, pred::IULT, index, counts[bound]);
            self.blocks[cur].term = Some(Term::CondBr(inside, then, next));
            for o in of {
                self.push(then, o.call.1, Op::Call(o.call.0, o.call.2.clone()));
            }
            self.terminate(then, Term::Br(next));
            self.terminate(next, Term::Ret);
            cur = next;
        }
        written
    }
}

/// A primitive written as culled, then under a guard as it is, on a way that ends early too: one write at the
/// end, of what each way wrote last. A vertex written once stays where it is.
#[cfg(test)]
#[test]
fn a_primitive_written_twice_is_written_once() {
    use super::{Attr, Bin};
    let mut m = Module::default();
    let (i32t, void) = (m.int(32), m.void());
    let (b0, then, early, on) = (m.new_block(), m.new_block(), m.new_block(), m.new_block());
    let k: Vec<V> = [0, 3, 7, 171].iter().map(|&v| m.i32(v)).collect();
    let flat = m.emit_dx_op(b0, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
    m.emit_dx_op(b0, "setMeshOutputCounts", Attr::NoUnwind, void, 168, &[k[1], k[2]]);
    m.emit_dx_op(b0, "emitIndices", Attr::NoUnwind, void, 169, &[flat, k[0], k[0], k[0]]);
    let odd = m.bin(b0, Bin::And, flat, k[1]);
    let guard = m.cmp(b0, pred::EQ, odd, k[1]);
    m.terminate(b0, Term::CondBr(guard, then, early));
    m.terminate(early, Term::Ret);
    m.emit_dx_op(then, "emitIndices", Attr::NoUnwind, void, 169, &[flat, odd, k[1], k[2]]);
    m.terminate(then, Term::Br(on));
    m.terminate(on, Term::Ret);
    assert_eq!(m.write_mesh_outputs_once(), 1);
    let calls: Vec<Vec<V>> = m.blocks.iter().flat_map(|b| &b.body).filter_map(|&i| match &m.insts[i as usize].op {
        Op::Call(f, a) if m.funcs[*f as usize].name == "dx.op.emitIndices" => Some(a.clone()),
        _ => None,
    }).collect();
    let [one] = &calls[..] else { panic!("{} writes", calls.len()) };
    assert_eq!(one[1], flat);
    let V::Inst(phi) = one[3] else { panic!("no choice between the ways") };
    let Op::Phi(from) = &m.insts[phi as usize].op else { panic!() };
    let mut got: Vec<V> = from.iter().map(|x| x.0).collect();
    got.sort_by_key(|&v| v == k[0]);
    assert_eq!(got, [k[1], k[0]]);
    assert!(!m.write().is_empty());
    assert_eq!(m.write_mesh_outputs_once(), 0, "nothing left to do");
}
