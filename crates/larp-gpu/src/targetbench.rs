//! What a render target's making costs the card: the same picture drawn into, blended over and read
//! from targets made with an exact format, a typeless one, a list of formats they may be cast to, and
//! the flag that shaders write them. (A driver may leave a target uncompressed for any of them.)

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, s};

const SOURCE: &str = "Texture2D<float4> t : register(t0);
cbuffer C : register(b0) { uint n; };
float4 whole(uint v : SV_VertexID) : SV_Position { return float4(v == 1 ? 3 : -1, v == 2 ? -3 : 1, 0.5, 1); }
float4 shade(float4 p : SV_Position) : SV_Target { float2 b = floor(p.xy / 24); return float4(frac(b.x * 0.13 + n * 0.01), frac(b.y * 0.17), p.x / 4096, 0.5); }
float4 taken(float4 p : SV_Position) : SV_Target { float4 c = 0; int3 at = int3(p.xy, 0);
    for (int k = 0; k < 4; k++) c += t.Load(at + int3(k * 5, k * 3, 0)); return c * 0.25; }";

const SIDE: (u32, u32) = (5120, 2880);
const TIMES: u32 = 8;

#[test]
#[ignore = "a measurement on the card"]
fn what_a_targets_making_costs() {
    let host = crate::host::host().expect("a device");
    let device = host.device10().expect("ID3D12Device10");
    const TARGET: D3D12_RESOURCE_FLAGS = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
    const WRITTEN: D3D12_RESOURCE_FLAGS = D3D12_RESOURCE_FLAGS(TARGET.0 | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0);
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let frequency = queue.GetTimestampFrequency().unwrap() as f64;
        let mut queries: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 8, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let (read, data) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let heap = |kind, flags| -> ID3D12DescriptorHeap {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: 2, Flags: flags, NodeMask: 0 }).unwrap()
        };
        let rtvs = heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, D3D12_DESCRIPTOR_HEAP_FLAG_NONE);
        let shown = heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE);
        let first = rtvs.GetCPUDescriptorHandleForHeapStart();
        let second = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first.ptr + device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize };
        let range = D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV, NumDescriptors: 1, ..Default::default() };
        let table = D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let root = crate::host::root_signature_from_params(&host.device, &[crate::host::root_param_constants(0, 1), table]).unwrap();
        let compiled = |name, model| crate::host::compile(SOURCE, name, model).unwrap();
        let (vs, shade, taken) = (compiled(s!("whole"), s!("vs_5_1")), compiled(s!("shade"), s!("ps_5_1")), compiled(s!("taken"), s!("ps_5_1")));
        let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
        let pipeline = |ps: &[u8], format: DXGI_FORMAT, blended: bool| -> ID3D12PipelineState {
            let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
            targets[0] = format;
            let mut blend = D3D12_BLEND_DESC::default();
            blend.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
                BlendEnable: blended.into(),
                SrcBlend: D3D12_BLEND_SRC_ALPHA,
                DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D12_BLEND_OP_ADD,
                SrcBlendAlpha: D3D12_BLEND_ONE,
                DestBlendAlpha: D3D12_BLEND_ZERO,
                BlendOpAlpha: D3D12_BLEND_OP_ADD,
                RenderTargetWriteMask: 15,
                ..Default::default()
            };
            device
                .CreateGraphicsPipelineState(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    VS: code(&vs),
                    PS: code(ps),
                    BlendState: blend,
                    SampleMask: u32::MAX,
                    RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                    PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: 1,
                    RTVFormats: targets,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                })
                .unwrap()
        };
        let texture = |format, flags, casts: &[DXGI_FORMAT]| -> ID3D12Resource {
            let desc = D3D12_RESOURCE_DESC1 {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(SIDE.0),
                Height: SIDE.1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: flags,
                ..Default::default()
            };
            let props = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let mut r: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource3(&props, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_COMMON, None, None::<&ID3D12ProtectedResourceSession>, (!casts.is_empty()).then_some(casts), &mut r)
                .unwrap();
            r.unwrap()
        };
        let small = texture(DXGI_FORMAT_R8G8B8A8_UNORM, TARGET, &[]);
        device.CreateRenderTargetView(&small, None, second);
        let read_by = pipeline(&taken, DXGI_FORMAT_R8G8B8A8_UNORM, false);
        let mut turn = 0;
        type Way = (&'static str, bool, D3D12_RESOURCE_FLAGS, Vec<DXGI_FORMAT>);
        for (name, exact, typeless, cast) in [
            ("8:8:8:8", DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R32_UINT),
            ("8:8:8:8 sRGB", DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM),
            ("10:10:10:2", DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R10G10B10A2_TYPELESS, DXGI_FORMAT_R32_UINT),
        ] {
            let mut ways: Vec<Way> = vec![
                ("exact", false, TARGET, vec![]),
                ("typeless", true, TARGET, vec![]),
                ("typeless, shaders write", true, WRITTEN, vec![]),
                ("exact, shaders write, cast", false, WRITTEN, vec![exact, cast]),
            ];
            if exact == DXGI_FORMAT_R8G8B8A8_UNORM {
                ways.push(("exact, write, cast to sRGB", false, WRITTEN, vec![exact, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB]));
                ways.push(("exact, write, cast to sRGB only", false, WRITTEN, vec![DXGI_FORMAT_R8G8B8A8_UNORM_SRGB]));
            }
            let (drawn, blended) = (pipeline(&shade, exact, false), pipeline(&shade, exact, true));
            println!("== {name}, {}x{} {TIMES} times: drawn, blended, read (4 texels a pixel), ms", SIDE.0, SIDE.1);
            for (way, loose, flags, casts) in ways {
                if exact == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB && !loose && flags == WRITTEN {
                    continue;
                }
                let t = texture(if loose { typeless } else { exact }, flags, &casts);
                device.CreateRenderTargetView(
                    &t,
                    Some(&D3D12_RENDER_TARGET_VIEW_DESC { Format: exact, ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D, ..Default::default() }),
                    first,
                );
                device.CreateShaderResourceView(
                    &t,
                    Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                        Format: exact,
                        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
                    }),
                    shown.GetCPUDescriptorHandleForHeapStart(),
                );
                let mut took = [const { Vec::new() }; 3];
                for round in 0..14 {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                    let l: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                    let moved = |r: &ID3D12Resource, before, after, discard| {
                        let b = D3D12_TEXTURE_BARRIER {
                            SyncBefore: D3D12_BARRIER_SYNC_ALL,
                            SyncAfter: D3D12_BARRIER_SYNC_ALL,
                            AccessBefore: if discard { D3D12_BARRIER_ACCESS_NO_ACCESS } else if before == D3D12_BARRIER_LAYOUT_RENDER_TARGET { D3D12_BARRIER_ACCESS_RENDER_TARGET } else { D3D12_BARRIER_ACCESS_SHADER_RESOURCE },
                            AccessAfter: if after == D3D12_BARRIER_LAYOUT_RENDER_TARGET { D3D12_BARRIER_ACCESS_RENDER_TARGET } else { D3D12_BARRIER_ACCESS_SHADER_RESOURCE },
                            LayoutBefore: if discard { D3D12_BARRIER_LAYOUT_UNDEFINED } else { before },
                            LayoutAfter: after,
                            pResource: std::mem::transmute_copy(r),
                            Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
                            Flags: if discard { D3D12_TEXTURE_BARRIER_FLAG_DISCARD } else { D3D12_TEXTURE_BARRIER_FLAG_NONE },
                        };
                        l.Barrier(&[D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: &b } }]);
                    };
                    let (rt, srv) = (D3D12_BARRIER_LAYOUT_RENDER_TARGET, D3D12_BARRIER_LAYOUT_SHADER_RESOURCE);
                    moved(&t, rt, rt, true);
                    moved(&small, rt, rt, true);
                    l.SetDescriptorHeaps(&[Some(shown.clone())]);
                    l.SetGraphicsRootSignature(&root);
                    l.SetGraphicsRootDescriptorTable(1, shown.GetGPUDescriptorHandleForHeapStart());
                    l.RSSetViewports(&[D3D12_VIEWPORT { Width: SIDE.0 as f32, Height: SIDE.1 as f32, MaxDepth: 1.0, ..Default::default() }]);
                    l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: SIDE.0 as i32, bottom: SIDE.1 as i32 }]);
                    l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    let run = |p: &ID3D12PipelineState, at: D3D12_CPU_DESCRIPTOR_HANDLE, times: u32| {
                        l.SetPipelineState(p);
                        l.OMSetRenderTargets(1, Some(&at), false, None);
                        for n in 0..times {
                            l.SetGraphicsRoot32BitConstant(0, n, 0);
                            l.DrawInstanced(3, 1, 0, 0);
                        }
                    };
                    // (Untimed first: the clock comes up.)
                    run(&drawn, first, 50);
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    run(&drawn, first, TIMES);
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    run(&blended, first, TIMES);
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 2);
                    // (The change of layout is part of reading: a target may be uncompressed there.)
                    run(&drawn, first, 1);
                    moved(&t, rt, srv, false);
                    run(&read_by, second, TIMES);
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 3);
                    l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 4, &read, 0);
                    l.Close().unwrap();
                    queue.ExecuteCommandLists(&[Some(l.cast::<ID3D12CommandList>().unwrap())]);
                    turn += 1;
                    queue.Signal(&fence, turn).unwrap();
                    fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                    device.GetDeviceRemovedReason().unwrap();
                    let q = (data as *const [u64; 4]).read_volatile();
                    if round > 1 {
                        (0..3).for_each(|k| took[k].push((q[k + 1] - q[k]) as f64 * 1e3 / frequency));
                    }
                }
                let [a, b, c] = took.map(|mut t| { t.sort_by(f64::total_cmp); t[t.len() / 2] });
                println!("  {way:32} {a:7.3} {b:7.3} {c:7.3}");
            }
        }
    }
}

/// An upload into a texture on the graphics queue, its bytes in the PC's memory and in the card's
/// that the CPU maps (`LARP_REBAR=1`), with the barriers around it: what crossing the bus costs.
#[test]
#[ignore = "a measurement on the card (LARP_REBAR=1)"]
fn what_an_upload_costs_by_where_it_lies() {
    let host = crate::host::host().expect("a device");
    let device = host.device10().expect("ID3D12Device10");
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let frequency = queue.GetTimestampFrequency().unwrap() as f64;
        let mut queries: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 8, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let (read, data) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        const MOST: u64 = 2048 * 2048 * 4;
        let (pc, at_pc) = host.upload_buffer(crate::hostmem::Pool::Upload, MOST).unwrap();
        let (card, at_card) = host.card_mapped_buffer(crate::hostmem::Pool::Upload, MOST).expect("LARP_REBAR=1");
        let bytes = vec![0x37u8; MOST as usize];
        for (name, to) in [("PC", at_pc), ("card", at_card)] {
            let began = std::time::Instant::now();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            println!("the CPU writes 16 MB, {name}: {:.2} ms", began.elapsed().as_secs_f64() * 1e3);
        }
        let mut turn = 0;
        for side in [64u32, 256, 512, 1024, 2048] {
            let desc = D3D12_RESOURCE_DESC1 {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(side),
                Height: side,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let props = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let mut t: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource3(&props, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_SHADER_RESOURCE, None, None::<&ID3D12ProtectedResourceSession>, None, &mut t)
                .unwrap();
            let t = t.unwrap();
            let mut took = [const { Vec::new() }; 3];
            for round in 0..24 {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let l: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                let moved = |to_copy: bool| {
                    let (read, copy) = (D3D12_BARRIER_LAYOUT_SHADER_RESOURCE, D3D12_BARRIER_LAYOUT_COPY_DEST);
                    let (reads, writes) = (D3D12_BARRIER_ACCESS_SHADER_RESOURCE, D3D12_BARRIER_ACCESS_COPY_DEST);
                    let b = D3D12_TEXTURE_BARRIER {
                        SyncBefore: D3D12_BARRIER_SYNC_ALL,
                        SyncAfter: D3D12_BARRIER_SYNC_ALL,
                        AccessBefore: if to_copy { reads } else { writes },
                        AccessAfter: if to_copy { writes } else { reads },
                        LayoutBefore: if to_copy { read } else { copy },
                        LayoutAfter: if to_copy { copy } else { read },
                        pResource: std::mem::transmute_copy(&t),
                        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
                        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
                    };
                    l.Barrier(&[D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: &b } }]);
                };
                let copied = |from: &ID3D12Resource| {
                    moved(true);
                    let to = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(&t),
                        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                    };
                    let from = D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::transmute_copy(from),
                        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                                Offset: 0,
                                Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R8G8B8A8_UNORM, Width: side, Height: side, Depth: 1, RowPitch: side * 4 },
                            },
                        },
                    };
                    l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                    moved(false);
                };
                // (Untimed first: the clock comes up.)
                (0..12).for_each(|_| copied(&card));
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                copied(&pc);
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                copied(&card);
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 2);
                moved(true);
                moved(false);
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 3);
                l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 4, &read, 0);
                l.Close().unwrap();
                queue.ExecuteCommandLists(&[Some(l.cast::<ID3D12CommandList>().unwrap())]);
                turn += 1;
                queue.Signal(&fence, turn).unwrap();
                fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                device.GetDeviceRemovedReason().unwrap();
                let q = (data as *const [u64; 4]).read_volatile();
                if round > 3 {
                    (0..3).for_each(|k| took[k].push((q[k + 1] - q[k]) as f64 * 1e3 / frequency));
                }
            }
            let [a, b, c] = took.map(|mut t| { t.sort_by(f64::total_cmp); t[t.len() / 2] });
            println!("{side:5} square, {:6.2} MB: from the PC {a:.4} ms, from the card {b:.4}, barriers alone {c:.4}", f64::from(side * side) * 4.0 / 1048576.0);
        }
    }
}

/// What finding a view costs the card: 5,000 small draws whose vertex and pixel programs each read their
/// constants (a) through a list behind a view in a table, (b) through a list behind a root address, (c)
/// at a slot given in the root constants. Lists and constants differ from draw to draw.
#[test]
#[ignore = "a measurement on the card"]
fn what_finding_a_view_costs() {
    const BODY: &str = "
ByteAddressBuffer heap[4096] : register(t0, space2);
cbuffer C : register(b0) { uint at; uint list; float size; };
#if WAY == 2
uint slot(uint k) { return list + k; }
#else
ByteAddressBuffer lists : register(t0, space1);
uint slot(uint k) { return lists.Load(list + 4 * k); }
#endif
float4 vs(uint v : SV_VertexID, out float3 view : V) : SV_Position {
    float4 p = asfloat(heap[slot(0)].Load4(at));
    float2 c = float2(v % 3 == 1, v % 3 == 2) * (v < 3 ? 1 : -1);
    view = float3(c, p.z);
    return float4(p.xy + c * size, 0.5, 1); }
float4 ps(float4 p : SV_Position, float3 view : V) : SV_Target {
    float4 k = asfloat(heap[slot(1)].Load4(at));
    float d = sqrt(dot(view, view)) + k.x;
    return float4(d, k.yz, 1); }";
    let host = crate::host::host().expect("a device");
    let device = host.device10().expect("ID3D12Device10");
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        const DRAWS: u32 = 5000;
        const VIEWS: u32 = 4096;
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let frequency = queue.GetTimestampFrequency().unwrap() as f64;
        let mut queries: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 8, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let (read, data) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        // Constants: 256 bytes a draw; lists: 64 bytes a draw, both on the card.
        const CONSTANTS: u64 = DRAWS as u64 * 256;
        const LISTS: u64 = DRAWS as u64 * 64;
        let (up, words) = host.shared_buffer(crate::hostmem::Pool::Upload, CONSTANTS + LISTS).unwrap();
        let slot_of = |d: u32, k: u32| 1 + (d.wrapping_mul(2_654_435_761) >> 7) % (VIEWS - 4) + k;
        for d in 0..DRAWS {
            let to = words.add(d as usize * 256).cast::<f32>();
            let (x, y) = ((d % 100) as f32 / 50.0 - 1.0, (d / 100) as f32 / 25.0 - 1.0);
            [x, y, 0.3, 0.03].iter().enumerate().for_each(|(i, v)| to.add(i).write(*v));
            let to = words.add(CONSTANTS as usize + d as usize * 64).cast::<u32>();
            (0..2).for_each(|k| to.add(k as usize).write(slot_of(d, k)));
        }
        let mut buffer: Option<ID3D12Resource> = None;
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: CONSTANTS + LISTS,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let props = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut buffer).unwrap();
        let buffer = buffer.unwrap();
        let heap = |kind, n, flags| -> ID3D12DescriptorHeap {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: n, Flags: flags, NodeMask: 0 }).unwrap()
        };
        let views = heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, VIEWS, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE);
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
        for n in 0..VIEWS {
            // (View 0 shows the lists, the others the constants.)
            let (first, count) = if n == 0 { (CONSTANTS / 4, LISTS / 4) } else { (0, CONSTANTS / 4) };
            device.CreateShaderResourceView(
                &buffer,
                Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV { FirstElement: first, NumElements: count as u32, StructureByteStride: 0, Flags: D3D12_BUFFER_SRV_FLAG_RAW },
                    },
                }),
                D3D12_CPU_DESCRIPTOR_HANDLE { ptr: views.GetCPUDescriptorHandleForHeapStart().ptr + (n * step) as usize },
            );
        }
        let rtvs = heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1, D3D12_DESCRIPTOR_HEAP_FLAG_NONE);
        let target_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 1280,
            Height: 720,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let mut target: Option<ID3D12Resource> = None;
        device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &target_desc, D3D12_RESOURCE_STATE_RENDER_TARGET, None, &mut target).unwrap();
        let rtv = rtvs.GetCPUDescriptorHandleForHeapStart();
        let shown = target.unwrap();
        device.CreateRenderTargetView(&shown, None, rtv);
        let range = |space, count| D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV, NumDescriptors: count, RegisterSpace: space, ..Default::default() };
        let (all, one) = (range(2, VIEWS), range(1, 1));
        let table = |r: &D3D12_DESCRIPTOR_RANGE| D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: r } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let mut address = crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0);
        address.Anonymous.Descriptor.RegisterSpace = 1;
        let ways: Vec<(&str, ID3D12RootSignature, ID3D12PipelineState)> = ["list behind a table", "list behind a root address", "slot in the root constants"]
            .into_iter()
            .enumerate()
            .map(|(way, name)| {
                let mut params = vec![crate::host::root_param_constants(0, 3), table(&all)];
                match way {
                    0 => params.push(table(&one)),
                    1 => params.push(address),
                    _ => {}
                }
                let root = crate::host::root_signature_from_params(&host.device, &params).unwrap();
                let source = format!("#define WAY {way}\n{BODY}");
                let (v, p) = (crate::host::compile(&source, s!("vs"), s!("vs_5_1")).unwrap(), crate::host::compile(&source, s!("ps"), s!("ps_5_1")).unwrap());
                let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
                let mut formats = [DXGI_FORMAT_UNKNOWN; 8];
                formats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
                let mut blend = D3D12_BLEND_DESC::default();
                blend.RenderTarget[0].RenderTargetWriteMask = 15;
                let made = device
                    .CreateGraphicsPipelineState(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&root),
                        VS: code(&v),
                        PS: code(&p),
                        BlendState: blend,
                        SampleMask: u32::MAX,
                        RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                        NumRenderTargets: 1,
                        RTVFormats: formats,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        ..Default::default()
                    })
                    .unwrap();
                (name, root, made)
            })
            .collect();
        let mut counts: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_PIPELINE_STATISTICS, Count: 1, NodeMask: 0 }, &mut counts).unwrap();
        let counts = counts.unwrap();
        let mut turn = 0;
        // (Sizes in the clip space: 19 by 11 pixels, 128 by 72, half the picture.)
        for (size, draws) in [(0.03f32, DRAWS), (0.2, 3000), (1.0, 400)] {
        let mut took = vec![Vec::new(); 3];
        for round in 0..33 {
            // (Each way at each place in turn.)
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            if round == 0 && turn == 0 {
                l.CopyBufferRegion(&buffer, 0, &up, 0, CONSTANTS + LISTS);
            }
            l.SetDescriptorHeaps(&[Some(views.clone())]);
            l.RSSetViewports(&[D3D12_VIEWPORT { Width: 1280.0, Height: 720.0, MaxDepth: 1.0, ..Default::default() }]);
            l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: 1280, bottom: 720 }]);
            l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            l.OMSetRenderTargets(1, Some(&rtv), false, None);
            let mut run = |way: usize| {
                let (_, root, pipeline) = &ways[way];
                l.SetGraphicsRootSignature(root);
                l.SetPipelineState(pipeline);
                l.SetGraphicsRootDescriptorTable(1, views.GetGPUDescriptorHandleForHeapStart());
                match way {
                    0 => l.SetGraphicsRootDescriptorTable(2, views.GetGPUDescriptorHandleForHeapStart()),
                    1 => l.SetGraphicsRootShaderResourceView(2, buffer.GetGPUVirtualAddress() + CONSTANTS),
                    _ => {}
                }
                for d in 0..draws {
                    let words = [d * 256, if way == 2 { slot_of(d, 0) } else { d * 64 }, size.to_bits()];
                    l.SetGraphicsRoot32BitConstants(0, 3, words.as_ptr().cast(), 0);
                    l.DrawInstanced(6, 1, 0, 0);
                }
            };
            l.BeginQuery(&counts, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, 0);
            run(round % 3);
            l.EndQuery(&counts, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, 0);
            l.ResolveQueryData(&counts, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, 0, 1, &read, 512);
            for k in 0..3u32 {
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, k);
                run((round + k as usize) % 3);
            }
            l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 3);
            l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 4, &read, 0);
            l.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(l.cast::<ID3D12CommandList>().unwrap())]);
            turn += 1;
            queue.Signal(&fence, turn).unwrap();
            fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
            device.GetDeviceRemovedReason().unwrap();
            let q = (data as *const [u64; 4]).read_volatile();
            if round == 5 {
                let c = data.cast::<u8>().add(512).cast::<D3D12_QUERY_DATA_PIPELINE_STATISTICS>().read_volatile();
                println!("shaded: {} vertices, {} triangles after clipping, {:.2} million pixels", c.VSInvocations, c.CPrimitives, c.PSInvocations as f64 / 1e6);
            }
            if round > 2 {
                (0..3).for_each(|k| took[(round + k) % 3].push((q[k + 1] - q[k]) as f64 * 1e3 / frequency));
            }
        }
        for ((name, ..), mut t) in ways.iter().zip(took) {
            t.sort_by(f64::total_cmp);
            println!("{name:28} {draws} draws of {:.0} by {:.0} pixels: middle {:.3} ms, least {:.3}, most {:.3}", size * 640.0, size * 360.0, t[t.len() / 2], t[0], t[t.len() - 1]);
        }
        }
    }
}
