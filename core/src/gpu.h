// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <cuda.h>

#include <array>
#include <memory>
#include <vector>

#include "kernels.h"
#include "view.h"

namespace koma {

void cuda_check(CUresult result, const char* what);
#define KOMA_CUDA(call) ::koma::cuda_check((call), #call)

/* RGBA8 picture in device memory. Move-only owner, except for a `part`, which lives as long as the whole. */
class Image {
public:
    Image() = default;
    Image(u32 width, u32 height);
    ~Image() { reset(); }
    Image(Image&& o) noexcept { swap(o); }
    Image& operator=(Image&& o) noexcept {
        swap(o);
        return *this;
    }
    void reset();

    CUdeviceptr data = 0;
    size_t pitch = 0;
    u32 width = 0, height = 0;

    bool is(u32 w, u32 h) const { return data && width == w && height == h; }
    explicit operator bool() const { return data != 0; }
    Image part(u32 x, u32 y, u32 w, u32 h) const;

private:
    void swap(Image& o) {
        std::swap(borrowed_, o.borrowed_);
        std::swap(data, o.data);
        std::swap(pitch, o.pitch);
        std::swap(width, o.width);
        std::swap(height, o.height);
    }
    bool borrowed_ = false;
};

/* A decoded frame in the layouts the decoder can produce. */
struct YuvView {
    enum class Layout { SemiPlanar8, SemiPlanar16, Planar8, Planar16 };
    Layout layout = Layout::SemiPlanar8;
    bool half_columns = true, half_rows = true;     /* of chroma: 4:2:0 both, 4:2:2 only columns, 4:4:4 none */
    std::array<CUdeviceptr, 3> plane{};
    std::array<size_t, 3> pitch{};
    u32 width = 0, height = 0;
};

/* One card. Holds its primary context and the kernels compiled for it. */
class Card {
public:
    explicit Card(int ordinal);
    ~Card();
    Card(const Card&) = delete;
    Card& operator=(const Card&) = delete;

    /* Makes the card current on this thread for a scope. Never throws, because destructors use it as well; on a lost card
       the calls that follow fail and tell. */
    class Use {
    public:
        explicit Use(const Card& card) : pushed_(cuCtxPushCurrent(card.context()) == CUDA_SUCCESS) {}
        ~Use() {
            CUcontext old;
            if (pushed_) cuCtxPopCurrent(&old);
        }
        Use(const Use&) = delete;
        Use& operator=(const Use&) = delete;

    private:
        const bool pushed_;
    };

    CUcontext context() const { return context_; }
    CUdevice device() const { return device_; }
    int ordinal() const { return ordinal_; }
    const std::string& name() const { return name_; }
    const LUID& luid() const { return luid_; }

    void yuv_to_rgba(const YuvView& in, const Image& out, const ColorParams& color, CUstream stream) const;
    void resize(const Image& in, const Image& out, CUstream stream) const;
    /* To BT.709 with 4:2:0 chroma beside each other, 8 bits or 10 at the top of 16, for an encoder. Even sizes only. */
    void rgba_to_yuv(const Image& in, CUdeviceptr luma, size_t luma_pitch, CUdeviceptr chroma, size_t chroma_pitch, bool deep,
                     CUstream stream) const;
    /* Lays something with transparent parts over a picture that will be turned: `x`, `y` is where it lies in the picture as
       it is seen. Its colours are multiplied by alpha. */
    void lay_over(const Image& over, const Image& picture, i32 x, i32 y, Turn turn, CUstream stream) const;
    void to_half(const Image& in, CUsurfObject out, CUstream stream) const;
    void from_half(CUsurfObject in, const Image& out, CUstream stream) const;
    /* `flow` 0 writes no motion. */
    void flow_to_motion(CUdeviceptr flow, size_t pitch, CUsurfObject out, u32 width, u32 height, CUstream stream) const;
    /* Adds up how much two pictures differ into one 32-bit number in device memory. */
    void difference(const Image& a, const Image& b, CUdeviceptr sum, CUstream stream) const;

private:
    void launch(CUfunction f, void** args, u32 width, u32 height, CUstream stream) const;

    int ordinal_ = 0;
    CUdevice device_ = 0;
    CUcontext context_ = nullptr;
    CUmodule module_ = nullptr;
    CUfunction semi8_ = nullptr, semi16_ = nullptr, planar8_ = nullptr, planar16_ = nullptr, resize_ = nullptr;
    CUfunction to_half_ = nullptr, from_half_ = nullptr, motion_ = nullptr, difference_ = nullptr, encode8_ = nullptr, encode10_ = nullptr, over_ = nullptr;
    std::string name_;
    LUID luid_{};
};

/* CUDA stream that lives on one card. */
class Stream {
public:
    explicit Stream(const Card& card);
    ~Stream();
    Stream(const Stream&) = delete;
    Stream& operator=(const Stream&) = delete;
    operator CUstream() const { return stream_; }
    void wait() const { KOMA_CUDA(cuStreamSynchronize(stream_)); }

private:
    const Card& card_;
    CUstream stream_ = nullptr;
};

/* A point in the work of a stream. Made at the first use, with the card of the stream current. */
class GpuMark {
public:
    GpuMark() = default;
    ~GpuMark() {
        if (event_) cuEventDestroy(event_);
    }
    GpuMark(const GpuMark&) = delete;
    GpuMark& operator=(const GpuMark&) = delete;
    void set(CUstream stream);
    /* Until the card has come past the mark. */
    void wait() const;
    /* Lets another stream, also one of another card, wait instead. */
    void hold(CUstream other) const;
    float ms_since(const GpuMark& earlier) const;

private:
    CUevent event_ = nullptr;
};

/* Measures how long the GPU was busy between two points of a stream. */
class GpuSpan {
public:
    void begin(CUstream s) { a_.set(s); }
    void end(CUstream s) {
        b_.set(s);
        used_ = true;
    }
    /* Call when the card has come past the end. Returns 0 when nothing was recorded. */
    float take_ms() { return std::exchange(used_, false) ? b_.ms_since(a_) : 0.0f; }

private:
    GpuMark a_, b_;
    bool used_ = false;
};

struct CardLoad {
    int ordinal = 0;
    LUID luid{};
    std::string name;
    float busy = 0.0f;         /* 0..1 over the last sampling period of the driver */
    u64 free_bytes = 0;
    int generation = 0;
};
/* What CUDA calls its compute capability, 75 for 7.5; 0 when it does not say. */
int generation(CUdevice card);
/* The first ones that NVIDIA offers frame generation and DLSS 5 for: Ada and Blackwell. */
inline constexpr int kCanSmooth = 89, kCanNeural = 120;
/* Whether there is code for the card: Turing, with which RTX began, and what came later. */
bool can_work(CUdevice card);
/* Load of every card that can work, without creating a context on any of them. */
std::vector<CardLoad> card_loads();

/* The driver compiles the effects' code for this card, which takes some twenty seconds, and keeps the result. Its usual
   store is shared by all programs and forgets old entries, so KOMA has one of its own. Before cuInit only. */
void keep_gpu_code();

/* Asks Windows to run this process's work on the cards before that of others, or on a large card before all other. Returns
   the class that was granted. */
const char* raise_gpu_priority(u64 card_bytes);

/* Into device memory with rows `pitch` bytes apart, which somebody else may own. */
void copy_image(const Image& in, CUdeviceptr out, size_t pitch, CUstream stream);
inline void copy_image(const Image& in, const Image& out, CUstream stream) { copy_image(in, out.data, out.pitch, stream); }
/* From ordinary memory, rows without gaps. The card reads it before what follows on the stream. */
void upload_image(const u8* rgba, const Image& out, CUstream stream);

}  // namespace koma
