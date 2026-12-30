// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "ring.h"

#include <algorithm>

#include <cstring>

namespace koma {

PictureRing::PictureRing(Screen& screen, const Card& display, size_t capacity) : screen_(screen), display_(display), stream_(display) {
    const Card::Use use(display_);
    const SharedFence w = make_fence(), r = make_fence();
    written_ = w.fence;
    written_semaphore_ = w.semaphore;
    read_ = r.fence;
    read_semaphore_ = r.semaphore;
    for (size_t i = 0; i < capacity; ++i) {
        pictures_.push_back(std::make_unique<Picture>());
        free_.push_back(pictures_.back().get());
    }
    ready_event_ = CreateEventW(nullptr, FALSE, FALSE, nullptr);
}

PictureRing::~PictureRing() {
    const Card::Use use(display_);
    cuStreamSynchronize(stream_);
    for (auto& p : pictures_) release(*p);
    for (Bridge& b : bridges_)
        if (b.data) cuMemFreeHost(b.data);
    cuDestroyExternalSemaphore(written_semaphore_);
    cuDestroyExternalSemaphore(read_semaphore_);
    CloseHandle(ready_event_);
}

PictureRing::SharedFence PictureRing::make_fence() {
    SharedFence f;
    KOMA_HR(screen_.device()->CreateFence(0, D3D11_FENCE_FLAG_SHARED, IID_PPV_ARGS(&f.fence)));
    HANDLE handle = nullptr;
    KOMA_HR(f.fence->CreateSharedHandle(nullptr, GENERIC_ALL, nullptr, &handle));
    CUDA_EXTERNAL_SEMAPHORE_HANDLE_DESC d{};
    d.type = CU_EXTERNAL_SEMAPHORE_HANDLE_TYPE_D3D11_FENCE;
    d.handle.win32.handle = handle;
    const CUresult r = cuImportExternalSemaphore(&f.semaphore, &d);
    CloseHandle(handle);
    KOMA_CUDA(r);
    return f;
}

void PictureRing::allocate(Picture& p, u32 width, u32 height) {
    release(p);
    D3D11_TEXTURE2D_DESC d{};
    d.Width = width;
    d.Height = height;
    d.MipLevels = d.ArraySize = 1;
    d.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    d.SampleDesc = {1, 0};
    d.Usage = D3D11_USAGE_DEFAULT;
    d.BindFlags = D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET;
    d.MiscFlags = D3D11_RESOURCE_MISC_SHARED_NTHANDLE | D3D11_RESOURCE_MISC_SHARED;
    KOMA_HR(screen_.device()->CreateTexture2D(&d, nullptr, &p.texture));
    KOMA_HR(screen_.device()->CreateShaderResourceView(p.texture.Get(), nullptr, &p.view));
    ComPtr<IDXGIResource1> resource;
    KOMA_HR(p.texture.As(&resource));
    HANDLE handle = nullptr;
    KOMA_HR(resource->CreateSharedHandle(nullptr, DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE, nullptr, &handle));
    CUDA_EXTERNAL_MEMORY_HANDLE_DESC m{};
    m.type = CU_EXTERNAL_MEMORY_HANDLE_TYPE_D3D11_RESOURCE;
    m.handle.win32.handle = handle;
    m.size = size_t(width) * height * 4;
    m.flags = CUDA_EXTERNAL_MEMORY_DEDICATED;
    const CUresult r = cuImportExternalMemory(&p.memory, &m);
    CloseHandle(handle);
    KOMA_CUDA(r);
    CUDA_EXTERNAL_MEMORY_MIPMAPPED_ARRAY_DESC a{};
    a.arrayDesc.Width = width;
    a.arrayDesc.Height = height;
    a.arrayDesc.Format = CU_AD_FORMAT_UNSIGNED_INT8;
    a.arrayDesc.NumChannels = 4;
    a.arrayDesc.Flags = CUDA_ARRAY3D_COLOR_ATTACHMENT;
    a.numLevels = 1;
    KOMA_CUDA(cuExternalMemoryGetMappedMipmappedArray(&p.levels, p.memory, &a));
    KOMA_CUDA(cuMipmappedArrayGetLevel(&p.array, p.levels, 0));
    p.width = width;
    p.height = height;
    p.read = 0;
}

void PictureRing::release(Picture& p) {
    if (p.levels) cuMipmappedArrayDestroy(p.levels);
    if (p.memory) cuDestroyExternalMemory(p.memory);
    p.levels = nullptr;
    p.memory = nullptr;
    p.array = nullptr;
    p.view.Reset();
    p.texture.Reset();
    p.width = p.height = 0;
}

Picture* PictureRing::acquire(size_t limit, size_t burst, const std::function<bool()>& give_up) {
    std::unique_lock lock(mutex_);
    freed_.wait(lock, [&] {
        if (ready_.size() >= limit) filling_ = false;
        if (ready_.size() + burst <= limit) filling_ = true;
        return (filling_ && !free_.empty()) || give_up();
    });
    if (give_up()) return nullptr;
    Picture* p = free_.front();
    free_.pop_front();
    p->end = p->still = false;
    return p;
}

void PictureRing::copy(Picture* p, u32 top, const Card& from, const Image& image, CUstream stream) {
    CUDA_MEMCPY2D c{};
    c.dstMemoryType = CU_MEMORYTYPE_ARRAY;
    c.dstArray = p->array;
    c.dstY = top;
    c.WidthInBytes = size_t(image.width) * 4;
    c.Height = image.height;
    if (from.device() == display_.device()) {
        c.srcMemoryType = CU_MEMORYTYPE_DEVICE;
        c.srcDevice = image.data;
        c.srcPitch = image.pitch;
        KOMA_CUDA(cuMemcpy2DAsync(&c, stream));
        return;
    }
    const size_t line = c.WidthInBytes, bytes = line * image.height;
    Bridge& bridge = bridges_[next_bridge_++ % bridges_.size()];
    {
        const Card::Use use(display_);
        bridge.emptied.wait();
        if (bridge.bytes < bytes) {
            if (bridge.data) cuMemFreeHost(bridge.data);
            bridge.data = nullptr;
            bridge.bytes = 0;
            KOMA_CUDA(cuMemHostAlloc(&bridge.data, bytes, CU_MEMHOSTALLOC_PORTABLE));
            bridge.bytes = bytes;
        }
    }
    CUDA_MEMCPY2D out{};
    out.srcMemoryType = CU_MEMORYTYPE_DEVICE;
    out.srcDevice = image.data;
    out.srcPitch = image.pitch;
    out.dstMemoryType = CU_MEMORYTYPE_HOST;
    out.dstHost = bridge.data;
    out.dstPitch = line;
    out.WidthInBytes = line;
    out.Height = image.height;
    KOMA_CUDA(cuMemcpy2DAsync(&out, stream));
    bridge.filled.set(stream);
    c.srcMemoryType = CU_MEMORYTYPE_HOST;
    c.srcHost = bridge.data;
    c.srcPitch = line;
    const Card::Use use(display_);
    bridge.filled.hold(stream_);
    KOMA_CUDA(cuMemcpy2DAsync(&c, stream_));
    bridge.emptied.set(stream_);
}

void PictureRing::submit(Picture* p, const Card& from, const Image& image, const Image* original, CUstream stream) try {
    const CUstream last = from.device() == display_.device() ? stream : CUstream(stream_);
    const u32 height = image.height * (original ? 2 : 1);
    {
        const Card::Use use(display_);
        if (p->width != image.width || p->height != height) {
            if (!reached(*written_.Get(), p->written) || !reached(*read_.Get(), p->read)) fail("the card does not finish its work");
            allocate(*p, image.width, height);
        } else if (p->read) {
            CUDA_EXTERNAL_SEMAPHORE_WAIT_PARAMS w{};
            w.params.fence.value = p->read;
            KOMA_CUDA(cuWaitExternalSemaphoresAsync(&read_semaphore_, &w, 1, last));
        }
    }
    copy(p, 0, from, image, stream);
    if (original) copy(p, image.height, from, *original, stream);
    {
        const Card::Use use(display_);
        CUDA_EXTERNAL_SEMAPHORE_SIGNAL_PARAMS s{};
        s.params.fence.value = written_value_ + 1;
        KOMA_CUDA(cuSignalExternalSemaphoresAsync(&written_semaphore_, &s, 1, last));
        p->written = ++written_value_;
        cuStreamQuery(last);      /* sends off what the driver holds back */
    }
    p->paired = original != nullptr;
    queue(p);
} catch (...) {
    recycle(p);
    throw;
}

std::optional<PictureRing::Stay> PictureRing::cut(u32 epoch, size_t keep) {
    std::lock_guard lock(mutex_);
    const auto count = size_t(std::count_if(ready_.begin(), ready_.end(), [&](const Picture* p) { return p->epoch == epoch; }));
    if (count <= keep) return std::nullopt;
    for (size_t i = keep; i < count; ++i) {
        free_.push_back(ready_.back());
        ready_.pop_back();
    }
    const Picture& last = *ready_.back();
    return Stay{last.media_ns, last.vsync, last.slips};
}

void PictureRing::finish(const Card& from, CUstream stream) const {
    {
        const Card::Use use(from);
        cuStreamSynchronize(stream);
    }
    const Card::Use use(display_);
    cuStreamSynchronize(stream_);
}

void PictureRing::submit_end(Picture* p) {
    p->end = true;
    p->written = written_value_;
    queue(p);
}

void PictureRing::queue(Picture* p) {
    {
        std::lock_guard lock(mutex_);
        ready_.push_back(p);
    }
    SetEvent(ready_event_);
}

void PictureRing::wake() {
    { std::lock_guard lock(mutex_); }
    freed_.notify_all();
}

Picture* PictureRing::take() {
    Picture* p = nullptr;
    {
        std::lock_guard lock(mutex_);
        const auto first = std::find_if(ready_.begin(), ready_.end(), [](const Picture* r) { return !r->still; });
        if (first == ready_.end()) return nullptr;
        p = *first;
        ready_.erase(first);
    }
    freed_.notify_one();
    return p;
}

const Picture* PictureRing::peek(u32 epoch) const {
    std::lock_guard lock(mutex_);
    const Picture* p = ready_.empty() ? nullptr : ready_.front();
    return p && p->epoch == epoch && !p->end && complete(p) ? p : nullptr;
}

Picture* PictureRing::take_still(u32 epoch) {
    Picture* newest = nullptr;
    {
        std::lock_guard lock(mutex_);
        for (auto it = ready_.begin(); it != ready_.end();) {
            Picture* const p = *it;
            const bool outdated = i32(p->epoch - epoch) < 0;
            if (!p->still || (!outdated && (p->epoch != epoch || !complete(p)))) {
                ++it;
                continue;
            }
            it = ready_.erase(it);
            if (Picture* const useless = outdated ? p : std::exchange(newest, p)) free_.push_back(useless);
        }
    }
    freed_.notify_one();
    return newest;
}

bool PictureRing::over(u32 epoch) const {
    std::lock_guard lock(mutex_);
    return std::any_of(ready_.begin(), ready_.end(), [&](const Picture* p) { return p->end && p->epoch == epoch; });
}

void PictureRing::before_read(const Picture* p) { KOMA_HR(screen_.context()->Wait(written_.Get(), p->written)); }

void PictureRing::after_read(Picture* p) {
    p->read = ++read_value_;
    KOMA_HR(screen_.context()->Signal(read_.Get(), p->read));
}

void PictureRing::recycle(Picture* p) {
    {
        std::lock_guard lock(mutex_);
        free_.push_back(p);
    }
    freed_.notify_one();
}

size_t PictureRing::ready() const {
    std::lock_guard lock(mutex_);
    size_t n = ready_.size();
    while (n > 0 && !complete(ready_[n - 1])) --n;
    return n;
}

}  // namespace koma
