// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <condition_variable>
#include <deque>
#include <memory>
#include <mutex>
#include <vector>

#include "gpu.h"

namespace koma {

/* An image of the pool, with the point where the card is done reading it. */
struct SourceImage : Image {
    GpuMark read;
    using Image::operator=;
};

/* Decoded pictures in working size, waiting on the card that does the work. */
struct SourceFrame {
    SourceImage* image = nullptr;       /* null marks the end of the file */
    SourceImage* raw = nullptr;         /* before DLSS 5, only while pictures are compared */
    i64 pts_ns = 0, duration_ns = 0;
    u32 epoch = 0;
    bool still = false;                 /* the only picture there is, beside sound */
};

class SourceQueue {
public:
    /* The decoder works at most `ahead` pictures ahead of the renderer. */
    explicit SourceQueue(size_t ahead) : ahead_(ahead) {}
    /* An image to fill; there are as many as the renderer keeps. */
    SourceImage* acquire(u32 width, u32 height, const std::function<bool()>& give_up);
    void push(const SourceFrame& frame);
    bool pop(SourceFrame& frame, const std::function<bool()>& give_up);
    /* Work on `reader` may still read the frame; it is written again only after that. */
    void recycle(const SourceFrame& frame, CUstream reader = nullptr);
    /* Drops what is ready, except for pictures of this epoch, which may be there already. */
    void clear(u32 epoch);
    void wake();
    /* Frees the memory; the card must be current. */
    void release();

private:
    const size_t ahead_;
    std::vector<std::unique_ptr<SourceImage>> images_;
    std::mutex mutex_;
    std::condition_variable changed_;
    std::deque<SourceImage*> free_;
    std::deque<SourceFrame> ready_;
};

}  // namespace koma
