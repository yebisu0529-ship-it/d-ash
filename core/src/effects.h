// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <condition_variable>
#include <mutex>

#include "koma_core.h"
#include "neural.h"
#include "vfx.h"

namespace koma {

/* NVIDIA's effects on the card that does the work. Starting one takes up to some seconds, so each is started once,
   on a thread of its own, and then serves every size and quality. Until then films play without it. */
class Effects {
public:
    /* Frame generation and super resolution work on `stream`, DLSS 5 on `decoding`, where the pictures come from. */
    Effects(const VfxLibrary& library, std::string runtime_dir, const Card& card, CUstream stream, CUstream decoding,
            std::function<void()> on_change);
    ~Effects();
    Effects(const Effects&) = delete;
    Effects& operator=(const Effects&) = delete;

    template <class T>
    class Slot {
    public:
        /* What the figures show. */
        KomaStage stage() const { return stage_; }
        /* Nobody needs the effect now. */
        void rest(KomaStage why) { stage_ = why; }
        /* It failed at work: leave it out until the next film. */
        void broke(const char* why);

    private:
        friend class Effects;
        enum class State { Unasked, Expected, Asked, Ready, Failed };
        std::unique_ptr<T> effect_;     /* the loader writes it before it sets Ready */
        std::atomic<State> state_{State::Unasked};
        std::atomic<KomaStage> stage_{KOMA_STAGE_OFF};
    };

    /* Asks for an effect. Null while it is being started and when it cannot be used. */
    template <class T>
    T* ask(Slot<T>& slot);
    /* It will probably be needed: start it when nothing else is to be started. */
    template <class T>
    void expect(Slot<T>& slot);
    /* A new film: what failed before may work now. */
    void forgive();
    /* Whether one of them is being started, which cannot be broken off. */
    bool starting() const;

    Slot<FrameGeneration> smooth;
    Slot<SuperResolution> upscale;
    Slot<NeuralRendering> neural;

private:
    template <class T>
    void want(Slot<T>& slot, typename Slot<T>::State how);
    template <class T, class Make>
    bool start(Slot<T>& slot, bool only_asked, const char* name, Make make);
    bool start_one(bool only_asked);
    void compile_elsewhere() const;
    void loop();

    const VfxLibrary& library_;
    const std::string runtime_dir_;
    const Card& card_;
    const CUstream stream_, decoding_;
    const std::function<void()> on_change_;
    std::mutex mutex_;
    std::condition_variable wake_;
    std::atomic<bool> stop_{false};
    Worker worker_;
};

template <class T>
void Effects::Slot<T>::broke(const char* why) {
    log(Level::Error, "%s", why);
    state_ = State::Failed;
    stage_ = KOMA_STAGE_UNAVAILABLE;
}

template <class T>
void Effects::want(Slot<T>& slot, typename Slot<T>::State how) {
    using State = typename Slot<T>::State;
    {
        std::lock_guard lock(mutex_);
        if (const State now = slot.state_; now != State::Unasked && now != State::Expected) return;
        slot.state_ = how;
    }
    wake_.notify_one();
}

template <class T>
void Effects::expect(Slot<T>& slot) {
    want(slot, Slot<T>::State::Expected);
}

template <class T>
T* Effects::ask(Slot<T>& slot) {
    using State = typename Slot<T>::State;
    State state = slot.state_;
    if (state == State::Unasked || state == State::Expected) {
        want(slot, State::Asked);
        state = slot.state_;
    }
    slot.stage_ = state == State::Ready ? KOMA_STAGE_ACTIVE : state == State::Failed ? KOMA_STAGE_UNAVAILABLE : KOMA_STAGE_LOADING;
    return state == State::Ready ? slot.effect_.get() : nullptr;
}

}  // namespace koma
