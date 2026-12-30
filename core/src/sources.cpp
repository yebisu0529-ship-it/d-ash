// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "sources.h"

namespace koma {

SourceImage* SourceQueue::acquire(u32 width, u32 height, const std::function<bool()>& give_up) {
    SourceImage* image = nullptr;
    {
        std::unique_lock lock(mutex_);
        changed_.wait(lock, [&] { return ready_.size() < ahead_ || give_up(); });
        if (give_up()) return nullptr;
        if (free_.empty()) {
            images_.push_back(std::make_unique<SourceImage>());
            free_.push_back(images_.back().get());
        }
        image = free_.front();
        free_.pop_front();
    }
    image->read.wait();
    if (!image->is(width, height)) *image = Image(width, height);
    return image;
}

void SourceQueue::push(const SourceFrame& frame) {
    {
        std::lock_guard lock(mutex_);
        ready_.push_back(frame);
    }
    changed_.notify_all();
}

bool SourceQueue::pop(SourceFrame& frame, const std::function<bool()>& give_up) {
    {
        std::unique_lock lock(mutex_);
        changed_.wait(lock, [&] { return !ready_.empty() || give_up(); });
        if (give_up()) return false;
        frame = ready_.front();
        ready_.pop_front();
    }
    changed_.notify_all();
    return true;
}

void SourceQueue::recycle(const SourceFrame& frame, CUstream reader) {
    for (SourceImage* image : {frame.image, frame.raw})
        if (image && reader) image->read.set(reader);
    {
        std::lock_guard lock(mutex_);
        if (frame.image) free_.push_back(frame.image);
        if (frame.raw) free_.push_back(frame.raw);
    }
    changed_.notify_all();
}

void SourceQueue::clear(u32 epoch) {
    {
        std::lock_guard lock(mutex_);
        std::erase_if(ready_, [&](const SourceFrame& f) {
            if (f.epoch == epoch) return false;
            if (f.image) free_.push_back(f.image);
            if (f.raw) free_.push_back(f.raw);
            return true;
        });
    }
    changed_.notify_all();
}

void SourceQueue::wake() {
    { std::lock_guard lock(mutex_); }
    changed_.notify_all();
}

void SourceQueue::release() {
    std::lock_guard lock(mutex_);
    ready_.clear();
    free_.clear();
    images_.clear();
}

}  // namespace koma
