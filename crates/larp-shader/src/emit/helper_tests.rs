//! Helper lanes in the wave operations of a pixel program (shader model 6.7), on the card.

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::bitcode::{Attr, Bin, Cast, Term, pred};
use super::container::SigElement;
use super::shader::{Shader, flags};

fn position(usage: u8) -> SigElement {
    SigElement { name: "SV_Position".into(), index: 0, kind: 3, comp: 9, interp: 4, row: Some(0), col: 0, cols: 4, usage, half: false }
}

/// A triangle with no edge along the pixels.
fn corners() -> Vec<u8> {
    let mut s = Shader::new(false);
    s.inputs = vec![SigElement { name: "SV_VertexID".into(), index: 0, kind: 1, comp: 5, interp: 0, row: Some(0), col: 0, cols: 1, usage: 1, half: false }];
    s.outputs = vec![position(15)];
    let b = s.entry;
    let (z, i8z, u, i32t, f32t, void) = (s.m.i32(0), s.m.i8(0), s.m.undef(s.t.i32), s.t.i32, s.t.f32, s.t.void);
    let id = s.op(b, "loadInput.i32", Attr::ReadNone, i32t, 4, &[z, z, i8z, u]);
    let of = |s: &mut Shader, v: [f32; 3]| {
        let k: Vec<_> = v.iter().map(|x| s.m.f32(x.to_bits())).collect();
        let (one, two) = (s.m.i32(1), s.m.i32(2));
        let (is1, is2) = (s.m.cmp(b, pred::EQ, id, one), s.m.cmp(b, pred::EQ, id, two));
        let r = s.m.select(b, is1, k[1], k[0]);
        s.m.select(b, is2, k[2], r)
    };
    let xy = [of(&mut s, [-0.93, 0.87, -0.21]), of(&mut s, [-0.81, -0.33, 0.94])];
    let (half, one) = (s.m.f32(0.5f32.to_bits()), s.m.f32(1f32.to_bits()));
    let _ = f32t;
    for (n, v) in [xy[0], xy[1], half, one].into_iter().enumerate() {
        let col = s.m.i8(n as u8);
        s.op(b, "storeOutput.f32", Attr::NoUnwind, void, 5, &[z, z, col, v]);
    }
    s.m.terminate(b, Term::Ret);
    s.finish()
}

/// The rounds of the loop a lane may take in the test, where a title's loop would hang the card.
const MOST: u32 = 200;

/// Takes the first lane's value until it is the lane's own, as a title's loop over views does; writes
/// the rounds it took and how far the neighbours' in the quad are from them.
fn rounds(in_waves: bool) -> Vec<u8> {
    let mut s = Shader::new(true);
    s.m.helper_waves = in_waves;
    s.flags |= flags::WAVE_OPS;
    s.inputs = vec![position(3)];
    s.outputs = vec![SigElement { name: "SV_Target".into(), index: 0, kind: 16, comp: 9, interp: 0, row: Some(0), col: 0, cols: 4, usage: 15, half: false }];
    let b = s.entry;
    let (z, i8z, u, i32t, f32t, void) = (s.m.i32(0), s.m.i8(0), s.m.undef(s.t.i32), s.t.i32, s.t.f32, s.t.void);
    let i8o = s.m.i8(1);
    let x = s.op(b, "loadInput.f32", Attr::ReadNone, f32t, 4, &[z, z, i8z, u]);
    let y = s.op(b, "loadInput.f32", Attr::ReadNone, f32t, 4, &[z, z, i8o, u]);
    let (x, y) = (s.m.cast(b, Cast::FpToUi, x, i32t), s.m.cast(b, Cast::FpToUi, y, i32t));
    // (One of eight values, others in every pixel of a quad.)
    let (one, three, seven, most) = (s.m.i32(1), s.m.i32(3), s.m.i32(7), s.m.i32(MOST));
    let y3 = s.m.bin(b, Bin::Mul, y, three);
    let sum = s.m.bin(b, Bin::Add, x, y3);
    let own = s.m.bin(b, Bin::And, sum, seven);
    let (head, next, end) = (s.m.new_block(), s.m.new_block(), s.m.new_block());
    s.m.terminate(b, Term::Br(head));
    let n = s.m.phi(head, i32t);
    let first = s.op(head, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[own]);
    let more = s.m.bin(head, Bin::Add, n, one);
    let mine = s.m.cmp(head, pred::EQ, first, own);
    s.m.terminate(head, Term::CondBr(mine, end, next));
    let on = s.m.cmp(next, pred::IULT, more, most);
    s.m.terminate(next, Term::CondBr(on, head, end));
    s.m.set_phi(n, vec![(z, b), (more, next)]);
    let took = s.m.phi(end, i32t);
    s.m.set_phi(took, vec![(more, head), (more, next)]);
    let took = s.m.cast(end, Cast::UiToFp, took, f32t);
    let dx = s.op(end, "unary.f32", Attr::ReadNone, f32t, 83, &[took]);
    let dy = s.op(end, "unary.f32", Attr::ReadNone, f32t, 84, &[took]);
    // The helper lanes the wave's sum sees.
    let i1t = s.t.i1;
    let helper = s.op(b, "isHelperLane.i1", Attr::ReadOnly, i1t, 221, &[]);
    let helper = s.m.cast(b, Cast::ZExt, helper, i32t);
    let i8z = s.m.i8(0);
    let helpers = s.op(b, "waveActiveOp.i32", Attr::NoUnwind, i32t, 119, &[helper, i8z, i8z]);
    let helpers = s.m.cast(end, Cast::UiToFp, helpers, f32t);
    let thousand = s.m.f32(1000f32.to_bits());
    let own = s.m.cast(end, Cast::UiToFp, own, f32t);
    let helpers = s.m.bin(end, Bin::Mul, helpers, thousand);
    let own = s.m.bin(end, Bin::Add, own, helpers);
    for (n, v) in [took, dx, dy, own].into_iter().enumerate() {
        let col = s.m.i8(n as u8);
        s.op(end, "storeOutput.f32", Attr::NoUnwind, void, 5, &[z, z, col, v]);
    }
    s.m.terminate(end, Term::Ret);
    s.finish()
}

/// With helper lanes in the waves every lane of every quad leaves such a loop within the eight rounds
/// its values need, and a sum over the wave sees the helper lanes; without, it does not.
#[test]
#[ignore = "needs a card with shader model 6.7"]
fn helper_lanes_leave_a_loop_over_the_first_lane() {
    let host = super::host::Host::new().unwrap();
    let device = &host.device;
    const SIDE: u32 = 64;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let mut sm = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_7 };
        device.CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut sm).cast(), size_of_val(&sm) as u32).unwrap();
        assert!(sm.HighestShaderModel.0 >= D3D_SHADER_MODEL_6_7.0, "shader model {:#x}", sm.HighestShaderModel.0);
        let mut blob = None;
        D3D12SerializeRootSignature(&D3D12_ROOT_SIGNATURE_DESC::default(), D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let root: ID3D12RootSignature =
            device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).unwrap();
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let heap = |kind| D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
        let mut desc = D3D12_RESOURCE_DESC {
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
        let (mut target, mut back): (Option<ID3D12Resource>, Option<ID3D12Resource>) = (None, None);
        device.CreateCommittedResource(&heap(D3D12_HEAP_TYPE_DEFAULT), D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut target).unwrap();
        (desc.Dimension, desc.Width, desc.Height) = (D3D12_RESOURCE_DIMENSION_BUFFER, u64::from(SIDE * SIDE * 16), 1);
        (desc.Format, desc.Flags, desc.Layout) = (DXGI_FORMAT_UNKNOWN, D3D12_RESOURCE_FLAG_NONE, D3D12_TEXTURE_LAYOUT_ROW_MAJOR);
        device.CreateCommittedResource(&heap(D3D12_HEAP_TYPE_READBACK), D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back).unwrap();
        let (target, back) = (target.unwrap(), back.unwrap());
        let rtvs: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() })
            .unwrap();
        let rtv = rtvs.GetCPUDescriptorHandleForHeapStart();
        device.CreateRenderTargetView(&target, None, rtv);
        let vs = corners();
        if let Some(path) = super::validator::Validator::default_path() {
            let mut validator = super::validator::Validator::load(Some(&path)).unwrap();
            for (name, mut code) in [("first stage", vs.clone()), ("plain", rounds(false)), ("helpers in waves", rounds(true))] {
                assert_eq!(validator.validate(&mut code), Ok(()), "{name}");
            }
        }
        for in_waves in [true, false] {
            let pipeline = host.pipeline_with(&root, &vs, &rounds(in_waves)).unwrap();
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, &pipeline).unwrap();
            l.SetGraphicsRootSignature(&root);
            l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
            l.RSSetViewports(&[D3D12_VIEWPORT { Width: SIDE as f32, Height: SIDE as f32, MaxDepth: 1.0, ..Default::default() }]);
            l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: SIDE as i32, bottom: SIDE as i32 }]);
            l.OMSetRenderTargets(1, Some(&rtv), false, None);
            l.ClearRenderTargetView(rtv, &[0.0; 4], None);
            l.DrawInstanced(3, 1, 0, 0);
            let turn = |from, to| {
                l.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                            pResource: std::mem::transmute_copy(&target),
                            Subresource: 0,
                            StateBefore: from,
                            StateAfter: to,
                        }),
                    },
                    ..Default::default()
                }]);
            };
            turn(D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE);
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&target),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&back),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R32G32B32A32_FLOAT, Width: SIDE, Height: SIDE, Depth: 1, RowPitch: SIDE * 16 },
                    },
                },
            };
            l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            turn(D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET);
            l.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(windows::core::Interface::cast(&l).unwrap())]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            queue.Signal(&fence, 1).unwrap();
            while fence.GetCompletedValue() < 1 {
                std::thread::yield_now();
            }
            device.GetDeviceRemovedReason().unwrap();
            let mut data = std::ptr::null_mut();
            back.Map(0, None, Some(&mut data)).unwrap();
            let texels = std::slice::from_raw_parts(data.cast::<[f32; 4]>(), (SIDE * SIDE) as usize);
            let (mut drawn, mut most, mut far, mut edges, mut helped) = (0, 0f32, 0f32, 0, 0);
            for (i, [took, dx, dy, own]) in texels.iter().enumerate().filter(|t| t.1[0] > 0.0) {
                let (x, y) = (i as u32 % SIDE, i as u32 / SIDE);
                assert_eq!(own % 1000.0, ((x + 3 * y) & 7) as f32, "at {x}, {y}");
                helped += u32::from(*own >= 1000.0);
                drawn += 1;
                most = most.max(*took);
                far = far.max(dx.abs()).max(dy.abs());
                edges += u32::from(dx.abs().max(dy.abs()) > 100.0);
            }
            back.Unmap(0, None);
            println!("helper lanes in the waves {in_waves}: {drawn} pixels, {most} rounds at most, {edges} beside a lane that never left, {helped} in a wave whose sum saw helper lanes");
            assert!(drawn > 1000 && most <= 8.0, "a pixel took {most} rounds for eight values");
            assert!(!in_waves || far < 8.0, "a neighbour took {far} rounds more");
            // (Without the attribute the sum leaves them out: the test sees the difference.)
            assert_eq!(helped > 0, in_waves, "helper lanes in the waves");
        }
    }
}

/// `LARP_REAL_DIR`: a folder of the title's programs (`<hash>.<stage>.dxbc`): each pixel program's
/// translation passes the validator, whichever way it treats helper lanes. How many go which way.
#[test]
#[ignore = "LARP_REAL_DIR is a folder of the title's programs; the Windows SDK's dxil.dll"]
fn title_pixel_programs_validate() {
    let Some(dir) = std::env::var_os("LARP_REAL_DIR") else { return };
    super::set_host_amd(true);
    super::set_host_helper_waves(true);
    let mut validator = super::validator::Validator::load(super::validator::Validator::default_path().as_deref()).unwrap();
    let (mut ways, mut wrong) = ([0; 3], Vec::new());
    for f in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.to_string_lossy().ends_with(".pixel.dxbc")) {
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        let Ok(mut made) = super::translate(&std::fs::read(&f).unwrap()) else {
            println!("{name}: not translated");
            continue;
        };
        let newer = made.dxil.windows(29).any(|w| w == b"waveops-include-helper-lanes\0") || {
            let at = made.dxil.windows(4).position(|w| w == b"DXIL").unwrap();
            // (The program's header: its shader model.)
            made.dxil[at + 8] == 0x67
        };
        ways[usize::from(newer)] += 1;
        if let Err(e) = validator.validate(&mut made.dxil) {
            ways[2] += 1;
            wrong.push(format!("{name}: {}", e.lines().next().unwrap_or_default()));
        }
    }
    wrong.iter().for_each(|w| println!("{w}"));
    println!("{} programs of shader model 6.6, {} of 6.7, {} refused", ways[0], ways[1], ways[2]);
}
