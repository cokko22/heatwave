//! The title's graphics heap in card memory the CPU writes, against card memory fed by copies:
//! where the driver puts a buffer shaders may write too, how fast the card reads and writes it, and
//! what the CPU takes for an announcement's bytes.

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, s};

#[test]
#[ignore = "a measurement on the card (LARP_REBAR=1)"]
fn what_card_memory_the_cpu_writes_costs() {
    const SIZE: u64 = 174 << 20;
    const GROUPS: u32 = 1024;
    const SOURCE: &str = "ByteAddressBuffer from : register(t0); RWByteAddressBuffer to : register(u0);
cbuffer C : register(b0) { uint most; };
groupshared uint sum[64];
[numthreads(64,1,1)] void look(uint3 id : SV_DispatchThreadID, uint i : SV_GroupIndex) { uint4 x = 0; for (uint k = 0; k < 256; k++) x ^= from.Load4((id.x * 4096 + k * 16) % most); to.Store(i * 4, x.x ^ x.y ^ x.z ^ x.w); }
[numthreads(64,1,1)] void jump(uint3 id : SV_DispatchThreadID, uint i : SV_GroupIndex) { uint a = id.x * 2654435761u, x = 0; for (uint k = 0; k < 64; k++) { a = a * 1664525u + 1013904223u; x ^= from.Load((a % (most / 4)) * 4); } to.Store(i * 4, x); }
[numthreads(64,1,1)] void fill(uint3 id : SV_DispatchThreadID) { for (uint k = 0; k < 256; k++) to.Store4((id.x * 4096 + k * 16) % most, id.xxxx + k); }";
    let host = crate::host::host().expect("a device");
    let device = &host.device;
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let used = || {
            use windows::Win32::Graphics::Dxgi::*;
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
            let adapter: IDXGIAdapter3 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).unwrap();
            [DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL].map(|g| {
                let mut i = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                adapter.QueryVideoMemoryInfo(0, g, &mut i).unwrap();
                i.CurrentUsage >> 20
            })
        };
        let make = |heap: D3D12_HEAP_PROPERTIES, uav: bool| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: SIZE,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: if uav { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS } else { D3D12_RESOURCE_FLAG_NONE },
                ..Default::default()
            };
            let mut b: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut b).map(|()| b.unwrap())
        };
        let custom = |page, pool| D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_CUSTOM, CPUPageProperty: page, MemoryPoolPreference: pool, ..Default::default() };
        let kinds = [
            ("the card's own (now)", D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }, true, false),
            ("custom, write-combined, L0, shaders write", custom(D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE, D3D12_MEMORY_POOL_L0), true, true),
            ("custom, write-combined, L0", custom(D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE, D3D12_MEMORY_POOL_L0), false, true),
            ("custom, write-back, L0, shaders write", custom(D3D12_CPU_PAGE_PROPERTY_WRITE_BACK, D3D12_MEMORY_POOL_L0), true, true),
        ];
        let root = {
            let view = |kind| D3D12_ROOT_PARAMETER {
                ParameterType: kind,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR::default() },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            };
            crate::host::root_signature_from_params(device, &[crate::host::root_param_constants(0, 1), view(D3D12_ROOT_PARAMETER_TYPE_SRV), view(D3D12_ROOT_PARAMETER_TYPE_UAV)]).unwrap()
        };
        let pipeline = |name| -> ID3D12PipelineState {
            let code = crate::host::compile(SOURCE, name, s!("cs_5_1")).unwrap();
            device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .unwrap()
        };
        let pipelines = [("reads in a row", pipeline(s!("look")), 256u64 * 16), ("reads here and there", pipeline(s!("jump")), 64 * 4), ("writes in a row", pipeline(s!("fill")), 256 * 16)];
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let hz = queue.GetTimestampFrequency().unwrap() as f64;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut stamps: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 8, NodeMask: 0 }, &mut stamps).unwrap();
        let stamps = stamps.unwrap();
        let (read, ticks) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let ticks = ticks.cast::<u64>();
        let out = make(kinds[0].1, true).unwrap();
        let mut value = 0;
        let title = vec![0x5au8; 32 << 20];
        for (name, heap, uav, mapped) in kinds {
            let before = used();
            let b = match make(heap, uav) {
                Ok(b) => b,
                Err(e) => {
                    println!("{name}: refused, {e}");
                    continue;
                }
            };
            let after = used();
            let mut line = format!("{name}: took {} MB of the card's, {} of the PC's;", after[0].saturating_sub(before[0]), after[1].saturating_sub(before[1]));
            for (what, pipeline, each) in &pipelines {
                if what.starts_with("writes") && !uav {
                    continue;
                }
                let mut took = Vec::new();
                for _ in 0..10 {
                    let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                    let l: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                    l.SetComputeRootSignature(&root);
                    l.SetPipelineState(pipeline);
                    l.SetComputeRoot32BitConstant(0, SIZE as u32, 0);
                    l.SetComputeRootShaderResourceView(1, b.GetGPUVirtualAddress());
                    l.SetComputeRootUnorderedAccessView(2, if what.starts_with("writes") { b.GetGPUVirtualAddress() } else { out.GetGPUVirtualAddress() });
                    l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    l.Dispatch(GROUPS, 1, 1);
                    crate::barriers::sync_on(&l).unwrap();
                    l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    l.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                    l.Close().unwrap();
                    queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]);
                    value += 1;
                    queue.Signal(&fence, value).unwrap();
                    while fence.GetCompletedValue() < value {
                        std::thread::yield_now();
                    }
                    took.push((ticks.add(1).read_volatile() - ticks.read_volatile()) as f64 / hz);
                }
                took.sort_by(f64::total_cmp);
                line += &format!(" {what} {:.0} GB/s;", (u64::from(GROUPS) * 64 * each) as f64 / took[5] / 1e9);
            }
            if mapped {
                let mut data = std::ptr::null_mut();
                b.Map(0, None, Some(&mut data)).unwrap();
                for len in [256usize, 2048, 16 << 10, 1 << 20] {
                    let began = std::time::Instant::now();
                    let times = (32 << 20) / len;
                    for n in 0..times {
                        let at = n * len;
                        assert!(crate::safecopy::copy_known(title.as_ptr().add(at), data.cast::<u8>().add(at), len));
                        std::arch::x86_64::_mm_sfence();
                    }
                    line += &format!(" the CPU writes {len}: {:.1} GB/s;", (times * len) as f64 / began.elapsed().as_secs_f64() / 1e9);
                }
            }
            println!("{line}");
        }
        device.GetDeviceRemovedReason().unwrap();
    }
}
