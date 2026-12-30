// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "effects.h"

#include <optional>

namespace koma {

namespace {

constexpr i64 kLongestCompile = 180 * kSecond;

/* What the driver has compiled is of use for this driver, this library and this card. Empty without the library. */
std::wstring compiled_for(const Card& card, const std::string& runtime_dir) {
    u64 hash = 0xcbf29ce484222325;
    const auto add = [&](const void* data, size_t bytes) {
        for (size_t i = 0; i < bytes; ++i) hash = (hash ^ static_cast<const u8*>(data)[i]) * 0x100000001b3;
    };
    wchar_t windows[MAX_PATH] = {};
    GetSystemDirectoryW(windows, MAX_PATH);
    for (const std::wstring& file : {windows + std::wstring(L"\\nvcuda.dll"), widen(runtime_dir) + L"\\nvngx_vsr.dll"}) {
        WIN32_FILE_ATTRIBUTE_DATA about{};
        if (!GetFileAttributesExW(file.c_str(), GetFileExInfoStandard, &about)) return {};
        add(&about.ftLastWriteTime, sizeof about.ftLastWriteTime);
        add(&about.nFileSizeLow, sizeof about.nFileSizeLow);
    }
    CUuuid id{};
    cuDeviceGetUuid(&id, card.device());
    add(&id, sizeof id);
    wchar_t text[24];
    swprintf_s(text, L"%016llx", hash);
    return text;
}

/* `koma_export.exe` beside the file that this code is in. */
std::wstring helper() {
    HMODULE self = nullptr;
    GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, reinterpret_cast<LPCWSTR>(&helper), &self);
    wchar_t path[1024] = {};
    GetModuleFileNameW(self, path, DWORD(std::size(path)));
    const std::wstring file = path;
    return file.substr(0, file.find_last_of(L"\\/")) + L"\\koma_export.exe";
}

/* Runs a program that nobody sees, until it ends or `stop` is set, and returns its exit code. It never outlives this process. */
std::optional<DWORD> run_unseen(const std::wstring& program, std::wstring command, const std::atomic<bool>& stop) {
    STARTUPINFOW how{};
    how.cb = sizeof how;
    PROCESS_INFORMATION it{};
    if (!CreateProcessW(program.c_str(), command.data(), nullptr, nullptr, FALSE, CREATE_NO_WINDOW | CREATE_SUSPENDED, nullptr, nullptr, &how, &it)) return std::nullopt;
    const HANDLE job = CreateJobObjectW(nullptr, nullptr);
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION limit{};
    /* What NVIDIA's runtime starts by itself goes its own way. */
    limit.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
    SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limit, sizeof limit);
    AssignProcessToJobObject(job, it.hProcess);
    ResumeThread(it.hThread);
    const i64 begin = now_ns();
    while (WaitForSingleObject(it.hProcess, 30) == WAIT_TIMEOUT)
        if (stop || now_ns() - begin > kLongestCompile) TerminateProcess(it.hProcess, ERROR_CANCELLED);
    DWORD code = 0;
    GetExitCodeProcess(it.hProcess, &code);
    CloseHandle(it.hThread);
    CloseHandle(it.hProcess);
    CloseHandle(job);
    return code;
}

}  // namespace

Effects::Effects(const VfxLibrary& library, std::string runtime_dir, const Card& card, CUstream stream, CUstream decoding,
                 std::function<void()> on_change)
    : library_(library), runtime_dir_(std::move(runtime_dir)), card_(card), stream_(stream), decoding_(decoding), on_change_(std::move(on_change)) {
    worker_.start(L"koma effects", [this] { loop(); });
}

Effects::~Effects() {
    {
        std::lock_guard lock(mutex_);
        stop_ = true;
    }
    wake_.notify_one();
    worker_.join();
    const Card::Use use(card_);
    neural.effect_.reset();
    upscale.effect_.reset();
    smooth.effect_.reset();
}

void Effects::forgive() {
    const auto again = [](auto& slot) {
        using State = typename std::remove_reference_t<decltype(slot)>::State;
        if (slot.state_ == State::Failed) slot.state_ = slot.effect_ ? State::Ready : State::Unasked;
    };
    again(smooth);
    again(upscale);
    again(neural);
}

bool Effects::starting() const {
    const auto is = [](const auto& slot) {
        using State = typename std::remove_reference_t<decltype(slot)>::State;
        const State now = slot.state_;
        return now == State::Asked || now == State::Expected;
    };
    return is(smooth) || is(upscale) || is(neural);
}

template <class T, class Make>
bool Effects::start(Slot<T>& slot, bool only_asked, const char* name, Make make) {
    using State = typename Slot<T>::State;
    {
        std::lock_guard lock(mutex_);
        if (slot.state_ != State::Asked && (only_asked || slot.state_ != State::Expected)) return false;
        slot.state_ = State::Asked;
    }
    const i64 begin = now_ns();
    try {
        slot.effect_ = make();
        slot.state_ = State::Ready;
        log(Level::Info, "%s ready after %.0f ms", name, double(now_ns() - begin) / 1e6);
    } catch (const std::exception& e) {
        slot.state_ = State::Failed;
        if (!stop_) log(Level::Error, "%s: %s", name, e.what());
    }
    /* While the film rests nobody asks for the effect, but the figures should not say that it is still starting. */
    KomaStage waiting = KOMA_STAGE_LOADING;
    slot.stage_.compare_exchange_strong(waiting, slot.effect_ ? KOMA_STAGE_ACTIVE : KOMA_STAGE_UNAVAILABLE);
    on_change_();
    return true;
}

/* When super resolution starts for the first time, NVIDIA's driver compiles it for the card. That takes up to half a minute,
   and nothing else of the same process gets to the card meanwhile, so the film would stand still. Another process starts it
   before, and after that the driver has the code in its folder. A mark there says so. */
void Effects::compile_elsewhere() const {
    wchar_t folder[MAX_PATH] = {};
    const DWORD length = GetEnvironmentVariableW(L"CUDA_CACHE_PATH", folder, MAX_PATH);
    if (!length || length >= MAX_PATH) return;
    const std::wstring what = compiled_for(card_, runtime_dir_), mark = folder + std::wstring(L"\\super-resolution-") + what;
    if (what.empty() || GetFileAttributesW(mark.c_str()) != INVALID_FILE_ATTRIBUTES) return;
    const std::wstring program = helper();
    const i64 begin = now_ns();
    log(Level::Info, "super resolution is being compiled for this card, which happens once");
    const auto code = run_unseen(program, L"\"" + program + L"\" --prepare " + std::to_wstring(card_.ordinal()) + L" \"" + widen(runtime_dir_) + L"\"", stop_);
    if (stop_) return;
    if (code != 0u) return log(Level::Warning, "that failed (%lu), so it will happen while films play", code ? *code : GetLastError());
    CloseHandle(CreateFileW(mark.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr));
    log(Level::Info, "compiled after %.0f ms", double(now_ns() - begin) / 1e6);
}

/* The quickest first; one after the other, because NVIDIA's runtime starts them all. */
bool Effects::start_one(bool only_asked) {
    return start(smooth, only_asked, "frame generation", [&] { return std::make_unique<FrameGeneration>(library_, card_, stream_); }) ||
           start(neural, only_asked, "DLSS 5", [&] { return std::make_unique<NeuralRendering>(runtime_dir_, card_, decoding_); }) ||
           start(upscale, only_asked, "super resolution", [&] {
               compile_elsewhere();
               if (stop_) fail("nobody waits for it any more");
               return std::make_unique<SuperResolution>(library_, card_, stream_);
           });
}

void Effects::loop() {
    const Card::Use use(card_);
    for (;;) {
        while (!stop_ && (start_one(true) || start_one(false))) {}
        std::unique_lock lock(mutex_);
        const auto due = [](const auto& slot) {
            using State = typename std::remove_reference_t<decltype(slot)>::State;
            return slot.state_ == State::Expected || slot.state_ == State::Asked;
        };
        wake_.wait(lock, [&] { return stop_ || due(smooth) || due(upscale) || due(neural); });
        if (stop_) return;
    }
}

}  // namespace koma
