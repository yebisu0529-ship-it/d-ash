// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <condition_variable>
#include <deque>
#include <optional>

#include "gpu.h"
#include "screen.h"

namespace koma {

/* A finished picture on the display card, with its place in the plan. */
struct Picture {
    ComPtr<ID3D11Texture2D> texture;
    ComPtr<ID3D11ShaderResourceView> view;
    CUexternalMemory memory = nullptr;
    CUmipmappedArray levels = nullptr;
    CUarray array = nullptr;
    u32 width = 0, height = 0;
    u64 written = 0;       /* fence value reached when the picture is complete */
    u64 read = 0;          /* fence value reached when the last flip has read it */

    u32 epoch = 0;
    i64 media_ns = 0;
    i64 began_ns = 0;      /* a picture of the film can have begun before that */
    i64 vsync = 0;         /* planned moment */
    i64 slips = 0;         /* how far the plan had slipped when this moment was computed */
    u32 run = 0;           /* and how often playing had been started by then */
    u32 gap = 1;           /* vsyncs after the picture before it */
    i64 period_ps = 0;     /* of the vsyncs it was planned with */
    u32 out_mhz = 0, hold = 0, level = 0;      /* of the plan it belongs to, for the figures */
    bool paired = false;   /* the original picture is stored below the processed one */
    bool end = false;      /* no picture: the film is over at this moment */
    bool still = false;    /* the only picture there is, made anew for another size or setting: to be shown at once */

    FilmShape film;        /* what it is a picture of */
    Placement made_for;    /* and where that was to lie in the window */
    Box part;              /* how much of the film it shows, as shares */
    RECT place{};          /* where it fits pixel by pixel then */
};

/* Pictures travel: free -> (renderer fills) -> ready -> (presenter shows) -> free.
   CUDA writes them on the display card, Direct3D reads them; two fences keep both sides apart on the GPU. */
class PictureRing {
public:
    PictureRing(Screen& screen, const Card& display, size_t capacity);
    ~PictureRing();
    PictureRing(const PictureRing&) = delete;
    PictureRing& operator=(const PictureRing&) = delete;

    /* Renderer: a place for the next picture. With `limit` pictures queued it rests until `burst` of them are gone, so
       that a card with other work is interrupted now and then instead of for every picture. Null when `give_up` says so. */
    Picture* acquire(size_t limit, size_t burst, const std::function<bool()>& give_up);
    /* Renderer: queues a picture whose content is still being made on `stream`, a stream of any card, together with its
       copy and, below it, the one of `original` when given. The place is given back when that fails. */
    void submit(Picture* picture, const Card& from, const Image& image, const Image* original, CUstream stream);
    void submit_end(Picture* picture);
    /* Renderer: takes back what is queued of this epoch except for the first `keep` pictures. Tells the last one that stays,
       or nothing when there are no more than that. */
    struct Stay {
        i64 media_ns, vsync, slips;
    };
    std::optional<Stay> cut(u32 epoch, size_t keep);
    /* Until all copies are over, or have failed. */
    void finish(const Card& from, CUstream stream) const;
    /* Wakes `acquire` so that it asks `give_up` again. */
    void wake();

    /* Presenter. */
    Picture* take();                     /* next ready picture or null */
    const Picture* peek(u32 epoch) const;        /* what `take` would give next, if it is a finished picture of this epoch */
    Picture* take_still(u32 epoch);              /* the newest finished one that is `still`, or null */
    bool over(u32 epoch) const;                  /* whether the end of the film is queued */
    bool complete(const Picture* p) const { return written_->GetCompletedValue() >= p->written; }
    void wait_complete(const Picture* p, HANDLE event) const { written_->SetEventOnCompletion(p->written, event); }
    void before_read(const Picture* p);  /* GPU side wait for the writer */
    void after_read(Picture* p);         /* GPU side mark for the writer */
    void recycle(Picture* p);

    HANDLE ready_event() const { return ready_event_; }
    /* Queued pictures that are finished. */
    size_t ready() const;
    size_t capacity() const { return pictures_.size(); }

private:
    struct SharedFence {
        ComPtr<ID3D11Fence> fence;
        CUexternalSemaphore semaphore = nullptr;
    };
    SharedFence make_fence();
    void allocate(Picture& p, u32 width, u32 height);
    void queue(Picture* p);
    void copy(Picture* p, u32 top, const Card& from, const Image& image, CUstream stream);
    void release(Picture& p);

    Screen& screen_;
    const Card& display_;
    Stream stream_;                      /* on the display card, for pictures from the other one */
    ComPtr<ID3D11Fence> written_, read_;
    CUexternalSemaphore written_semaphore_ = nullptr, read_semaphore_ = nullptr;
    u64 written_value_ = 0, read_value_ = 0;

    /* Host memory for the way from one card to the other. */
    struct Bridge {
        void* data = nullptr;
        size_t bytes = 0;
        GpuMark filled, emptied;
    };
    std::array<Bridge, 6> bridges_{};
    size_t next_bridge_ = 0;

    std::vector<std::unique_ptr<Picture>> pictures_;
    mutable std::mutex mutex_;
    std::condition_variable freed_;
    std::deque<Picture*> free_, ready_;
    bool filling_ = true;
    HANDLE ready_event_ = nullptr;
};

}  // namespace koma
