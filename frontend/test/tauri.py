"""Linux WebKitGTK integration test. Run in a private D-Bus/Xvfb session with a built app."""
import base64
import json
import os
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

BINARY = Path(sys.argv[1]).resolve()
APP_ID = "com.hrc090.autoduty.preview"


class Receiver(BaseHTTPRequestHandler):
    received = []

    def do_POST(self):
        data = self.rfile.read(int(self.headers["Content-Length"]))
        self.received.append((self.path, self.headers.get_content_type(), data.decode()))
        self.send_response(204)
        self.end_headers()

    def log_message(self, *args):
        pass


def wait_for(check, seconds=8):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        if check():
            return
        time.sleep(0.08)
    raise AssertionError("Condition not met in time")


class Window:
    def __init__(self, env):
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        self.root = f"http://127.0.0.1:{port}"
        self.driver = subprocess.Popen(
            ["WebKitWebDriver", "-p", str(port)], env=env, start_new_session=True
        )

    def request(self, path, data=None):
        request = urllib.request.Request(
            self.root + path, data=None if data is None else json.dumps(data).encode(),
            headers={"Content-Type": "application/json"},
        )
        try:
            with urllib.request.urlopen(request, timeout=25) as response:
                return json.load(response)["value"]
        except urllib.error.HTTPError as error:
            raise AssertionError(error.read().decode()[:1200]) from error

    def open(self):
        def ready():
            try:
                return self.request("/status")["ready"]
            except urllib.error.URLError:
                return False

        wait_for(ready)
        caps = {"webkitgtk:browserOptions": {"binary": str(BINARY), "args": []}}
        session = self.request("/session", {"capabilities": {"alwaysMatch": caps}})
        self.root += "/session/" + session["sessionId"]
        wait_for(lambda: self.js('return !!document.querySelector("#manual-date")'))
        assert self.js("return location.protocol === 'tauri:' && window.isTauri && !window.autoduty")

    def close(self):
        os.killpg(self.driver.pid, signal.SIGTERM)
        self.driver.wait(timeout=10)

    def js(self, code, *args):
        return self.request("/execute/sync", {"script": code, "args": args})

    def ipc(self, command, params=None):
        result = self.request("/execute/async", {
            "script": """
                const [command, params, done] = arguments;
                window.__TAURI_INTERNALS__.invoke(command, params).then(
                    data => done({data}), error => done({error: String(error)}));
            """, "args": [command, params or {}],
        })
        assert "error" not in result, result
        return result["data"]

    def click(self, label):
        wait_for(lambda: self.js("""
            const label = arguments[0];
            const nodes = [...document.querySelectorAll('button,span,div')].reverse();
            const element = nodes.find(node => node.innerText?.trim() === label && node.offsetWidth);
            if (!element || element.closest('button:disabled')) return false;
            element.click();
            return true;
        """, label))

    def fill(self, selector, value):
        wait_for(lambda: self.js("""
            const el = document.querySelector(arguments[0]);
            if (!el || el.disabled) return false;
            el.value = arguments[1];
            el.dispatchEvent(new Event("input", { bubbles: true }));
            el.dispatchEvent(new Event("change", { bubbles: true }));
            return true;
        """, selector, value))

    def text(self, value):
        wait_for(lambda: self.js("return document.body.innerText.includes(arguments[0])", value))

    def shot(self, name):
        if os.environ.get("SHOTS"):
            # The remote inspector sees DOM updates before GTK has painted them.
            if name != "failure":
                wait_for(lambda: self.js("return !document.querySelector('.ad-toast')"))
                self.request("/execute/async", {
                    "script": """
                        const done = arguments[0];
                        requestAnimationFrame(() => requestAnimationFrame(() => done(true)));
                    """, "args": [],
                })
            file = Path(os.environ["SHOTS"]) / (name + ".png")
            file.write_bytes(base64.b64decode(self.request("/screenshot")))


def test(app, data_dir, port):
    app.open()
    config = app.ipc("config_get")
    assert config["switchHour"] == 18 and not config["autoNotify"] and not config["registerProtocol"]
    assert config["currentVersion"] and not config["signedUpdates"]
    assert (data_dir / "值日表.xlsx").exists() and (data_dir / "aliases.xlsx").exists()
    app.text("当天没有值日安排")
    app.click("设置")
    app.text("AutoDuty Preview · v")
    app.text("尚未配置自动更新")
    app.fill("input.ad-number", "19")
    app.fill('input[placeholder*="localhost"]', f"http://127.0.0.1:{port}/duty")
    app.click("保存设置")
    app.text("设置已保存")
    assert app.ipc("config_get")["switchHour"] == 19
    app.shot("settings")

    def table():
        return app.ipc("table_get", {"name": "duty"})

    def edit(action, data):
        request = {"name": "duty", "version": table()["version"], "action": action, "data": data}
        result = app.ipc("table_edit", {"request": request})
        assert result["success"], result

    edit("save", {
        "headers": ["扫地", "值日日期", "擦窗", "备注"],
        "rows": [["zs", "2026-06-01", "ls", ""], ["王五", "", "赵六", ""]],
    })
    app.click("值日表")
    app.text("2 行 · 已同步")
    app.click("自动填充姓名")
    wait_for(lambda: table()["rows"][0][0] == "张三")
    app.click("分配日期")
    app.click("确认分配")
    wait_for(lambda: table()["rows"][1][1] == "2026-06-01~2026-06-02")
    app.text("已同步")
    wait_for(lambda: app.js("""
        return document.querySelector('input[aria-label="第2行 值日日期"]')?.value
            === "2026-06-01~2026-06-02"
    """))
    app.shot("table")
    app.fill('input[aria-label="第1行 扫地"]', "草稿")
    app.text("未保存到 Excel")
    edit("save", {"headers": table()["headers"], "rows": [["李四", "2026-06-01", "张三", ""]]})
    app.text("本地 Excel 已更改")
    assert app.js("""return document.querySelector('input[aria-label="第1行 扫地"]').value""") == "草稿"
    app.js("localStorage.removeItem('autoduty-draft-duty')")
    app.click("首页")
    app.text("每天 19:00")
    app.fill("#manual-date", "2026-06-01")
    app.fill("#tpl", "今日值日生：{值日生}")
    app.text("今日值日生：李四、张三")
    app.shot("home")
    app.click("发送 2026-06-01 的安排")
    app.text("发送成功")
    assert Receiver.received == [("/duty", "application/x-www-form-urlencoded", "今日值日生：李四、张三")]
    history = app.ipc("duty_history")
    assert len(history) == 1 and history[0]["success"] and history[0]["source"] == "手动"
    assert not any(s in (data_dir / "history.json").read_text() for s in ["张三", "李四", "127.0.0.1"])
    app.click("发送记录")
    app.text("已发送 · 1")
    app.shot("history")
    print("Native WebKitGTK, Vue, Rust IPC, Excel, external change events, loopback delivery and history passed.")


def isolated_env(home):
    return {**os.environ, "HOME": str(home), "XDG_DATA_HOME": str(home / "data"),
            "XDG_CONFIG_HOME": str(home / "config"), "XDG_CACHE_HOME": str(home / "cache")}


def test_tray():
    """Start without automation so WebKit cannot keep a test WebView alive."""
    with tempfile.TemporaryDirectory(prefix="autoduty-tray-") as directory:
        home = Path(directory)
        env = isolated_env(home)
        env.pop("TAURI_WEBVIEW_AUTOMATION", None)
        folder = home / "data" / APP_ID
        folder.mkdir(parents=True)
        (folder / "config.json").write_text(json.dumps({"startHidden": True}))
        app = subprocess.Popen([BINARY], env=env)

        def windows():
            query = subprocess.run(
                ["xdotool", "search", "--onlyvisible", "--name", "^AutoDuty"],
                capture_output=True, text=True, timeout=5,
            )
            return query.stdout.splitlines()

        def has_renderer():
            tasks = Path("/proc") / str(app.pid) / "task"
            for children in tasks.glob("*/children"):
                try:
                    for pid in children.read_text().split():
                        if (Path("/proc") / pid / "comm").read_text().startswith("WebKitWeb"):
                            return True
                except FileNotFoundError:
                    continue  # Threads and children can exit between /proc reads.
            return False

        try:
            wait_for(lambda: (folder / "aliases.xlsx").exists())
            time.sleep(1)
            assert app.poll() is None and not windows() and not has_renderer()
            for _ in range(2):
                subprocess.run([BINARY], env=env, check=True, timeout=10)
                wait_for(lambda: len(windows()) == 1 and has_renderer())
                subprocess.run(
                    ["xdotool", "windowactivate", "--sync", windows()[0], "key", "alt+F4"],
                    check=True, timeout=5,
                )
                wait_for(lambda: not windows() and not has_renderer())
                assert app.poll() is None
        finally:
            if app.poll() is None:
                app.terminate()
            app.wait(timeout=10)
    print("Hidden launch, single-instance reopen and renderer teardown passed twice.")


def main():
    with tempfile.TemporaryDirectory(prefix="autoduty-ui-") as directory:
        home = Path(directory)
        env = {**isolated_env(home), "TAURI_WEBVIEW_AUTOMATION": "true"}
        server = HTTPServer(("127.0.0.1", 0), Receiver)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        app = Window(env)
        try:
            test(app, home / "data" / APP_ID, server.server_port)
        except Exception:
            try:
                print(app.js("return document.body.innerText"))
                app.shot("failure")
            except Exception:
                pass
            raise
        finally:
            app.close()
            server.shutdown()
            server.server_close()
    test_tray()


if __name__ == "__main__":
    main()
