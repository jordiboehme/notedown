#!/usr/bin/env python3
"""A made-up Supernote for app-try.sh: the web page of Browse & Access, over a folder of this Mac.

usage: made-up-supernote.py <folder> <port>

Each folder is a page with the line `const json = '...'` that the backup reads
(crates/notedown-cloud/src/device_backup.rs), each file is its bytes. Only 127.0.0.1 can ask.
"""

import http.server
import json
import pathlib
import sys
import time
import urllib.parse


def entry(root: pathlib.Path, path: pathlib.Path) -> dict:
    about = path.stat()
    return {
        "date": time.strftime("%Y-%m-%d %H:%M", time.localtime(about.st_mtime)),
        "isDirectory": path.is_dir(),
        "name": path.name,
        "size": 0 if path.is_dir() else about.st_size,
        "uri": "/" + urllib.parse.quote_plus(path.relative_to(root).as_posix(), safe="/"),
    }


class Supernote(http.server.BaseHTTPRequestHandler):
    def do_GET(self) -> None:
        root = pathlib.Path(sys.argv[1]).resolve()
        path = (root / urllib.parse.unquote_plus(self.path).lstrip("/")).resolve()
        if not path.is_relative_to(root) or not path.exists():
            self.send_error(404)
            return
        if path.is_dir():
            files = [entry(root, one) for one in sorted(path.iterdir())]
            listing = json.dumps({"deviceName": "Supernote", "fileList": files}).replace("'", "\\'")
            body = f"<html><script>\n    const json = '{listing}'\n</script></html>".encode()
            kind = "text/html; charset=utf-8"
        else:
            body, kind = path.read_bytes(), "application/octet-stream"
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


if len(sys.argv) != 3:
    sys.exit(__doc__)
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[2])), Supernote).serve_forever()
