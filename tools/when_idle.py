# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Waits until nobody has touched the PC for a while, then runs a command, and ends it at the first touch.

  python tools/when_idle.py <idle seconds> <give up after seconds> -- command args...

Exit code 75 when somebody came back in the middle, 76 when nobody left for long enough.
"""
import ctypes
import subprocess
import sys
import time


class LastInput(ctypes.Structure):
    _fields_ = [('size', ctypes.c_uint), ('tick', ctypes.c_uint)]


def idle():
    info = LastInput(ctypes.sizeof(LastInput))
    ctypes.windll.user32.GetLastInputInfo(ctypes.byref(info))
    return ((ctypes.windll.kernel32.GetTickCount() - info.tick) & 0xFFFFFFFF) / 1000


need, limit = float(sys.argv[1]), float(sys.argv[2])
command = sys.argv[sys.argv.index('--') + 1:]
start = time.time()
while idle() < need:
    if time.time() - start > limit:
        print(f'gave up: the PC was in use for {limit:.0f} s')
        sys.exit(76)
    time.sleep(1)
print(f'idle for {idle():.0f} s, waited {time.time() - start:.0f} s', flush=True)
begin = time.time()
running = subprocess.Popen(command)
while running.poll() is None:
    if idle() < time.time() - begin:
        running.kill()
        print('somebody is back: stopped')
        sys.exit(75)
    time.sleep(0.05)
sys.exit(running.returncode)
