"""Exercise the real Slint window under Xvfb, using only temporary data and loopback HTTP."""
import json
import os
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import xml.etree.ElementTree as ET
import zipfile

BINARY = Path(sys.argv[1]).resolve()
APP = "com.hrc090.autoduty"


class Receiver(BaseHTTPRequestHandler):
    requests = []

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"])).decode()
        self.requests.append((self.path, self.headers.get_content_type(), body))
        self.send_response(204)
        self.end_headers()

    def log_message(self, *args):
        pass


def strings(path):
    with zipfile.ZipFile(path) as book:
        return [t.text for t in ET.fromstring(book.read("xl/sharedStrings.xml")).iterfind(".//{*}t")]


def external_change(path, before, after):
    temp = path.with_suffix(".tmp")
    with zipfile.ZipFile(path) as source, zipfile.ZipFile(temp, "w") as dest:
        for item in source.infolist():
            data = source.read(item)
            if item.filename == "xl/sharedStrings.xml":
                assert before.encode() in data
                data = data.replace(before.encode(), after.encode())
            dest.writestr(item, data)
    temp.replace(path)


def xdo(*args):
    return subprocess.check_output(["xdotool", *map(str, args)], text=True, timeout=8).strip()


class Window:
    def __init__(self, home):
        env = {**os.environ, "HOME": str(home), "APPDATA": str(home),
               "XDG_CACHE_HOME": str(home / "cache"), "SLINT_SCALE_FACTOR": "1"}
        self.process = subprocess.Popen([BINARY, "--software"], env=env)
        self.data = home / APP

    def wait(self, check, detail):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise AssertionError(f"AutoDuty exited while waiting for {detail}")
            if check():
                return
            time.sleep(0.08)
        raise AssertionError("Timed out waiting for " + detail)

    def focus(self):
        self.wait(lambda: (self.data / "config.json").exists(), "initialization")
        self.id = xdo("search", "--sync", "--onlyvisible", "--pid", self.process.pid,
                      "--name", "^AutoDuty$").splitlines()[-1]
        xdo("windowsize", self.id, 1020, 700)
        xdo("windowfocus", self.id)
        time.sleep(0.6)

    def click(self, x, y):
        xdo("mousemove", "--window", self.id, x, y, "click", 1)
        time.sleep(0.28)

    def type(self, value):
        xdo("type", "--delay", 40, value)
        time.sleep(0.25)

    def key(self, chord):
        xdo("key", "--clearmodifiers", chord)
        time.sleep(0.2)

    def close(self):
        self.click(54, 300)
        self.click(940, 295)
        assert self.process.wait(timeout=12) == 0

    def cleanup(self):
        if self.process.poll() is None:
            self.process.terminate()
            self.process.wait(timeout=10)


def exercise(home, url):
    w = Window(home)
    try:
        w.focus()
        duty = w.data / "值日表.xlsx"
        draft = duty.with_suffix(".draft")
        config = w.data / "config.json"
        assert not json.loads(config.read_text())["autoNotify"]
        w.click(60, 300)
        w.click(302, 142)
        w.type(url)
        w.click(443, 187)
        w.key("ctrl+a")
        w.type("19")
        w.click(235, 295)
        w.wait(lambda: json.loads(config.read_text())["apiUrl"] == url, "settings")
        assert json.loads(config.read_text())["switchHour"] == 19

        w.click(60, 156)
        w.click(360, 245)
        w.type("zs")
        w.click(810, 245)
        w.type("2026-06-01")
        w.wait(lambda: draft.exists() and "2026-06-01" in draft.read_text(), "durable draft")
        w.click(883, 130)
        w.click(646, 450)
        w.wait(lambda: "2026-06-01~2026-06-02" in strings(duty), "date assignment")
        w.click(948, 128)
        w.click(646, 450)
        w.wait(lambda: "zs" not in strings(duty), "alias expansion")
        assert "张三" in strings(duty) and not draft.exists()

        w.click(62, 110)
        w.click(530, 218)
        w.type("2026-06-01")
        w.click(854, 596)
        assert not Receiver.requests
        w.click(646, 450)
        history = w.data / "history.json"
        w.wait(history.exists, "manual delivery")
        assert Receiver.requests == [("/duty", "application/x-www-form-urlencoded", "扫：张三、拖：李四、倒：王五、伞：赵六")]
        raw = history.read_text()
        assert json.loads(raw)[0]["success"] and not any(x in raw for x in ["张三", "127.0.0.1"])
        w.click(60, 253)

        # Clean books auto-refresh, but a conflicting edit must remain recoverable.
        w.click(60, 156)
        external_change(duty, "张三", "测试甲")
        time.sleep(0.8)
        w.click(360, 245)
        w.type("draft")
        w.wait(lambda: draft.exists() and "draft" in draft.read_text(), "edited cell")
        assert "测试甲" in draft.read_text().splitlines()[0]
        external_change(duty, "测试甲", "测试乙")
        time.sleep(0.8)
        w.click(200, 87)
        assert "测试乙" in strings(duty) and draft.exists()
        w.close()
    finally:
        w.cleanup()
    reopened = Window(home)
    try:
        reopened.focus()
        reopened.click(60, 156)
        time.sleep(0.5)
        reopened.click(946, 129)
        reopened.click(646, 450)
        reopened.wait(lambda: "draft" in strings(duty) and not draft.exists(), "confirmed conflict resolution")
        assert len(Receiver.requests) == 1
        reopened.close()
    finally:
        reopened.cleanup()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="autoduty-ui-") as root, HTTPServer(("127.0.0.1", 0), Receiver) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            exercise(Path(root), f"http://127.0.0.1:{server.server_port}/duty")
        finally:
            server.shutdown()
    print("Native window, settings, Excel, preview, loopback delivery, history and draft recovery passed.")
