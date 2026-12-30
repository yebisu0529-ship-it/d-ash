// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
/* Stands between Blood and clang, because Blood links Microsoft's C runtime as libraries that a PC may not have: this one
   takes those that become part of koma_pace.dll. pace/build.sh compiles it; KOMA_CLANG names the real compiler. */
#include <process.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char* instead(const char* argument) {
    static const char* const swap[][2] = {{"-fms-runtime-lib=dll", "-fms-runtime-lib=static"}, {"-Wl,/NODEFAULTLIB:libcmt", "-Wl,/NODEFAULTLIB:msvcrt"},
                                          {"-lmsvcrt", "-llibcmt"}, {"-lucrt", "-llibucrt"}, {"-lvcruntime", "-llibvcruntime"}};
    for (size_t i = 0; i < sizeof swap / sizeof *swap; ++i)
        if (!strcmp(argument, swap[i][0])) return swap[i][1];
    return argument;
}

int main(int argc, char** argv) {
    const char* clang = getenv("KOMA_CLANG");
    const char** command = calloc((size_t)argc + 1, sizeof *command);
    if (!clang || !command) return 1;
    for (int i = 0; i < argc; ++i) {
        const char* a = i ? instead(argv[i]) : "clang";
        char* quoted = malloc(strlen(a) + 3);
        if (!quoted) return 1;
        sprintf(quoted, strpbrk(a, " \t") ? "\"%s\"" : "%s", a);
        command[i] = quoted;
    }
    return (int)_spawnv(_P_WAIT, clang, command);
}
