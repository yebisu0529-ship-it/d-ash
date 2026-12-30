// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

/* Shared between host code and kernels.cu. Plain data only. */

namespace koma {

enum class Transfer : int { Sdr = 0, Pq = 1, Hlg = 2 };

/* Decoded YUV to display RGB. Samples are first scaled to 0..1 by `scale`. */
struct ColorParams {
    float scale;
    float offset_y, gain_y, gain_c;
    float r_v, g_u, g_v, b_u;
    float peak;       /* brightest value of an HDR source in cd/m2 */
    int transfer;     /* Transfer */
};

}  // namespace koma
