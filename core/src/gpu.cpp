// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "gpu.h"

#include <algorithm>
#include <cstring>

extern "C" const unsigned char koma_kernels[];

namespace koma {

void cuda_check(CUresult result, const char* what) {
    if (result == CUDA_SUCCESS) return;
    const char* name = "unknown";
    cuGetErrorName(result, &name);
    fail("%s in %.160s", name, what);
}

Image::Image(u32 w, u32 h) : width(w), height(h) { KOMA_CUDA(cuMemAllocPitch(&data, &pitch, size_t(w) * 4, h, 16)); }

Image Image::part(u32 x, u32 y, u32 w, u32 h) const {
    Image out;
    out.data = data + pitch * y + size_t(x) * 4;
    out.pitch = pitch;
    out.width = w;
    out.height = h;
    out.borrowed_ = true;
    return out;
}

void Image::reset() {
    if (data && !borrowed_) cuMemFree(data);
    borrowed_ = false;
    data = 0;
    pitch = 0;
    width = height = 0;
}

Card::Card(int ordinal) : ordinal_(ordinal) {
    KOMA_CUDA(cuDeviceGet(&device_, ordinal));
    char name[128] = {};
    cuDeviceGetName(name, sizeof name, device_);
    name_ = name;
    unsigned node_mask = 0;
    KOMA_CUDA(cuDeviceGetLuid(reinterpret_cast<char*>(&luid_), &node_mask, device_));
    cuDevicePrimaryCtxSetFlags(device_, CU_CTX_SCHED_BLOCKING_SYNC);
    KOMA_CUDA(cuDevicePrimaryCtxRetain(&context_, device_));
    Use use(*this);
    KOMA_CUDA(cuModuleLoadData(&module_, koma_kernels));
    KOMA_CUDA(cuModuleGetFunction(&semi8_, module_, "semi_planar_8"));
    KOMA_CUDA(cuModuleGetFunction(&semi16_, module_, "semi_planar_16"));
    KOMA_CUDA(cuModuleGetFunction(&planar8_, module_, "planar_8"));
    KOMA_CUDA(cuModuleGetFunction(&planar16_, module_, "planar_16"));
    KOMA_CUDA(cuModuleGetFunction(&resize_, module_, "resize"));
    KOMA_CUDA(cuModuleGetFunction(&to_half_, module_, "to_half"));
    KOMA_CUDA(cuModuleGetFunction(&from_half_, module_, "from_half"));
    KOMA_CUDA(cuModuleGetFunction(&motion_, module_, "flow_to_motion"));
    KOMA_CUDA(cuModuleGetFunction(&difference_, module_, "difference"));
    KOMA_CUDA(cuModuleGetFunction(&encode8_, module_, "to_yuv_8"));
    KOMA_CUDA(cuModuleGetFunction(&encode10_, module_, "to_yuv_10"));
    KOMA_CUDA(cuModuleGetFunction(&over_, module_, "lay_over"));
}

Card::~Card() {
    {
        Use use(*this);
        cuModuleUnload(module_);
    }
    cuDevicePrimaryCtxRelease(device_);
}

void Card::launch(CUfunction f, void** args, u32 width, u32 height, CUstream stream) const {
    constexpr u32 bw = 32, bh = 8;
    KOMA_CUDA(cuLaunchKernel(f, (width + bw - 1) / bw, (height + bh - 1) / bh, 1, bw, bh, 1, 0, stream, args, nullptr));
}

namespace {
/* Layout of Plane and Target in kernels.cu. */
struct Pitched {
    CUdeviceptr data;
    size_t pitch;
};
}  // namespace

void Card::yuv_to_rgba(const YuvView& in, const Image& out, const ColorParams& color, CUstream stream) const {
    Pitched a{in.plane[0], in.pitch[0]}, b{in.plane[1], in.pitch[1]}, c{in.plane[2], in.pitch[2]}, o{out.data, out.pitch};
    int w = int(in.width), h = int(in.height), half_columns = in.half_columns, half_rows = in.half_rows;
    ColorParams p = color;
    using L = YuvView::Layout;
    if (in.layout == L::SemiPlanar8 || in.layout == L::SemiPlanar16) {
        void* args[] = {&a, &b, &o, &w, &h, &half_columns, &half_rows, &p};
        launch(in.layout == L::SemiPlanar8 ? semi8_ : semi16_, args, in.width, in.height, stream);
    } else {
        void* args[] = {&a, &b, &c, &o, &w, &h, &half_columns, &half_rows, &p};
        launch(in.layout == L::Planar8 ? planar8_ : planar16_, args, in.width, in.height, stream);
    }
}

void Card::resize(const Image& in, const Image& out, CUstream stream) const {
    Pitched a{in.data, in.pitch}, o{out.data, out.pitch};
    int sw = int(in.width), sh = int(in.height), dw = int(out.width), dh = int(out.height);
    void* args[] = {&a, &sw, &sh, &o, &dw, &dh};
    launch(resize_, args, out.width, out.height, stream);
}

void Card::rgba_to_yuv(const Image& in, CUdeviceptr luma, size_t luma_pitch, CUdeviceptr chroma, size_t chroma_pitch, bool deep,
                       CUstream stream) const {
    Pitched a{in.data, in.pitch}, y{luma, luma_pitch}, c{chroma, chroma_pitch};
    int w = int(in.width), h = int(in.height);
    void* args[] = {&a, &y, &c, &w, &h};
    launch(deep ? encode10_ : encode8_, args, in.width / 2, in.height / 2, stream);
}

void Card::lay_over(const Image& over, const Image& picture, i32 x, i32 y, Turn turn, CUstream stream) const {
    const int w = int(picture.width), h = int(picture.height);
    auto [xx, xy, x1, yx, yy, y1] = pixel_turn(turn, picture.width, picture.height);
    /* The corners of what is laid over, back in the picture. */
    const int left = x - x1, top = y - y1, right = left + int(over.width) - 1, bottom = top + int(over.height) - 1;
    const auto [ax, bx] = std::minmax({xx * left + yx * top, xx * right + yx * bottom});
    const auto [ay, by] = std::minmax({xy * left + yy * top, xy * right + yy * bottom});
    int x0 = std::max(ax, 0), y0 = std::max(ay, 0), pw = std::min(bx, w - 1) - x0 + 1, ph = std::min(by, h - 1) - y0 + 1;
    if (pw <= 0 || ph <= 0) return;
    Pitched a{over.data, over.pitch}, o{picture.data, picture.pitch};
    int ow = int(over.width), oh = int(over.height);
    x1 -= x;
    y1 -= y;
    void* args[] = {&a, &ow, &oh, &o, &x0, &y0, &pw, &ph, &xx, &xy, &x1, &yx, &yy, &y1};
    launch(over_, args, u32(pw), u32(ph), stream);
}

void Card::to_half(const Image& in, CUsurfObject out, CUstream stream) const {
    Pitched a{in.data, in.pitch};
    int w = int(in.width), h = int(in.height);
    void* args[] = {&a, &out, &w, &h};
    launch(to_half_, args, in.width, in.height, stream);
}

void Card::from_half(CUsurfObject in, const Image& out, CUstream stream) const {
    Pitched o{out.data, out.pitch};
    int w = int(out.width), h = int(out.height);
    void* args[] = {&in, &o, &w, &h};
    launch(from_half_, args, out.width, out.height, stream);
}

void Card::flow_to_motion(CUdeviceptr flow, size_t pitch, CUsurfObject out, u32 width, u32 height, CUstream stream) const {
    Pitched f{flow, pitch};
    int w = int(width), h = int(height);
    void* args[] = {&f, &out, &w, &h};
    launch(motion_, args, width, height, stream);
}

void Card::difference(const Image& a, const Image& b, CUdeviceptr sum, CUstream stream) const {
    Pitched p{a.data, a.pitch}, q{b.data, b.pitch};
    int w = int(a.width), h = int(a.height);
    void* args[] = {&p, &q, &sum, &w, &h};
    KOMA_CUDA(cuMemsetD32Async(sum, 0, 1, stream));
    launch(difference_, args, (a.width + 7) / 8, (a.height + 7) / 8, stream);
}

Stream::Stream(const Card& card) : card_(card) {
    const Card::Use use(card);
    KOMA_CUDA(cuStreamCreate(&stream_, CU_STREAM_NON_BLOCKING));
}

Stream::~Stream() {
    const Card::Use use(card_);
    cuStreamDestroy(stream_);
}

void GpuMark::set(CUstream stream) {
    if (!event_) KOMA_CUDA(cuEventCreate(&event_, CU_EVENT_BLOCKING_SYNC));
    KOMA_CUDA(cuEventRecord(event_, stream));
}

void GpuMark::wait() const {
    if (event_) KOMA_CUDA(cuEventSynchronize(event_));
}

void GpuMark::hold(CUstream other) const {
    if (event_) KOMA_CUDA(cuStreamWaitEvent(other, event_, 0));
}

float GpuMark::ms_since(const GpuMark& earlier) const {
    float ms = 0.0f;
    return cuEventElapsedTime(&ms, earlier.event_, event_) == CUDA_SUCCESS ? ms : 0.0f;
}

void copy_image(const Image& in, CUdeviceptr out, size_t pitch, CUstream stream) {
    CUDA_MEMCPY2D c{};
    c.srcMemoryType = CU_MEMORYTYPE_DEVICE;
    c.srcDevice = in.data;
    c.srcPitch = in.pitch;
    c.dstMemoryType = CU_MEMORYTYPE_DEVICE;
    c.dstDevice = out;
    c.dstPitch = pitch;
    c.WidthInBytes = size_t(in.width) * 4;
    c.Height = in.height;
    KOMA_CUDA(cuMemcpy2DAsync(&c, stream));
}

void upload_image(const u8* rgba, const Image& out, CUstream stream) {
    CUDA_MEMCPY2D c{};
    c.srcMemoryType = CU_MEMORYTYPE_HOST;
    c.srcHost = rgba;
    c.srcPitch = c.WidthInBytes = size_t(out.width) * 4;
    c.dstMemoryType = CU_MEMORYTYPE_DEVICE;
    c.dstDevice = out.data;
    c.dstPitch = out.pitch;
    c.Height = out.height;
    KOMA_CUDA(cuMemcpy2DAsync(&c, stream));
}

namespace {

struct Nvml {
    using Device = struct nvmlDevice_st*;
    struct Utilization {
        unsigned gpu, memory;
    };
    struct Memory {
        unsigned long long total, free, used;
    };
    int (*init)() = nullptr;
    int (*by_bus)(const char*, Device*) = nullptr;
    int (*utilization)(Device, Utilization*) = nullptr;
    int (*memory)(Device, Memory*) = nullptr;
    bool ready = false;

    Nvml() {
        const HMODULE m = LoadLibraryExW(L"nvml.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (!m) return;
        init = reinterpret_cast<decltype(init)>(GetProcAddress(m, "nvmlInit_v2"));
        by_bus = reinterpret_cast<decltype(by_bus)>(GetProcAddress(m, "nvmlDeviceGetHandleByPciBusId_v2"));
        utilization = reinterpret_cast<decltype(utilization)>(GetProcAddress(m, "nvmlDeviceGetUtilizationRates"));
        memory = reinterpret_cast<decltype(memory)>(GetProcAddress(m, "nvmlDeviceGetMemoryInfo"));
        ready = init && by_bus && utilization && memory && init() == 0;
    }
};

}  // namespace

int generation(CUdevice card) {
    int major = 0, minor = 0;
    const bool told = cuDeviceGetAttribute(&major, CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MAJOR, card) == CUDA_SUCCESS &&
                      cuDeviceGetAttribute(&minor, CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MINOR, card) == CUDA_SUCCESS;
    return told ? major * 10 + minor : 0;
}

bool can_work(CUdevice card) {
    /* To try on a PC with two new cards what an old one beside a new one does. */
    if (const char* const old = std::getenv("KOMA_OLD_CARD"); old && std::atoi(old) == card) return false;
    return generation(card) >= 75;
}

std::vector<CardLoad> card_loads() {
    static Nvml nvml;
    /* To try on a large card what a small one does. */
    const char* const small = std::getenv("KOMA_FREE_GB");
    const u64 most = small ? u64(std::atof(small) * 1e9) : UINT64_MAX;
    int count = 0;
    KOMA_CUDA(cuDeviceGetCount(&count));
    std::vector<CardLoad> out;
    for (int i = 0; i < count; ++i) {
        CardLoad load;
        load.ordinal = i;
        CUdevice dev;
        KOMA_CUDA(cuDeviceGet(&dev, i));
        if (!can_work(dev)) continue;
        load.generation = generation(dev);
        char text[128] = {};
        cuDeviceGetName(text, sizeof text, dev);
        load.name = text;
        unsigned mask = 0;
        cuDeviceGetLuid(reinterpret_cast<char*>(&load.luid), &mask, dev);
        cuDeviceGetPCIBusId(text, sizeof text, dev);
        Nvml::Device handle = nullptr;
        if (nvml.ready && nvml.by_bus(text, &handle) == 0) {
            Nvml::Utilization u{};
            Nvml::Memory m{};
            if (nvml.utilization(handle, &u) == 0) load.busy = float(u.gpu) / 100.0f;
            if (nvml.memory(handle, &m) == 0) load.free_bytes = std::min<u64>(m.free, most);
        }
        out.push_back(std::move(load));
    }
    return out;
}

void keep_gpu_code() {
    if (GetEnvironmentVariableW(L"CUDA_CACHE_PATH", nullptr, 0)) return;
    wchar_t base[MAX_PATH] = {};
    if (!GetEnvironmentVariableW(L"LOCALAPPDATA", base, MAX_PATH)) return;
    const std::wstring own = std::wstring(base) + L"\\" KOMA_PROGRAM, folder = own + L"\\gpu-code";
    CreateDirectoryW(own.c_str(), nullptr);
    CreateDirectoryW(folder.c_str(), nullptr);
    SetEnvironmentVariableW(L"CUDA_CACHE_PATH", folder.c_str());
    SetEnvironmentVariableW(L"CUDA_CACHE_MAXSIZE", L"268435456");
}

const char* raise_gpu_priority(u64 card_bytes) {
    /* D3DKMT_SCHEDULINGPRIORITYCLASS: 5 realtime, 4 high, 2 normal. Large cards are often kept at 100 % by computations, and
       then a job of 2 ms waits up to 60 ms with "normal". On a small card our own jobs take long enough to hold up the
       desktop, if they come first. */
    using Set = LONG(APIENTRY*)(HANDLE, int);
    const HMODULE gdi = GetModuleHandleW(L"gdi32.dll");
    const auto set = gdi ? reinterpret_cast<Set>(GetProcAddress(gdi, "D3DKMTSetProcessSchedulingPriorityClass")) : nullptr;
    if (!set) return "normal";
    if (card_bytes > 30'000'000'000 && set(GetCurrentProcess(), 5) >= 0) return "realtime";
    if (set(GetCurrentProcess(), 4) >= 0) return "high";
    return "normal";
}

}  // namespace koma
