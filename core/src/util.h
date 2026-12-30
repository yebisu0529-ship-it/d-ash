// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <atomic>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <functional>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>

namespace koma {

using i64 = std::int64_t;
using u64 = std::uint64_t;
using i32 = std::int32_t;
using u32 = std::uint32_t;
using u8 = std::uint8_t;

inline constexpr i64 kMs = 1'000'000;
inline constexpr i64 kSecond = 1'000'000'000;

inline i64 ticks_to_ns(i64 ticks) {
    static const i64 freq = [] {
        LARGE_INTEGER f;
        QueryPerformanceFrequency(&f);
        return i64(f.QuadPart);
    }();
    return ticks / freq * kSecond + ticks % freq * kSecond / freq;
}

inline i64 now_ns() {
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return ticks_to_ns(t.QuadPart);
}

enum class Level : i32 { Error = 0, Warning = 1, Info = 2 };

/* The host decides where lines go. After a call with null nothing is sent any more, also not by other threads. */
void send_log_to(void* ctx, void (*sink)(void*, i32, const char*));
void log(Level level, const char* format, ...);

struct Error : std::runtime_error {
    using std::runtime_error::runtime_error;
};
[[noreturn]] void fail(const char* format, ...);

/* As much of a text as fits into a field of the interface, without half a letter at the end. */
template <size_t N>
void put_text(char (&out)[N], const std::string& text) {
    size_t n = text.size() < N ? text.size() : N - 1;
    if (n < text.size())
        while (n > 0 && (static_cast<unsigned char>(text[n]) & 0xC0) == 0x80) --n;
    for (size_t i = 0; i < N; ++i) out[i] = i < n ? text[i] : '\0';
}

std::wstring widen(const std::string& utf8);
std::string narrow(const wchar_t* text);

/* Exponential mean for the figures on the stats panel. */
class Mean {
public:
    void add(float x) {
        const float old = value_.load(std::memory_order_relaxed);
        value_.store(old == 0.0f ? x : old + (x - old) * 0.05f, std::memory_order_relaxed);
    }
    void clear() { value_.store(0.0f, std::memory_order_relaxed); }
    float get() const { return value_.load(std::memory_order_relaxed); }

private:
    std::atomic<float> value_{0.0f};
};

/* A thread that names itself and turns an escaped exception into a log line plus a callback. */
class Worker {
public:
    Worker() = default;
    ~Worker() { join(); }
    void start(const wchar_t* name, std::function<void()> body, std::function<void(const char*)> on_error = {});
    void join() {
        if (thread_.joinable()) thread_.join();
    }

private:
    std::thread thread_;
};

/* Runs something when a scope ends, however that comes about. */
template <class F>
struct Finally {
    F run;
    ~Finally() { run(); }
};
template <class F>
Finally(F) -> Finally<F>;

/* Raises the calling thread to the multimedia class for the lifetime of the object. */
class RealtimeThread {
public:
    explicit RealtimeThread(const wchar_t* task);
    ~RealtimeThread();
    RealtimeThread(const RealtimeThread&) = delete;
    RealtimeThread& operator=(const RealtimeThread&) = delete;

private:
    HANDLE handle_ = nullptr;
};

/* Sleeps to an absolute QPC time with sub-millisecond accuracy, or until the event is set. */
class PreciseTimer {
public:
    PreciseTimer();
    ~PreciseTimer();
    PreciseTimer(const PreciseTimer&) = delete;
    PreciseTimer& operator=(const PreciseTimer&) = delete;
    /* Returns false when `interrupt` ended the wait early. */
    bool wait_until(i64 qpc_ns, HANDLE interrupt) const;

private:
    HANDLE timer_ = nullptr;
};

}  // namespace koma
