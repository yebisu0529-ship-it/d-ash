// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "screen.h"

#include <dwmapi.h>

#include <algorithm>
#include <cmath>

#include "quad_ps_main.h"
#include "quad_vs_main.h"

namespace koma {

void hr_check(HRESULT hr, const char* what) {
    if (FAILED(hr)) fail("0x%08lx in %.160s", static_cast<unsigned long>(hr), what);
}

namespace {

/* As in quad.hlsl. */
struct Constants {
    float across[4], down[4];
    float tone[3][4];
    float exponent, split, halves, inset;
};

}  // namespace

namespace {

bool drives(IDXGIAdapter1& card, HMONITOR monitor) {
    ComPtr<IDXGIOutput> output;
    for (UINT i = 0; card.EnumOutputs(i, output.ReleaseAndGetAddressOf()) == S_OK; ++i) {
        DXGI_OUTPUT_DESC d{};
        if (SUCCEEDED(output->GetDesc(&d)) && d.Monitor == monitor) return true;
    }
    return false;
}

/* To try on a PC with two cards what a laptop does. */
bool elsewhere() { return GetEnvironmentVariableW(L"KOMA_ELSEWHERE", nullptr, 0) > 0; }

}  // namespace

MonitorCard::MonitorCard(HWND window, const std::vector<LUID>& among) {
    KOMA_HR(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)));
    const HMONITOR monitor = MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY);
    ComPtr<IDXGIAdapter1> candidate;
    for (UINT i = 0; !direct && factory->EnumAdapters1(i, candidate.ReleaseAndGetAddressOf()) == S_OK; ++i) {
        DXGI_ADAPTER_DESC1 desc{};
        candidate->GetDesc1(&desc);
        if (desc.VendorId != 0x10DE) continue;
        const auto same = [&](const LUID& l) { return l.LowPart == desc.AdapterLuid.LowPart && l.HighPart == desc.AdapterLuid.HighPart; };
        if (!among.empty() && std::none_of(among.begin(), among.end(), same)) continue;
        const bool here = drives(*candidate.Get(), monitor);
        if (here ? elsewhere() : desc.DedicatedVideoMemory <= bytes) continue;
        adapter = candidate;
        luid = desc.AdapterLuid;
        bytes = desc.DedicatedVideoMemory;
        direct = here;
    }
    if (!adapter) fail("this PC has no card of NVIDIA");
}

Screen::Screen(HWND window, const MonitorCard& card)
    : window_(window), factory_(card.factory), luid_(card.luid), monitor_(MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY)), direct_(card.direct) {
    const D3D_FEATURE_LEVEL level = D3D_FEATURE_LEVEL_11_1;
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> context;
    KOMA_HR(D3D11CreateDevice(card.adapter.Get(), D3D_DRIVER_TYPE_UNKNOWN, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT, &level, 1,
                              D3D11_SDK_VERSION, &device, nullptr, &context));
    KOMA_HR(device.As(&device_));
    KOMA_HR(context.As(&context_));
    ComPtr<IDXGIDevice1> dxgi;
    if (SUCCEEDED(device.As(&dxgi))) dxgi->SetGPUThreadPriority(7);
    KOMA_HR(device_->CreateVertexShader(koma_vs_main, sizeof koma_vs_main, nullptr, &vertex_));
    KOMA_HR(device_->CreatePixelShader(koma_ps_main, sizeof koma_ps_main, nullptr, &pixel_));
    D3D11_SAMPLER_DESC s{};
    s.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    s.AddressU = s.AddressV = s.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    KOMA_HR(device_->CreateSamplerState(&s, &sampler_));
    D3D11_RASTERIZER_DESC raster{};
    raster.FillMode = D3D11_FILL_SOLID;
    raster.CullMode = D3D11_CULL_NONE;
    raster.ScissorEnable = TRUE;
    raster.DepthClipEnable = TRUE;
    KOMA_HR(device_->CreateRasterizerState(&raster, &raster_));
    const D3D11_BUFFER_DESC buffer{sizeof(Constants), D3D11_USAGE_DEFAULT, D3D11_BIND_CONSTANT_BUFFER};
    KOMA_HR(device_->CreateBuffer(&buffer, nullptr, &constants_));

    RECT r{};
    GetClientRect(window, &r);
    want_w_ = r.right > 0 ? u32(r.right) : 1;
    want_h_ = r.bottom > 0 ? u32(r.bottom) : 1;
    look_up_rates();
    refresh_ = {0, now_ns(), rates_.front().period_ps, rates_.front().mhz};
    nominal_ps_ = refresh_.period_ps;
    create_chain();
    look_around();
    draw({});
    present();
    take_change();
}

Screen::~Screen() {
    if (place_free_) CloseHandle(place_free_);
}

void Screen::create_chain() {
    DXGI_SWAP_CHAIN_DESC1 d{};
    d.Width = have_w_ = want_w_;
    d.Height = have_h_ = want_h_;
    d.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    d.SampleDesc = {1, 0};
    d.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    d.BufferCount = kQueue + 2;
    d.Scaling = DXGI_SCALING_NONE;
    d.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
    d.AlphaMode = DXGI_ALPHA_MODE_IGNORE;
    d.Flags = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
    ComPtr<IDXGISwapChain1> chain;
    KOMA_HR(factory_->CreateSwapChainForHwnd(device_.Get(), window_, &d, nullptr, nullptr, &chain));
    KOMA_HR(chain.As(&chain_));
    factory_->MakeWindowAssociation(window_, DXGI_MWA_NO_WINDOW_CHANGES | DXGI_MWA_NO_ALT_ENTER);
    KOMA_HR(chain_->SetMaximumFrameLatency(kQueue));
    place_free_ = chain_->GetFrameLatencyWaitableObject();
}

void Screen::set_size(u32 width, u32 height) {
    std::lock_guard lock(mutex_);
    want_w_ = width ? width : 1;
    want_h_ = height ? height : 1;
}

void Screen::size(u32& width, u32& height) const {
    std::lock_guard lock(mutex_);
    width = want_w_;
    height = want_h_;
}

Refresh Screen::refresh() const {
    std::lock_guard lock(mutex_);
    Refresh r = refresh_;
    /* Without reports for minutes or days the count goes on from a refresh close to now. */
    if (const i64 passed = (now_ns() - r.qpc_ns) / r.period_ps * 1000; passed > 50'000) {
        r.index += passed;
        r.qpc_ns += passed * r.period_ps / 1000;
    }
    return r;
}

void Screen::apply_size() {
    u32 w, h;
    size(w, h);
    if (w == have_w_ && h == have_h_) return;
    context_->ClearState();
    context_->Flush();
    KOMA_HR(chain_->ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT));
    have_w_ = w;
    have_h_ = h;
    keep_time(direct_, kUnknown);       /* it may have left full screen */
}

/* Exact rates as fractions; EnumDisplaySettings only knows whole numbers. */
void Screen::look_up_rates() {
    std::vector<Rate> found;
    UINT32 paths = 0, modes = 0;
    if (GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &paths, &modes) == ERROR_SUCCESS) {
        std::vector<DISPLAYCONFIG_PATH_INFO> p(paths);
        std::vector<DISPLAYCONFIG_MODE_INFO> m(modes);
        if (QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &paths, p.data(), &modes, m.data(), nullptr) == ERROR_SUCCESS) {
            for (UINT32 i = 0; i < paths; ++i) {
                const DISPLAYCONFIG_RATIONAL r = p[i].targetInfo.refreshRate;
                if (!r.Numerator || !r.Denominator) continue;
                DISPLAYCONFIG_SOURCE_DEVICE_NAME name{};
                name.header = {DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, sizeof name, p[i].sourceInfo.adapterId, p[i].sourceInfo.id};
                DisplayConfigGetDeviceInfo(&name.header);
                found.push_back({i64(double(r.Denominator) * 1e12 / r.Numerator + 0.5), u32(u64(r.Numerator) * 1000 / r.Denominator), name.viewGdiDeviceName});
            }
        }
    }
    if (found.empty()) found.push_back({16'666'666'667, 60'000, {}});
    std::sort(found.begin(), found.end(), [](const Rate& a, const Rate& b) { return a.mhz > b.mhz; });
    rates_ = std::move(found);
}

/* The window can come to another monitor and that to another rate. Asking costs a tenth of a millisecond. */
void Screen::look_around() {
    if (now_ns() - looked_ns_ < kSecond / 4) return;
    looked_ns_ = now_ns();
    look_up_rates();
    const HMONITOR now = MonitorFromWindow(window_, MONITOR_DEFAULTTONEAREST);
    if (now != monitor_ || !watch_ || !watch_->IsCurrent()) {
        ComPtr<IDXGIAdapter1> card;
        /* While Windows rearranges its monitors it may not know, and then the next look will tell. */
        if (SUCCEEDED(CreateDXGIFactory2(0, IID_PPV_ARGS(watch_.ReleaseAndGetAddressOf()))) && SUCCEEDED(watch_->EnumAdapterByLuid(luid_, IID_PPV_ARGS(&card)))) {
            const bool direct = !elsewhere() && drives(*card.Get(), now);
            if (direct != direct_) log(Level::Info, direct ? "the window is on a monitor of its card" : "the window is on a monitor of another chip");
            keep_time(direct, now == monitor_ ? path_ : kUnknown);
            monitor_ = now;
        }
    }
    MONITORINFOEXW about{};
    about.cbSize = sizeof about;
    GetMonitorInfoW(monitor_, &about);
    const auto rate = std::find_if(rates_.begin(), rates_.end(), [&](const Rate& r) { return r.device == about.szDevice; });
    if (rate != rates_.end()) use_rate(*rate);
    if (!keeps_time()) follow_composition();
}

void Screen::keep_time(bool direct, int path) {
    const bool kept = keeps_time();
    direct_ = direct;
    path_ = path;
    if (path == kUnknown) path_asked_ = now_ns();       /* what Windows says now may still be about how it was */
    if (keeps_time() == kept) return;
    std::lock_guard lock(mutex_);
    base_qpc_ = 0;
    change_ = std::max(change_, Change::Keeper);
}

/* Windows says when it composed last. */
void Screen::follow_composition() {
    DWM_TIMING_INFO t{};
    t.cbSize = sizeof t;
    if (FAILED(DwmGetCompositionTimingInfo(nullptr, &t)) || !t.qpcVBlank) return;
    std::lock_guard lock(mutex_);
    /* With several monitors it can be the clock of another one. */
    if (std::abs(double(ticks_to_ns(i64(t.qpcRefreshPeriod))) * 1000.0 / double(nominal_ps_) - 1.0) > 0.01) return;
    const i64 at = ticks_to_ns(i64(t.qpcVBlank));
    refresh_.index += std::llround(double(at - refresh_.qpc_ns) * 1000.0 / double(refresh_.period_ps));
    refresh_.qpc_ns = at;
}

void Screen::use_rate(const Rate& rate) {
    std::lock_guard lock(mutex_);
    if (rate.mhz == refresh_.mhz) return;
    nominal_ps_ = rate.period_ps;
    refresh_ = {refresh_.at_or_after(now_ns()), now_ns(), rate.period_ps, rate.mhz};
    base_qpc_ = 0;
    change_ = Change::Rate;
}

Screen::Change Screen::take_change() {
    std::lock_guard lock(mutex_);
    return std::exchange(change_, Change::None);
}

bool Screen::wait_place(HANDLE interrupt, DWORD timeout_ms) {
    const HANDLE handles[] = {interrupt, place_free_};
    return WaitForMultipleObjects(2, handles, FALSE, timeout_ms) == WAIT_OBJECT_0 + 1;
}

/* `part` of the window fills the target. */
void Screen::paint(const Drawing& d, ID3D11RenderTargetView* target, const RECT& part) {
    const LONG width = part.right - part.left, height = part.bottom - part.top;
    const LONG left = std::max(part.left, std::lround(d.box.x)), top = std::max(part.top, std::lround(d.box.y));
    const LONG right = std::min(part.right, std::lround(d.box.x + d.box.width)), bottom = std::min(part.bottom, std::lround(d.box.y + d.box.height));
    const bool something = d.picture && right > left && bottom > top;
    if (!something || left > part.left || top > part.top || right < part.right || bottom < part.bottom) {
        const float black[4] = {0, 0, 0, 1};
        context_->ClearRenderTargetView(target, black);
    }
    if (!something) return;
    /* Turning leads from the picture to the window, and a pixel of the window asks the other way round. */
    const Turn back = d.turn.inverse();
    double corner[3][2] = {{0, 0}, {1, 0}, {0, 1}};
    for (auto& c : corner) back.apply(c[0], c[1]);
    Constants k{};
    for (int i = 0; i < 2; ++i) {
        const double x = (corner[1][i] - corner[0][i]) / d.box.width, y = (corner[2][i] - corner[0][i]) / d.box.height;
        float* row = i ? k.down : k.across;
        row[0] = float(x);
        row[1] = float(y);
        row[2] = float(corner[0][i] + x * (part.left - d.box.x) + y * (part.top - d.box.y));
    }
    std::copy_n(&d.tone.rows[0][0], 12, &k.tone[0][0]);
    k.exponent = d.tone.plain ? 0.0f : d.tone.exponent;
    k.split = float(d.split - part.left);
    k.halves = d.paired ? 2.0f : 1.0f;
    k.inset = 0.5f / float(std::max(d.lines, 1u));
    context_->UpdateSubresource(constants_.Get(), 0, nullptr, &k, 0, 0);
    context_->OMSetRenderTargets(1, &target, nullptr);
    context_->RSSetState(raster_.Get());
    context_->IASetInputLayout(nullptr);
    context_->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    context_->VSSetShader(vertex_.Get(), nullptr, 0);
    context_->PSSetShader(pixel_.Get(), nullptr, 0);
    context_->PSSetConstantBuffers(0, 1, constants_.GetAddressOf());
    context_->PSSetSamplers(0, 1, sampler_.GetAddressOf());
    context_->PSSetShaderResources(0, 1, &d.picture);
    const D3D11_VIEWPORT v{0, 0, float(width), float(height), 0, 1};
    const D3D11_RECT inside{left - part.left, top - part.top, right - part.left, bottom - part.top};
    context_->RSSetViewports(1, &v);
    context_->RSSetScissorRects(1, &inside);
    context_->Draw(3, 0);
    ID3D11ShaderResourceView* none = nullptr;
    context_->PSSetShaderResources(0, 1, &none);
}

void Screen::draw(const Drawing& drawing) {
    apply_size();
    ComPtr<ID3D11Texture2D> back;
    KOMA_HR(chain_->GetBuffer(0, IID_PPV_ARGS(&back)));
    ComPtr<ID3D11RenderTargetView> target;
    KOMA_HR(device_->CreateRenderTargetView(back.Get(), nullptr, &target));
    paint(drawing, target.Get(), {0, 0, LONG(have_w_), LONG(have_h_)});
}

Pixels Screen::grab(const Drawing& drawing, const RECT& part) {
    Pixels out{u32(part.right - part.left), u32(part.bottom - part.top)};
    D3D11_TEXTURE2D_DESC d{};
    d.Width = out.width;
    d.Height = out.height;
    d.MipLevels = d.ArraySize = 1;
    d.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
    d.SampleDesc = {1, 0};
    d.BindFlags = D3D11_BIND_RENDER_TARGET;
    ComPtr<ID3D11Texture2D> texture, copy;
    ComPtr<ID3D11RenderTargetView> target;
    KOMA_HR(device_->CreateTexture2D(&d, nullptr, &texture));
    KOMA_HR(device_->CreateRenderTargetView(texture.Get(), nullptr, &target));
    paint(drawing, target.Get(), part);
    d.BindFlags = 0;
    d.Usage = D3D11_USAGE_STAGING;
    d.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    KOMA_HR(device_->CreateTexture2D(&d, nullptr, &copy));
    context_->CopyResource(copy.Get(), texture.Get());
    D3D11_MAPPED_SUBRESOURCE m{};
    KOMA_HR(context_->Map(copy.Get(), 0, D3D11_MAP_READ, 0, &m));
    const size_t line = size_t(out.width) * 4;
    out.rgba.resize(line * out.height);
    for (u32 y = 0; y < out.height; ++y) std::copy_n(static_cast<const u8*>(m.pData) + size_t(m.RowPitch) * y, line, out.rgba.data() + line * y);
    context_->Unmap(copy.Get(), 0);
    return out;
}

u32 Screen::present() {
    const HRESULT hr = chain_->Present(1, 0);
    if (hr == DXGI_STATUS_OCCLUDED) return 0;
    KOMA_HR(hr);
    UINT id = 0;
    chain_->GetLastPresentCount(&id);
    return id;
}

/* Whether Windows composes the window or gives its pictures straight to the monitor. */
void Screen::note_path() {
    if (now_ns() - path_asked_ < kSecond / 2) return;
    path_asked_ = now_ns();
    ComPtr<IDXGISwapChainMedia> media;
    DXGI_FRAME_STATISTICS_MEDIA s{};
    if (FAILED(chain_.As(&media)) || FAILED(media->GetFrameStatisticsMedia(&s)) || int(s.CompositionMode) == path_) return;
    keep_time(direct_, int(s.CompositionMode));
    /* The third one is what Windows says of a window that it has not shown yet. */
    static constexpr const char* ways[] = {"composed by Windows", "straight", "in no known way", "composition failed"};
    log(Level::Info, "pictures go to the monitor: %s", ways[std::clamp(path_, 0, 3)]);
}

std::optional<Shown> Screen::poll() {
    note_path();
    look_around();
    DXGI_FRAME_STATISTICS s{};
    if (FAILED(chain_->GetFrameStatistics(&s)) || s.SyncQPCTime.QuadPart == 0) return std::nullopt;
    const i64 qpc = ticks_to_ns(s.SyncQPCTime.QuadPart);
    if (now_ns() - qpc > 200 * kMs) return std::nullopt;   /* a frozen report */
    if (!keeps_time()) {
        /* The refreshes in it are those of the fastest monitor. */
        if (s.PresentCount == last_shown_) return std::nullopt;
        last_shown_ = s.PresentCount;
        const Refresh r = refresh();
        const i64 at = qpc - i64(s.SyncRefreshCount - s.PresentRefreshCount) * rates_.front().period_ps / 1000;
        return Shown{s.PresentCount, r.index + std::llround(double(at - r.qpc_ns) * 1000.0 / double(r.period_ps))};
    }
    i64 offset = 0;
    {
        std::lock_guard lock(mutex_);
        const i64 raw = i64(s.SyncRefreshCount);
        const bool restarted = base_qpc_ == 0 || raw < last_raw_;
        /* Numbers go on where the estimate was, so plans made before the first report stay valid. */
        if (restarted) raw_offset_ = refresh_.index + i64(std::llround(double(qpc - refresh_.qpc_ns) * 1000.0 / double(refresh_.period_ps))) - raw;
        last_raw_ = raw;
        offset = raw_offset_;
        const i64 index = raw + offset;
        if (restarted) {
            base_index_ = index;
            base_qpc_ = qpc;
            refresh_.period_ps = nominal_ps_;
        } else if (index - base_index_ > 1000) {
            const i64 measured = i64(double(qpc - base_qpc_) * 1000.0 / double(index - base_index_));
            if (std::abs(double(measured) / double(nominal_ps_) - 1.0) < 0.005) {
                refresh_.period_ps = measured;
            } else {
                base_index_ = index;
                base_qpc_ = qpc;
            }
        }
        refresh_.index = index;
        refresh_.qpc_ns = qpc;
    }
    if (s.PresentCount == last_shown_) return std::nullopt;
    last_report_ns_ = now_ns();
    last_shown_ = s.PresentCount;
    return Shown{s.PresentCount, i64(s.PresentRefreshCount) + offset};
}

}  // namespace koma
