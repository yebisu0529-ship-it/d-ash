// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* Whether this PC has what the core needs. NVIDIA's driver is loaded late (see core/build.py), so that this can answer without it. */

#include "gpu.h"
#include "koma_core.h"

namespace koma {

namespace {

constexpr int kOldestDriver = 13000;            /* version of CUDA that it knows; our code for the cards needs that one or a later one */

KomaReady readiness() {
    if (!LoadLibraryExW(L"nvcuda.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32) || cuInit(0) != CUDA_SUCCESS) return KOMA_NO_CARD;
    int version = 0, count = 0;
    if (cuDriverGetVersion(&version) != CUDA_SUCCESS || version < kOldestDriver) return KOMA_OLD_DRIVER;
    if (cuDeviceGetCount(&count) != CUDA_SUCCESS || count == 0) return KOMA_NO_CARD;
    for (int i = 0; i < count; ++i) {
        CUdevice card = 0;
        if (cuDeviceGet(&card, i) == CUDA_SUCCESS && can_work(card)) return KOMA_READY;
    }
    return KOMA_OLD_CARD;
}

}  // namespace

}  // namespace koma

extern "C" __declspec(dllexport) int32_t koma_ready(void) {
    koma::keep_gpu_code();      /* before the driver starts, which reads this once */
    return koma::readiness();
}
