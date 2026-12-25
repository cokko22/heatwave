//! What a clear costs the card by how it is asked: the value given at the texture's making or
//! not, the whole surface or rectangles, one plane or both.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

#[test]
#[ignore = "a measurement on the card"]
fn what_a_clear_costs_by_how_it_is_asked() {
    const TIMES: u32 = 40;
    let host = crate::host::host().expect("a device");
    let device = host.device10().expect("ID3D12Device10");
    // SAFETY: plain D3D12 calls on objects of the test's, waited for before they go.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let hz = queue.GetTimestampFrequency().unwrap() as f64;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        let mut stamps: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut stamps).unwrap();
        let stamps = stamps.unwrap();
        let (read, ticks) = host.shared_buffer(crate::hostmem::Pool::ReadBack, 4096).unwrap();
        let ticks = ticks.cast::<u64>();
        let views = |kind| -> ID3D12DescriptorHeap { device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: 1, ..Default::default() }).unwrap() };
        let mut value = 0;
        let depths = [
            ("depth 32, 1280x720", DXGI_FORMAT_D32_FLOAT, 1280u32, 720u32),
            ("depth 32 and stencil, 1280x720", DXGI_FORMAT_D32_FLOAT_S8X24_UINT, 1280, 720),
            ("depth 16, 1024x1024", DXGI_FORMAT_D16_UNORM, 1024, 1024),
            ("depth 32, 2048x2048", DXGI_FORMAT_D32_FLOAT, 2048, 2048),
            ("colour 16F, 1280x720", DXGI_FORMAT_R16G16B16A16_FLOAT, 1280, 720),
            ("colour 8, 1280x720", DXGI_FORMAT_R8G8B8A8_UNORM, 1280, 720),
        ];
        for (kind, format, w, h) in depths {
            let depth = kind.starts_with("depth");
            // (The value given at the making, the values cleared to.)
            for given in [Some(0.0f32), None] {
                let desc = D3D12_RESOURCE_DESC1 {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: w.into(),
                    Height: h,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: if depth { D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL } else { D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET },
                    ..Default::default()
                };
                let layout = if depth { D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE } else { D3D12_BARRIER_LAYOUT_RENDER_TARGET };
                let clear = given.map(|v| D3D12_CLEAR_VALUE {
                    Format: format,
                    Anonymous: if depth {
                        D3D12_CLEAR_VALUE_0 { DepthStencil: D3D12_DEPTH_STENCIL_VALUE { Depth: v, Stencil: 0 } }
                    } else {
                        D3D12_CLEAR_VALUE_0 { Color: [v; 4] }
                    },
                });
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                let mut t: Option<ID3D12Resource> = None;
                device.CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, layout, clear.as_ref().map(std::ptr::from_ref), None, None, &mut t).unwrap();
                let t = t.unwrap();
                let heap = views(if depth { D3D12_DESCRIPTOR_HEAP_TYPE_DSV } else { D3D12_DESCRIPTOR_HEAP_TYPE_RTV });
                let view = heap.GetCPUDescriptorHandleForHeapStart();
                if depth { device.CreateDepthStencilView(&t, None, view) } else { device.CreateRenderTargetView(&t, None, view) };
                let (w, h) = (w as i32, h as i32);
                let whole = [RECT { left: 0, top: 0, right: w, bottom: h }];
                let half = [RECT { left: 0, top: 0, right: w / 2, bottom: h }];
                let most = [RECT { left: 0, top: 0, right: w, bottom: h - 8 }];
                let ways: [(&str, f32, Option<&[RECT]>); 6] = [
                    ("to 0", 0.0, None),
                    ("to 1", 1.0, None),
                    ("to 0.37", 0.37, None),
                    ("to 0, a rectangle over all", 0.0, Some(&whole)),
                    ("to 0, all but 8 lines", 0.0, Some(&most)),
                    ("to 0, half", 0.0, Some(&half)),
                ];
                let stencil = format == DXGI_FORMAT_D32_FLOAT_S8X24_UINT;
                let planes: &[(&str, D3D12_CLEAR_FLAGS)] =
                    if stencil { &[("", D3D12_CLEAR_FLAGS(3)), (", depth alone", D3D12_CLEAR_FLAG_DEPTH), (", stencil alone", D3D12_CLEAR_FLAG_STENCIL)] } else { &[("", D3D12_CLEAR_FLAG_DEPTH)] };
                for (plane, flags) in planes {
                    let mut line = format!("{kind}{plane}, value at the making {given:?}:");
                    for (name, to, rects) in ways {
                        let mut took = Vec::new();
                        for _ in 0..9 {
                            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                            let l: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                            let full = || crate::barriers::sync_on(&l.cast().unwrap()).unwrap();
                            full();
                            l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                            for _ in 0..TIMES {
                                if depth {
                                    l.ClearDepthStencilView(view, *flags, to, 0, rects);
                                } else {
                                    l.ClearRenderTargetView(view, &[to; 4], rects);
                                }
                                full();
                            }
                            l.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                            l.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &read, 0);
                            l.Close().unwrap();
                            queue.ExecuteCommandLists(&[Some(l.cast().unwrap())]);
                            value += 1;
                            queue.Signal(&fence, value).unwrap();
                            while fence.GetCompletedValue() < value {
                                std::thread::yield_now();
                            }
                            took.push((ticks.add(1).read_volatile() - ticks.read_volatile()) as f64 / hz * 1e6 / f64::from(TIMES));
                        }
                        took.sort_by(f64::total_cmp);
                        line += &format!(" {name} {:.1};", took[took.len() / 2]);
                    }
                    println!("{line} us each");
                }
            }
        }
        device.GetDeviceRemovedReason().unwrap();
    }
}
