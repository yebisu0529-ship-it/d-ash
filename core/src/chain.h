// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include "neural.h"

namespace koma {

/* Feeds DLSS 5 with pictures in playing order and finds the cuts, where it must not build on the picture before. */
class NeuralChain {
public:
    NeuralChain(const Card& card, CUstream stream);
    ~NeuralChain();
    NeuralChain(const NeuralChain&) = delete;
    NeuralChain& operator=(const NeuralChain&) = delete;

    /* The next picture does not follow on the last one. */
    void cut() { chained_ = false; }
    /* Puts the processed picture in place of the given one. */
    void run(NeuralRendering& neural, const Image& picture, float strength);

private:
    const Card& card_;
    const CUstream stream_;
    Image before_;
    CUdeviceptr changed_ = 0;
    bool chained_ = false;
};

}  // namespace koma
