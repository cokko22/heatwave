//! Runs title programs on made-up inputs: what two translations of one program write is held against
//! each other, and on the card what each takes.

use super::*;
use std::collections::BTreeMap;

const W: u32 = 256;
const H: u32 = 144;
const TABLE: u32 = 1024;
const FIRST: u32 = 8;
/// Where the views stand side by side with `LARP_REAL_DIRECT`.
const DIRECT: u32 = 2048;

fn mixed(seed: u32) -> impl FnMut() -> u32 {
    let mut s = u64::from(seed) * 0x9e37_79b9_7f4a_7c15 | 1;
    move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 16) as u32
    }
}

/// Dwords as constants are: a third small counts, the others numbers up to 2.
fn numbers(seed: u32, n: usize) -> Vec<u32> {
    let mut next = mixed(seed);
    (0..n).map(|_| if next() % 3 == 0 { next() % 5 } else { (0.03 + (next() % 4096) as f32 / 2048.0).to_bits() }).collect()
}

fn filled(device: &ID3D12Device, words: &[u32]) -> ID3D12Resource {
    let b = buffer(device, 4 * words.len() as u64, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
    // SAFETY: mapped for the whole of `words`.
    unsafe {
        let mut p = std::ptr::null_mut();
        b.Map(0, None, Some(&mut p)).unwrap();
        std::ptr::copy_nonoverlapping(words.as_ptr(), p.cast(), words.len());
        b.Unmap(0, None);
    }
    b
}

struct Texture {
    card: ID3D12Resource,
    cpu: ID3D12Resource,
    slices: u32,
    depth: u32,
    texel: u32,
}

/// `kind`: DXIL's (2 2D, 4 3D, 5 cube, 7 2D array, 9 cube array); `comp` 9 a float.
fn texture(device: &ID3D12Device, kind: u32, comp: u32, written: bool, seed: u32) -> Texture {
    let (dim, w, h, layers) = match kind {
        4 => (D3D12_RESOURCE_DIMENSION_TEXTURE3D, 64, 64, 16),
        5 => (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 64, 64, 6),
        9 => (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 64, 64, 12),
        7 => (D3D12_RESOURCE_DIMENSION_TEXTURE2D, W, H, 8),
        _ => (D3D12_RESOURCE_DIMENSION_TEXTURE2D, W, H, 1),
    };
    let (format, texel) = if comp == 9 { (DXGI_FORMAT_R16G16B16A16_FLOAT, 8) } else { (DXGI_FORMAT_R32G32B32A32_UINT, 16) };
    let make = |cpu: bool| {
        let props = if cpu {
            D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            }
        } else {
            D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: dim,
            Width: u64::from(w),
            Height: h,
            DepthOrArraySize: layers as u16,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: if written && !cpu { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS } else { D3D12_RESOURCE_FLAG_NONE },
            ..Default::default()
        };
        let mut r: Option<ID3D12Resource> = None;
        // SAFETY: valid descriptions and out pointer.
        unsafe { device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut r) }.unwrap();
        r.unwrap()
    };
    let (card, cpu) = (make(false), make(true));
    let (slices, depth) = if kind == 4 { (1, layers) } else { (layers, 1) };
    let half = |x: f32| -> u16 { if x <= 0.0 { 0 } else { ((x.to_bits() >> 13).wrapping_sub(0x1C000)) as u16 } };
    let mut next = mixed(seed + 77);
    for s in 0..slices {
        let mut data = vec![0u8; (w * h * depth * texel) as usize];
        for (i, t) in data.chunks_mut(texel as usize).enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            for (c, d) in t.chunks_mut(texel as usize / 4).enumerate() {
                if comp == 9 {
                    let v = ((x as f32 * 0.031 * (c + 1) as f32 + y as f32 * 0.047 + (seed + s) as f32).sin() * 0.5 + 0.5).max(1.0 / 512.0);
                    d.copy_from_slice(&half(if next() % 61 == 0 { 0.0 } else { v }).to_le_bytes());
                } else {
                    d.copy_from_slice(&(next() % 7).to_le_bytes());
                }
            }
        }
        // SAFETY: the data holds the subresource at these pitches.
        unsafe {
            cpu.Map(s, None, None).unwrap();
            cpu.WriteToSubresource(s, None, data.as_ptr().cast(), w * texel, w * h * texel).unwrap();
            cpu.Unmap(s, None);
        }
    }
    Texture { card, cpu, slices, depth, texel }
}

/// `LARP_REAL_DIR`: a folder of the title's programs (`<hash>.<stage>.dxbc`); `LARP_REAL_HASHES`: which
/// (all without); `LARP_REAL_OUT`: a file for what each of `LARP_REAL_LANES` lanes (12) writes.
#[test]
#[ignore = "LARP_REAL_DIR is a folder of the title's programs"]
fn title_programs_run_on_the_processor() {
    use crate::emit::bitcode::run::{LANES, WROTE};
    use std::io::Write;
    let Some(dir) = std::env::var_os("LARP_REAL_DIR").map(std::path::PathBuf::from) else { return };
    let lanes = std::env::var("LARP_REAL_LANES").ok().and_then(|n| n.parse().ok()).unwrap_or(12);
    crate::emit::set_host_amd(true);
    crate::emit::set_host_helper_waves(true);
    // (The holds a card's view heap brings, as `descriptor::host::probe_view_limit` sets them.)
    crate::emit::set_view_heap_limit(999_999);
    crate::emit::set_view_title_limit(606_782);
    let asked = std::env::var("LARP_REAL_HASHES").unwrap_or_default();
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "dxbc")).collect();
    files.sort();
    files.retain(|f| asked.is_empty() || asked.contains(&f.file_name().unwrap().to_string_lossy()[..16]));
    let out = std::sync::Mutex::new(std::fs::File::create(std::env::var_os("LARP_REAL_OUT").expect("LARP_REAL_OUT")).unwrap());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|t| {
        for _ in 0..6 {
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(t, || {
                LANES.with(|l| *l.borrow_mut() = Some(lanes));
                while let Some(f) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let name = f.file_name().unwrap().to_string_lossy().trim_end_matches(".dxbc").to_owned();
                    WROTE.with(|w| w.borrow_mut().clear());
                    let made = super::super::super::translate(&std::fs::read(f).unwrap());
                    let wrote = WROTE.with(|w| w.take());
                    let mut text = format!("P {name} {}\n", made.err().map_or("ok".into(), |e| e.to_string()));
                    // (A translation written twice: the last is the one kept.)
                    for (n, (w, end)) in wrote.iter().rev().take(lanes as usize).rev().enumerate() {
                        text += &format!("L {n} {end}\n");
                        w.iter().for_each(|(k, x)| text += &format!("{k} {x:08x}\n"));
                    }
                    out.lock().unwrap().write_all(text.as_bytes()).unwrap();
                }
            }).unwrap();
        }
    });
}

/// `LARP_REAL_DIR`: a folder of `<hash>.compute.dxbc`; `LARP_REAL_HASHES`: which (all without);
/// `LARP_REAL_OUT`: where each program's outputs go; `LARP_WARP=1`: the software renderer.
#[test]
#[ignore = "LARP_REAL_DIR is a folder of the title's programs"]
fn title_programs_run_on_made_up_inputs() {
    let Some(dir) = std::env::var_os("LARP_REAL_DIR").map(std::path::PathBuf::from) else { return };
    let out = std::path::PathBuf::from(std::env::var_os("LARP_REAL_OUT").expect("LARP_REAL_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let warp = std::env::var("LARP_WARP").as_deref() == Ok("1");
    assert!(warp || std::env::var("LARP_REAL_ON_CARD").as_deref() == Ok("1"), "made-up inputs have hung the card (577248728544d74b, 2026-12-24): LARP_REAL_ON_CARD=1 with someone at the PC");
    let mut host = device(warp).unwrap();
    crate::emit::set_host_amd(true);
    crate::emit::set_host_helper_waves(true);
    // (The holds a card's view heap brings, as `descriptor::host::probe_view_limit` sets them.)
    crate::emit::set_view_heap_limit(999_999);
    crate::emit::set_view_title_limit(606_782);
    let asked = std::env::var("LARP_REAL_HASHES").unwrap_or_default();
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.to_string_lossy().ends_with(".compute.dxbc")).collect();
    files.sort();
    for f in files {
        let hash = f.file_name().unwrap().to_string_lossy()[..16].to_owned();
        if !asked.is_empty() && !asked.contains(&hash) {
            continue;
        }
        eprintln!("RUN {hash}");
        super::super::super::shader::PLACES.with(|p| p.borrow_mut().clear());
        let shader = match super::super::super::translate(&std::fs::read(&f).unwrap()) {
            Ok(s) => s,
            Err(e) => {
                println!("{hash} not translated: {e}");
                continue;
            }
        };
        let places = super::super::super::shader::PLACES.with(|p| p.take());
        // `LARP_REAL_CODE=1`: only a number for each program's translation, to tell two forms apart.
        if std::env::var("LARP_REAL_CODE").as_deref() == Ok("1") {
            let sum = shader.dxil.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
            println!("CODE {hash} {sum:016x}");
            continue;
        }
        if shader.root_srvs.iter().any(|&s| crate::emit::sites::is_rtas_slot(s)) || shader.root_srvs.contains(&super::super::super::SLOT_MEMORY) {
            println!("{hash} skipped: traces rays or reads memory by address");
            continue;
        }
        // On the card only what cannot reach past its memory: views of the heap are bounded, root views
        // are not, nor is a table's list at a place the program computes from made-up numbers.
        let own = |s: &u8| matches!(*s, super::super::super::SLOT_TABLES | super::super::super::SLOT_STRIDES | super::super::super::SLOT_SHIFTS);
        let computed = places.iter().any(|p| !p.1 && matches!(p.0, Some((_, None))));
        if !warp && (computed || !shader.root_srvs.iter().all(own) || !shader.root_uavs.is_empty() || !shader.root_cbvs.is_empty()) {
            println!("{hash} skipped: could read past its memory on the card");
            continue;
        }
        match one(&host, &shader, &places, warp) {
            Ok((bytes, ms)) => {
                println!("{hash} ran: {} bytes written, {ms:.4} ms, {} places", bytes.len(), places.len());
                std::fs::write(out.join(format!("{hash}.bin")), bytes).unwrap();
            }
            Err(e) => {
                println!("{hash} failed: {e}");
                // (On the software renderer the next program gets a device of its own.)
                if !warp {
                    return;
                }
                host = device(warp).unwrap();
            }
        }
    }
}

type Place = (Option<(u8, Option<u32>)>, bool, (u32, u32));

fn one(host: &Host, shader: &HostShader, places: &[Place], warp: bool) -> Result<(Vec<u8>, f64), String> {
    let (root, pso) = host.compute_pipeline(shader)?;
    // `LARP_REAL_MAKE=1`: made and not run (whether the driver took what its file holds).
    if std::env::var("LARP_REAL_MAKE").as_deref() == Ok("1") {
        return Ok((Vec::new(), 0.0));
    }
    let device = &host.device;
    let e = |e: windows::core::Error| e.message().to_string();
    // SAFETY: D3D12 calls on live objects with valid descriptions; everything is waited for below.
    unsafe {
        let heap_of = |kind, n| -> ID3D12DescriptorHeap {
            device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: n, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0 })
                .unwrap()
        };
        let (views, samplers) = (heap_of(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, 4096), heap_of(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, 2048));
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let at = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: views.GetCPUDescriptorHandleForHeapStart().ptr + n as usize * step };
        let sstep = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER) as usize;
        for n in 0..2048 {
            let mode = D3D12_TEXTURE_ADDRESS_MODE_CLAMP;
            let s = D3D12_SAMPLER_DESC { Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR, AddressU: mode, AddressV: mode, AddressW: mode, MaxLOD: 100.0, ..Default::default() };
            device.CreateSampler(&s, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: samplers.GetCPUDescriptorHandleForHeapStart().ptr + n * sstep });
        }
        // Slots without a view of their own: made-up numbers.
        let numbers_at = |n: u32, b: &ID3D12Resource| {
            device.CreateShaderResourceView(
                b,
                Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV { FirstElement: 0, NumElements: 1 << 14, Flags: D3D12_BUFFER_SRV_FLAG_RAW, ..Default::default() },
                    },
                }),
                at(n),
            )
        };
        let mut kept = vec![filled(device, &numbers(3, 1 << 14))];
        (0..4096).for_each(|n| numbers_at(n, &kept[0]));
        // The tables, one a root parameter, and the views at their places.
        let mut tables: Vec<u8> = shader.user_data.iter().filter(|u| u.root == RootType::Table).map(|u| u.slot).collect();
        tables.sort_unstable();
        tables.dedup();
        let mut list_words = vec![FIRST - 1; (tables.len().max(1) as u32 * TABLE) as usize];
        let mut by_place: BTreeMap<(u8, u32), (u32, u32)> = BTreeMap::new();
        let mut any: BTreeMap<u8, (u32, u32)> = BTreeMap::new();
        for &(place, sampler, props) in places {
            if sampler {
                continue;
            }
            match place {
                Some((slot, Some(b))) => drop(by_place.insert((slot, b / 32), props)),
                Some((slot, None)) => drop(any.insert(slot, props)),
                None => {}
            }
        }
        let mut todo: Vec<(Vec<usize>, (u32, u32))> = Vec::new();
        for (k, slot) in tables.iter().enumerate() {
            let from = k * TABLE as usize;
            if let Some(&p) = any.get(slot) {
                todo.push(((0..TABLE as usize).filter(|&n| !by_place.contains_key(&(*slot, n as u32))).map(|n| from + n).collect(), p));
            }
            todo.extend(by_place.iter().filter(|p| p.0.0 == *slot && p.0.1 < TABLE).map(|(p, &x)| (vec![from + p.1 as usize], x)));
        }
        let (mut textures, mut outs) = (Vec::new(), Vec::new());
        for (n, (entries, (p0, p1))) in todo.into_iter().enumerate() {
            let slot = FIRST + n as u32;
            entries.iter().for_each(|&k| list_words[k] = slot);
            let (kind, uav, comp) = (p0 & 0xff, p0 & 0x1000 != 0, p1 & 0xff);
            let float = comp == 9;
            match kind {
                2 | 4 | 5 | 7 | 9 => {
                    let t = texture(device, kind, comp, uav, slot);
                    if uav {
                        device.CreateUnorderedAccessView(&t.card, None, None, at(slot));
                    } else {
                        let format = t.card.GetDesc().Format;
                        let mut d = D3D12_SHADER_RESOURCE_VIEW_DESC { Format: format, Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, ..Default::default() };
                        match kind {
                            4 => (d.ViewDimension, d.Anonymous.Texture3D) = (D3D12_SRV_DIMENSION_TEXTURE3D, D3D12_TEX3D_SRV { MipLevels: 1, ..Default::default() }),
                            5 => (d.ViewDimension, d.Anonymous.TextureCube) = (D3D12_SRV_DIMENSION_TEXTURECUBE, D3D12_TEXCUBE_SRV { MipLevels: 1, ..Default::default() }),
                            9 => (d.ViewDimension, d.Anonymous.TextureCubeArray) = (D3D12_SRV_DIMENSION_TEXTURECUBEARRAY, D3D12_TEXCUBE_ARRAY_SRV { MipLevels: 1, NumCubes: 2, ..Default::default() }),
                            7 => (d.ViewDimension, d.Anonymous.Texture2DArray) = (D3D12_SRV_DIMENSION_TEXTURE2DARRAY, D3D12_TEX2D_ARRAY_SRV { MipLevels: 1, ArraySize: 8, ..Default::default() }),
                            _ => (d.ViewDimension, d.Anonymous.Texture2D) = (D3D12_SRV_DIMENSION_TEXTURE2D, D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() }),
                        }
                        device.CreateShaderResourceView(&t.card, Some(&d), at(slot));
                    }
                    textures.push((t, uav));
                }
                13 => {
                    let b = filled(device, &numbers(slot, 1 << 14));
                    device.CreateConstantBufferView(Some(&D3D12_CONSTANT_BUFFER_VIEW_DESC { BufferLocation: b.GetGPUVirtualAddress(), SizeInBytes: 1 << 16 }), at(slot));
                    kept.push(b);
                }
                _ => {
                    let (format, each, stride, raw) = match kind {
                        10 if float => (DXGI_FORMAT_R32G32B32A32_FLOAT, 16, 0, false),
                        10 => (DXGI_FORMAT_R32G32B32A32_UINT, 16, 0, false),
                        12 => (DXGI_FORMAT_UNKNOWN, p1.max(4), p1.max(4), false),
                        _ => (DXGI_FORMAT_R32_TYPELESS, 4, 0, true),
                    };
                    let count = (1u32 << 16) / each;
                    if uav {
                        let b = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                        let flags = if raw { D3D12_BUFFER_UAV_FLAG_RAW } else { D3D12_BUFFER_UAV_FLAG_NONE };
                        let d = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                            Format: format,
                            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Buffer: D3D12_BUFFER_UAV { NumElements: count, StructureByteStride: stride, Flags: flags, ..Default::default() } },
                        };
                        device.CreateUnorderedAccessView(&b, None, Some(&d), at(slot));
                        outs.push(b);
                    } else {
                        let b = filled(device, &numbers(slot, 1 << 14));
                        let flags = if raw { D3D12_BUFFER_SRV_FLAG_RAW } else { D3D12_BUFFER_SRV_FLAG_NONE };
                        let d = D3D12_SHADER_RESOURCE_VIEW_DESC {
                            Format: format,
                            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Buffer: D3D12_BUFFER_SRV { NumElements: count, StructureByteStride: stride, Flags: flags, ..Default::default() } },
                        };
                        device.CreateShaderResourceView(&b, Some(&d), at(slot));
                        kept.push(b);
                    }
                }
            }
        }
        // `LARP_REAL_DIRECT=1`: each table's views also side by side, as the console has them, and a
        // table's number is the low half of their address (what the console's own code takes).
        let direct = std::env::var("LARP_REAL_DIRECT").as_deref() == Ok("1");
        if direct {
            assert!(tables.len() <= 2);
            for (n, &slot) in list_words.iter().enumerate().filter(|w| *w.1 >= FIRST) {
                device.CopyDescriptorsSimple(1, at(DIRECT + n as u32), at(slot), D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            }
            println!("user data: {:?}", shader.user_data.iter().map(|u| (u.index, u.root, u.slot)).collect::<Vec<_>>());
        }
        let lists = filled(device, &list_words);
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).map_err(e)?;
        let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(e)?;
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).map_err(e)?;
        for (t, _) in &textures {
            list.CopyResource(&t.card, &t.cpu);
        }
        let written = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let to = |uav: bool| if uav { written } else { D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE };
        for (t, uav) in &textures {
            list.ResourceBarrier(&[transition(&t.card, D3D12_RESOURCE_STATE_COPY_DEST, to(*uav))]);
        }
        list.SetDescriptorHeaps(&[Some(views.clone()), Some(samplers.clone())]);
        list.SetComputeRootSignature(&root);
        list.SetPipelineState(&pso);
        let mut roots: Vec<(u8, u8)> =
            shader.root_cbvs.iter().map(|&r| (r, 0)).chain(shader.root_srvs.iter().map(|&r| (r, 1))).chain(shader.root_uavs.iter().map(|&r| (r, 2))).collect();
        roots.sort_unstable();
        roots.dedup();
        for (k, &(slot, kind)) in roots.iter().enumerate() {
            let param = 1 + k as u32;
            match kind {
                0 | 1 => {
                    let va = if kind == 1 && slot == super::super::super::SLOT_TABLES {
                        lists.GetGPUVirtualAddress()
                    } else {
                        let own = matches!(slot, super::super::super::SLOT_STRIDES | super::super::super::SLOT_SHIFTS) && kind == 1;
                        let b = filled(device, &if own { vec![0; 1 << 20] } else { numbers(200 + u32::from(slot), 1 << 18) });
                        let va = b.GetGPUVirtualAddress();
                        kept.push(b);
                        va
                    };
                    if kind == 0 { list.SetComputeRootConstantBufferView(param, va) } else { list.SetComputeRootShaderResourceView(param, va) }
                }
                _ => {
                    let b = buffer(device, 1 << 20, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                    list.SetComputeRootUnorderedAccessView(param, b.GetGPUVirtualAddress());
                    outs.push(b);
                }
            }
        }
        let made_up = numbers(9, 256);
        let mut ud = vec![0u32; shader.user_data_dwords().max(1) as usize];
        for u in &shader.user_data {
            ud[u.index as usize] = match u.root {
                RootType::Constants => made_up[(u32::from(u.slot) * 16 + u.dword) as usize % 256],
                RootType::Table if direct => {
                    let own = std::env::var("LARP_TABLE_DIRECT").as_deref() == Ok("1");
                    let place = DIRECT + tables.iter().position(|&t| t == u.slot).unwrap() as u32 * TABLE;
                    if own { place * 32 } else { (views.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(place) * step as u64) as u32 }
                }
                RootType::Table => tables.iter().position(|&t| t == u.slot).unwrap() as u32 * TABLE * 32,
                _ => 0,
            };
        }
        list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
        let mut queries: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).map_err(e)?;
        let queries = queries.ok_or("queries")?;
        // `LARP_REAL_SIDE`: thread groups a side (8). `LARP_REAL_APART=1`: each timed dispatch ends
        // before the next begins.
        let side: u32 = std::env::var("LARP_REAL_SIDE").ok().and_then(|n| n.parse().ok()).unwrap_or(8);
        let apart = std::env::var("LARP_REAL_APART").as_deref() == Ok("1");
        list.Dispatch(side, side, 1);
        // What the first dispatch wrote is what is compared; on the card more follow, timed.
        let times = if warp { 0 } else { 60 };
        let back = buffer(device, 16 + outs.len() as u64 * (1 << 20), D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
        for (k, b) in outs.iter().enumerate() {
            list.ResourceBarrier(&[transition(b, written, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyBufferRegion(&back, 16 + ((k as u64) << 20), b, 0, b.GetDesc().Width);
            list.ResourceBarrier(&[transition(b, D3D12_RESOURCE_STATE_COPY_SOURCE, written)]);
        }
        for (t, _) in textures.iter().filter(|t| t.1) {
            list.ResourceBarrier(&[transition(&t.card, written, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyResource(&t.cpu, &t.card);
            list.ResourceBarrier(&[transition(&t.card, D3D12_RESOURCE_STATE_COPY_SOURCE, written)]);
        }
        (0..times / 3).for_each(|_| list.Dispatch(side, side, 1));
        list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
        (0..times).for_each(|_| {
            list.Dispatch(side, side, 1);
            if apart {
                let uav = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
                list.ResourceBarrier(&[uav]);
            }
        });
        list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
        list.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 0);
        list.Close().map_err(e)?;
        queue.ExecuteCommandLists(&[Some(list.cast().map_err(e)?)]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(e)?;
        queue.Signal(&fence, 1).map_err(e)?;
        let start = std::time::Instant::now();
        while fence.GetCompletedValue() < 1 {
            device.GetDeviceRemovedReason().map_err(|e| format!("device removed: {e}"))?;
            if start.elapsed().as_secs() > 60 {
                return Err("did not complete".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        device.GetDeviceRemovedReason().map_err(|e| format!("device removed: {e}"))?;
        let mut p = std::ptr::null_mut();
        back.Map(0, None, Some(&mut p)).map_err(e)?;
        let all = std::slice::from_raw_parts(p.cast::<u8>(), 16 + (outs.len() << 20));
        let q: Vec<u64> = all[..16].chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
        // Each output behind a line's worth of header: 1 halves, 2 dwords; its bytes.
        let mut bytes = Vec::new();
        let mut put = |kind: u32, data: &[u8]| {
            bytes.extend(kind.to_le_bytes());
            bytes.extend((data.len() as u32).to_le_bytes());
            bytes.extend(data);
        };
        for (k, b) in outs.iter().enumerate() {
            put(2, &all[16 + (k << 20)..][..b.GetDesc().Width as usize]);
        }
        for (t, _) in textures.iter().filter(|t| t.1) {
            let d = t.cpu.GetDesc();
            for s in 0..t.slices {
                let row = d.Width as u32 * t.texel;
                let mut data = vec![0u8; (row * d.Height * t.depth) as usize];
                t.cpu.Map(s, None, None).map_err(e)?;
                t.cpu.ReadFromSubresource(data.as_mut_ptr().cast(), row, row * d.Height, s, None).map_err(e)?;
                t.cpu.Unmap(s, None);
                put(if t.texel == 8 { 1 } else { 2 }, &data);
            }
        }
        back.Unmap(0, None);
        let ms = (q[1] - q[0]) as f64 * 1e3 / queue.GetTimestampFrequency().map_err(e)? as f64 / f64::from(times.max(1));
        Ok((bytes, ms))
    }
}
