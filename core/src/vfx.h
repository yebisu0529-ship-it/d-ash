// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <mutex>

#include "gpu.h"

struct NvVFX_Object;

namespace koma {

/* NVIDIA Video Effects SDK from the folder with its libraries. Nothing is loaded before the first effect
   needs it, so a film also plays without that folder. */
class VfxLibrary {
public:
    explicit VfxLibrary(const std::string& folder);
    ~VfxLibrary();
    VfxLibrary(const VfxLibrary&) = delete;
    VfxLibrary& operator=(const VfxLibrary&) = delete;

    struct Functions;
    const Functions& fn() const;
    /* The SDK opens its feature libraries by bare name; this makes them findable without touching the
       search path of the whole process. */
    void preload(const wchar_t* library) const;

private:
    void load() const;
    const std::wstring folder_;
    mutable std::once_flag once_;
    mutable std::unique_ptr<Functions> fn_;
};

/* One effect of the SDK, destroyed with its owner, also when the rest of its setup fails. */
class VfxEffect {
public:
    VfxEffect(const VfxLibrary& lib, const Card& card, const char* name, const wchar_t* library);
    ~VfxEffect();
    VfxEffect(const VfxEffect&) = delete;
    VfxEffect& operator=(const VfxEffect&) = delete;
    operator NvVFX_Object*() const { return object_; }

private:
    const VfxLibrary& lib_;
    NvVFX_Object* object_ = nullptr;
};

enum class Upscale : u32 { Off = 0, High = 1, Ultra = 2, HighBitrate = 3 };
enum class Smooth : u32 { Off = 0, Low = 1, Medium = 2, High = 3 };

/* RTX Video Super Resolution. One instance serves every size and quality; starting it takes seconds. */
class SuperResolution {
public:
    SuperResolution(const VfxLibrary& lib, const Card& card, CUstream stream);
    /* `out` must not be smaller than `in`. */
    void run(const Image& in, const Image& out, Upscale quality);

private:
    const VfxLibrary& lib_;
    VfxEffect effect_;
};

/* Video Frame Generation. Another size or quality costs some ten milliseconds with the next picture. */
class FrameGeneration {
public:
    FrameGeneration(const VfxLibrary& lib, const Card& card, CUstream stream);
    /* Gets ready for a size and quality. `run` does it by itself, but then the picture has to wait. */
    void prepare(u32 width, u32 height, Smooth quality);
    /* Writes the picture at `step` (0..1) between the two frames. */
    void run(const Image& first, const Image& second, float step, const Image& out, Smooth quality);

private:
    const VfxLibrary& lib_;
    const CUstream stream_;
    VfxEffect effect_;
    u32 w_ = 0, h_ = 0;
    Smooth quality_ = Smooth::Off;
};

}  // namespace koma
