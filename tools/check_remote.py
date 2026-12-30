# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
"""Checks films from the network against a small server on this PC: good, slow, locked, silent, in pieces, and live.

  python tools/check_remote.py [folder with koma_features.exe]        about 45 s, one small window on the second monitor
"""
import http.server
import re
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.stdout.reconfigure(encoding='utf-8')
ROOT = Path(__file__).resolve().parent.parent
MEDIA = ROOT / 'build' / 'media'
SLOW = 48_000       # bytes a second; place.mkv needs about 58,000
over = threading.Event()


class Server(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def log_message(self, *args):
        pass

    def do_GET(self):
        parts = self.path.lstrip('/').split('/')
        way = parts.pop(0) if parts[0] in ('slow', 'locked', 'silence', 'ticket', 'away', 'stranger') else ''
        file = MEDIA.joinpath(*parts)
        if way == 'silence':
            over.wait()
            return
        if way == 'away':
            self.send_response(302)
            self.send_header('Location', f'http://localhost:{self.server.server_port}/stranger/{"/".join(parts)}')
            self.send_header('Content-Length', '0')
            self.end_headers()
            return
        cookie = self.headers.get('Cookie', '')
        locked = {'locked': self.headers.get('X-Key') != 'koma', 'ticket': cookie != 'ticket=koma', 'stranger': bool(cookie)}.get(way, False)
        if '..' in parts or not file.is_file() or locked:
            self.send_response(403 if locked else 404)
            self.send_header('Content-Length', '0')
            self.end_headers()
            return
        data = file.read_bytes()
        first, last = 0, len(data) - 1
        if asked := re.fullmatch(r'bytes=(\d+)-(\d*)', self.headers.get('Range', '')):
            first, last = int(asked[1]), int(asked[2] or last)
            self.send_response(206)
            self.send_header('Content-Range', f'bytes {first}-{last}/{len(data)}')
        else:
            self.send_response(200)
        self.send_header('Accept-Ranges', 'bytes')
        self.send_header('Content-Length', str(max(0, last - first + 1)))
        self.end_headers()
        step = SLOW // 10 if way == 'slow' else 1 << 20
        try:
            for at in range(first, last + 1, step):
                self.wfile.write(data[at:min(at + step, last + 1)])
                if way == 'slow' and over.wait(0.1):
                    return
        except OSError:
            pass        # the player has heard enough


def main():
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / 'build' / 'core'
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Server)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    address = f'http://127.0.0.1:{server.server_port}'
    checks = subprocess.run([folder / 'koma_features.exe', 'remote', '2', ROOT / 'dist' / 'nvidia', MEDIA, address], capture_output=True, text=True, encoding='utf-8',
                            errors='replace', timeout=110)
    over.set()
    print('\n'.join(line for line in checks.stdout.splitlines() if re.match(r'  (ok|FAIL)|remote:', line)))
    return checks.returncode


if __name__ == '__main__':
    sys.exit(main())
