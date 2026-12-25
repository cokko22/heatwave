//! What an indirect execution costs the card against the same draw made directly, by its kind, the
//! distance of its records and whether a count is given: the title makes some 2,200 a frame.

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::bitcode::{Attr, Term};
use super::container::SigElement;
use super::shader::{Mesh, Shader};

fn position() -> SigElement {
    SigElement { name: "SV_Position".into(), index: 0, kind: 3, comp: 9, interp: 4, row: Some(0), col: 0, cols: 4, usage: 15, half: false }
}

/// A triangle of a few pixels.
const AT: [[f32; 2]; 3] = [[0.0, 0.0], [0.02, 0.0], [0.0, 0.02]];

fn mesh() -> Vec<u8> {
    let mut s = Shader::new(false);
    s.mesh = Some(Mesh { max_vertices: 3, max_primitives: 1, topology: 2 });
    s.threads = Some([1, 1, 1]);
    s.outputs = vec![position()];
    let (b, void) = (s.entry, s.t.void);
    let k = [0, 1, 2, 3].map(|n| s.m.i32(n));
    s.op(b, "setMeshOutputCounts", Attr::NoUnwind, void, 168, &[k[3], k[1]]);
    s.op(b, "emitIndices", Attr::NoUnwind, void, 169, &[k[0], k[0], k[1], k[2]]);
    for (n, at) in AT.iter().enumerate() {
        for (col, v) in [at[0], at[1], 0.5, 1.0].into_iter().enumerate() {
            let (col, v) = (s.m.i8(col as u8), s.m.f32(v.to_bits()));
            s.op(b, "storeVertexOutput.f32", Attr::NoUnwind, void, 171, &[k[0], k[0], col, v, k[n]]);
        }
    }
    s.m.terminate(b, Term::Ret);
    s.finish()
}

fn vertex() -> Vec<u8> {
    let mut s = Shader::new(false);
    s.inputs = vec![SigElement { name: "SV_VertexID".into(), index: 0, kind: 1, comp: 5, interp: 0, row: Some(0), col: 0, cols: 1, usage: 1, half: false }];
    s.outputs = vec![position()];
    let (b, void, i32t) = (s.entry, s.t.void, s.t.i32);
    let (z, i8z, u) = (s.m.i32(0), s.m.i8(0), s.m.undef(i32t));
    let id = s.op(b, "loadInput.i32", Attr::ReadNone, i32t, 4, &[z, z, i8z, u]);
    let is = [1, 2].map(|n| {
        let n = s.m.i32(n);
        s.m.cmp(b, super::bitcode::pred::EQ, id, n)
    });
    for col in 0..4usize {
        let of = |n: usize| if col < 2 { AT[n][col] } else { [0.5, 1.0][col - 2] };
        let v = [0, 1, 2].map(|n| s.m.f32(of(n).to_bits()));
        let r = s.m.select(b, is[0], v[1], v[0]);
        let r = s.m.select(b, is[1], v[2], r);
        let col = s.m.i8(col as u8);
        s.op(b, "storeOutput.f32", Attr::NoUnwind, void, 5, &[z, z, col, r]);
    }
    s.m.terminate(b, Term::Ret);
    s.finish()
}

fn pixel() -> Vec<u8> {
    let mut s = Shader::new(true);
    s.outputs = vec![SigElement { name: "SV_Target".into(), index: 0, kind: 16, comp: 9, interp: 0, row: Some(0), col: 0, cols: 4, usage: 15, half: false }];
    let (b, void) = (s.entry, s.t.void);
    let (z, v) = (s.m.i32(0), s.m.f32(0.5f32.to_bits()));
    for col in 0..4 {
        let col = s.m.i8(col);
        s.op(b, "storeOutput.f32", Attr::NoUnwind, void, 5, &[z, z, col, v]);
    }
    s.m.terminate(b, Term::Ret);
    s.finish()
}

#[test]
#[ignore = "a measurement on the card"]
fn what_an_indirect_draw_costs() {
    const N: u32 = 2000;
    const SIDE: u32 = 256;
    let host = super::host::Host::new().unwrap();
    let device = &host.device;
    if let Some(path) = super::validator::Validator::default_path() {
        let mut validator = super::validator::Validator::load(Some(&path)).unwrap();
        for (name, mut code) in [("mesh", mesh()), ("vertex", vertex()), ("pixel", pixel())] {
            assert_eq!(validator.validate(&mut code), Ok(()), "{name}");
        }
    }
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let mut blob = None;
        D3D12SerializeRootSignature(&D3D12_ROOT_SIGNATURE_DESC::default(), D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let root: ID3D12RootSignature = device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).unwrap();
        let ps = pixel();
        let draws = host.pipeline_with(&root, &vertex(), &ps).unwrap();
        let meshes = host.mesh_pipeline_with(&root, &mesh(), &ps).unwrap();
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let hz = queue.GetTimestampFrequency().unwrap() as f64;
        let buffer = |kind, bytes: u64, state| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: bytes,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let mut b: Option<ID3D12Resource> = None;
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut b).unwrap();
            b.unwrap()
        };
        // Records of every distance, 256 KiB each, up and then in the card's memory; the count behind them.
        const PART: u64 = 256 << 10;
        const PARTS: u64 = 8;
        let up = buffer(D3D12_HEAP_TYPE_UPLOAD, PART * PARTS, D3D12_RESOURCE_STATE_GENERIC_READ);
        let args = buffer(D3D12_HEAP_TYPE_DEFAULT, PART * PARTS, D3D12_RESOURCE_STATE_COMMON);
        let read = buffer(D3D12_HEAP_TYPE_READBACK, 4096, D3D12_RESOURCE_STATE_COPY_DEST);
        let mut at = std::ptr::null_mut();
        up.Map(0, None, Some(&mut at)).unwrap();
        let words = at.cast::<u32>();
        const DRAW: i32 = 0;
        const MESH: i32 = 10;
        let ways: [(&str, i32, u32, u32, bool); 9] = [
            ("mesh, records 12 apart", MESH, 12, 1, false),
            ("mesh, 16 apart", MESH, 16, 1, false),
            ("mesh, 32 apart", MESH, 32, 1, false),
            ("mesh, 12 apart, a count given", MESH, 12, 1, true),
            ("mesh, 12 apart, all in one call", MESH, 12, N, false),
            ("draw, records 16 apart", DRAW, 16, 1, false),
            ("draw, 20 apart", DRAW, 20, 1, false),
            ("draw, 16 apart, a count given", DRAW, 16, 1, true),
            ("draw, 16 apart, all in one call", DRAW, 16, N, false),
        ];
        // (One place for each distance and kind.)
        let place = |kind: i32, stride: u32| -> u64 { PART * u64::from([(MESH, 12), (MESH, 16), (MESH, 32), (DRAW, 16), (DRAW, 20)].iter().position(|p| *p == (kind, stride)).unwrap() as u32) };
        for &(_, kind, stride, ..) in &ways {
            for n in 0..N {
                let record = words.add((place(kind, stride) / 4) as usize + (n * stride / 4) as usize);
                let values: &[u32] = if kind == MESH { &[1, 1, 1] } else { &[3, 1, 0, 0] };
                values.iter().enumerate().for_each(|(i, v)| record.add(i).write(*v));
            }
        }
        let count_at = PART * (PARTS - 1);
        words.add((count_at / 4) as usize).write(1);
        let heap = |kind, n| -> ID3D12DescriptorHeap { device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: n, ..Default::default() }).unwrap() };
        let mut target: Option<ID3D12Resource> = None;
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: SIDE.into(),
            Height: SIDE,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let default = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        device.CreateCommittedResource(&default, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut target).unwrap();
        let target = target.unwrap();
        let rtvs = heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1);
        let rtv = rtvs.GetCPUDescriptorHandleForHeapStart();
        device.CreateRenderTargetView(&target, None, rtv);
        let mut stamps: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 128, NodeMask: 0 }, &mut stamps).unwrap();
        let stamps = stamps.unwrap();
        let signature = |kind: i32, stride: u32| -> ID3D12CommandSignature {
            let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE(kind), ..Default::default() };
            let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: stride, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 };
            let mut s: Option<ID3D12CommandSignature> = None;
            device.CreateCommandSignature(&desc, None::<&ID3D12RootSignature>, &mut s).unwrap();
            s.unwrap()
        };
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let l: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
        l.CopyResource(&args, &up);
        l.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: std::mem::transmute_copy(&args),
                    Subresource: 0,
                    StateBefore: D3D12_RESOURCE_STATE_COPY_DEST,
                    StateAfter: D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
                }),
            },
            ..Default::default()
        }]);
        l.SetGraphicsRootSignature(&root);
        l.RSSetViewports(&[D3D12_VIEWPORT { Width: SIDE as f32, Height: SIDE as f32, MaxDepth: 1.0, ..Default::default() }]);
        l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: SIDE as i32, bottom: SIDE as i32 }]);
        l.OMSetRenderTargets(1, Some(&rtv), false, None);
        l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
        // (Each measured behind all work before it.)
        let full = || {
            let b = D3D12_GLOBAL_BARRIER { SyncBefore: D3D12_BARRIER_SYNC_ALL, SyncAfter: D3D12_BARRIER_SYNC_ALL, ..Default::default() };
            l.Barrier(&[D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &b } }]);
        };
        // What stands between two draws: nothing, another scissor, another pipeline of the same kind.
        const BETWEEN: [&str; 3] = ["", " | a scissor between", " | a pipeline between"];
        let others = [host.pipeline_with(&root, &vertex(), &ps).unwrap(), host.mesh_pipeline_with(&root, &mesh(), &ps).unwrap()];
        // (Direct ones first; each measured in both orders, so that what stands before does not decide.)
        let direct = [("mesh, direct", MESH, 0, 1, false), ("draw, direct", DRAW, 0, 1, false)];
        let all: Vec<_> = (0..BETWEEN.len()).flat_map(|b| direct.iter().chain(&ways).filter(move |w| b == 0 || w.3 == 1).map(move |w| (*w, b))).collect();
        let names: Vec<String> = all.iter().map(|(w, b)| format!("{}{}", w.0, BETWEEN[*b])).collect();
        let order: Vec<usize> = (0..all.len()).chain((0..all.len()).rev()).collect();
        for (n, &which) in order.iter().enumerate() {
            let ((_, kind, stride, most, counted), between) = all[which];
            let pair = if kind == MESH { [&meshes, &others[1]] } else { [&draws, &others[0]] };
            l.SetPipelineState(pair[0]);
            let s = (stride != 0).then(|| signature(kind, stride));
            let base = if stride != 0 { place(kind, stride) } else { 0 };
            full();
            l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 2 * n as u32);
            for k in 0..N / most {
                match between {
                    1 => l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: SIDE as i32, bottom: (SIDE - k % 2) as i32 }]),
                    2 => l.SetPipelineState(pair[k as usize % 2]),
                    _ => {}
                }
                match &s {
                    Some(s) => l.ExecuteIndirect(s, most, &args, base + u64::from(k * stride), counted.then_some(&args), if counted { count_at } else { 0 }),
                    None if kind == MESH => l.DispatchMesh(1, 1, 1),
                    None => l.DrawInstanced(3, 1, 0, 0),
                }
            }
            full();
            l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 2 * n as u32 + 1);
            // (Held by the list until it has run: leaked, for a test.)
            std::mem::forget(s);
        }
        l.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2 * order.len() as u32, &read, 0);
        l.Close().unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut ticks = std::ptr::null_mut();
        read.Map(0, None, Some(&mut ticks)).unwrap();
        let ticks = ticks.cast::<u64>();
        let mut took = vec![Vec::new(); order.len()];
        for round in 1..=30u64 {
            queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]);
            queue.Signal(&fence, round).unwrap();
            while fence.GetCompletedValue() < round {
                std::thread::yield_now();
            }
            if round > 8 {
                for (i, t) in took.iter_mut().enumerate() {
                    t.push((ticks.add(2 * i + 1).read_volatile() - ticks.add(2 * i).read_volatile()) as f64 / hz * 1e6 / f64::from(N));
                }
            }
        }
        device.GetDeviceRemovedReason().unwrap();
        took.iter_mut().for_each(|t| t.sort_by(f64::total_cmp));
        for (i, name) in names.iter().enumerate() {
            let [a, b] = [i, order.len() - 1 - i].map(|n| took[n][took[n].len() / 2]);
            println!("{name:56} {a:.3} and {b:.3} us each");
        }
    }
}
