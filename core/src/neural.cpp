// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "neural.h"

#include <d3d12.h>
#include <dxgi1_6.h>
#include <wrl/client.h>

#include <nvOpticalFlowCuda.h>
#include <nvsdk_ngx.h>
#include <nvsdk_ngx_defs.h>
#include <nvsdk_ngx_defs_dlssnr.h>
#include <nvsdk_ngx_params.h>

#include <algorithm>
#include <cstring>

#include "screen.h"

namespace koma {

namespace {

/* Names this program to NGX. */
constexpr char kProject[] = "5d7f3a52-6b0e-4c57-9f5e-2f3b8f0f4b1d";

void ngx_check(NVSDK_NGX_Result r, const char* what) {
    const auto code = static_cast<unsigned>(r);
    if ((code & 0xFFF00000u) == static_cast<unsigned>(NVSDK_NGX_Result_Fail)) fail("DLSS 5: 0x%08x in %s", code, what);
}

void NVSDK_CONV ngx_log(const char*, NVSDK_NGX_Logging_Level, NVSDK_NGX_Feature) {}

/* The optical flow unit of the card: how far every 4x4 block moved since the picture before. */
class Motion {
public:
    Motion(const Card& card, u32 width, u32 height, CUstream stream) : card_(card) {
        const HMODULE m = LoadLibraryExW(L"nvofapi64.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
        const auto create = m ? reinterpret_cast<decltype(&NvOFAPICreateInstanceCuda)>(GetProcAddress(m, "NvOFAPICreateInstanceCuda")) : nullptr;
        if (!create) fail("no optical flow in this driver");
        check(create(NV_OF_API_VERSION, &api_), "interface");
        check(api_.nvCreateOpticalFlowCuda(card.context(), &flow_), "session");
        NV_OF_INIT_PARAMS p{};
        p.width = width;
        p.height = height;
        p.outGridSize = NV_OF_OUTPUT_VECTOR_GRID_SIZE_4;
        p.mode = NV_OF_MODE_OPTICALFLOW;
        p.perfLevel = NV_OF_PERF_LEVEL_FAST;
        check(api_.nvOFInit(flow_, &p), "init");
        check(api_.nvOFSetIOCudaStreams(flow_, stream, stream), "streams");
        for (auto& b : input_) make(b, width, height, NV_OF_BUFFER_USAGE_INPUT, NV_OF_BUFFER_FORMAT_ABGR8);
        make(output_, (width + 3) / 4, (height + 3) / 4, NV_OF_BUFFER_USAGE_OUTPUT, NV_OF_BUFFER_FORMAT_SHORT2);
    }
    ~Motion() {
        for (auto& b : input_)
            if (b.handle) api_.nvOFDestroyGPUBufferCuda(b.handle);
        if (output_.handle) api_.nvOFDestroyGPUBufferCuda(output_.handle);
        if (flow_) api_.nvOFDestroy(flow_);
    }
    Motion(const Motion&) = delete;
    Motion& operator=(const Motion&) = delete;

    /* Takes the next picture and writes its motion against the one before. */
    void run(const Image& in, bool first, CUsurfObject out, CUstream stream) {
        Buffer &now = input_[turn_], &before = input_[turn_ ^ 1];
        turn_ ^= 1;
        copy_image(in, now.data, now.pitch, stream);
        if (!first) {
            NV_OF_EXECUTE_INPUT_PARAMS i{};
            i.inputFrame = now.handle;
            i.referenceFrame = before.handle;
            i.disableTemporalHints = NV_OF_FALSE;
            NV_OF_EXECUTE_OUTPUT_PARAMS o{};
            o.outputBuffer = output_.handle;
            check(api_.nvOFExecute(flow_, &i, &o), "run");
        }
        card_.flow_to_motion(first ? 0 : output_.data, output_.pitch, out, in.width, in.height, stream);
    }

private:
    struct Buffer {
        NvOFGPUBufferHandle handle = nullptr;
        CUdeviceptr data = 0;
        size_t pitch = 0;
    };
    static void check(NV_OF_STATUS s, const char* what) {
        if (s != NV_OF_SUCCESS) fail("optical flow %s: %d", what, int(s));
    }
    void make(Buffer& b, u32 w, u32 h, NV_OF_BUFFER_USAGE usage, NV_OF_BUFFER_FORMAT format) {
        NV_OF_BUFFER_DESCRIPTOR d{};
        d.width = w;
        d.height = h;
        d.bufferUsage = usage;
        d.bufferFormat = format;
        check(api_.nvOFCreateGPUBufferCuda(flow_, &d, NV_OF_CUDA_BUFFER_TYPE_CUDEVICEPTR, &b.handle), "buffer");
        b.data = api_.nvOFGPUBufferGetCUdeviceptr(b.handle);
        NV_OF_CUDA_BUFFER_STRIDE_INFO s{};
        check(api_.nvOFGPUBufferGetStrideInfo(b.handle, &s), "stride");
        b.pitch = s.strideInfo[0].strideXInBytes;
    }

    const Card& card_;
    NV_OF_CUDA_API_FUNCTION_LIST api_{};
    NvOFHandle flow_ = nullptr;
    std::array<Buffer, 2> input_{};
    Buffer output_{};
    size_t turn_ = 0;
};

}  // namespace

/* The Direct3D 12 side of the card, with NGX started on it. */
struct NeuralRendering::Runtime {
    struct Batch {
        ComPtr<ID3D12CommandAllocator> allocator;
        u64 done = 0;
    };

    const Card& card;
    ComPtr<ID3D12Device> device;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12GraphicsCommandList> list;
    ComPtr<ID3D12Fence> fence;
    CUexternalSemaphore semaphore = nullptr;
    u64 value = 0;                  /* the newest one that somebody was told to signal */
    std::array<Batch, 3> batches;
    size_t turn = 0;
    NVSDK_NGX_Parameter* params = nullptr;
    bool started = false;

    explicit Runtime(const Card& c) : card(c) {}
    /* When this fails half way, the destructor ends what has begun, because the constructor above has done its part. */
    Runtime(const std::string& dir, const Card& c) : Runtime(c) {
        ComPtr<IDXGIFactory4> factory;
        ComPtr<IDXGIAdapter1> adapter;
        KOMA_HR(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)));
        KOMA_HR(factory->EnumAdapterByLuid(card.luid(), IID_PPV_ARGS(&adapter)));
        KOMA_HR(D3D12CreateDevice(adapter.Get(), D3D_FEATURE_LEVEL_12_0, IID_PPV_ARGS(&device)));
        D3D12_COMMAND_QUEUE_DESC q{};
        q.Type = D3D12_COMMAND_LIST_TYPE_DIRECT;
        q.Priority = D3D12_COMMAND_QUEUE_PRIORITY_HIGH;
        KOMA_HR(device->CreateCommandQueue(&q, IID_PPV_ARGS(&queue)));
        for (Batch& b : batches) KOMA_HR(device->CreateCommandAllocator(q.Type, IID_PPV_ARGS(&b.allocator)));
        KOMA_HR(device->CreateCommandList(0, q.Type, batches[0].allocator.Get(), nullptr, IID_PPV_ARGS(&list)));
        KOMA_HR(device->CreateFence(0, D3D12_FENCE_FLAG_SHARED, IID_PPV_ARGS(&fence)));
        share_fence();

        const std::wstring folder = widen(dir);
        const wchar_t* folders[] = {folder.c_str()};
        wchar_t data[MAX_PATH] = {};
        GetTempPathW(MAX_PATH, data);
        NVSDK_NGX_FeatureCommonInfo info{};
        info.PathListInfo.Path = folders;
        info.PathListInfo.Length = 1;
        info.LoggingInfo.LoggingCallback = ngx_log;
        info.LoggingInfo.MinimumLoggingLevel = NVSDK_NGX_LOGGING_LEVEL_OFF;
        info.LoggingInfo.DisableOtherLoggingSinks = true;
        ngx_check(NVSDK_NGX_D3D12_Init_with_ProjectID(kProject, NVSDK_NGX_ENGINE_TYPE_CUSTOM, "0.1", data, device.Get(), &info), "start");
        started = true;
        ngx_check(NVSDK_NGX_D3D12_GetCapabilityParameters(&params), "capabilities");
        int available = 0, outdated = 0;
        params->Get(NVSDK_NGX_Parameter_DLSSNR_Available, &available);
        params->Get(NVSDK_NGX_Parameter_DLSSNR_NeedsUpdatedDriver, &outdated);
        if (outdated) fail("DLSS 5 needs a newer driver");
        if (!available) fail("DLSS 5 is not available on this card");
    }

    ~Runtime() {
        wait_idle();
        if (params) NVSDK_NGX_D3D12_DestroyParameters(params);
        if (started) NVSDK_NGX_D3D12_Shutdown1(device.Get());
        if (semaphore) cuDestroyExternalSemaphore(semaphore);
    }

    void wait_idle() const {
        if (fence && !reached(*fence.Get(), value)) log(Level::Error, "DLSS 5: the card does not finish its work");
    }

    void share_fence() {
        HANDLE handle = nullptr;
        KOMA_HR(device->CreateSharedHandle(fence.Get(), nullptr, GENERIC_ALL, nullptr, &handle));
        CUDA_EXTERNAL_SEMAPHORE_HANDLE_DESC d{};
        d.type = CU_EXTERNAL_SEMAPHORE_HANDLE_TYPE_D3D12_FENCE;
        d.handle.win32.handle = handle;
        const CUresult r = cuImportExternalSemaphore(&semaphore, &d);
        CloseHandle(handle);
        KOMA_CUDA(r);
    }

    /* Sends the recorded commands and opens the list for the next ones. */
    void execute() {
        KOMA_HR(list->Close());
        ID3D12CommandList* const lists[] = {list.Get()};
        queue->ExecuteCommandLists(1, lists);
        KOMA_HR(queue->Signal(fence.Get(), value + 1));
        batches[turn].done = ++value;
        turn = (turn + 1) % batches.size();
        Batch& next = batches[turn];
        if (!reached(*fence.Get(), next.done)) fail("DLSS 5: the card does not finish its work");
        KOMA_HR(next.allocator->Reset());
        KOMA_HR(list->Reset(next.allocator.Get(), nullptr));
    }
};

/* The network for one picture size, with its inputs and outputs. */
struct NeuralRendering::Network {
    /* A texture both Direct3D 12 and CUDA can use. */
    struct Shared {
        ComPtr<ID3D12Resource> resource;
        CUexternalMemory memory = nullptr;
        CUmipmappedArray levels = nullptr;
        CUsurfObject surface = 0;
        ~Shared() {
            if (surface) cuSurfObjectDestroy(surface);
            if (levels) cuMipmappedArrayDestroy(levels);
            if (memory) cuDestroyExternalMemory(memory);
        }
    };

    Runtime& run;
    const u32 width, height;
    NVSDK_NGX_Handle* feature = nullptr;
    Shared color, output, motion, depth, mask;
    Motion flow;

    Network(Runtime& r, u32 w, u32 h, CUstream stream) : run(r), width(w), height(h), flow(r.card, w, h, stream) {
        make(color, DXGI_FORMAT_R16G16B16A16_FLOAT, CU_AD_FORMAT_HALF, 4);
        make(output, DXGI_FORMAT_R16G16B16A16_FLOAT, CU_AD_FORMAT_HALF, 4);
        make(motion, DXGI_FORMAT_R16G16_FLOAT, CU_AD_FORMAT_HALF, 2);
        make(depth, DXGI_FORMAT_R32_FLOAT, CU_AD_FORMAT_FLOAT, 1);
        make(mask, DXGI_FORMAT_R8G8B8A8_UNORM, CU_AD_FORMAT_UNSIGNED_INT8, 4);
        fill(depth, 0x3f000000u);
        fill(mask, 0xffffffffu);
        KOMA_CUDA(cuCtxSynchronize());      /* a copy from host memory returns before it has arrived */
        NVSDK_NGX_Parameter* const p = run.params;
        p->Set(NVSDK_NGX_Parameter_CreationNodeMask, 1u);
        p->Set(NVSDK_NGX_Parameter_VisibilityNodeMask, 1u);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_Width, width);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_Height, height);
        /* B is the light network NVIDIA uses in RTX Remix. */
        p->Set(NVSDK_NGX_Parameter_DLSSNR_Hint_Render_Preset, int(NVSDK_NGX_DLSSNR_Hint_Render_Preset_B));
        ngx_check(NVSDK_NGX_D3D12_CreateFeature(run.list.Get(), NVSDK_NGX_Feature_DLSSNR, p, &feature), "create");
        run.execute();
        run.wait_idle();
    }

    ~Network() {
        run.wait_idle();
        if (feature) NVSDK_NGX_D3D12_ReleaseFeature(feature);
    }

    void make(Shared& s, DXGI_FORMAT format, CUarray_format element, u32 channels) const {
        const D3D12_HEAP_PROPERTIES heap{D3D12_HEAP_TYPE_DEFAULT};
        D3D12_RESOURCE_DESC d{};
        d.Dimension = D3D12_RESOURCE_DIMENSION_TEXTURE2D;
        d.Width = width;
        d.Height = height;
        d.DepthOrArraySize = d.MipLevels = 1;
        d.Format = format;
        d.SampleDesc = {1, 0};
        d.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        KOMA_HR(run.device->CreateCommittedResource(&heap, D3D12_HEAP_FLAG_SHARED, &d, D3D12_RESOURCE_STATE_COMMON, nullptr,
                                                    IID_PPV_ARGS(&s.resource)));
        HANDLE handle = nullptr;
        KOMA_HR(run.device->CreateSharedHandle(s.resource.Get(), nullptr, GENERIC_ALL, nullptr, &handle));
        CUDA_EXTERNAL_MEMORY_HANDLE_DESC m{};
        m.type = CU_EXTERNAL_MEMORY_HANDLE_TYPE_D3D12_RESOURCE;
        m.handle.win32.handle = handle;
        m.size = run.device->GetResourceAllocationInfo(0, 1, &d).SizeInBytes;
        m.flags = CUDA_EXTERNAL_MEMORY_DEDICATED;
        const CUresult r = cuImportExternalMemory(&s.memory, &m);
        CloseHandle(handle);
        KOMA_CUDA(r);
        CUDA_EXTERNAL_MEMORY_MIPMAPPED_ARRAY_DESC a{};
        a.arrayDesc.Width = width;
        a.arrayDesc.Height = height;
        a.arrayDesc.Format = element;
        a.arrayDesc.NumChannels = channels;
        a.arrayDesc.Flags = CUDA_ARRAY3D_SURFACE_LDST;
        a.numLevels = 1;
        KOMA_CUDA(cuExternalMemoryGetMappedMipmappedArray(&s.levels, s.memory, &a));
        CUDA_RESOURCE_DESC v{};
        v.resType = CU_RESOURCE_TYPE_ARRAY;
        KOMA_CUDA(cuMipmappedArrayGetLevel(&v.res.array.hArray, s.levels, 0));
        KOMA_CUDA(cuSurfObjectCreate(&s.surface, &v));
    }

    /* Constant content for an input that a video cannot provide. */
    void fill(const Shared& s, u32 texel) const {
        std::vector<u32> pixels(size_t(width) * height, texel);
        CUDA_MEMCPY2D c{};
        c.srcMemoryType = CU_MEMORYTYPE_HOST;
        c.srcHost = pixels.data();
        c.srcPitch = c.WidthInBytes = size_t(width) * 4;
        c.dstMemoryType = CU_MEMORYTYPE_ARRAY;
        KOMA_CUDA(cuMipmappedArrayGetLevel(&c.dstArray, s.levels, 0));
        c.Height = height;
        KOMA_CUDA(cuMemcpy2D(&c));
    }

    void transition(D3D12_RESOURCE_STATES in, D3D12_RESOURCE_STATES out, bool back) const {
        std::array<D3D12_RESOURCE_BARRIER, 5> b{};
        ID3D12Resource* const r[] = {color.resource.Get(), motion.resource.Get(), depth.resource.Get(), mask.resource.Get(),
                                     output.resource.Get()};
        for (size_t i = 0; i < b.size(); ++i) {
            const D3D12_RESOURCE_STATES used = i < 4 ? in : out;
            b[i].Transition = {r[i], 0, back ? used : D3D12_RESOURCE_STATE_COMMON, back ? D3D12_RESOURCE_STATE_COMMON : used};
        }
        run.list->ResourceBarrier(UINT(b.size()), b.data());
    }

    void evaluate(float strength, bool reset) const {
        NVSDK_NGX_Parameter* const p = run.params;
        const auto resource = [&](const char* name, const Shared& s) {
            p->Set((std::string("DLSSNR.") + name).c_str(), s.resource.Get());
            const std::string rect = std::string("DLSSNR.") + name + "Subrect";
            p->Set((rect + "BaseX").c_str(), 0u);
            p->Set((rect + "BaseY").c_str(), 0u);
            p->Set((rect + "Width").c_str(), width);
            p->Set((rect + "Height").c_str(), height);
        };
        resource("Color", color);
        resource("Output", output);
        resource("Depth", depth);
        resource("MVec", motion);
        resource("ControlMask", mask);
        /* Up to 0.7 the effect fades in with NVIDIA's own proportions, above it the changes themselves grow. */
        const float more = std::clamp((strength - 0.7f) / 0.3f, 0.0f, 1.0f);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_Intensity, std::min(strength / 0.7f, 1.0f));
        p->Set(NVSDK_NGX_Parameter_DLSSNR_LocalToneStrength, 0.3f + 0.3f * more);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_LocalStructureStrength, 0.7f + 0.3f * more);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_SkinStructureStrength, 0.5f + 0.3f * more);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_UseAutoMask, 1);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_MaskBlendMode, int(NVSDK_NGX_DLSSNR_Mask_Blend_Mode_Min));
        p->Set(NVSDK_NGX_Parameter_DLSSNR_Style, 0);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_Enabled, 1);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_Reset, reset ? 1 : 0);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_DepthInverted, 0);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_MVecScaleX, 1.0f);
        p->Set(NVSDK_NGX_Parameter_DLSSNR_MVecScaleY, 1.0f);
        p->Set(NVSDK_NGX_Parameter_Jitter_Offset_X, 0.0f);
        p->Set(NVSDK_NGX_Parameter_Jitter_Offset_Y, 0.0f);
        transition(D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, false);
        ngx_check(NVSDK_NGX_D3D12_EvaluateFeature(run.list.Get(), feature, p, nullptr), "evaluate");
        transition(D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, true);
    }
};

NeuralRendering::NeuralRendering(const std::string& dir, const Card& card, CUstream stream) : stream_(stream) {
    const Card::Use use(card);
    runtime_ = std::make_unique<Runtime>(dir, card);
}

NeuralRendering::~NeuralRendering() {
    const Card::Use use(runtime_->card);
    network_.reset();
    runtime_.reset();
}

void NeuralRendering::run(const Image& in, const Image& out, float strength, bool reset) {
    Runtime& r = *runtime_;
    const CUstream stream = stream_;
    if (!network_ || !in.is(network_->width, network_->height)) {
        const i64 begin = now_ns();
        KOMA_CUDA(cuStreamSynchronize(stream));
        network_.reset();
        network_ = std::make_unique<Network>(r, in.width, in.height, stream);
        log(Level::Info, "DLSS 5 set up for %ux%u in %.0f ms", in.width, in.height, double(now_ns() - begin) / 1e6);
        reset = true;
    }
    Network& n = *network_;
    n.flow.run(in, reset, n.motion.surface, stream);
    r.card.to_half(in, n.color.surface, stream);
    CUDA_EXTERNAL_SEMAPHORE_SIGNAL_PARAMS signal{};
    signal.params.fence.value = r.value + 1;
    KOMA_CUDA(cuSignalExternalSemaphoresAsync(&r.semaphore, &signal, 1, stream));
    KOMA_HR(r.queue->Wait(r.fence.Get(), ++r.value));
    n.evaluate(strength, reset);
    r.execute();
    CUDA_EXTERNAL_SEMAPHORE_WAIT_PARAMS wait{};
    wait.params.fence.value = r.value;
    KOMA_CUDA(cuWaitExternalSemaphoresAsync(&r.semaphore, &wait, 1, stream));
    r.card.from_half(n.output.surface, out, stream);
}

}  // namespace koma
