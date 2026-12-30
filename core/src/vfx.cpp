// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "vfx.h"

#include <nvCVImage.h>
#include <nvVideoEffects.h>

/* The SDK header marks its image class for export, which makes the compiler emit members that call these.
   Nothing here uses them, and the real ones are only in NVCVImage.dll. */
extern "C" {
NvCV_Status NvCV_API NvCVImage_Alloc(NvCVImage*, unsigned, unsigned, NvCVImage_PixelFormat, NvCVImage_ComponentType, unsigned, unsigned,
                                     unsigned) {
    return NVCV_ERR_UNIMPLEMENTED;
}
void NvCV_API NvCVImage_InitView(NvCVImage*, NvCVImage*, int, int, unsigned, unsigned) {}
void NvCV_API NvCVImage_Dealloc(NvCVImage*) {}
NvCV_Status NvCV_API NvCVImage_Transfer(const NvCVImage*, NvCVImage*, float, struct CUstream_st*, NvCVImage*) {
    return NVCV_ERR_UNIMPLEMENTED;
}
NvCV_Status NvCV_API NvCVImage_TransferRect(const NvCVImage*, const NvCVRect2i*, NvCVImage*, const NvCVPoint2i*, float, struct CUstream_st*,
                                            NvCVImage*) {
    return NVCV_ERR_UNIMPLEMENTED;
}
}

namespace koma {

struct VfxLibrary::Functions {
    decltype(&NvVFX_CreateEffect) create = nullptr;
    decltype(&NvVFX_DestroyEffect) destroy = nullptr;
    decltype(&NvVFX_SetU32) set_u32 = nullptr;
    decltype(&NvVFX_SetF32) set_f32 = nullptr;
    decltype(&NvVFX_SetImage) set_image = nullptr;
    decltype(&NvVFX_SetCudaStream) set_stream = nullptr;
    decltype(&NvVFX_Load) load = nullptr;
    decltype(&NvVFX_Run) run = nullptr;
    decltype(&NvVFX_GetVersion) version = nullptr;
};

namespace {

template <class F>
void bind(HMODULE module, const char* name, F& slot) {
    slot = reinterpret_cast<F>(GetProcAddress(module, name));
    if (!slot) fail("NVVideoEffects.dll has no %s", name);
}

void vfx_check(int status, const char* what) {
    if (status != NVCV_SUCCESS) fail("NVIDIA effect error %d in %.120s", status, what);
}
#define KOMA_VFX(call) vfx_check(int(call), #call)

/* The SDK's image description, filled by hand. */
struct alignas(NvCVImage) View {
    unsigned char bytes[sizeof(NvCVImage)] = {};
    explicit View(const Image& image) {
        auto* v = reinterpret_cast<NvCVImage*>(bytes);
        v->width = image.width;
        v->height = image.height;
        v->pitch = int(image.pitch);
        v->pixelFormat = NVCV_RGBA;
        v->componentType = NVCV_U8;
        v->pixelBytes = 4;
        v->componentBytes = 1;
        v->numComponents = 4;
        v->planar = NVCV_INTERLEAVED;
        v->gpuMem = NVCV_CUDA;
        v->pixels = reinterpret_cast<void*>(image.data);
        v->bufferBytes = image.pitch * image.height;
    }
    NvCVImage* get() { return reinterpret_cast<NvCVImage*>(bytes); }
};

unsigned vsr_level(Upscale q) {
    switch (q) {
        case Upscale::Ultra: return 4;
        case Upscale::HighBitrate: return 19;
        default: return 3;
    }
}

::CUstream sdk_stream(CUstream s) { return reinterpret_cast<::CUstream>(s); }

}  // namespace

void VfxLibrary::preload(const wchar_t* library) const {
    const std::wstring path = folder_ + L"\\" + library;
    if (LoadLibraryExW(path.c_str(), nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)) return;
    const DWORD why = GetLastError();
    fail("%s not usable (%lu)", narrow(library).c_str(), why);
}

VfxLibrary::VfxLibrary(const std::string& folder) : folder_(widen(folder)) {}

VfxLibrary::~VfxLibrary() = default;

const VfxLibrary::Functions& VfxLibrary::fn() const {
    std::call_once(once_, [this] { load(); });
    return *fn_;
}

void VfxLibrary::load() const {
    preload(L"NVCVImage.dll");
    preload(L"nvngxruntime.dll");
    preload(L"NVVideoEffects.dll");
    const HMODULE m = GetModuleHandleW(L"NVVideoEffects.dll");
    auto f = std::make_unique<Functions>();
    bind(m, "NvVFX_CreateEffect", f->create);
    bind(m, "NvVFX_DestroyEffect", f->destroy);
    bind(m, "NvVFX_SetU32", f->set_u32);
    bind(m, "NvVFX_SetF32", f->set_f32);
    bind(m, "NvVFX_SetImage", f->set_image);
    bind(m, "NvVFX_SetCudaStream", f->set_stream);
    bind(m, "NvVFX_Load", f->load);
    bind(m, "NvVFX_Run", f->run);
    bind(m, "NvVFX_GetVersion", f->version);
    unsigned v = 0;
    f->version(&v);
    fn_ = std::move(f);
    log(Level::Info, "NVIDIA Video Effects %u.%u.%u", v >> 24, (v >> 16) & 255, (v >> 8) & 255);
}

VfxEffect::VfxEffect(const VfxLibrary& lib, const Card& card, const char* name, const wchar_t* library) : lib_(lib) {
    const Card::Use use(card);
    const auto& f = lib_.fn();
    lib_.preload(library);
    KOMA_VFX(f.create(name, &object_));
}

VfxEffect::~VfxEffect() { lib_.fn().destroy(object_); }

SuperResolution::SuperResolution(const VfxLibrary& lib, const Card& card, CUstream stream)
    : lib_(lib), effect_(lib, card, "VideoSuperRes", L"nvVFXVideoSuperRes.dll") {
    const Card::Use use(card);
    const auto& f = lib_.fn();
    /* Loading wants pictures, but works for every size afterwards. */
    const Image in(640, 360), out(1280, 720);
    View a(in), b(out);
    KOMA_VFX(f.set_u32(effect_, "QualityLevel", vsr_level(Upscale::High)));
    KOMA_VFX(f.set_stream(effect_, NVVFX_CUDA_STREAM, sdk_stream(stream)));
    KOMA_VFX(f.set_image(effect_, NVVFX_INPUT_IMAGE, a.get()));
    KOMA_VFX(f.set_image(effect_, NVVFX_OUTPUT_IMAGE, b.get()));
    KOMA_VFX(f.load(effect_));
}

void SuperResolution::run(const Image& in, const Image& out, Upscale quality) {
    const auto& f = lib_.fn();
    View a(in), b(out);
    KOMA_VFX(f.set_u32(effect_, "QualityLevel", vsr_level(quality)));
    KOMA_VFX(f.set_image(effect_, NVVFX_INPUT_IMAGE, a.get()));
    KOMA_VFX(f.set_image(effect_, NVVFX_OUTPUT_IMAGE, b.get()));
    KOMA_VFX(f.run(effect_, 1));
}

FrameGeneration::FrameGeneration(const VfxLibrary& lib, const Card& card, CUstream stream)
    : lib_(lib), stream_(stream), effect_(lib, card, "VideoFrameGeneration", L"nvVFXVideoFrameGeneration.dll") {
    const Card::Use use(card);
    KOMA_VFX(lib_.fn().set_stream(effect_, NVVFX_CUDA_STREAM, sdk_stream(stream)));
}

void FrameGeneration::prepare(u32 width, u32 height, Smooth quality) {
    if (width == w_ && height == h_ && quality == quality_) return;
    const auto& f = lib_.fn();
    w_ = h_ = 0;
    KOMA_CUDA(cuStreamSynchronize(stream_));
    KOMA_VFX(f.set_u32(effect_, "InputWidth", width));
    KOMA_VFX(f.set_u32(effect_, "InputHeight", height));
    KOMA_VFX(f.set_u32(effect_, "Mode", static_cast<u32>(quality) - 1));
    KOMA_VFX(f.set_u32(effect_, "AutomaticShotChangeDetectionEnabled", 1));
    KOMA_VFX(f.load(effect_));
    KOMA_VFX(f.set_u32(effect_, "FrameMultiplier", 0));
    w_ = width;
    h_ = height;
    quality_ = quality;
}

void FrameGeneration::run(const Image& first, const Image& second, float step, const Image& out, Smooth quality) {
    prepare(first.width, first.height, quality);
    const auto& f = lib_.fn();
    View a(first), b(second), o(out);
    KOMA_VFX(f.set_image(effect_, NVVFX_INPUT_IMAGE_0, a.get()));
    KOMA_VFX(f.set_image(effect_, NVVFX_INPUT_IMAGE_1, b.get()));
    KOMA_VFX(f.set_image(effect_, NVVFX_OUTPUT_IMAGE, o.get()));
    KOMA_VFX(f.set_f32(effect_, "Timestep", step));
    KOMA_VFX(f.run(effect_, 1));
}

}  // namespace koma
