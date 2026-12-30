// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include "gpu.h"

namespace koma {

/* DLSS 5 (3D-guided neural rendering) through NVIDIA's public NGX interface, on the card that does the work.
   It wants motion and depth, which a video does not have: motion is measured between the pictures, depth is flat.
   Pictures must arrive in playing order; `reset` marks the first one after a jump or a cut. */
class NeuralRendering {
public:
    /* Starts NVIDIA's runtime, which takes seconds. */
    NeuralRendering(const std::string& runtime_dir, const Card& card, CUstream stream);
    ~NeuralRendering();
    NeuralRendering(const NeuralRendering&) = delete;
    NeuralRendering& operator=(const NeuralRendering&) = delete;

    /* `out` may be the same image as `in`. Work is queued on the stream. The first picture of another size takes longer. */
    void run(const Image& in, const Image& out, float strength, bool reset);

private:
    struct Runtime;
    struct Network;
    const CUstream stream_;
    std::unique_ptr<Runtime> runtime_;
    std::unique_ptr<Network> network_;      /* for one picture size */
};

}  // namespace koma
