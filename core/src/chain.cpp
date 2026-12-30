// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "chain.h"

namespace koma {

namespace {
constexpr u32 kCut = 45;        /* mean difference of neighbouring pictures, of 255, that means a cut */
}

NeuralChain::NeuralChain(const Card& card, CUstream stream) : card_(card), stream_(stream) {
    KOMA_CUDA(cuMemAlloc(&changed_, sizeof(u32)));
}

NeuralChain::~NeuralChain() {
    const Card::Use use(card_);
    cuStreamSynchronize(stream_);
    cuMemFree(changed_);
    before_.reset();
}

void NeuralChain::run(NeuralRendering& neural, const Image& picture, float strength) {
    if (!before_.is(picture.width, picture.height)) {
        before_ = Image(picture.width, picture.height);
        chained_ = false;
    }
    if (chained_) {
        card_.difference(picture, before_, changed_, stream_);
        KOMA_CUDA(cuStreamSynchronize(stream_));
        u32 sum = 0;
        KOMA_CUDA(cuMemcpyDtoH(&sum, changed_, sizeof sum));
        const u32 samples = ((before_.width + 7) / 8) * ((before_.height + 7) / 8) * 3;
        if (sum / samples > kCut) chained_ = false;
    }
    copy_image(picture, before_, stream_);
    neural.run(picture, picture, strength, !std::exchange(chained_, false));
    chained_ = true;
}

}  // namespace koma
