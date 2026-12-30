// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include <cuda_fp16.h>

#include "kernels.h"

using koma::ColorParams;
using koma::Transfer;

namespace {

__device__ __forceinline__ float clamp01(float x) { return x < 0.0f ? 0.0f : (x > 1.0f ? 1.0f : x); }
__device__ __forceinline__ int clampi(int x, int lo, int hi) { return x < lo ? lo : (x > hi ? hi : x); }

struct Plane {
    const void* data;
    size_t pitch;
    template <class T>
    __device__ __forceinline__ const T* row(int y) const {
        return reinterpret_cast<const T*>(static_cast<const char*>(data) + pitch * size_t(y));
    }
};

struct Target {
    void* data;
    size_t pitch;
    __device__ __forceinline__ void put(int x, int y, uchar4 c) const {
        reinterpret_cast<uchar4*>(static_cast<char*>(data) + pitch * size_t(y))[x] = c;
    }
};

/* Interleaved gradient noise: a fixed pattern in +-0.5 that hides banding when more than 8 bits become 8. */
__device__ __forceinline__ float grain(int x, int y) {
    const float a = 0.06711056f * x + 0.00583715f * y;
    const float n = 52.9829189f * (a - floorf(a));
    return n - floorf(n) - 0.5f;
}

/* The bits of a half float. Its own conversions to and from integers convert the value. */
__device__ __forceinline__ unsigned short half_bits(float v) {
    const __half h = __float2half_rn(v);
    return *reinterpret_cast<const unsigned short*>(&h);
}
__device__ __forceinline__ float half_value(unsigned short bits) { return __half2float(*reinterpret_cast<const __half*>(&bits)); }

__device__ __forceinline__ unsigned char to8(float v, float noise) {
    return (unsigned char)(clamp01(v + noise * (1.0f / 255.0f)) * 255.0f + 0.5f);
}

/* Returns linear light where 1.0 is 10000 cd/m2. */
__device__ __forceinline__ float pq_to_linear(float v) {
    const float p = powf(clamp01(v), 1.0f / 78.84375f);
    return powf(fmaxf(p - 0.8359375f, 0.0f) / (18.8515625f - 18.6875f * p), 1.0f / 0.1593017578125f);
}

__device__ __forceinline__ float hlg_to_scene(float v) {
    v = clamp01(v);
    return v <= 0.5f ? v * v / 3.0f : (expf((v - 0.55991073f) / 0.17883277f) + 0.28466892f) / 12.0f;
}

/* HDR on an SDR monitor. Diffuse white (203 cd/m2, BT.2408) becomes monitor white. Values up to half of that
   keep their ratio; above, a smooth curve on the brightest channel brings `peak` to white, so hues stay put. */
__device__ float3 hdr_to_sdr(float3 c, Transfer transfer, float peak) {
    float3 l;
    if (transfer == Transfer::Hlg) {
        l = make_float3(hlg_to_scene(c.x), hlg_to_scene(c.y), hlg_to_scene(c.z));
        const float y = 0.2627f * l.x + 0.6780f * l.y + 0.0593f * l.z;
        const float gain = 1000.0f * powf(fmaxf(y, 1e-6f), 0.2f);
        l = make_float3(l.x * gain, l.y * gain, l.z * gain);
    } else {
        l = make_float3(pq_to_linear(c.x) * 1e4f, pq_to_linear(c.y) * 1e4f, pq_to_linear(c.z) * 1e4f);
    }
    const float white = 203.0f, knee = 0.5f;
    float3 s = make_float3(l.x / white, l.y / white, l.z / white);
    const float m = fmaxf(s.x, fmaxf(s.y, s.z));
    if (m > knee) {
        const float slope = (peak / white - knee) / (1.0f - knee);
        const float t = (m - knee) / (peak / white - knee);
        const float k = fminf(knee + (1.0f - knee) * t * slope / (1.0f + t * (slope - 1.0f)), 1.0f) / m;
        s = make_float3(s.x * k, s.y * k, s.z * k);
    }
    const float r = 1.660491f * s.x - 0.587641f * s.y - 0.072850f * s.z;
    const float g = -0.124550f * s.x + 1.132900f * s.y - 0.008349f * s.z;
    const float b = -0.018151f * s.x - 0.100579f * s.y + 1.118730f * s.z;
    return make_float3(powf(clamp01(r), 1.0f / 2.2f), powf(clamp01(g), 1.0f / 2.2f), powf(clamp01(b), 1.0f / 2.2f));
}

template <bool Deep>
__device__ __forceinline__ uchar4 to_rgb(float y, float u, float v, const ColorParams& p, int px, int py) {
    y = (y * p.scale - p.offset_y) * p.gain_y;
    u = (u * p.scale - 128.0f / 255.0f) * p.gain_c;
    v = (v * p.scale - 128.0f / 255.0f) * p.gain_c;
    float3 c = make_float3(y + p.r_v * v, y + p.g_u * u + p.g_v * v, y + p.b_u * u);
    const Transfer transfer = static_cast<Transfer>(p.transfer);
    if (transfer != Transfer::Sdr) c = hdr_to_sdr(c, transfer, p.peak);
    const float noise = Deep ? grain(px, py) : 0.0f;
    return make_uchar4(to8(c.x, noise), to8(c.y, noise), to8(c.z, noise), 255);
}

/* Chroma the way decoders deliver it: both values side by side, or each in a plane of its own. */
template <class T2>
struct Together {
    Plane both;
    __device__ __forceinline__ float2 at(int x, int y) const {
        const T2 c = both.row<T2>(y)[x];
        return make_float2(c.x, c.y);
    }
};
template <class T>
struct Apart {
    Plane u, v;
    __device__ __forceinline__ float2 at(int x, int y) const { return make_float2(u.row<T>(y)[x], v.row<T>(y)[x]); }
};

/* Where chroma has half the columns or rows it sits on the left luma column and between the luma rows, the usual siting
   of H.264, HEVC and AV1. */
template <class T, class Chroma>
__device__ __forceinline__ void picture(Plane luma, Chroma chroma, Target out, int w, int h, int half_columns, int half_rows,
                                        const ColorParams& p) {
    const int x = blockIdx.x * blockDim.x + threadIdx.x, y = blockIdx.y * blockDim.y + threadIdx.y;
    if (x >= w || y >= h) return;
    const int cw = half_columns ? (w + 1) >> 1 : w, ch = half_rows ? (h + 1) >> 1 : h;
    const float cx = half_columns ? x * 0.5f : float(x), cy = half_rows ? (y - 0.5f) * 0.5f : float(y);
    const int fx = int(floorf(cx)), fy = int(floorf(cy));
    const int x0 = clampi(fx, 0, cw - 1), x1 = clampi(fx + 1, 0, cw - 1), y0 = clampi(fy, 0, ch - 1), y1 = clampi(fy + 1, 0, ch - 1);
    const float wx = cx - fx, wy = cy - fy;
    const float2 a = chroma.at(x0, y0), b = chroma.at(x1, y0), c = chroma.at(x0, y1), d = chroma.at(x1, y1);
    const float u = (a.x * (1 - wx) + b.x * wx) * (1 - wy) + (c.x * (1 - wx) + d.x * wx) * wy;
    const float v = (a.y * (1 - wx) + b.y * wx) * (1 - wy) + (c.y * (1 - wx) + d.y * wx) * wy;
    out.put(x, y, to_rgb<(sizeof(T) > 1)>(luma.row<T>(y)[x], u, v, p, x, y));
}

/* One thread writes 2x2 luma samples and the chroma sample they share, which sits on the left column between the rows. */
template <class T, class T2, int Bits>
__device__ __forceinline__ void to_yuv(Plane in, Target luma, Target chroma, int w, int h) {
    const int x = 2 * (blockIdx.x * blockDim.x + threadIdx.x), y = 2 * (blockIdx.y * blockDim.y + threadIdx.y);
    if (x + 1 >= w || y + 1 >= h) return;
    const float unit = float(1 << (Bits - 8)), k = 1.0f / 255.0f;
    const int shift = sizeof(T) * 8 - Bits;
    float r = 0, g = 0, b = 0;
    for (int j = 0; j < 2; ++j) {
        const uchar4* row = in.row<uchar4>(y + j);
        T* out = reinterpret_cast<T*>(static_cast<char*>(luma.data) + luma.pitch * size_t(y + j));
        for (int i = -1; i < 2; ++i) {
            const uchar4 c = row[clampi(x + i, 0, w - 1)];
            const float weight = i == 0 ? 0.25f : 0.125f;
            r += c.x * weight;
            g += c.y * weight;
            b += c.z * weight;
        }
        for (int i = 0; i < 2; ++i) {
            const uchar4 c = row[x + i];
            const float v = (0.2126f * c.x + 0.7152f * c.y + 0.0722f * c.z) * k;
            out[x + i] = T(int((16.0f + 219.0f * v) * unit + 0.5f) << shift);
        }
    }
    const float v = 0.2126f * r + 0.7152f * g + 0.0722f * b;
    const float cb = (b - v) * k / 1.8556f, cr = (r - v) * k / 1.5748f;
    T2 c;
    c.x = T(int((128.0f + 224.0f * cb) * unit + 0.5f) << shift);
    c.y = T(int((128.0f + 224.0f * cr) * unit + 0.5f) << shift);
    reinterpret_cast<T2*>(static_cast<char*>(chroma.data) + chroma.pitch * size_t(y / 2))[x / 2] = c;
}

/* Catmull-Rom. */
__device__ __forceinline__ float cubic(float d) {
    d = fabsf(d);
    if (d < 1.0f) return (1.5f * d - 2.5f) * d * d + 1.0f;
    if (d < 2.0f) return ((-0.5f * d + 2.5f) * d - 4.0f) * d + 2.0f;
    return 0.0f;
}

}  // namespace

extern "C" {

__global__ void semi_planar_8(Plane luma, Plane chroma, Target out, int w, int h, int half_columns, int half_rows, ColorParams p) {
    picture<unsigned char>(luma, Together<uchar2>{chroma}, out, w, h, half_columns, half_rows, p);
}

__global__ void semi_planar_16(Plane luma, Plane chroma, Target out, int w, int h, int half_columns, int half_rows, ColorParams p) {
    picture<unsigned short>(luma, Together<ushort2>{chroma}, out, w, h, half_columns, half_rows, p);
}

__global__ void planar_8(Plane luma, Plane cb, Plane cr, Target out, int w, int h, int half_columns, int half_rows, ColorParams p) {
    picture<unsigned char>(luma, Apart<unsigned char>{cb, cr}, out, w, h, half_columns, half_rows, p);
}

__global__ void planar_16(Plane luma, Plane cb, Plane cr, Target out, int w, int h, int half_columns, int half_rows, ColorParams p) {
    picture<unsigned short>(luma, Apart<unsigned short>{cb, cr}, out, w, h, half_columns, half_rows, p);
}

__global__ void to_yuv_8(Plane in, Target luma, Target chroma, int w, int h) { to_yuv<unsigned char, uchar2, 8>(in, luma, chroma, w, h); }
__global__ void to_yuv_10(Plane in, Target luma, Target chroma, int w, int h) { to_yuv<unsigned short, ushort2, 10>(in, luma, chroma, w, h); }

/* Picture to the half-float texture DLSS 5 reads, in display gamma as it is, and back. */
__global__ void to_half(Plane in, unsigned long long surface, int w, int h) {
    const int x = blockIdx.x * blockDim.x + threadIdx.x, y = blockIdx.y * blockDim.y + threadIdx.y;
    if (x >= w || y >= h) return;
    const uchar4 c = in.row<uchar4>(y)[x];
    const float k = 1.0f / 255.0f;
    surf2Dwrite(make_ushort4(half_bits(c.x * k), half_bits(c.y * k), half_bits(c.z * k), 0x3c00), surface, x * 8, y);
}

__global__ void from_half(unsigned long long surface, Target out, int w, int h) {
    const int x = blockIdx.x * blockDim.x + threadIdx.x, y = blockIdx.y * blockDim.y + threadIdx.y;
    if (x >= w || y >= h) return;
    const ushort4 c = surf2Dread<ushort4>(surface, x * 8, y);
    const float n = grain(x, y);
    out.put(x, y, make_uchar4(to8(half_value(c.x), n), to8(half_value(c.y), n), to8(half_value(c.z), n), 255));
}

/* Block motion of the optical flow unit (S10.5, one vector per 4x4 pixels) to one vector per pixel. */
__global__ void flow_to_motion(Plane flow, unsigned long long surface, int w, int h) {
    const int x = blockIdx.x * blockDim.x + threadIdx.x, y = blockIdx.y * blockDim.y + threadIdx.y;
    if (x >= w || y >= h) return;
    float2 m = make_float2(0, 0);
    if (flow.data) {
        const int gw = (w + 3) / 4, gh = (h + 3) / 4;
        const float fx = (x + 0.5f) * 0.25f - 0.5f, fy = (y + 0.5f) * 0.25f - 0.5f;
        const int ix = int(floorf(fx)), iy = int(floorf(fy));
        const float tx = fx - ix, ty = fy - iy;
        for (int j = 0; j < 2; ++j)
            for (int i = 0; i < 2; ++i) {
                const short2 v = flow.row<short2>(clampi(iy + j, 0, gh - 1))[clampi(ix + i, 0, gw - 1)];
                const float k = (i ? tx : 1 - tx) * (j ? ty : 1 - ty) * (1.0f / 32.0f);
                m.x += v.x * k;
                m.y += v.y * k;
            }
    }
    surf2Dwrite(make_ushort2(half_bits(m.x), half_bits(m.y)), surface, x * 4, y);
}

/* Sum of brightness differences on every 8th pixel in both directions, to notice cuts. */
__global__ void difference(Plane a, Plane b, unsigned int* sum, int w, int h) {
    const int x = (blockIdx.x * blockDim.x + threadIdx.x) * 8, y = (blockIdx.y * blockDim.y + threadIdx.y) * 8;
    if (x >= w || y >= h) return;
    const uchar4 p = a.row<uchar4>(y)[x], q = b.row<uchar4>(y)[x];
    atomicAdd(sum, (unsigned int)(abs(int(p.x) - q.x) + abs(int(p.y) - q.y) + abs(int(p.z) - q.z)));
}

/* Any size to any size. When shrinking, the filter widens so that every source pixel counts. */
__global__ void resize(Plane in, int sw, int sh, Target out, int dw, int dh) {
    const int x = blockIdx.x * blockDim.x + threadIdx.x, y = blockIdx.y * blockDim.y + threadIdx.y;
    if (x >= dw || y >= dh) return;
    const float rx = float(sw) / dw, ry = float(sh) / dh;
    const float kx = fmaxf(rx, 1.0f), ky = fmaxf(ry, 1.0f);
    const float cx = (x + 0.5f) * rx - 0.5f, cy = (y + 0.5f) * ry - 0.5f;
    const int xa = int(ceilf(cx - 2.0f * kx)), xb = int(floorf(cx + 2.0f * kx));
    const int ya = int(ceilf(cy - 2.0f * ky)), yb = int(floorf(cy + 2.0f * ky));
    float3 sum = make_float3(0, 0, 0);
    float total = 0;
    for (int j = ya; j <= yb; ++j) {
        const float wy = cubic((j - cy) / ky);
        const uchar4* line = in.row<uchar4>(clampi(j, 0, sh - 1));
        for (int i = xa; i <= xb; ++i) {
            const float w = wy * cubic((i - cx) / kx);
            const uchar4 c = line[clampi(i, 0, sw - 1)];
            sum.x += w * c.x;
            sum.y += w * c.y;
            sum.z += w * c.z;
            total += w;
        }
    }
    const float k = 1.0f / (total * 255.0f);
    out.put(x, y, make_uchar4(to8(sum.x * k, 0), to8(sum.y * k, 0), to8(sum.z * k, 0), 255));
}

/* A picture with transparent parts, its colours already multiplied by alpha, over another one. `x0`, `y0` is where the piece
   begins that they share; the factors say which pixel of the upper picture lies there. */
__global__ void lay_over(Plane over, int ow, int oh, Target out, int x0, int y0, int w, int h, int xx, int xy, int x1, int yx, int yy, int y1) {
    const int i = blockIdx.x * blockDim.x + threadIdx.x, j = blockIdx.y * blockDim.y + threadIdx.y;
    if (i >= w || j >= h) return;
    const int x = x0 + i, y = y0 + j, ox = xx * x + xy * y + x1, oy = yx * x + yy * y + y1;
    if (ox < 0 || oy < 0 || ox >= ow || oy >= oh) return;
    const uchar4 a = over.row<uchar4>(oy)[ox];
    if (!a.w) return;
    const uchar4 b = reinterpret_cast<const uchar4*>(static_cast<const char*>(out.data) + out.pitch * size_t(y))[x];
    const int rest = 255 - a.w;
    const auto mix = [rest](int over_it, int under) { return (unsigned char)min(over_it + (under * rest + 127) / 255, 255); };
    out.put(x, y, make_uchar4(mix(a.x, b.x), mix(a.y, b.y), mix(a.z, b.z), 255));
}
}
