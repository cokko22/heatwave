//! What the card pays for how work is cut up: the same draws in one list or in many, and the
//! ray tracing builds of a frame behind the draws or beside them on a compute queue.

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, s};

const SOURCE: &str = "cbuffer C : register(b0) { uint n; };
struct V { float4 p : SV_Position; nointerpolation uint c : C; };
V corner(uint v : SV_VertexID, uint i : SV_InstanceID) {
    uint t = v / 3 + n * 97; float2 at = float2((t * 2654435761u >> 16 & 1023) / 1024.0, (t * 40503u >> 4 & 1023) / 1024.0) * 2 - 1;
    float2 o = float2(v % 3 == 1, v % 3 == 2) * 0.06; V r; r.p = float4(at + o, (t & 255) / 256.0, 1); r.c = t; return r; }
struct P { float4 a : SV_Target0; float4 b : SV_Target1; float4 c : SV_Target2; };
P shade(V v) { P p; float x = v.c & 255; for (uint k = 0; k < 12; k++) x = mad(x, 1.0001, v.p.x * 0.001);
    p.a = x / 256; p.b = v.p.z; p.c = float4(v.p.xy / 1024, x, 1); return p; }";

/// How many of the 1280 columns the draws of [`Scene`] may write: fewer leave the triangles and take the pixels.
pub(crate) static SHOWN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1280);

/// What the draws of these benches need.
pub(crate) struct Scene {
    colours: Vec<ID3D12Resource>,
    depth: ID3D12Resource,
    _views: (ID3D12DescriptorHeap, ID3D12DescriptorHeap),
    shown: ID3D12DescriptorHeap,
    first: D3D12_CPU_DESCRIPTOR_HANDLE,
    dsv: D3D12_CPU_DESCRIPTOR_HANDLE,
    root: ID3D12RootSignature,
    pipelines: [ID3D12PipelineState; 2],
}

impl Scene {
    /// Plain D3D12 calls.
    pub(crate) unsafe fn new(device: &ID3D12Device) -> Scene {
        unsafe {
            let formats = [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R10G10B10A2_UNORM];
            let texture = |format, state, flags| {
                let mut r: Option<ID3D12Resource> = None;
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: 1280,
                    Height: 720,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: flags,
                    ..Default::default()
                };
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r).unwrap();
                r.unwrap()
            };
            let colours: Vec<_> =
                formats.iter().map(|&f| texture(f, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)).collect();
            let depth = texture(DXGI_FORMAT_D32_FLOAT, D3D12_RESOURCE_STATE_DEPTH_WRITE, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL);
            let heap = |kind, n, flags| -> ID3D12DescriptorHeap {
                device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: n, Flags: flags, NodeMask: 0 }).unwrap()
            };
            let (rtvs, dsvs) = (
                heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 3, D3D12_DESCRIPTOR_HEAP_FLAG_NONE),
                heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 1, D3D12_DESCRIPTOR_HEAP_FLAG_NONE),
            );
            let shown = heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 1024, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE);
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
            let at = |n: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: rtvs.GetCPUDescriptorHandleForHeapStart().ptr + n * step };
            for (n, c) in colours.iter().enumerate() {
                device.CreateRenderTargetView(c, None, at(n));
            }
            let dsv = dsvs.GetCPUDescriptorHandleForHeapStart();
            device.CreateDepthStencilView(&depth, None, dsv);
            let root = crate::host::root_signature_from_params(device, &[crate::host::root_param_constants(0, 1)]).unwrap();
            let (vs, ps) = (
                crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1")).unwrap(),
                crate::host::compile(SOURCE, s!("shade"), s!("ps_5_1")).unwrap(),
            );
            let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
            let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
            targets[..3].copy_from_slice(&formats);
            let mut blend = D3D12_BLEND_DESC::default();
            for t in &mut blend.RenderTarget {
                t.RenderTargetWriteMask = 15;
            }
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                VS: code(&vs),
                PS: code(&ps),
                BlendState: blend,
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
                    DepthEnable: true.into(),
                    DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
                    DepthFunc: D3D12_COMPARISON_FUNC_GREATER_EQUAL,
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 3,
                RTVFormats: targets,
                DSVFormat: DXGI_FORMAT_D32_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let one: ID3D12PipelineState = device.CreateGraphicsPipelineState(&desc).unwrap();
            desc.RasterizerState.DepthClipEnable = true.into();
            let two: ID3D12PipelineState = device.CreateGraphicsPipelineState(&desc).unwrap();
            Scene { first: at(0), colours, depth, _views: (rtvs, dsvs), shown, dsv, root, pipelines: [one, two] }
        }
    }

    /// Records `draws` draws of 24 triangles, numbered from `from`.
    pub(crate) unsafe fn draw(&self, l: &ID3D12GraphicsCommandList, clear: bool, from: u32, draws: u32) {
        unsafe {
            l.SetDescriptorHeaps(&[Some(self.shown.clone())]);
            l.SetGraphicsRootSignature(&self.root);
            l.OMSetRenderTargets(3, Some(&self.first), true, Some(&self.dsv));
            l.RSSetViewports(&[D3D12_VIEWPORT { Width: 1280.0, Height: 720.0, MaxDepth: 1.0, ..Default::default() }]);
            l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: SHOWN.load(std::sync::atomic::Ordering::Relaxed), bottom: 720 }]);
            l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            if clear {
                l.ClearDepthStencilView(self.dsv, D3D12_CLEAR_FLAG_DEPTH, 0.0, 0, None);
            }
            for d in 0..draws {
                l.SetPipelineState(&self.pipelines[(d / 4 % 2) as usize]);
                l.SetGraphicsRoot32BitConstant(0, from + d, 0);
                l.DrawInstanced(72, 1, 0, 0);
            }
        }
    }
}

/// Draws of 24 triangles into three targets and a depth buffer, `draws` of them over `lists` lists of
/// one submission: the milliseconds the card took, the least and the middle of some rounds.
#[test]
#[ignore = "a measurement on the card"]
fn the_same_draws_in_few_and_many_lists() {
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let frequency = queue.GetTimestampFrequency().unwrap() as f64;
        let scene = Scene::new(device);
        let mut queries: Option<ID3D12QueryHeap> = None;
        device
            .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries)
            .unwrap();
        let queries = queries.unwrap();
        let (read, data) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut turn = 0;
        for draws in [1600u32, 6400] {
            let ways = [1u32, 10, 40, 160];
            let mut times = vec![Vec::new(); ways.len()];
            for round in 0..20 {
                for k in 0..ways.len() {
                    let k = (k + round) % ways.len();
                    let lists = ways[k];
                    let mut kept = Vec::new();
                    // (List 0 brings the clock up with the same draws, and is not timed.)
                    for n in 0..lists + 2 {
                        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                        let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                        if n == lists + 1 {
                            l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                            l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                        } else {
                            let per = draws / lists;
                            scene.draw(&l, n <= 1, if n == 0 { 0 } else { (n - 1) * per }, if n == 0 { 6400 } else { per });
                            if n == 0 {
                                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                            }
                        }
                        l.Close().unwrap();
                        kept.push((allocator, l));
                    }
                    let all: Vec<_> = kept.iter().map(|k| Some(k.1.cast::<ID3D12CommandList>().unwrap())).collect();
                    queue.ExecuteCommandLists(&all);
                    turn += 1;
                    queue.Signal(&fence, turn).unwrap();
                    fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                    device.GetDeviceRemovedReason().unwrap();
                    let t = (data as *const [u64; 2]).read_volatile();
                    times[k].push((t[1] - t[0]) as f64 * 1e3 / frequency);
                }
            }
            println!("== {draws} draws");
            for (n, t) in ways.iter().zip(&mut times) {
                t.sort_by(f64::total_cmp);
                println!("  in {n:3} lists: middle {:.3} ms, least {:.3}", t[t.len() / 2], t[0]);
            }
        }
    }
}

/// What the card's front end takes for a draw by what is set before it: 4,000 draws of one triangle of
/// some pixels, so that nothing else can hold them up. Nanoseconds a draw, the middle of some rounds.
#[test]
#[ignore = "a measurement on the card"]
fn what_a_draw_costs_by_what_is_set_before_it() {
    const DRAWS: u32 = 4000;
    const VIEWS: u32 = 12;
    let source = "cbuffer C : register(b0) { uint4 n[14]; }; StructuredBuffer<uint> views[12] : register(t0);
struct V { float4 p : SV_Position; nointerpolation uint c : C; };
V corner(uint v : SV_VertexID) { uint t = n[0].x; float2 at = float2((t * 2654435761u >> 16 & 1023) / 1024.0, (t * 40503u >> 4 & 1023) / 1024.0) * 2 - 1;
    uint all = 0; for (uint k = 0; k < 14; k++) all += n[k].x + n[k].w; ALL
    V r; r.p = float4(at + float2(v == 1, v == 2) * SIZE, (all & 1) / 4.0 + 0.25, 1); r.c = all; return r; }
struct P { float4 a : SV_Target0; float4 b : SV_Target1; float4 c : SV_Target2; };
P shade(V v) { P p; float x = v.p.x; for (uint k = 0; k < LONG; k++) x = mad(x, 1.0001, v0[(uint(x) + k) & 63] * 0.001); p.a = (v.c & KIND) + x * 1e-9; p.b = v.p.z; p.c = float4(v.p.xy / 1024, KIND, 1); return p; }";
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let frequency = queue.GetTimestampFrequency().unwrap() as f64;
        let scene = Scene::new(device);
        let mut params = vec![crate::host::root_param_constants(0, 40)];
        params.extend((0..VIEWS).map(|k| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, k)));
        let root = crate::host::root_signature_from_params(device, &params).unwrap();
        let formats = [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R10G10B10A2_UNORM];
        let make = |kind: u32, other_state: bool| -> ID3D12PipelineState {
            let views: String = (0..VIEWS).map(|k| format!("all += views[{k}][n[0].x & 7];")).collect();
            let text = source.replace("ALL", &views.replace("views[", "v").replace("][", "[")).replace("KIND", &format!("{}", kind + 1));
            let names: String = (0..VIEWS).map(|k| format!("StructuredBuffer<uint> v{k} : register(t{k});")).collect();
            let text = text.replace("StructuredBuffer<uint> views[12] : register(t0);", &names).replace("uint4 n[14]", "uint4 n[10]").replace("k < 14", "k < 10");
            let (size, long) = if std::env::var("LARP_BENCH_PIXELS").is_ok() { ("0.08", "24") } else { ("0.01", "1") };
            let text = text.replace("SIZE", size).replace("LONG", long);
            let vs = crate::host::compile(&text, s!("corner"), s!("vs_5_1")).unwrap();
            let ps = crate::host::compile(&text, s!("shade"), s!("ps_5_1")).unwrap();
            let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
            let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
            targets[..3].copy_from_slice(&formats);
            let mut blend = D3D12_BLEND_DESC::default();
            for t in &mut blend.RenderTarget {
                t.RenderTargetWriteMask = if other_state { 7 } else { 15 };
            }
            device
                .CreateGraphicsPipelineState(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    VS: code(&vs),
                    PS: code(&ps),
                    BlendState: blend,
                    SampleMask: u32::MAX,
                    RasterizerState: D3D12_RASTERIZER_DESC {
                        FillMode: D3D12_FILL_MODE_SOLID,
                        CullMode: if other_state { D3D12_CULL_MODE_BACK } else { D3D12_CULL_MODE_NONE },
                        ..Default::default()
                    },
                    DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
                        DepthEnable: true.into(),
                        DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
                        DepthFunc: if other_state { D3D12_COMPARISON_FUNC_GREATER } else { D3D12_COMPARISON_FUNC_GREATER_EQUAL },
                        ..Default::default()
                    },
                    PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: 3,
                    RTVFormats: targets,
                    DSVFormat: DXGI_FORMAT_D32_FLOAT,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                })
                .unwrap()
        };
        let alike: Vec<_> = (0..64).map(|k| make(k, false)).collect();
        let other = make(0, true);
        let (buffer, _) = host.shared_buffer(crate::hostmem::Pool::Upload, 1 << 20).unwrap();
        let base = buffer.GetGPUVirtualAddress();
        let (records, at) = host.shared_buffer(crate::hostmem::Pool::Upload, 1 << 20).unwrap();
        for d in 0..DRAWS as usize {
            at.cast::<[u32; 4]>().add(d).write([3, 1, 0, 0]);
        }
        let mut signature: Option<ID3D12CommandSignature> = None;
        let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DRAW, ..Default::default() };
        device
            .CreateCommandSignature(
                &D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 16, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 },
                None,
                &mut signature,
            )
            .unwrap();
        let signature = signature.unwrap();
        let mut queries: Option<ID3D12QueryHeap> = None;
        device
            .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries)
            .unwrap();
        let queries = queries.unwrap();
        let (read, data) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        type Set<'a> = (&'a str, Box<dyn Fn(&ID3D12GraphicsCommandList, u32) + 'a>);
        let constants = |l: &ID3D12GraphicsCommandList, d: u32, n: u32| l.SetGraphicsRoot32BitConstants(0, n, [d; 40].as_ptr().cast(), 0);
        let views = |l: &ID3D12GraphicsCommandList, d: u32, n: u32| {
            (0..n).for_each(|k| l.SetGraphicsRootShaderResourceView(1 + k, base + u64::from((d * 7 + k) % 4000) * 256));
        };
        // As a frame's G-buffer has them: 859 changes among 142 programs, or each program's together.
        let mixed: Vec<usize> = {
            let mut order: Vec<usize> = Vec::new();
            let mut x = 1u32;
            for g in 0..859usize {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // (A few programs come often, most once or twice.)
                let k = if g < 142 { g } else { ((x >> 8) as usize % 142) * ((x >> 20) as usize % 142) / 142 };
                order.push(k);
            }
            order
        };
        let mut together = mixed.clone();
        together.sort_unstable();
        let gbuffer: Vec<_> = (0..142).map(|k| make(100 + k, false)).collect();
        let draw_order = |order: &[usize], l: &ID3D12GraphicsCommandList, d: u32| {
            let k = order[(d as usize * order.len() / DRAWS as usize).min(order.len() - 1)];
            // (Set only where it changes, as the layer does.)
            if d == 0 || order[((d as usize - 1) * order.len() / DRAWS as usize).min(order.len() - 1)] != k {
                l.SetPipelineState(&gbuffer[k]);
            }
            constants(l, d, 40);
            views(l, d, 6);
        };
        let ways: Vec<Set> = vec![
            ("G-buffer: 859 changes of 142 programs, mixed", Box::new(|l, d| draw_order(&mixed, l, d))),
            ("G-buffer: the same draws, programs together", Box::new(|l, d| draw_order(&together, l, d))),
            ("nothing", Box::new(|_, _| {})),
            ("1 constant", Box::new(|l, d| constants(l, d, 1))),
            ("16 constants", Box::new(|l, d| constants(l, d, 16))),
            ("40 constants", Box::new(|l, d| constants(l, d, 40))),
            ("4 root views", Box::new(|l, d| views(l, d, 4))),
            ("12 root views", Box::new(|l, d| views(l, d, 12))),
            ("40 constants, 12 root views", Box::new(|l, d| { constants(l, d, 40); views(l, d, 12) })),
            ("another program of 2, one state", Box::new(|l, d| l.SetPipelineState(&alike[d as usize % 2]))),
            ("another program of 64, one state", Box::new(|l, d| l.SetPipelineState(&alike[d as usize % 64]))),
            ("another program and state of 2", Box::new(|l, d| l.SetPipelineState(if d % 2 == 0 { &alike[0] } else { &other }))),
            ("the same pipeline again", Box::new(|l, _| l.SetPipelineState(&alike[0]))),
            ("the same targets again", Box::new(|l, _| l.OMSetRenderTargets(3, Some(&scene.first), true, Some(&scene.dsv)))),
            ("another viewport", Box::new(|l, d| l.RSSetViewports(&[D3D12_VIEWPORT { Width: 1280.0 - (d % 2) as f32, Height: 720.0, MaxDepth: 1.0, ..Default::default() }]))),
            ("another scissor", Box::new(|l, d| l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: 1280 - (d % 2) as i32, bottom: 720 }]))),
            ("another stencil reference", Box::new(|l, d| l.OMSetStencilRef(d % 2))),
            ("the descriptor heap again", Box::new(|l, _| l.SetDescriptorHeaps(&[Some(scene.shown.clone())]))),
            ("an indirect draw", Box::new(|_, _| {})),
            ("all: 40 constants, 12 views, program of 64", Box::new(|l, d| { l.SetPipelineState(&alike[d as usize % 64]); constants(l, d, 40); views(l, d, 12) })),
        ];
        let mut times = vec![Vec::new(); ways.len()];
        let mut turn = 0;
        for round in 0..13 {
            for k in 0..ways.len() {
                let k = (k + round) % ways.len();
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                // (Work ahead that brings the clock up.)
                scene.draw(&l, true, 0, 4000);
                l.SetGraphicsRootSignature(&root);
                l.SetPipelineState(&alike[0]);
                constants(&l, 0, 40);
                views(&l, 0, 12);
                crate::barriers::sync_on(&l).unwrap();
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                for d in 0..DRAWS {
                    (ways[k].1)(&l, d);
                    if ways[k].0 == "an indirect draw" {
                        l.ExecuteIndirect(&signature, 1, &records, u64::from(d) * 16, None, 0);
                    } else {
                        l.DrawInstanced(3, 1, 0, 0);
                    }
                }
                crate::barriers::sync_on(&l).unwrap();
                l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                l.Close().unwrap();
                queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]);
                turn += 1;
                queue.Signal(&fence, turn).unwrap();
                fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                device.GetDeviceRemovedReason().unwrap();
                let t = (data as *const [u64; 2]).read_volatile();
                if round > 1 {
                    times[k].push((t[1] - t[0]) as f64 * 1e9 / frequency / f64::from(DRAWS));
                }
            }
        }
        for ((name, _), t) in ways.iter().zip(&mut times) {
            t.sort_by(f64::total_cmp);
            println!("  {name:46} {:6.0} ns a draw (least {:.0})", t[t.len() / 2], t[0]);
        }
    }
}

/// A frame's ray tracing builds in groups with a barrier between, behind the draws on their queue or
/// beside them on a compute queue (its lists sent first, the graphics queue's end waiting for them).
#[test]
#[ignore = "a measurement on the card"]
fn ray_tracing_builds_behind_the_draws_and_beside_them() {
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let five: ID3D12Device5 = device.cast().unwrap();
        let direct: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let compute: ID3D12CommandQueue = device
            .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COMPUTE, ..Default::default() })
            .unwrap();
        let frequency = direct.GetTimestampFrequency().unwrap() as f64;
        let scene = Scene::new(device);
        const SIDE: u32 = 65;
        let vertices: Vec<[f32; 3]> = (0..SIDE * 33 * 8)
            .map(|v| [(v % SIDE) as f32, (v.wrapping_mul(2_654_435_761) >> 24) as f32 / 512.0, (v / SIDE % 33) as f32])
            .collect();
        let indices: Vec<u32> =
            (0..2048u32).flat_map(|q| { let a = q / 64 * SIDE + q % 64; [a, a + 1, a + SIDE, a + 1, a + SIDE + 1, a + SIDE] }).collect();
        let buffer = |size: u64, state| {
            let mut r: Option<ID3D12Resource> = None;
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: size,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r).unwrap();
            r.unwrap()
        };
        let (up, at) = host.shared_buffer(crate::hostmem::Pool::Upload, 1 << 20).unwrap();
        let (vn, inn) = (vertices.len() * 12, indices.len() * 4);
        std::ptr::copy_nonoverlapping(vertices.as_ptr().cast::<u8>(), at, vn);
        std::ptr::copy_nonoverlapping(indices.as_ptr().cast::<u8>(), at.add(vn), inn);
        let mesh = buffer((vn + inn) as u64, D3D12_RESOURCE_STATE_COMMON);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut queries: Option<ID3D12QueryHeap> = None;
        device
            .CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries)
            .unwrap();
        let queries = queries.unwrap();
        let (read, data) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let mut turn = 0;
        let list = |kind| {
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
            let l: ID3D12GraphicsCommandList4 = device.CreateCommandList(0, kind, &allocator, None).unwrap();
            (allocator, l)
        };
        // (meshes, triangles each) of a group: as the game's log has them, a heavy frame.
        let groups = [(5u64, 4096u32), (8, 1024), (4, 2048), (1, 4096)];
        let geometry = |m: u64, triangles: u32| D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    Transform3x4: 0,
                    IndexFormat: DXGI_FORMAT_R32_UINT,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    IndexCount: triangles * 3,
                    VertexCount: SIDE * 33,
                    IndexBuffer: mesh.GetGPUVirtualAddress() + vn as u64,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                        StartAddress: mesh.GetGPUVirtualAddress() + m % 8 * u64::from(SIDE * 33 * 12),
                        StrideInBytes: 12,
                    },
                },
            },
        };
        let inputs = |g: &D3D12_RAYTRACING_GEOMETRY_DESC| D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
            Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE,
            NumDescs: 1,
            DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
            Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: g },
        };
        let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        five.GetRaytracingAccelerationStructurePrebuildInfo(&inputs(&geometry(0, 4096)), &mut info);
        let (size, scratch_size) = (info.ResultDataMaxSizeInBytes.next_multiple_of(256), info.ScratchDataSizeInBytes.next_multiple_of(256));
        let made = buffer(size * 20, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
        let scratch = buffer(scratch_size * 20, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
        let uav = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
        let builds = |l: &ID3D12GraphicsCommandList4| {
            let mut n = 0;
            for (meshes, triangles) in groups {
                for m in 0..meshes {
                    let g = geometry(m, triangles);
                    l.BuildRaytracingAccelerationStructure(
                        &D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                            DestAccelerationStructureData: made.GetGPUVirtualAddress() + n * size,
                            Inputs: inputs(&g),
                            SourceAccelerationStructureData: 0,
                            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress() + n * scratch_size,
                        },
                        None,
                    );
                    n += 1;
                }
                l.ResourceBarrier(&[uav.clone()]);
            }
        };
        let mut copied = false;
        let ways = ["the draws alone", "the builds alone", "the builds, then the draws", "the builds beside the draws"];
        let mut times = vec![Vec::new(); ways.len()];
        for round in 0..24 {
            for k in 0..ways.len() {
                let k = (k + round) % ways.len();
                let first = list(D3D12_COMMAND_LIST_TYPE_DIRECT);
                if !copied {
                    first.1.CopyBufferRegion(&mesh, 0, &up, 0, (vn + inn) as u64);
                    copied = true;
                }
                scene.draw(&first.1, true, 0, 6400);
                first.1.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                first.1.Close().unwrap();
                direct.ExecuteCommandLists(&[Some(first.1.cast().unwrap())]);
                turn += 1;
                direct.Signal(&fence, turn).unwrap();
                let beside = list(D3D12_COMMAND_LIST_TYPE_COMPUTE);
                if k == 3 {
                    builds(&beside.1);
                    beside.1.Close().unwrap();
                    compute.Wait(&fence, turn).unwrap();
                    compute.ExecuteCommandLists(&[Some(beside.1.cast().unwrap())]);
                    turn += 1;
                    compute.Signal(&fence, turn).unwrap();
                }
                let main = list(D3D12_COMMAND_LIST_TYPE_DIRECT);
                if k == 1 || k == 2 {
                    builds(&main.1);
                }
                if k != 1 {
                    scene.draw(&main.1, true, 0, 16000);
                }
                main.1.Close().unwrap();
                direct.ExecuteCommandLists(&[Some(main.1.cast().unwrap())]);
                if k == 3 {
                    direct.Wait(&fence, turn).unwrap();
                }
                let end = list(D3D12_COMMAND_LIST_TYPE_DIRECT);
                end.1.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                end.1.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                end.1.Close().unwrap();
                direct.ExecuteCommandLists(&[Some(end.1.cast().unwrap())]);
                turn += 1;
                direct.Signal(&fence, turn).unwrap();
                fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                device.GetDeviceRemovedReason().unwrap();
                let t = (data as *const [u64; 2]).read_volatile();
                times[k].push((t[1] - t[0]) as f64 * 1e3 / frequency);
            }
        }
        for (what, t) in ways.iter().zip(&mut times) {
            t.sort_by(f64::total_cmp);
            println!("  in all, {what:28} middle {:.3} ms, least {:.3}", t[t.len() / 2], t[0]);
        }
    }
}

const READS: &str = "Texture2D<float4> t : register(t0); RWByteAddressBuffer o : register(u0);
[numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID) {
    uint wrong = 0; int2 at = i.xy & 255;
    for (uint k = 0; k < 96; k++) { float4 c = t.Load(int3((at + int2(k * 7, k * 13)) & 255, 2)); if (any(abs(c - float4(0.2, 0.4, 0.6, 1)) > 0.05)) wrong++; }
    o.InterlockedAdd(0, wrong); o.InterlockedAdd(4, 1); }";

/// What the uploads of streamed textures lean on with the compute queue beside the graphics one
/// (`crate::queues::title_orders`): compute work reads one level of a texture while the graphics queue
/// takes the whole texture to the copy state, fills another level and takes it back, with no wait
/// between the queues. No read may be wrong, in the formats streamed.
#[test]
#[ignore = "takes the card for some seconds"]
fn a_level_is_read_while_another_is_filled() {
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue = |kind| -> ID3D12CommandQueue {
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).unwrap()
        };
        let (direct, compute) = (queue(D3D12_COMMAND_LIST_TYPE_DIRECT), queue(D3D12_COMMAND_LIST_TYPE_COMPUTE));
        let frequency = direct.GetTimestampFrequency().unwrap() as f64;
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            ..Default::default()
        };
        let table = D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let root = crate::host::root_signature_from_params(
            device,
            &[table, crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)],
        )
        .unwrap();
        let code = crate::host::compile(READS, s!("main"), s!("cs_5_1")).unwrap();
        let pipeline: ID3D12PipelineState = device
            .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })
            .unwrap();
        let heap: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 1,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .unwrap();
        let (found, seen) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let counts = {
            let mut r: Option<ID3D12Resource> = None;
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: 256,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            let at = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            device.CreateCommittedResource(&at, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut r).unwrap();
            r.unwrap()
        };
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut turn = 0;
        // (Blocks of one colour, 0.2 0.4 0.6: BC1's and BC7's (mode 5) by hand, plain texels else.)
        let bc1 = { let c = (6u16 << 11) | (25 << 5) | 19; [(c as u64) | (c as u64) << 16, 0] };
        let bc7 = { let (r, g, b) = (25u128, 51, 76); let (lo, hi) = ((1u128 << 5) | r << 8 | r << 15 | g << 22 | g << 29 | b << 36 | b << 43 | 255 << 50 | 255 << 58, 0u128); let v = lo | hi; [v as u64, (v >> 64) as u64] };
        let plain = { let c = u64::from(u32::from_le_bytes([51, 102, 153, 255])); [c | c << 32; 2] };
        // (Last a control: the level that is read is the one filled, with nothing. Reads must go wrong,
        // or the two never ran at once and the others say nothing.)
        for (format, name, block, bytes, one, control) in [
            (DXGI_FORMAT_BC1_UNORM, "BC1", 4u32, 8usize, bc1, false),
            (DXGI_FORMAT_BC7_UNORM, "BC7", 4, 16, bc7, false),
            (DXGI_FORMAT_R8G8B8A8_UNORM, "RGBA8", 1, 4, plain, false),
            (DXGI_FORMAT_R8G8B8A8_UNORM, "RGBA8, the level read filled", 1, 4, plain, true),
        ] {
            let nothing = host.shared_buffer(crate::hostmem::Pool::Upload, 8 << 20).unwrap();
            std::ptr::write_bytes(nothing.1, 0, 8 << 20);
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 1024,
                Height: 1024,
                DepthOrArraySize: 1,
                MipLevels: 3,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let mut texture: Option<ID3D12Resource> = None;
            let at = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            device.CreateCommittedResource(&at, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut texture).unwrap();
            let texture = texture.unwrap();
            device.CreateShaderResourceView(&texture, None, heap.GetCPUDescriptorHandleForHeapStart());
            let (mut feet, mut whole) = ([D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); 3], 0);
            device.GetCopyableFootprints(&desc, 0, 3, 0, Some(feet.as_mut_ptr()), None, None, Some(&mut whole));
            let (up, to) = host.shared_buffer(crate::hostmem::Pool::Upload, whole).unwrap();
            for foot in &feet {
                let (rows, wide) = (foot.Footprint.Height.div_ceil(block) as usize, foot.Footprint.Width.div_ceil(block) as usize);
                for row in 0..rows {
                    for n in 0..wide {
                        let at = to.add(foot.Offset as usize + row * foot.Footprint.RowPitch as usize + n * bytes);
                        std::ptr::copy_nonoverlapping(one.as_ptr().cast::<u8>(), at, bytes);
                    }
                }
            }
            const READ: D3D12_RESOURCE_STATES =
                D3D12_RESOURCE_STATES(D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0);
            let copy_from = |l: &ID3D12GraphicsCommandList, level: u32, up: &ID3D12Resource| {
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&texture),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: level },
                };
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(up),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: feet[level as usize] },
                };
                l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            };
            let copy = |l: &ID3D12GraphicsCommandList, level: u32| copy_from(l, level, &up);
            let list = |kind| {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
                let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None).unwrap();
                (allocator, l)
            };
            let mut signal = |q: &ID3D12CommandQueue| {
                turn += 1;
                q.Signal(&fence, turn).unwrap();
                turn
            };
            let first = list(D3D12_COMMAND_LIST_TYPE_DIRECT);
            (0..3).for_each(|level| copy(&first.1, level));
            first.1.ResourceBarrier(&[crate::host::transition(&texture, D3D12_RESOURCE_STATE_COPY_DEST, READ)]);
            first.1.Close().unwrap();
            direct.ExecuteCommandLists(&[Some(first.1.cast().unwrap())]);
            let ready = signal(&direct);
            compute.Wait(&fence, ready).unwrap();
            // The reads, some 40 lists of them, and the fills beside them.
            let mut kept = Vec::new();
            let zero = list(D3D12_COMMAND_LIST_TYPE_DIRECT);
            zero.1.CopyBufferRegion(&counts, 0, &counts, 128, 8);
            zero.1.Close().unwrap();
            let mut ends = Vec::new();
            for n in 0..60 {
                let r = list(D3D12_COMMAND_LIST_TYPE_COMPUTE);
                r.1.SetDescriptorHeaps(&[Some(heap.clone())]);
                r.1.SetComputeRootSignature(&root);
                r.1.SetPipelineState(&pipeline);
                r.1.SetComputeRootDescriptorTable(0, heap.GetGPUDescriptorHandleForHeapStart());
                r.1.SetComputeRootUnorderedAccessView(1, counts.GetGPUVirtualAddress() + 8 * (format == DXGI_FORMAT_BC7_UNORM) as u64 + 16 * (block == 1) as u64 + 8 * control as u64);
                r.1.Dispatch(128, 128, 1);
                if n == 5 {
                    // (Told from the card, behind this list's reads.)
                    r.1.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
                    let told = D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: found.GetGPUVirtualAddress() + 2048, Value: 1 };
                    r.1.cast::<ID3D12GraphicsCommandList2>().unwrap().WriteBufferImmediate(1, &told, Some(&D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT));
                }
                r.1.Close().unwrap();
                let f = list(D3D12_COMMAND_LIST_TYPE_DIRECT);
                for _ in 0..4 {
                    f.1.ResourceBarrier(&[crate::host::transition(&texture, READ, D3D12_RESOURCE_STATE_COPY_DEST)]);
                    if control {
                        copy_from(&f.1, 2, &nothing.0);
                    } else {
                        copy(&f.1, n % 2);
                    }
                    f.1.ResourceBarrier(&[crate::host::transition(&texture, D3D12_RESOURCE_STATE_COPY_DEST, READ)]);
                }
                f.1.Close().unwrap();
                kept.push((r, f));
            }
            // (All recorded first, the reads sent in one call and the fills once the card says it is among
            // them: in calls of their own, with the fills waiting on the card, or after a fixed time, no
            // fill met a read.)
            let reads: Vec<_> = kept.iter().map(|k| Some(k.0.1.cast::<ID3D12CommandList>().unwrap())).collect();
            let sent = std::time::Instant::now();
            seen.add(2048).cast::<u32>().write_volatile(0);
            compute.ExecuteCommandLists(&reads);
            // (A fence of its own: the graphics queue's end comes first and is a higher value.)
            let over: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            compute.Signal(&over, 1).unwrap();
            while seen.add(2048).cast::<u32>().read_volatile() == 0 && sent.elapsed().as_secs() < 2 {
                std::hint::spin_loop();
            }
            assert!(over.GetCompletedValue() == 0, "the reads run on as the fills are sent");
            for (_, f) in &kept {
                direct.ExecuteCommandLists(&[Some(f.1.cast().unwrap())]);
            }
            // (How much of it ran at once: each queue's clock at its end.)
            ends.push(signal(&direct));
            direct.Wait(&over, 1).unwrap();
            let last = list(D3D12_COMMAND_LIST_TYPE_DIRECT);
            last.1.ResourceBarrier(&[crate::host::transition(&counts, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            last.1.CopyBufferRegion(&found, 0, &counts, 0, 32);
            last.1.ResourceBarrier(&[crate::host::transition(&counts, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COMMON)]);
            last.1.Close().unwrap();
            for end in ends {
                direct.Wait(&fence, end).unwrap();
            }
            direct.ExecuteCommandLists(&[Some(last.1.cast().unwrap())]);
            let end = signal(&direct);
            fence.SetEventOnCompletion(end, windows::Win32::Foundation::HANDLE::default()).unwrap();
            device.GetDeviceRemovedReason().unwrap();
            let at = if control { 6 } else if block == 1 { 4 } else if format == DXGI_FORMAT_BC7_UNORM { 2 } else { 0 };
            let (wrong, ran) = (*seen.cast::<u32>().add(at), *seen.cast::<u32>().add(at + 1));
            // (Of the control's six thousand million reads as many as 32 bits count.)
            println!("  in {name}: {wrong} wrong reads (all of them would be {}) in {ran} groups", (u64::from(ran) * 96) as u32);
            assert_eq!(ran, 60 * 1024 * 1024, "all of it ran");
            assert_eq!(wrong != 0, control, "{name}");
            assert_ne!(wrong, ran.wrapping_mul(96), "some of the reads before a fill");
            drop((kept, zero, frequency));
        }
    }
}

/// What one barrier costs by what it names, between small dispatches and between small draws that each
/// write a buffer: the title has some 800 calls a frame, most of all kinds of shaders before and after.
#[test]
#[ignore = "a measurement on the card"]
fn what_a_barrier_costs_by_its_kind() {
    const WORK: &str = "RWByteAddressBuffer o : register(u0); cbuffer C : register(b0) { uint n; };
[numthreads(64, 1, 1)] void work(uint3 i : SV_DispatchThreadID) { uint v; o.InterlockedAdd((i.x & 4095) * 4, n + 1, v); }
float4 corner(uint v : SV_VertexID) : SV_Position { return float4(float(v & 1) * 0.1 - 0.5, float(v >> 1) * 0.1 - 0.5, 0.5, 1); }
void shade(float4 p : SV_Position) { uint v; o.InterlockedAdd((uint(p.x) & 63) * 4 + (uint(p.y) & 63) * 256, n + 1, v); }";
    const TIMES: u32 = 400;
    let host = crate::host::host().expect("a device");
    let device = host.device10().expect("ID3D12Device10");
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let hz = queue.GetTimestampFrequency().unwrap() as f64;
        let mut stamps: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 64, NodeMask: 0 }, &mut stamps).unwrap();
        let stamps = stamps.unwrap();
        let (read, ticks) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let out = host.zeroed_buffer(crate::hostmem::Pool::Copies, 65536).unwrap();
        let root = crate::host::root_signature_from_params(
            &host.device,
            &[crate::host::root_param_constants(0, 1), crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)],
        )
        .unwrap();
        let built = |name, model| crate::host::compile(WORK, name, model).unwrap();
        let (work, corner, shade) = (built(s!("work"), s!("cs_5_1")), built(s!("corner"), s!("vs_5_1")), built(s!("shade"), s!("ps_5_1")));
        let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
        let compute: ID3D12PipelineState = device
            .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC { pRootSignature: std::mem::transmute_copy(&root), CS: code(&work), ..Default::default() })
            .unwrap();
        let draws: ID3D12PipelineState = device
            .CreateGraphicsPipelineState(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                VS: code(&corner),
                PS: code(&shade),
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            })
            .unwrap();
        const ALL: i32 = 0x1;
        const COMPUTE: i32 = 0x80;
        const SHADING: i32 = 0x1000;
        const INDIRECT: i32 = 0x800;
        // (A sync with [`NAMED`] set names the buffer: a buffer barrier.)
        const NAMED: i32 = 1 << 30;
        let kinds: [(&str, &[[i32; 4]]); 15] = [
            ("none", &[]),
            ("compute > compute, UAV > UAV", &[[COMPUTE, COMPUTE, 0x10, 0x10]]),
            ("compute > compute, UAV > SRV", &[[COMPUTE, COMPUTE, 0x10, 0x80]]),
            ("shading > shading, UAV > UAV", &[[SHADING, SHADING, 0x10, 0x10]]),
            ("shading > shading, UAV > SRV", &[[SHADING, SHADING, 0x10, 0x80]]),
            ("shading > indirect + shading, UAV > argument + SRV", &[[SHADING, INDIRECT | SHADING, 0x10, 0x280]]),
            ("shading > shading, any > any", &[[SHADING, SHADING, 0, 0]]),
            ("all > all, any > any", &[[ALL, ALL, 0, 0]]),
            ("shading > shading, UAV > SRV, twice over", &[[SHADING, SHADING, 0x10, 0x80], [SHADING, SHADING, 0x10, 0x80]]),
            ("the buffer: compute > compute, UAV > UAV", &[[COMPUTE | NAMED, COMPUTE, 0x10, 0x10]]),
            ("the buffer: compute > compute, UAV > SRV", &[[COMPUTE | NAMED, COMPUTE, 0x10, 0x80]]),
            ("the buffer: shading > shading, UAV > SRV", &[[SHADING | NAMED, SHADING, 0x10, 0x80]]),
            ("the buffer: shading > indirect + shading, UAV > argument + SRV", &[[SHADING | NAMED, INDIRECT | SHADING, 0x10, 0x280]]),
            ("the buffer: shading > shading, UAV > SRV, twice over", &[[SHADING | NAMED, SHADING, 0x10, 0x80], [SHADING | NAMED, SHADING, 0x10, 0x80]]),
            ("the buffer: shading > shading, SRV > UAV", &[[SHADING | NAMED, SHADING, 0x80, 0x10]]),
        ];
        let mut lists = Vec::new();
        for (work_kind, draw) in [("dispatches", false), ("draws", true)] {
            for (name, barriers) in kinds {
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let l: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                let full = || crate::barriers::sync_on(&l.cast().unwrap()).unwrap();
                l.SetComputeRootSignature(&root);
                l.SetGraphicsRootSignature(&root);
                l.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                l.SetGraphicsRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
                l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
                l.RSSetViewports(&[D3D12_VIEWPORT { Width: 640.0, Height: 640.0, MaxDepth: 1.0, ..Default::default() }]);
                l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: 640, bottom: 640 }]);
                l.SetPipelineState(if draw { &draws } else { &compute });
                full();
                l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                for n in 0..TIMES {
                    if draw {
                        l.SetGraphicsRoot32BitConstant(0, n, 0);
                        l.DrawInstanced(3, 1, 0, 0);
                    } else {
                        l.SetComputeRoot32BitConstant(0, n, 0);
                        l.Dispatch(32, 1, 1);
                    }
                    for &[before, after, from, to] in barriers {
                        if before & NAMED != 0 {
                            let b = D3D12_BUFFER_BARRIER {
                                SyncBefore: D3D12_BARRIER_SYNC(before & !NAMED),
                                SyncAfter: D3D12_BARRIER_SYNC(after),
                                AccessBefore: D3D12_BARRIER_ACCESS(from),
                                AccessAfter: D3D12_BARRIER_ACCESS(to),
                                pResource: std::mem::transmute_copy(&out),
                                Offset: 0,
                                Size: u64::MAX,
                            };
                            l.Barrier(&[D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_BUFFER, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pBufferBarriers: &b } }]);
                            continue;
                        }
                        let b = D3D12_GLOBAL_BARRIER {
                            SyncBefore: D3D12_BARRIER_SYNC(before),
                            SyncAfter: D3D12_BARRIER_SYNC(after),
                            AccessBefore: D3D12_BARRIER_ACCESS(from),
                            AccessAfter: D3D12_BARRIER_ACCESS(to),
                        };
                        l.Barrier(&[D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &b } }]);
                    }
                }
                full();
                l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                l.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                l.Close().unwrap();
                lists.push((work_kind, name, allocator, Some(l.cast::<ID3D12CommandList>().unwrap()), Vec::new()));
            }
        }
        let mut value = 0;
        for round in 0..40 {
            for (.., list, took) in &mut lists {
                queue.ExecuteCommandLists(&[list.clone()]);
                value += 1;
                queue.Signal(&fence, value).unwrap();
                while fence.GetCompletedValue() < value {
                    std::thread::yield_now();
                }
                let at = |i: usize| ticks.cast::<u64>().add(i).read_volatile() as f64;
                if round >= 10 {
                    took.push((at(1) - at(0)) / hz * 1e6 / f64::from(TIMES));
                }
            }
        }
        device.GetDeviceRemovedReason().unwrap();
        for (work, name, .., took) in &mut lists {
            took.sort_by(f64::total_cmp);
            println!("{work:10} {name:64} {:.3} us each", took[took.len() / 2]);
        }
    }
}

/// What a reader finds behind a buffer barrier: of the buffer it reads, of another one, and behind none
/// (the control). The first is what D3D12 promises; the second is what the console does, whose caches
/// know no buffers, in case the title leans on it.
#[test]
#[ignore = "needs a card"]
fn what_a_reader_finds_behind_a_buffer_barrier() {
    const WORK: &str = "RWByteAddressBuffer o : register(u0); ByteAddressBuffer i : register(t0); RWByteAddressBuffer wrong : register(u1);
cbuffer C : register(b0) { uint n; };
[numthreads(64, 1, 1)] void put(uint3 k : SV_DispatchThreadID) { for (uint j = 0; j < 200; j++) o.Store(k.x * 4, n + 200 - j); o.Store(k.x * 4, n); }
[numthreads(64, 1, 1)] void look(uint3 k : SV_DispatchThreadID) {
    uint v; if (i.Load(16) != n) wrong.InterlockedAdd(0, 1, v); if (i.Load((k.x & 4095) * 4) != n) wrong.InterlockedAdd(4, 1, v); }";
    const TIMES: u32 = 2000;
    let host = crate::host::host().expect("a device");
    let device = host.device10().expect("ID3D12Device10");
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let buffer = || host.zeroed_buffer(crate::hostmem::Pool::Copies, 1 << 20).unwrap();
        let (data, other, wrong) = (buffer(), buffer(), buffer());
        let (read, seen) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let view = |kind, register| {
            let mut p = crate::host::root_param_descriptor(kind, 0);
            p.Anonymous.Descriptor.ShaderRegister = register;
            p
        };
        let params = [
            crate::host::root_param_constants(0, 1),
            view(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            view(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            view(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
        ];
        let root = crate::host::root_signature_from_params(&host.device, &params).unwrap();
        let program = |name| -> ID3D12PipelineState {
            let code = crate::host::compile(WORK, name, s!("cs_5_1")).unwrap();
            device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .unwrap()
        };
        let (put, look) = (program(s!("put")), program(s!("look")));
        let mut found = Vec::new();
        for (value, (name, of)) in [("none", None), ("of the buffer", Some(&data)), ("of another buffer", Some(&other))].into_iter().enumerate() {
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let l: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            let full = || crate::barriers::sync_on(&l.cast().unwrap()).unwrap();
            let named = |before, after| {
                if let Some(of) = of {
                    let b = D3D12_BUFFER_BARRIER {
                        SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                        SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                        AccessBefore: before,
                        AccessAfter: after,
                        pResource: std::mem::transmute_copy(of),
                        Offset: 0,
                        Size: u64::MAX,
                    };
                    l.Barrier(&[D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_BUFFER, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pBufferBarriers: &b } }]);
                }
            };
            l.CopyBufferRegion(&wrong, 0, &other, 4096, 4096);
            full();
            l.SetComputeRootSignature(&root);
            l.SetComputeRootUnorderedAccessView(1, data.GetGPUVirtualAddress());
            l.SetComputeRootShaderResourceView(2, data.GetGPUVirtualAddress());
            l.SetComputeRootUnorderedAccessView(3, wrong.GetGPUVirtualAddress());
            for n in 1..=TIMES {
                l.SetComputeRoot32BitConstant(0, n, 0);
                l.SetPipelineState(&put);
                l.Dispatch(64, 1, 1);
                named(D3D12_BARRIER_ACCESS_UNORDERED_ACCESS, D3D12_BARRIER_ACCESS_SHADER_RESOURCE);
                l.SetPipelineState(&look);
                l.Dispatch(64, 1, 1);
                named(D3D12_BARRIER_ACCESS_SHADER_RESOURCE, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS);
            }
            full();
            l.CopyBufferRegion(&read, 0, &wrong, 0, 16);
            l.Close().unwrap();
            queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]);
            queue.Signal(&fence, value as u64 + 1).unwrap();
            while fence.GetCompletedValue() <= value as u64 {
                std::thread::yield_now();
            }
            device.GetDeviceRemovedReason().unwrap();
            let [once, each] = [0, 1].map(|k| seen.cast::<u32>().add(k).read_volatile());
            println!("barrier {name}: of {} reads {once} read once for the wave and {each} of a lane's own found another value", TIMES * 4096);
            found.push(once + each);
        }
        assert!(found[0] > 0, "without a barrier nothing is stale: the test proves nothing");
        assert_eq!(found[1], 0, "stale behind the buffer's own barrier");
    }
}

/// What taking a drawn image to its readers and back costs by the layout and accesses named: a target
/// drawn over, read by a draw into another one, over and over.
#[test]
#[ignore = "a measurement on the card"]
fn what_a_texture_barrier_costs_by_what_it_names() {
    const DRAWN: &str = "Texture2D<float4> t : register(t0); cbuffer C : register(b0) { uint n; };
float4 whole(uint v : SV_VertexID) : SV_Position { return float4(v == 1 ? 3 : -1, v == 2 ? -3 : 1, (n & 7) / 8.0 + 0.05, 1); }
float4 put(float4 p : SV_Position) : SV_Target { float2 b = floor(p.xy / 16); return float4(frac(b.x * 0.13 + n * 0.01), frac(b.y * 0.17), 0.5, 1); }
float4 look(float4 p : SV_Position) : SV_Target { return t.Load(int3(p.xy, 0)) + t.Load(int3(p.yx, 0)); }";
    const TIMES: u32 = 60;
    let host = crate::host::host().expect("a device");
    let device = host.device10().expect("ID3D12Device10");
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let hz = queue.GetTimestampFrequency().unwrap() as f64;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut stamps: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 8, NodeMask: 0 }, &mut stamps).unwrap();
        let stamps = stamps.unwrap();
        let (read, ticks) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let heap = |kind, n, flags| -> ID3D12DescriptorHeap {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: n, Flags: flags, NodeMask: 0 }).unwrap()
        };
        let range = D3D12_DESCRIPTOR_RANGE { RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV, NumDescriptors: 1, ..Default::default() };
        let table = D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let root = crate::host::root_signature_from_params(&host.device, &[crate::host::root_param_constants(0, 1), table]).unwrap();
        let built = |name, model| crate::host::compile(DRAWN, name, model).unwrap();
        let (vs, put, look) = (built(s!("whole"), s!("vs_5_1")), built(s!("put"), s!("ps_5_1")), built(s!("look"), s!("ps_5_1")));
        let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
        let pipeline = |ps: Option<&[u8]>, target: DXGI_FORMAT, depth: bool| -> ID3D12PipelineState {
            let mut formats = [DXGI_FORMAT_UNKNOWN; 8];
            formats[0] = target;
            let mut blend = D3D12_BLEND_DESC::default();
            blend.RenderTarget[0].RenderTargetWriteMask = 15;
            device
                .CreateGraphicsPipelineState(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    VS: code(&vs),
                    PS: ps.map(code).unwrap_or_default(),
                    BlendState: blend,
                    SampleMask: u32::MAX,
                    RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                    DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
                        DepthEnable: depth.into(),
                        DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
                        DepthFunc: D3D12_COMPARISON_FUNC_ALWAYS,
                        ..Default::default()
                    },
                    PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: u32::from(target != DXGI_FORMAT_UNKNOWN),
                    RTVFormats: formats,
                    DSVFormat: if depth { DXGI_FORMAT_D32_FLOAT } else { DXGI_FORMAT_UNKNOWN },
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                })
                .unwrap()
        };
        let texture = |format, flags, layout| {
            let desc = D3D12_RESOURCE_DESC1 {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 1280,
                Height: 720,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: flags,
                ..Default::default()
            };
            let mut t: Option<ID3D12Resource> = None;
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            device.CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, layout, None, None, None, &mut t).unwrap();
            t.unwrap()
        };
        const PUT: D3D12_RESOURCE_FLAGS = D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET;
        let both = D3D12_RESOURCE_FLAGS(PUT.0 | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0);
        let out = texture(DXGI_FORMAT_R8G8B8A8_UNORM, PUT, D3D12_BARRIER_LAYOUT_RENDER_TARGET);
        let (all, copy) = (D3D12_BARRIER_SYNC_ALL_SHADING.0, D3D12_BARRIER_SYNC_COPY.0);
        let (shown, copied) = (D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0, D3D12_BARRIER_ACCESS_COPY_SOURCE.0);
        let ways = [
            ("read by shaders alone", D3D12_BARRIER_LAYOUT_SHADER_RESOURCE, all, shown),
            ("generic read, by shaders", D3D12_BARRIER_LAYOUT_GENERIC_READ, all, shown),
            ("generic read, shaders and copies", D3D12_BARRIER_LAYOUT_GENERIC_READ, all | copy, shown | copied),
            ("common, any", D3D12_BARRIER_LAYOUT_COMMON, D3D12_BARRIER_SYNC_ALL.0, 0),
        ];
        let mut value = 0;
        for (kind, format, flags) in [
            ("8 bits a channel", DXGI_FORMAT_R8G8B8A8_UNORM, PUT),
            ("16-bit floats", DXGI_FORMAT_R16G16B16A16_FLOAT, PUT),
            ("16-bit floats, shaders write it too", DXGI_FORMAT_R16G16B16A16_FLOAT, both),
            ("depth", DXGI_FORMAT_R32_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
        ] {
            let depth = kind == "depth";
            let written = if depth { D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE } else { D3D12_BARRIER_LAYOUT_RENDER_TARGET };
            let image = texture(format, flags, written);
            let (rtvs, views) = (heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 2, D3D12_DESCRIPTOR_HEAP_FLAG_NONE), heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 1, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE));
            let dsvs = heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 1, D3D12_DESCRIPTOR_HEAP_FLAG_NONE);
            let first = rtvs.GetCPUDescriptorHandleForHeapStart();
            let second = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first.ptr + device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize };
            let dsv = dsvs.GetCPUDescriptorHandleForHeapStart();
            device.CreateRenderTargetView(&out, None, second);
            if depth {
                let view = D3D12_DEPTH_STENCIL_VIEW_DESC { Format: DXGI_FORMAT_D32_FLOAT, ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D, ..Default::default() };
                device.CreateDepthStencilView(&image, Some(&view), dsv);
            } else {
                device.CreateRenderTargetView(&image, None, first);
            }
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: if depth { DXGI_FORMAT_R32_FLOAT } else { format },
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
            };
            device.CreateShaderResourceView(&image, Some(&view), views.GetCPUDescriptorHandleForHeapStart());
            let drawn = if depth { pipeline(None, DXGI_FORMAT_UNKNOWN, true) } else { pipeline(Some(&put), format, false) };
            let looked = pipeline(Some(&look), DXGI_FORMAT_R8G8B8A8_UNORM, false);
            let mut took = vec![Vec::new(); ways.len()];
            for round in 0..14 {
                for (way, &(_, layout, sync, access)) in ways.iter().enumerate() {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                    let l: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                    let full = || crate::barriers::sync_on(&l.cast().unwrap()).unwrap();
                    let (made, making) = if depth {
                        (D3D12_BARRIER_SYNC_DEPTH_STENCIL, D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE)
                    } else {
                        (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET)
                    };
                    let turn = |to_readers: bool| {
                        let reads = (D3D12_BARRIER_SYNC(sync), D3D12_BARRIER_ACCESS(access), layout);
                        let writes = (made, making, written);
                        let (a, b) = if to_readers { (writes, reads) } else { (reads, writes) };
                        let t = D3D12_TEXTURE_BARRIER {
                            SyncBefore: a.0,
                            SyncAfter: b.0,
                            AccessBefore: a.1,
                            AccessAfter: b.1,
                            LayoutBefore: a.2,
                            LayoutAfter: b.2,
                            pResource: std::mem::transmute_copy(&image),
                            Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
                            Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
                        };
                        l.Barrier(&[D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: &t } }]);
                    };
                    l.SetDescriptorHeaps(&[Some(views.clone())]);
                    l.SetGraphicsRootSignature(&root);
                    l.SetGraphicsRootDescriptorTable(1, views.GetGPUDescriptorHandleForHeapStart());
                    l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
                    l.RSSetViewports(&[D3D12_VIEWPORT { Width: 1280.0, Height: 720.0, MaxDepth: 1.0, ..Default::default() }]);
                    l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: 1280, bottom: 720 }]);
                    full();
                    l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    for n in 0..TIMES {
                        l.SetGraphicsRoot32BitConstant(0, n, 0);
                        l.SetPipelineState(&drawn);
                        if depth {
                            l.OMSetRenderTargets(0, None, false, Some(&dsv));
                        } else {
                            l.OMSetRenderTargets(1, Some(&first), false, None);
                        }
                        l.DrawInstanced(3, 1, 0, 0);
                        turn(true);
                        l.SetPipelineState(&looked);
                        l.OMSetRenderTargets(1, Some(&second), false, None);
                        l.DrawInstanced(3, 1, 0, 0);
                        turn(false);
                    }
                    full();
                    l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    l.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                    l.Close().unwrap();
                    queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]);
                    value += 1;
                    queue.Signal(&fence, value).unwrap();
                    while fence.GetCompletedValue() < value {
                        std::thread::yield_now();
                    }
                    let at = |i: usize| ticks.cast::<u64>().add(i).read_volatile() as f64;
                    if round > 3 {
                        took[way].push((at(1) - at(0)) / hz * 1e6 / f64::from(TIMES));
                    }
                }
            }
            device.GetDeviceRemovedReason().unwrap();
            for ((name, ..), took) in ways.iter().zip(&mut took) {
                took.sort_by(f64::total_cmp);
                println!("{kind:36} {name:34} {:.2} us a turn", took[took.len() / 2]);
            }
        }
    }
}

/// Small jobs of as many programs in a row with no barrier between them (the title's `CS_RaytracingResolve`, 603 a
/// frame of which 138 have work): whether the card runs them beside each other, by how they are started.
#[test]
#[ignore = "a measurement on the card"]
fn small_jobs_of_many_programs_in_a_row() {
    const JOBS: usize = 64;
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let hz = queue.GetTimestampFrequency().unwrap() as f64;
        let mut queries: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 256, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let buffer = |kind, state, size: u64, flags| -> ID3D12Resource {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: size,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: flags,
                ..Default::default()
            };
            let mut r: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(&D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() }, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r)
                .unwrap();
            r.unwrap()
        };
        let out = buffer(D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON, 1 << 20, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let read = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST, 4096, D3D12_RESOURCE_FLAG_NONE);
        let records = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ, 4096, D3D12_RESOURCE_FLAG_NONE);
        let mut at = std::ptr::null_mut();
        records.Map(0, None, Some(&mut at)).unwrap();
        // A record with one group, and at 16 one with none.
        at.cast::<[u32; 8]>().write([1, 1, 1, 0, 0, 1, 1, 0]);
        let root = crate::host::root_signature_from_params(device, &[crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)]).unwrap();
        let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
        let mut signature: Option<ID3D12CommandSignature> = None;
        let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 12, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 };
        device.CreateCommandSignature(&desc, None::<&ID3D12RootSignature>, &mut signature).unwrap();
        let signature = signature.unwrap();
        // (Each its own program: by the number of its rounds, or, large, by what it does, some 20 KB of code run once.)
        let programs = |large: bool| -> Vec<ID3D12PipelineState> { (0..if large { 24 } else { JOBS })
            .map(|j| {
                let source = if large {
                    format!(
                        "RWByteAddressBuffer o : register(u0); [numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID, uint g : SV_GroupIndex)
                         {{ float a = i.x + {j}; [unroll(1000)] for (uint k = 0; k < 1000; k++) a = mad(a, 1.0001 + k * 0.00001, 0.5 + {j} + k * 0.01); o.Store({} + g * 4, asuint(a)); }}",
                        j * 1024
                    )
                } else { format!(
                    "RWByteAddressBuffer o : register(u0); [numthreads(8, 8, 1)] void main(uint3 i : SV_DispatchThreadID, uint g : SV_GroupIndex)
                     {{ float a = i.x + {j}; for (uint k = 0; k < {}; k++) a = mad(a, 1.0001, 0.5); o.Store({} + g * 4, asuint(a)); }}",
                    860 + j,
                    j * 1024
                ) };
                let code = crate::host::compile(&source, s!("main"), s!("cs_5_1")).unwrap();
                device
                    .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&root),
                        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                        ..Default::default()
                    })
                    .unwrap()
            })
            .collect() };
        let (small, large) = (programs(false), programs(true));
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
        list.Close().unwrap();
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut turn = 0;
        // (name, jobs, indirect, a wait between them, a time mark between them, empty records between them)
        for (name, jobs, indirect, wait, marks, empty) in [
            ("one job alone", 1, false, false, false, 0),
            ("64 started directly", JOBS, false, false, false, 0),
            ("64 directly, a wait between them", JOBS, false, true, false, 0),
            ("64 indirectly", JOBS, true, false, false, 0),
            ("64 directly, a time mark between them", JOBS, false, false, true, 0),
            ("64 indirectly, a time mark between them", JOBS, true, false, true, 0),
            ("64 indirectly, 4 empty ones between them", JOBS, true, false, false, 4),
            ("LARGE: one alone", 1, true, false, false, 0),
            ("LARGE: 24 indirectly", 24, true, false, false, 0),
            ("LARGE: 24 indirectly, a time mark between them", 24, true, false, true, 0),
            ("LARGE: 24 directly, a wait between them", 24, false, true, false, 0),
        ] {
            let programs = if name.starts_with("LARGE") { &large } else { &small };
            let mut took: Vec<f64> = (0..9)
                .map(|_| {
                    allocator.Reset().unwrap();
                    list.Reset(&allocator, None).unwrap();
                    list.SetComputeRootSignature(&root);
                    list.SetComputeRootUnorderedAccessView(0, out.GetGPUVirtualAddress());
                    list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    for j in 0..jobs {
                        for e in 0..empty {
                            list.SetPipelineState(&programs[(j + e + 1) % programs.len()]);
                            list.ExecuteIndirect(&signature, 1, &records, 16, None, 0);
                        }
                        list.SetPipelineState(&programs[j]);
                        if indirect {
                            list.ExecuteIndirect(&signature, 1, &records, 0, None, 0);
                        } else {
                            list.Dispatch(1, 1, 1);
                        }
                        if wait {
                            list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
                        }
                        if marks {
                            list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 2 + j as u32);
                        }
                    }
                    list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    list.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                    list.Close().unwrap();
                    queue.ExecuteCommandLists(&[Some(list.cast::<ID3D12CommandList>().unwrap())]);
                    turn += 1;
                    queue.Signal(&fence, turn).unwrap();
                    fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                    let mut data = std::ptr::null_mut();
                    read.Map(0, None, Some(&mut data)).unwrap();
                    let [from, to] = data.cast::<[u64; 2]>().read();
                    read.Unmap(0, None);
                    to.saturating_sub(from) as f64 * 1e6 / hz
                })
                .collect();
            took.sort_by(f64::total_cmp);
            println!("{name:<44} {:8.1} us (least {:.1})", took[4], took[0]);
        }
    }
}

/// A frame of the title at 60: its first half is drawing, held up by the triangles with the card a quarter
/// full; its second half is rays and light, a hundred jobs that wait for each other with the triangle units
/// idle (9 and 12 ms of a 21.7 ms frame on an RX 6650 XT, 2026-12-25). What a frame takes with the second half
/// behind its own first half, and beside the first half of the frame after it, on the compute queue: the same
/// work in the same order for each frame's data, a frame later on the screen.
#[test]
#[ignore = "a measurement on the card"]
fn the_second_half_of_a_frame_beside_the_first_of_the_next() {
    const FRAMES: u64 = 14;
    const JOBS: u32 = 100;
    // WALK steps of a walk through 128 MB, each step's address read from memory as a ray's next node is, and
    // MATHS operations for each.
    const RAYS: &str = "cbuffer C : register(b0) { uint n; }; ByteAddressBuffer m : register(t0); RWByteAddressBuffer o : register(u0);
[numthreads(64, 1, 1)] void main(uint3 i : SV_DispatchThreadID) {
    uint a = (i.x * 2654435761u + n * 40503u) & 0x7FFFFF0u; float4 f = i.x;
    [loop] for (uint k = 0; k < WALK; k++) { uint4 v = m.Load4(a); a = (v.x ^ (a * 1664525u + 1013904223u + k)) & 0x7FFFFF0u;
        [loop] for (uint j = 0; j < MATHS; j++) f = mad(f, 1.0001, float4(v & 255)); }
    if (f.x + a == 1) o.Store(0, 1); }";
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let kinds = [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COMPUTE];
        let queues = kinds.map(|k| {
            device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC { Type: k, ..Default::default() }).unwrap()
        });
        let fences = kinds.map(|_| device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE).unwrap());
        let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let scene = Scene::new(device);
        let memory = host.uav_buffer(crate::hostmem::Pool::Bind, 128 << 20).unwrap();
        let out = host.uav_buffer(crate::hostmem::Pool::Bind, 65536).unwrap();
        let root = crate::host::root_signature_from_params(
            device,
            &[
                crate::host::root_param_constants(0, 1),
                crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
                crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            ],
        )
        .unwrap();
        let program = |walk: u32, maths: u32| -> ID3D12PipelineState {
            let source = RAYS.replace("WALK", &walk.to_string()).replace("MATHS", &maths.to_string());
            let code = crate::host::compile(&source, s!("main"), s!("cs_5_1")).unwrap();
            device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .unwrap()
        };
        let rays = |l: &ID3D12GraphicsCommandList, pso: &ID3D12PipelineState, groups: u32| {
            l.SetComputeRootSignature(&root);
            l.SetPipelineState(pso);
            l.SetComputeRootShaderResourceView(1, memory.GetGPUVirtualAddress());
            l.SetComputeRootUnorderedAccessView(2, out.GetGPUVirtualAddress());
            let wait = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
            for n in 0..JOBS {
                l.SetComputeRoot32BitConstant(0, n, 0);
                l.Dispatch(groups, 1, 1);
                l.ResourceBarrier(&[wait.clone()]);
            }
        };
        let mut values = [0u64; 2];
        let mut opened = 0;
        // The milliseconds a frame takes: `draws` draws, the jobs behind them, or beside the next frame's.
        let mut run = |draws: u32, jobs: Option<(&ID3D12PipelineState, u32)>, beside: bool| {
            let mut kept = Vec::new();
            opened += 1;
            for q in &queues {
                q.Wait(&gate, opened).unwrap();
            }
            let start = values[1];
            for n in 0..FRAMES {
                let list = |k: usize| {
                    let a: ID3D12CommandAllocator = device.CreateCommandAllocator(kinds[k]).unwrap();
                    let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, kinds[k], &a, None).unwrap();
                    (a, l)
                };
                let g = list(0);
                if draws > 0 {
                    scene.draw(&g.1, true, 0, draws);
                }
                if let Some((pso, groups)) = jobs.filter(|_| !beside) {
                    rays(&g.1, pso, groups);
                }
                g.1.Close().unwrap();
                // (No more than one frame's second half is ever outstanding.)
                if beside && n > 1 {
                    queues[0].Wait(&fences[1], start + n - 1).unwrap();
                }
                queues[0].ExecuteCommandLists(&[Some(g.1.cast().unwrap())]);
                values[0] += 1;
                queues[0].Signal(&fences[0], values[0]).unwrap();
                kept.push(g);
                if let Some((pso, groups)) = jobs.filter(|_| beside) {
                    let c = list(1);
                    rays(&c.1, pso, groups);
                    c.1.Close().unwrap();
                    queues[1].Wait(&fences[0], values[0]).unwrap();
                    queues[1].ExecuteCommandLists(&[Some(c.1.cast().unwrap())]);
                    values[1] += 1;
                    queues[1].Signal(&fences[1], values[1]).unwrap();
                    kept.push(c);
                }
            }
            let began = std::time::Instant::now();
            gate.Signal(opened).unwrap();
            for k in 0..2 {
                fences[k].SetEventOnCompletion(values[k], windows::Win32::Foundation::HANDLE::default()).unwrap();
            }
            device.GetDeviceRemovedReason().unwrap();
            began.elapsed().as_secs_f64() * 1e3 / FRAMES as f64
        };
        // Loads brought to the title's two lengths first.
        let mut fit = |goal: f64, mut size: u32, of: &mut dyn FnMut(u32) -> f64| {
            for _ in 0..3 {
                size = ((f64::from(size) * goal / of(size)).round() as u32).max(1);
            }
            size
        };
        for (shown, what) in [(8, "triangles only"), (320, "triangles and some pixels"), (1280, "many pixels")] {
            SHOWN.store(shown, std::sync::atomic::Ordering::Relaxed);
            let draws = fit(9.0, 40_000, &mut |d| run(d, None, false));
            // (A wave of 64 threads a group: 512 of them fill the card's 32 units.)
            for (groups, maths, kind) in
                [(120, 0, "walks, a quarter full"), (240, 0, "walks, half full"), (240, 24, "walks and maths, half full"), (512, 24, "walks and maths, full"), (240, 200, "maths, half full")]
            {
                let walk = fit(12.0, 64, &mut |w| run(0, Some((&program(w, maths), groups)), false));
                let pso = program(walk, maths);
                let mut t = [const { Vec::new() }; 4];
                for _ in 0..3 {
                    t[0].push(run(draws, None, false));
                    t[1].push(run(0, Some((&pso, groups)), false));
                    t[2].push(run(draws, Some((&pso, groups)), false));
                    t[3].push(run(draws, Some((&pso, groups)), true));
                }
                let [first, second, behind, next] = t.map(|mut v| {
                    v.sort_by(f64::total_cmp);
                    v[v.len() / 2]
                });
                println!(
                    "{what:26} + {kind:27}: {first:5.2} and {second:5.2} ms; one behind the other {behind:5.2}, beside the next frame {next:5.2}: saves {:5.2} ms",
                    behind - next
                );
            }
        }
    }
}

/// The same with a frame in three stages, as the PS5 Pro settings need it (their second half alone is longer than
/// 16.7 ms): drawing on the graphics queue, rays and light on a compute queue, what follows them on another; each
/// stage behind the stage before it of its own frame and behind the same stage of the frame before.
/// `LARP_STAGES=11,9,8`: the stages' lengths alone, ms.
#[test]
#[ignore = "a measurement on the card"]
fn three_stages_of_three_frames_at_once() {
    const FRAMES: usize = 16;
    const JOBS: u32 = 60;
    const JOB: &str = "cbuffer C : register(b0) { uint n; }; ByteAddressBuffer m : register(t0); RWByteAddressBuffer o : register(u0);
[numthreads(64, 1, 1)] void main(uint3 i : SV_DispatchThreadID) {
    uint a = (i.x * 2654435761u + n * 40503u) & 0x7FFFFF0u; float4 f = i.x;
    [loop] for (uint k = 0; k < WALK; k++) { uint4 v = m.Load4(a); a = (v.x ^ (a * 1664525u + 1013904223u + k)) & 0x7FFFFF0u;
        [loop] for (uint j = 0; j < 24; j++) f = mad(f, 1.0001, float4(v & 255)); }
    if (f.x + a == 1) o.Store(0, 1); }";
    let asked = std::env::var("LARP_STAGES").unwrap_or_else(|_| "11,9,8".into());
    let goals: Vec<f64> = asked.split(',').map(|v| v.trim().parse().unwrap()).collect();
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let kinds = [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_COMPUTE];
        let queues = kinds.map(|k| device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC { Type: k, ..Default::default() }).unwrap());
        let fences = kinds.map(|_| device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE).unwrap());
        let gate: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let scene = Scene::new(device);
        let memory = host.uav_buffer(crate::hostmem::Pool::Bind, 128 << 20).unwrap();
        let out = host.uav_buffer(crate::hostmem::Pool::Bind, 65536).unwrap();
        let params = [
            crate::host::root_param_constants(0, 1),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
        ];
        let root = crate::host::root_signature_from_params(device, &params).unwrap();
        let program = |walk: u32| -> ID3D12PipelineState {
            let code = crate::host::compile(&JOB.replace("WALK", &walk.to_string()), s!("main"), s!("cs_5_1")).unwrap();
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            device.CreateComputePipelineState(&desc).unwrap()
        };
        let mut opened = 0;
        let mut values = [0u64; 3];
        // The milliseconds a frame takes; `queue_of` the queue of each stage; no work for a stage without a program.
        // Second: the longest step from one frame's end to the next's, by the clock the
        // processor waits on.
        let mut run = |draws: u32, jobs: [Option<&ID3D12PipelineState>; 2], groups: u32, queue_of: [usize; 3]| {
            let mut kept = Vec::new();
            opened += 1;
            for q in &queues {
                q.Wait(&gate, opened).unwrap();
            }
            let mut ends: Vec<(usize, u64)> = Vec::new();
            let mut last: Vec<Vec<(usize, u64)>> = Vec::new();
            for n in 0..FRAMES {
                let mut mine = Vec::new();
                for stage in 0..3 {
                    let q = queue_of[stage];
                    if stage > 0 && jobs[stage - 1].is_none() || stage == 0 && draws == 0 {
                        continue;
                    }
                    let a: ID3D12CommandAllocator = device.CreateCommandAllocator(kinds[q]).unwrap();
                    let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, kinds[q], &a, None).unwrap();
                    if stage == 0 {
                        scene.draw(&l, true, 0, draws);
                    } else {
                        l.SetComputeRootSignature(&root);
                        l.SetPipelineState(jobs[stage - 1].unwrap());
                        l.SetComputeRootShaderResourceView(1, memory.GetGPUVirtualAddress());
                        l.SetComputeRootUnorderedAccessView(2, out.GetGPUVirtualAddress());
                        let wait = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
                        for n in 0..JOBS {
                            l.SetComputeRoot32BitConstant(0, n, 0);
                            l.Dispatch(groups, 1, 1);
                            l.ResourceBarrier(&[wait.clone()]);
                        }
                    }
                    l.Close().unwrap();
                    if let Some(&(before, value)) = mine.last()
                        && before != q
                    {
                        queues[q].Wait(&fences[before], value).unwrap();
                    }
                    // Three frames at once and no more: the drawing waits for the end of the third before.
                    if stage == 0 && n >= 3 {
                        let &(before, value): &(usize, u64) = last[n - 3].last().unwrap();
                        if before != q {
                            queues[q].Wait(&fences[before], value).unwrap();
                        }
                    }
                    queues[q].ExecuteCommandLists(&[Some(l.cast().unwrap())]);
                    values[q] += 1;
                    queues[q].Signal(&fences[q], values[q]).unwrap();
                    mine.push((q, values[q]));
                    kept.push((a, l));
                }
                ends.push(*mine.last().unwrap());
                last.push(mine);
            }
            let began = std::time::Instant::now();
            gate.Signal(opened).unwrap();
            let at: Vec<f64> = ends
                .iter()
                .map(|&(q, v)| {
                    fences[q].SetEventOnCompletion(v, windows::Win32::Foundation::HANDLE::default()).unwrap();
                    began.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            for k in 0..3 {
                fences[k].SetEventOnCompletion(values[k], windows::Win32::Foundation::HANDLE::default()).unwrap();
            }
            device.GetDeviceRemovedReason().unwrap();
            // The steady middle: the first three fill the stages.
            let steps: Vec<f64> = at[3..FRAMES - 1].windows(2).map(|w| w[1] - w[0]).collect();
            (steps.iter().sum::<f64>() / steps.len() as f64, steps.iter().copied().fold(0.0, f64::max))
        };
        let fit = |goal: f64, mut size: u32, of: &mut dyn FnMut(u32) -> f64| {
            for _ in 0..3 {
                size = ((f64::from(size) * goal / of(size)).round() as u32).max(1);
            }
            size
        };
        for (shown, what) in [(8, "triangles only"), (320, "some pixels")] {
            SHOWN.store(shown, std::sync::atomic::Ordering::Relaxed);
            let draws = fit(goals[0], 40_000, &mut |d| run(d, [None; 2], 1, [0; 3]).0);
            for (groups, full) in [(120, "a quarter full"), (240, "half full"), (360, "70% full")] {
                let walks = [1, 2].map(|k| fit(goals[k], 24, &mut |w| run(0, [Some(&program(w)), None], groups, [0; 3]).0));
                let p = walks.map(program);
                let jobs = [Some(&p[0]), Some(&p[1])];
                let ways = [[0, 0, 0], [0, 1, 1], [0, 1, 2]];
                let mut t = [const { Vec::new() }; 3];
                for _ in 0..3 {
                    for (k, way) in ways.into_iter().enumerate() {
                        t[k].push(run(draws, jobs, groups, way));
                    }
                }
                let [one, two, three] = t.map(|mut v| {
                    v.sort_by(|a, b| a.0.total_cmp(&b.0));
                    v[1]
                });
                println!(
                    "{what:14} + jobs {full:14}: in a row {:5.2} ms | two halves at once {:5.2} (longest {:5.2}) | three stages at once {:5.2} (longest {:5.2})",
                    one.0, two.0, two.1, three.0, three.1
                );
            }
        }
    }
}

/// What a wait between small jobs costs by the stages it names, with nothing else on the card and with a draw
/// still running ahead of them: the title names every shader stage where only compute work stands on both sides
/// (304 of 701 waits of a PS5 Pro frame, 2026-12-26).
#[test]
#[ignore = "a measurement on the card"]
fn what_a_wait_costs_by_its_stages() {
    const JOBS: u32 = 300;
    const JOB: &str = "RWByteAddressBuffer o : register(u0); [numthreads(64, 1, 1)] void main(uint3 i : SV_DispatchThreadID) { o.Store(i.x * 4, o.Load(i.x * 4) + 1); }";
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
        let hz = queue.GetTimestampFrequency().unwrap() as f64;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let scene = Scene::new(device);
        SHOWN.store(320, std::sync::atomic::Ordering::Relaxed);
        let out = host.uav_buffer(crate::hostmem::Pool::Bind, 65536).unwrap();
        let (read, data) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let root = crate::host::root_signature_from_params(device, &[crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0)]).unwrap();
        let code = crate::host::compile(JOB, s!("main"), s!("cs_5_1")).unwrap();
        let pso: ID3D12PipelineState = device
            .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })
            .unwrap();
        let mut queries: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let uav = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS;
        let (all, shading, compute) = (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_SYNC_ALL_SHADING, D3D12_BARRIER_SYNC_COMPUTE_SHADING);
        let mut turn = 0;
        for draws in [0u32, 6_000] {
            for (name, sync) in [("no wait", None), ("everything", Some(all)), ("all shader stages", Some(shading)), ("compute alone", Some(compute))] {
                let mut took: Vec<f64> = (0..15)
                    .map(|_| {
                        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                        let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                        list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                        if draws > 0 {
                            scene.draw(&list.cast().unwrap(), true, 0, draws);
                        }
                        list.SetComputeRootSignature(&root);
                        list.SetPipelineState(&pso);
                        list.SetComputeRootUnorderedAccessView(0, out.GetGPUVirtualAddress());
                        for _ in 0..JOBS {
                            list.Dispatch(8, 1, 1);
                            if let Some(sync) = sync {
                                let wait = D3D12_GLOBAL_BARRIER { SyncBefore: sync, SyncAfter: sync, AccessBefore: uav, AccessAfter: uav };
                                list.Barrier(&[D3D12_BARRIER_GROUP {
                                    Type: D3D12_BARRIER_TYPE_GLOBAL,
                                    NumBarriers: 1,
                                    Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &wait },
                                }]);
                            }
                        }
                        list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                        list.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                        list.Close().unwrap();
                        queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                        turn += 1;
                        queue.Signal(&fence, turn).unwrap();
                        fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                        let [from, to] = data.cast::<[u64; 2]>().read_volatile();
                        to.saturating_sub(from) as f64 * 1e6 / hz
                    })
                    .collect();
                device.GetDeviceRemovedReason().unwrap();
                took.sort_by(f64::total_cmp);
                println!("{draws:5} draws ahead, {JOBS} jobs, {name:<18} {:8.1} us (least {:.1})", took[7], took[0]);
            }
        }
    }
}

/// What another root signature costs beside another program alone: 2,000 small jobs of two programs in turn, with
/// one signature for both (only what changed is sent), and with one each that differ by a constant more (all is
/// sent again, as the layer does), on the card and in recording.
#[test]
#[ignore = "a measurement on the card"]
fn what_another_root_signature_costs() {
    const JOBS: u32 = 2000;
    const JOB: &str = "cbuffer C : register(b0) { uint4 c[6]; }; cbuffer D : register(b1) { uint4 d; }; ByteAddressBuffer a : register(t0); ByteAddressBuffer b : register(t1);
RWByteAddressBuffer o : register(u0); [numthreads(64, 1, 1)] void main(uint3 i : SV_DispatchThreadID) { uint v = a.Load(i.x * 4) + b.Load(i.x * 4) + c[i.x & 3].x + d.y; if (v == SALT) o.Store(i.x * 4, v); }";
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
        let hz = queue.GetTimestampFrequency().unwrap() as f64;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let buffers = [0; 4].map(|_| host.uav_buffer(crate::hostmem::Pool::Bind, 65536).unwrap());
        let (read, data) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let root = |constants: u32| {
            crate::host::root_signature_from_params(
                device,
                &[
                    crate::host::root_param_constants(0, constants),
                    crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_CBV, 1),
                    crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
                    crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
                    crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
                ],
            )
            .unwrap()
        };
        let roots = [root(24), root(25)];
        let pso = |salt: u32, root: &ID3D12RootSignature| -> ID3D12PipelineState {
            let code = crate::host::compile(&JOB.replace("SALT", &salt.to_string()), s!("main"), s!("cs_5_1")).unwrap();
            device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .unwrap()
        };
        let one = [pso(77, &roots[0]), pso(78, &roots[0])];
        let two = [pso(77, &roots[0]), pso(78, &roots[1])];
        let mut queries: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let at = buffers.each_ref().map(|b| b.GetGPUVirtualAddress());
        let mut turn = 0;
        for (name, psos, ways) in [
            ("one program, one signature", [&one[0], &one[0]], 0),
            ("two programs, one signature", [&one[0], &one[1]], 0),
            ("two programs, one signature, all sent again", [&one[0], &one[1]], 1),
            ("two programs, a signature each", [&two[0], &two[1]], 2),
        ] {
            let mut took: Vec<(f64, f64)> = (0..15)
                .map(|_| {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                    let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                    let began = std::time::Instant::now();
                    list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    let values = [3u32; 24];
                    for n in 0..JOBS {
                        let k = (n & 1) as usize;
                        if n == 0 || ways == 2 {
                            list.SetComputeRootSignature(&roots[if ways == 2 { k } else { 0 }]);
                        }
                        list.SetPipelineState(psos[k]);
                        if n == 0 || ways > 0 {
                            list.SetComputeRoot32BitConstants(0, 24, values.as_ptr().cast(), 0);
                            list.SetComputeRootConstantBufferView(1, at[0]);
                            list.SetComputeRootShaderResourceView(2, at[1]);
                            list.SetComputeRootShaderResourceView(3, at[2]);
                            list.SetComputeRootUnorderedAccessView(4, at[3]);
                        }
                        // (What changes from job to job in any case: one constant.)
                        list.SetComputeRoot32BitConstant(0, n, 5);
                        list.Dispatch(1, 1, 1);
                    }
                    list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    list.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                    let recorded = began.elapsed().as_secs_f64() * 1e6;
                    list.Close().unwrap();
                    queue.ExecuteCommandLists(&[Some(list.cast::<ID3D12CommandList>().unwrap())]);
                    turn += 1;
                    queue.Signal(&fence, turn).unwrap();
                    fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                    let [from, to] = data.cast::<[u64; 2]>().read_volatile();
                    (to.saturating_sub(from) as f64 * 1e6 / hz, recorded)
                })
                .collect();
            device.GetDeviceRemovedReason().unwrap();
            took.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut cpu: Vec<f64> = took.iter().map(|t| t.1).collect();
            cpu.sort_by(f64::total_cmp);
            println!("{name:<46} card {:7.1} us (least {:.1}), recording {:7.1} us", took[7].0, took[0].0, cpu[7]);
        }
    }
}
