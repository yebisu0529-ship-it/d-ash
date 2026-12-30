// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#include "util.h"

#include <avrt.h>

#include <mutex>

namespace koma {

namespace {
std::mutex log_mutex;
void* log_ctx = nullptr;
void (*log_sink)(void*, i32, const char*) = nullptr;
}  // namespace

void send_log_to(void* ctx, void (*sink)(void*, i32, const char*)) {
    std::lock_guard lock(log_mutex);
    log_ctx = ctx;
    log_sink = sink;
}

static std::string format_text(const char* format, va_list args) {
    char line[1024];
    std::vsnprintf(line, sizeof line, format, args);
    return line;
}

void log(Level level, const char* format, ...) {
    va_list args;
    va_start(args, format);
    const std::string line = format_text(format, args);
    va_end(args);
    std::lock_guard lock(log_mutex);
    if (log_sink) log_sink(log_ctx, static_cast<i32>(level), line.c_str());
}

void fail(const char* format, ...) {
    va_list args;
    va_start(args, format);
    std::string line = format_text(format, args);
    va_end(args);
    throw Error(std::move(line));
}

std::wstring widen(const std::string& utf8) {
    const int n = MultiByteToWideChar(CP_UTF8, 0, utf8.data(), int(utf8.size()), nullptr, 0);
    std::wstring out(size_t(n), L'\0');
    MultiByteToWideChar(CP_UTF8, 0, utf8.data(), int(utf8.size()), out.data(), n);
    return out;
}

std::string narrow(const wchar_t* text) {
    const int n = WideCharToMultiByte(CP_UTF8, 0, text, -1, nullptr, 0, nullptr, nullptr);
    if (n <= 1) return {};
    std::string out(size_t(n) - 1, '\0');
    WideCharToMultiByte(CP_UTF8, 0, text, -1, out.data(), n, nullptr, nullptr);
    return out;
}

void Worker::start(const wchar_t* name, std::function<void()> body, std::function<void(const char*)> on_error) {
    join();
    thread_ = std::thread([name, body = std::move(body), on_error = std::move(on_error)] {
        SetThreadDescription(GetCurrentThread(), name);
        try {
            body();
        } catch (const std::exception& e) {
            log(Level::Error, "%s: %s", narrow(name).c_str(), e.what());
            if (on_error) on_error(e.what());
        }
    });
}

RealtimeThread::RealtimeThread(const wchar_t* task) {
    DWORD index = 0;
    handle_ = AvSetMmThreadCharacteristicsW(task, &index);
    if (handle_) AvSetMmThreadPriority(handle_, AVRT_PRIORITY_HIGH);
}

RealtimeThread::~RealtimeThread() {
    if (handle_) AvRevertMmThreadCharacteristics(handle_);
}

PreciseTimer::PreciseTimer() {
    timer_ = CreateWaitableTimerExW(nullptr, nullptr, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS);
    if (!timer_) fail("no high-resolution timer (%lu)", GetLastError());
}

PreciseTimer::~PreciseTimer() { CloseHandle(timer_); }

bool PreciseTimer::wait_until(i64 qpc_ns, HANDLE interrupt) const {
    for (;;) {
        const i64 left = qpc_ns - now_ns();
        if (left <= 0) return true;
        LARGE_INTEGER due;
        due.QuadPart = -(left / 100 > 0 ? left / 100 : 1);
        SetWaitableTimerEx(timer_, &due, 0, nullptr, nullptr, nullptr, 0);
        const HANDLE handles[] = {timer_, interrupt};
        if (WaitForMultipleObjects(interrupt ? 2 : 1, handles, FALSE, INFINITE) == WAIT_OBJECT_0 + 1) return false;
    }
}

}  // namespace koma
