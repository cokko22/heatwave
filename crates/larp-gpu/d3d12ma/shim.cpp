// The layer's use of D3D12 Memory Allocator (D3D12MemAlloc.h, D3D12MemAlloc.cpp: AMD's, v3.3.0, as
// released but for one change, marked `larp:`, in `BlockMetadata_TLSF::CreateAllocationRequest`;
// LICENSE.txt, NOTICES.txt), as C functions for `larp_gpu::texheap`.
//
// A texture is placed in a piece of a heap of one of three pools of the allocator's: by what the heap
// may hold (textures that are targets, and those that are not: as the lowest heap tier wants them),
// and the textures placed on 4 KiB apart from the others (below).
// The pools have a fixed heap size. That is what keeps the allocator's own budget rule out: in its
// default pools, and in a pool that sizes its heaps itself, an allocation made while the process is
// over the system's budget gets a heap of its own before the heaps there are looked at
// (`CalcAllocationParams`, `AllocateMemory`), so their free space is never taken again and every
// texture is a heap. A pool with a fixed heap size has no such path. Whether a pool may make a heap
// is the caller's word (`grow`).
//
// A small texture is placed on 4 KiB where the host allows it (`on_4k`): at the default alignment
// every texture takes a multiple of 64 KiB, and most streamed textures are smaller than that. The
// allocator asks for it only on its own `CreateResource` path, which would own the texture; here
// the caller's `AllocateMemory` is given the sizes the device answers. These textures have heaps of
// their own: tens of thousands of pieces of a few KiB, taken and given back among pieces of
// megabytes, leave free space in which no large texture fits, and a heap is then made for one with
// hundreds of megabytes free (a drive as a Series S: 12 heaps made so with 600 to 870 MB free).
//
// The piece is the texture's private data, so it goes back to the allocator when the host destroys
// the texture, whoever held it last.
#include "D3D12MemAlloc.h"

#include <atomic>
#include <mutex>
#include <unordered_map>

// {5C2E8E1B-93F4-4B0C-A6D1-3E7F0B2A9C44}
static const GUID PIECE = { 0x5c2e8e1b, 0x93f4, 0x4b0c, { 0xa6, 0xd1, 0x3e, 0x7f, 0x0b, 0x2a, 0x9c, 0x44 } };

// The bytes taken in each heap of the pools, by the pieces in it (`larp_d3d12ma_fill`): what
// `crate::mips` moves textures out of nearly empty heaps by, so that those empty and go.
static std::mutex TAKEN_LOCK;
static std::unordered_map<ID3D12Heap*, UINT64> TAKEN;

// A texture's piece, its private data: the allocator's piece, counted in its heap's bytes taken
// while the texture lives.
struct Piece final : IUnknown {
    std::atomic<ULONG> refs{1};
    D3D12MA::Allocation* allocation;
    ID3D12Heap* heap;  // none for a texture with a heap of its own
    UINT64 size;
    UINT64 heap_size;

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void** out) override {
        if (!out) return E_POINTER;
        if (iid == __uuidof(IUnknown)) {
            AddRef();
            *out = static_cast<IUnknown*>(this);
            return S_OK;
        }
        *out = nullptr;
        return E_NOINTERFACE;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return ++refs; }
    ULONG STDMETHODCALLTYPE Release() override {
        const ULONG left = --refs;
        if (left == 0) {
            if (heap) {
                std::lock_guard<std::mutex> g(TAKEN_LOCK);
                auto it = TAKEN.find(heap);
                if (it != TAKEN.end()) {
                    it->second -= size;
                    if (it->second == 0) TAKEN.erase(it);
                }
            }
            allocation->Release();
            delete this;
        }
        return left;
    }
};

// Set on a thread for its next textures: a texture is placed only in free space of the heaps
// there are, never in a heap made for it (`crate::mips` moving a texture).
static thread_local bool STRICT_FIT = false;

struct Heaps {
    D3D12MA::Allocator* allocator;
    // [0] textures that are no targets, [1] targets, [2] textures placed on 4 KiB (no targets),
    // [3] textures that are no targets of `LARGE_LEAST` bytes or more.
    D3D12MA::Pool* pools[4];
    UINT64 block;
};

static D3D12_HEAP_FLAGS holds(int target) {
    return target ? D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES : D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES;
}

// The allocator and its pools of heaps of `block` bytes.
// `priority`: the residency priority of the pools' heaps (0: the system's normal), so that past the
// card's budget the system moves the streamed textures' heaps to the PC's memory before what the
// card reads every frame (`crate::hostmem::kept_on_card`).
extern "C" HRESULT larp_d3d12ma_create(ID3D12Device* device, IDXGIAdapter* adapter, UINT64 block, UINT32 priority,
                                       Heaps** heaps) {
    *heaps = nullptr;
    D3D12MA::ALLOCATOR_DESC desc = {};
    desc.pDevice = device;
    desc.pAdapter = adapter;
    // A heap is not zeroed at its making: a piece holds what the texture before it held anyway.
    desc.Flags = D3D12MA::ALLOCATOR_FLAG_DEFAULT_POOLS_NOT_ZEROED;
    Heaps made = {};
    made.block = block;
    HRESULT hr = D3D12MA::CreateAllocator(&desc, &made.allocator);
    for (int i = 0; SUCCEEDED(hr) && i < 4; ++i) {
        D3D12MA::POOL_DESC pool = {};
        pool.HeapProperties.Type = D3D12_HEAP_TYPE_DEFAULT;
        pool.HeapFlags = holds(i == 1) | D3D12MA_RECOMMENDED_HEAP_FLAGS;
        // The small textures' heaps a quarter of the others': a heap goes back only when it is empty,
        // and 32 MB of textures of 4 to 128 KB hardly ever is. 179 MB of 384 stood free in them after a
        // drive (2026-12-23), 30 to 50 in the pools of the larger ones.
        pool.BlockSize = i == 2 ? block / 4 : block;
        pool.ResidencyPriority = static_cast<D3D12_RESIDENCY_PRIORITY>(priority);
        hr = made.allocator->CreatePool(&pool, &made.pools[i]);
    }
    if (FAILED(hr)) {
        for (D3D12MA::Pool* pool : made.pools)
            if (pool) pool->Release();
        if (made.allocator) made.allocator->Release();
        return hr;
    }
    *heaps = new Heaps(made);
    return S_OK;
}

// The most a texture takes at the default alignment for the small alignment to be asked for it.
// The host allows 4 KiB for a texture whose most detailed level is 64 KiB at most, and such a
// texture with all its levels takes under 128 KiB; the device says whether one asked is allowed.
static const UINT64 SMALL_MOST = 128 << 10;

// The least a texture that is no target takes to be placed with the large ones (their own pool):
// a 2048-square BC1 with its levels and up; a 1024-square BC7 (1.4 MB) is medium.
static const UINT64 LARGE_LEAST = 2 << 20;

// What `desc` takes placed on 4 KiB, where that is allowed and is less than `whole` (what it takes
// at the default alignment): `desc` then names that alignment, as the placed texture's description
// must. Not for a target (the host allows those only the default) nor a texture of several samples.
// A host that cannot place on 4 KiB answers with the default alignment, with a size made larger so
// that it can align the texture itself (vkd3d-proton, where the driver wants more), or with no
// size: each leaves `desc` as it was.
static bool on_4k(ID3D12Device* device, D3D12_RESOURCE_DESC* desc, D3D12_RESOURCE_ALLOCATION_INFO* whole) {
    if (whole->SizeInBytes > SMALL_MOST || desc->Alignment != 0 || desc->SampleDesc.Count != 1 ||
        desc->Layout != D3D12_TEXTURE_LAYOUT_UNKNOWN || desc->Dimension == D3D12_RESOURCE_DIMENSION_BUFFER ||
        (desc->Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)))
        return false;
    desc->Alignment = D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT;
    const D3D12_RESOURCE_ALLOCATION_INFO on = device->GetResourceAllocationInfo(0, 1, desc);
    if (on.SizeInBytes != UINT64_MAX && on.Alignment == D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT &&
        on.SizeInBytes < whole->SizeInBytes) {
        *whole = on;
        return true;
    }
    desc->Alignment = 0;
    return false;
}

// A texture of `desc` in `state`, placed in a piece of `info`'s size and alignment (what the device
// answered for `desc`) of a heap, of the pool of the textures on 4 KiB with `on_small`; `how` as
// `larp_d3d12ma_texture`'s, without the 4.
static HRESULT place(Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC* desc,
                     const D3D12_RESOURCE_ALLOCATION_INFO* info, bool on_small, D3D12_RESOURCE_STATES state, BOOL grow,
                     ID3D12Resource** texture, UINT32* how) {
    *texture = nullptr;
    *how = 0;
    const int target = (desc->Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)) != 0;
    D3D12MA::Allocation* piece = nullptr;
    HRESULT hr;
    if (info->SizeInBytes > heaps->block) {
        D3D12MA::ALLOCATION_DESC own = {};
        own.HeapType = D3D12_HEAP_TYPE_DEFAULT;
        own.ExtraHeapFlags = holds(target);
        own.Flags = D3D12MA::ALLOCATION_FLAG_COMMITTED;
        if (STRICT_FIT) return E_OUTOFMEMORY;
        hr = heaps->allocator->AllocateMemory(&own, info, &piece);
        *how = 2;
    } else {
        D3D12MA::ALLOCATION_DESC in = {};
        // Large textures apart from the medium ones: a medium texture taken into the space a large
        // one left keeps the next large one out of it, and free space no large texture fits in
        // was a fifth of the heaps on an 8 GB card (2026-12-07: 450 MB free of 63 heaps of 32 MB,
        // over the budget all the while).
        const int pool = on_small ? 2 : target ? 1 : info->SizeInBytes >= LARGE_LEAST ? 3 : 0;
        in.CustomPool = heaps->pools[pool];
        // The smallest free space a texture fits in (best fit), not the first found: the larger
        // spaces stay whole for the textures that need them.
        const D3D12MA::ALLOCATION_FLAGS fit = D3D12MA::ALLOCATION_FLAG_STRATEGY_MIN_MEMORY;
        in.Flags = grow && !STRICT_FIT ? fit : static_cast<D3D12MA::ALLOCATION_FLAGS>(fit | D3D12MA::ALLOCATION_FLAG_NEVER_ALLOCATE);
        hr = heaps->allocator->AllocateMemory(&in, info, &piece);
        if (FAILED(hr) && !grow && !STRICT_FIT) {
            in.Flags = fit;
            hr = heaps->allocator->AllocateMemory(&in, info, &piece);
            *how = 1;
        }
    }
    if (FAILED(hr)) return hr;
    hr = device->CreatePlacedResource(piece->GetHeap(), piece->GetOffset(), desc, state, nullptr, IID_PPV_ARGS(texture));
    // The piece, counted in its heap (a heap of the pools; a texture with a heap of its own is
    // not counted).
    Piece* held = new Piece();
    held->allocation = piece;
    held->heap = *how == 2 ? nullptr : piece->GetHeap();
    held->size = piece->GetSize();
    held->heap_size = held->heap ? held->heap->GetDesc().SizeInBytes : 0;
    if (held->heap) {
        std::lock_guard<std::mutex> g(TAKEN_LOCK);
        TAKEN[held->heap] += held->size;
    }
    if (SUCCEEDED(hr)) hr = (*texture)->SetPrivateDataInterface(PIECE, held);
    // The texture holds the piece now; where it does not, this gives the piece back.
    held->Release();
    if (FAILED(hr) && *texture) {
        (*texture)->Release();
        *texture = nullptr;
    }
    return hr;
}

// A texture of `asked` in `state`, placed in a piece of a heap; `bytes` is the piece's size. With
// `grow` its pool may make a heap for it; without, it is placed in the heaps there are, and only
// where none has room is a heap made all the same (`how` 1: the texture is needed). A texture
// larger than a heap gets a heap of its own (`how` 2). `how` has 4 added for a texture placed on
// 4 KiB, and `saved` is what that took less than the default alignment would have. A texture the
// device said it places on 4 KiB and then does not is placed at the default alignment.
extern "C" HRESULT larp_d3d12ma_texture(Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC* asked,
                                           D3D12_RESOURCE_STATES state, BOOL grow, ID3D12Resource** texture,
                                           UINT64* bytes, UINT32* how, UINT64* saved) {
    *texture = nullptr;
    *how = 0;
    *saved = 0;
    D3D12_RESOURCE_DESC desc = *asked;
    const D3D12_RESOURCE_ALLOCATION_INFO whole = device->GetResourceAllocationInfo(0, 1, &desc);
    if (whole.SizeInBytes == UINT64_MAX) return E_INVALIDARG;
    D3D12_RESOURCE_ALLOCATION_INFO info = whole;
    if (on_4k(device, &desc, &info)) {
        *bytes = info.SizeInBytes;
        if (SUCCEEDED(place(heaps, device, &desc, &info, true, state, grow, texture, how))) {
            *how += 4;
            *saved = whole.SizeInBytes - info.SizeInBytes;
            return S_OK;
        }
        desc.Alignment = 0;
    }
    *bytes = whole.SizeInBytes;
    return place(heaps, device, &desc, &whole, false, state, grow, texture, how);
}

// The bytes of the allocator's heaps of the card's own memory, and those of them in pieces taken (the
// allocator's own counts; no pass over its heaps).
extern "C" void larp_d3d12ma_bytes(Heaps* heaps, UINT64* all, UINT64* taken) {
    D3D12MA::Budget own = {};
    heaps->allocator->GetBudget(&own, nullptr);
    *all = own.Stats.BlockBytes;
    *taken = own.Stats.AllocationBytes;
}

// The pools' heaps: their count and bytes (a pass over them, for a line said now and then). What
// `larp_d3d12ma_bytes` counts beyond these bytes is in heaps of one texture.
extern "C" void larp_d3d12ma_blocks(Heaps* heaps, UINT64* count, UINT64* bytes) {
    *count = 0;
    *bytes = 0;
    for (D3D12MA::Pool* pool : heaps->pools) {
        D3D12MA::Statistics s = {};
        pool->GetStatistics(&s);
        *count += s.BlockCount;
        *bytes += s.BlockBytes;
    }
}

// Each pool's heaps' bytes and those in pieces taken: medium textures, targets, those on 4 KiB, large
// ones (a pass over the heaps, as above).
extern "C" void larp_d3d12ma_pools(Heaps* heaps, UINT64* bytes) {
    for (int i = 0; i < 4; ++i) {
        D3D12MA::Statistics s = {};
        heaps->pools[i]->GetStatistics(&s);
        bytes[2 * i] = s.BlockBytes;
        bytes[2 * i + 1] = s.AllocationBytes;
    }
}

// Makes the calling thread's next textures strict (`STRICT_FIT`) or not.
extern "C" void larp_d3d12ma_strict(BOOL on) { STRICT_FIT = on != FALSE; }

// The bytes taken in the heap `heap` (what `larp_d3d12ma_fill` gave a texture of it), as it is now.
extern "C" UINT64 larp_d3d12ma_taken(UINT64 heap) {
    std::lock_guard<std::mutex> g(TAKEN_LOCK);
    auto it = TAKEN.find(reinterpret_cast<ID3D12Heap*>(heap));
    return it == TAKEN.end() ? 0 : it->second;
}

// The heap `texture` (a texture of `larp_d3d12ma_texture`'s) lies in: the bytes its pieces take
// and its size. Both 0 for a texture with a heap of its own, or one not of these heaps.
extern "C" void larp_d3d12ma_fill(ID3D12Resource* texture, UINT64* taken, UINT64* heap_size, UINT64* heap) {
    *taken = 0;
    *heap_size = 0;
    *heap = 0;
    IUnknown* unknown = nullptr;
    UINT size = sizeof(unknown);
    if (FAILED(texture->GetPrivateData(PIECE, &size, &unknown)) || !unknown) return;
    Piece* piece = static_cast<Piece*>(unknown);
    if (piece->heap) {
        std::lock_guard<std::mutex> g(TAKEN_LOCK);
        auto it = TAKEN.find(piece->heap);
        *taken = it == TAKEN.end() ? 0 : it->second;
        *heap_size = piece->heap_size;
        *heap = reinterpret_cast<UINT64>(piece->heap);
    }
    unknown->Release();
}
