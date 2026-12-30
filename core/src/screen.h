// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#include <d3d11_4.h>
#include <dxgi1_6.h>
#include <wrl/client.h>

#include <mutex>
#include <optional>
#include <vector>

#include "view.h"

namespace koma {

using Microsoft::WRL::ComPtr;

void hr_check(HRESULT hr, const char* what);
#define KOMA_HR(call) ::koma::hr_check((call), #call)

/* Waits until a fence of Direct3D 11 or 12 has come to a value, but not for ever: a lost card never gets there. */
template <class Fence>
bool reached(Fence& fence, u64 value) {
    if (fence.GetCompletedValue() >= value) return true;
    const HANDLE event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    const bool good = SUCCEEDED(fence.SetEventOnCompletion(value, event)) && WaitForSingleObject(event, 3000) == WAIT_OBJECT_0;
    CloseHandle(event);
    return good;
}

/* What is known about the monitor's refreshes. Vsync numbers are the ones DXGI reports. */
struct Refresh {
    i64 index = 0;
    i64 qpc_ns = 0;
    i64 period_ps = 0;
    u32 mhz = 0;               /* nominal rate in millihertz */

    i64 time_of(i64 vsync) const { return qpc_ns + (vsync - index) * period_ps / 1000; }
    /* First vsync at or after a time. */
    i64 at_or_after(i64 qpc) const {
        const i64 d = (qpc - qpc_ns) * 1000;
        const i64 n = d / period_ps;
        return index + n + (n * period_ps < d ? 1 : 0);
    }
};

struct Shown {
    u32 present_id = 0;
    i64 vsync = 0;
};

/* The card of NVIDIA from which the window gets its pictures: the one that drives the monitor, or else each flip crosses the
   bus. In most laptops another chip drives the monitor. Then it is the largest one, and Windows takes the pictures across. */
struct MonitorCard {
    /* Only among these cards, unless there is no list. */
    explicit MonitorCard(HWND window, const std::vector<LUID>& among = {});
    ComPtr<IDXGIFactory5> factory;
    ComPtr<IDXGIAdapter1> adapter;
    LUID luid{};
    u64 bytes = 0;
    bool direct = false;
};

/* A picture on its way to the window, turned and stretched into a box. */
struct Drawing {
    ID3D11ShaderResourceView* picture = nullptr;    /* null: only black */
    bool paired = false;        /* the texture holds the processed picture in its upper half and the original below */
    u32 lines = 0;              /* of one picture in it */
    Box box;                    /* where all of it lies in the window, as it is seen */
    Turn turn;
    LONG split = 0;             /* left of this column of the window the original shows */
    Tone tone;
};

struct Pixels {
    u32 width = 0, height = 0;
    std::vector<u8> rgba;       /* rows without gaps */
};

/* The window's swap chain. `set_size` and `refresh` may be called from any thread, the rest belongs to the
   thread that presents. */
class Screen {
public:
    Screen(HWND window, const MonitorCard& card);
    ~Screen();
    Screen(const Screen&) = delete;
    Screen& operator=(const Screen&) = delete;

    ID3D11Device5* device() const { return device_.Get(); }
    ID3D11DeviceContext4* context() const { return context_.Get(); }

    void set_size(u32 width, u32 height);
    void size(u32& width, u32& height) const;
    Refresh refresh() const;

    /* Pictures wait in a queue of `kQueue` flips, so a late thread or a busy card does not show. */
    static constexpr UINT kQueue = 3;
    /* Waits for a free place in the queue. False when `interrupt` was set first. */
    bool wait_place(HANDLE interrupt, DWORD timeout_ms);
    void draw(const Drawing& drawing);
    /* The same for a part of the window, into memory. */
    Pixels grab(const Drawing& drawing, const RECT& part);
    /* Queues what was drawn. It appears one refresh after the flip before it, or at the next one when that moment has passed.
       Longer intervals do not mean the same everywhere: a flip that goes straight to the monitor stays so long, and one that
       Windows composes comes so much later. Returns the present id, 0 while the window is hidden. */
    u32 present();
    /* Whether flips that wait in the queue appear one refresh after the other. They do when Windows gives them straight to the
       monitor, which it can in full screen. What it composes is paced by the fastest monitor and falls behind on a busy PC, and
       when another chip drives the monitor a flip appears as soon as it can. Then every flip has to be sent when it is due.
       That works everywhere, so it is also the way as long as nothing is known. */
    bool keeps_time() const { return direct_ && path_ == DXGI_FRAME_PRESENTATION_MODE_OVERLAY; }
    /* The newest flip that reached the monitor. Also updates the refresh model. */
    std::optional<Shown> poll();
    /* What has changed since the last call: nothing, only who keeps the time, or the refresh rate that flips follow. */
    enum class Change { None, Keeper, Rate };
    Change take_change();
    /* Reports about shown flips stop for long stretches on a second monitor. */
    bool reports_alive() const { return now_ns() - last_report_ns_ < 150 * kMs; }

private:
    void create_chain();
    void paint(const Drawing& drawing, ID3D11RenderTargetView* target, const RECT& part);
    void apply_size();
    struct Rate {
        i64 period_ps = 0;
        u32 mhz = 0;
        std::wstring device;
    };
    void look_up_rates();
    void look_around();
    void follow_composition();
    void keep_time(bool direct, int path);
    void note_path();
    void use_rate(const Rate& rate);

    static constexpr int kUnknown = -1;

    HWND window_;
    ComPtr<ID3D11Device5> device_;
    ComPtr<ID3D11DeviceContext4> context_;
    ComPtr<IDXGIFactory5> factory_;
    ComPtr<IDXGISwapChain3> chain_;
    ComPtr<ID3D11VertexShader> vertex_;
    ComPtr<ID3D11PixelShader> pixel_;
    ComPtr<ID3D11SamplerState> sampler_;
    ComPtr<ID3D11RasterizerState> raster_;
    ComPtr<ID3D11Buffer> constants_;
    HANDLE place_free_ = nullptr;
    LUID luid_{};
    ComPtr<IDXGIFactory5> watch_;           /* says when Windows has other cards or monitors */
    HMONITOR monitor_ = nullptr;            /* where the window is */
    bool direct_ = false;                   /* whether the card drives it */
    i64 looked_ns_ = 0;

    mutable std::mutex mutex_;
    u32 want_w_ = 1, want_h_ = 1;
    Refresh refresh_{};
    u32 have_w_ = 0, have_h_ = 0;
    std::vector<Rate> rates_;               /* of all active monitors, fastest first */
    Change change_ = Change::None;
    i64 base_index_ = 0, base_qpc_ = 0, nominal_ps_ = 0;
    i64 raw_offset_ = 0, last_raw_ = -1;
    i64 last_report_ns_ = 0;
    int path_ = kUnknown;                   /* DXGI_FRAME_PRESENTATION_MODE */
    i64 path_asked_ = 0;
    u32 last_shown_ = 0;
};

}  // namespace koma
