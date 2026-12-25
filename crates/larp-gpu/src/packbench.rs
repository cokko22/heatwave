//! Whether how a target is described costs the card its colour compression: one flat picture blended over
//! and over into a target larger than the card's cache, by the flags, the format and the castable formats
//! it is made with. What is packed moves a fraction of the bytes.

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, s};

const SOURCE: &str = "float4 corner(uint v : SV_VertexID) : SV_Position { return float4(v == 1 ? 3 : -1, v == 2 ? 3 : -1, 0, 1); }
float4 shade() : SV_Target { return float4(0.25, 0.5, 0.125, 0.5); }";
const SIZE: (u32, u32) = (3840, 2160);
const DRAWS: u32 = 60;

#[test]
#[ignore = "a measurement on the card"]
fn what_a_targets_description_costs() {
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let ns = 1e9 / queue.GetTimestampFrequency().unwrap() as f64;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let (read, seen) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 256).unwrap();
        let mut queries: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        let root = crate::host::root_signature_from_params(device, &[crate::host::root_param_constants(0, 1)]).unwrap();
        let (vs, ps) = (
            crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1")).unwrap(),
            crate::host::compile(SOURCE, s!("shade"), s!("ps_5_1")).unwrap(),
        );
        let code = |b: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: b.as_ptr().cast(), BytecodeLength: b.len() };
        let rtvs: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() })
            .unwrap();
        let rtv = rtvs.GetCPUDescriptorHandleForHeapStart();
        let (target, both) = (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let mut turn = 0;
        // Format of the view, its typeless one, another of its size outside the family.
        for (name, view, typeless, far) in [
            ("RGBA16F", DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_TYPELESS, DXGI_FORMAT_R32G32_UINT),
            ("RGBA8 sRGB", DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R32_UINT),
            ("R11G11B10F", DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_UNKNOWN, DXGI_FORMAT_R32_UINT),
        ] {
            let mut blend = D3D12_BLEND_DESC::default();
            blend.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D12_BLEND_SRC_ALPHA,
                DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D12_BLEND_OP_ADD,
                SrcBlendAlpha: D3D12_BLEND_ONE,
                DestBlendAlpha: D3D12_BLEND_ZERO,
                BlendOpAlpha: D3D12_BLEND_OP_ADD,
                RenderTargetWriteMask: 15,
                ..Default::default()
            };
            let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
            targets[0] = view;
            let pipeline: ID3D12PipelineState = device
                .CreateGraphicsPipelineState(&D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    VS: code(&vs),
                    PS: code(&ps),
                    BlendState: blend,
                    SampleMask: u32::MAX,
                    RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                    PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                    NumRenderTargets: 1,
                    RTVFormats: targets,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    ..Default::default()
                })
                .unwrap();
            let ways = [
                ("a target, typed", view, target, vec![]),
                ("and unordered access", view, both, vec![]),
                ("typeless", typeless, target, vec![]),
                ("typeless, unordered access", typeless, both, vec![]),
                ("typed, castable to another family", view, target, vec![view, far]),
                ("the same, unordered access", view, both, vec![view, far]),
            ];
            for (what, format, flags, casts) in ways {
                if format == DXGI_FORMAT_UNKNOWN {
                    continue;
                }
                // (No unordered access in sRGB: such textures are typeless.)
                if format == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB && flags == both {
                    continue;
                }
                let desc = D3D12_RESOURCE_DESC1 {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: u64::from(SIZE.0),
                    Height: SIZE.1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: flags,
                    ..Default::default()
                };
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                let mut texture: Option<ID3D12Resource> = None;
                let list = (!casts.is_empty()).then_some(&casts[..]);
                let made = device.cast::<ID3D12Device10>().unwrap().CreateCommittedResource3(
                    &heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_RENDER_TARGET, None, None, list, &mut texture,
                );
                let Some(texture) = texture else {
                    println!("{name:11} {what:36} not made: {made:?}");
                    continue;
                };
                device.CreateRenderTargetView(
                    &texture,
                    Some(&D3D12_RENDER_TARGET_VIEW_DESC { Format: view, ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D, ..Default::default() }),
                    rtv,
                );
                let mut times = Vec::new();
                for _ in 0..7 {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                    let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                    l.SetGraphicsRootSignature(&root);
                    l.SetPipelineState(&pipeline);
                    l.OMSetRenderTargets(1, Some(&rtv), false, None);
                    l.RSSetViewports(&[D3D12_VIEWPORT { Width: SIZE.0 as f32, Height: SIZE.1 as f32, MaxDepth: 1.0, ..Default::default() }]);
                    l.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: SIZE.0 as i32, bottom: SIZE.1 as i32 }]);
                    l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    // (Ahead: the clock comes up, the target is written whole.)
                    l.DrawInstanced(3, DRAWS, 0, 0);
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    l.DrawInstanced(3, DRAWS, 0, 0);
                    l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                    l.Close().unwrap();
                    queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]);
                    turn += 1;
                    queue.Signal(&fence, turn).unwrap();
                    fence.SetEventOnCompletion(turn, windows::Win32::Foundation::HANDLE::default()).unwrap();
                    let t = std::slice::from_raw_parts(seen.cast::<u64>(), 2);
                    times.push((t[1] - t[0]) as f64 * ns / 1e3 / f64::from(DRAWS));
                }
                times.sort_by(f64::total_cmp);
                println!("{name:11} {what:36} {:7.1} us a picture", times[times.len() / 2]);
            }
        }
    }
}
