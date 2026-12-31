"""Exercise the real Slint window under Xvfb with temporary data and loopback HTTP."""

import argparse
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import threading
import time
import xml.etree.ElementTree as ET
import zipfile

import pyatspi
from gi.repository import GLib

APP = "com.hrc090.autoduty"
DATE = "2026-06-01"
BODY = "扫：张三、拖：李四、倒：王五、伞：赵六"
TARGET = "/duty?key=test%2Bvalue&slot=1"


class Receiver(BaseHTTPRequestHandler):
    requests = []
    response = 204

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"])).decode()
        self.requests.append((self.path, self.headers.get_content_type(), body))
        self.send_response(self.response if self.path == TARGET else 400)
        if self.response == 307 and self.path == TARGET:
            self.send_header("Location", "/unexpected-redirect")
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


def descendants(node):
    for child in node:
        if child is None:  # AT-SPI can retire a child during an enumeration.
            continue
        yield child
        yield from descendants(child)


class Window:
    def __init__(self, binary, home, size, *, picker_dir=None, manual_save=True):
        data = home / APP
        data.mkdir(exist_ok=True)
        if manual_save and not (data / "config.json").exists():
            (data / "config.json").write_text(json.dumps({"autoSave": False, "autoNotify": False, "switchHour": 18, "apiUrl": "", "dutyTemplate": ""}))
        (home / "runtime").mkdir(mode=0o700,exist_ok=True)
        env = {**os.environ, "XDG_RUNTIME_DIR": str(home / "runtime"),
               "XDG_CONFIG_HOME": str(home / ".config"), "XDG_DATA_HOME": str(home / ".local/share"), "HOME": str(home), "APPDATA": str(home),
               "XDG_CACHE_HOME": str(home / "cache"), "SLINT_SCALE_FACTOR": "1",
               "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1"}
        if picker_dir is not None:
            env["PATH"] = str(picker_dir) + os.pathsep + env["PATH"]
        self.env = env
        self.process = subprocess.Popen([binary, "--software"], env=env)
        self.data = home / APP
        self.size = size

    def wait(self, check, detail):
        deadline = time.monotonic() + 15
        last_error = None
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise AssertionError(f"AutoDuty exited with {self.process.returncode} while waiting for {detail}")
            try:
                result = check()
            except GLib.Error as error:
                # Slint replaces subtrees on navigation. A just-removed AT-SPI
                # node can disappear between reading its name and its children.
                # Retry the observation only, never the action that caused it.
                if error.domain != "atspi_error":
                    raise
                last_error = error
                result = None
            if result:
                return result
            time.sleep(0.08)
        raise AssertionError("Timed out waiting for " + detail) from last_error

    def focus(self):
        self.wait(lambda: (self.data / "config.json").exists(), "initialization")
        self.id = xdo("search", "--sync", "--onlyvisible", "--pid", self.process.pid,
                      "--name", "^AutoDuty$").splitlines()[-1]
        xdo("windowmove", self.id, 0, 0, "windowsize", self.id, *self.size, "windowfocus", self.id)
        self.tree = self.wait(
            lambda: next((app for app in pyatspi.Registry.getDesktop(0)
                          if app.get_process_id() == self.process.pid), None),
            "AutoDuty accessibility tree",
        )
        self.assert_size()

    def assert_size(self):
        # A dialog's content may otherwise shrink the entire top-level window.
        geometry = xdo("getwindowgeometry", "--shell", self.id)
        self.width, self.height = map(int, re.findall(r"^(?:WIDTH|HEIGHT)=(\d+)$", geometry, re.M))
        assert (self.width, self.height) == self.size, geometry

    def find(self, name, role, *, enabled=None):
        for node in descendants(self.tree):
            if node.name != name or node.getRoleName() != role:
                continue
            state = node.getState()
            if enabled is None or state.contains(pyatspi.STATE_ENABLED) == enabled:
                return node
        return None

    def observe(self, name, role="label", *, enabled=None):
        return self.wait(lambda: self.find(name, role, enabled=enabled), f"{role} {name!r}")

    def focused(self, name, role="push button"):
        self.wait(lambda: (node := self.find(name, role)) and
                  node.getState().contains(pyatspi.STATE_FOCUSED), f"focus on {name!r}")

    def click(self, name, role="push button"):
        def bounds():
            node = self.find(name, role, enabled=True)
            if node is not None:
                return node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)

        x, y, width, height = self.wait(bounds, f"clickable {role} {name!r}")
        cx, cy = x + width // 2, y + height // 2
        assert 0 <= cx < self.width and 0 <= cy < self.height, (name, x, y, width, height)
        xdo("mousemove", "--window", self.id, cx, cy, "click", 1)

    def type(self, value):
        xdo("type", "--delay", 20, value)

    def replace(self, name, value):
        self.click(name, "entry")
        self.key("ctrl+a")
        self.type(value)

    def clipboard(self):
        return subprocess.check_output(["xclip", "-selection", "clipboard", "-o"],
                                       text=True, timeout=5)

    def preview_is(self, text):
        def matches():
            entry = self.find("即将发送的消息", "entry")
            return entry and entry.queryText().getText(0, -1) == text

        self.wait(matches, "updated message preview")

    def key(self, chord):
        xdo("key", "--clearmodifiers", chord)

    def close(self):
        self.click("系统设置")
        self.click("退出程序")
        assert self.process.wait(timeout=12) == 0

    def cleanup(self):
        if self.process.poll() is None:
            self.process.terminate()
            self.process.wait(timeout=10)


def review_workbooks(w, duty):
    """Cancel a trial run, choose a weekend rule, then restore both versions."""
    original = duty.read_bytes()
    backups = w.data / "backups" / "duty"
    draft = duty.with_suffix(".draft")
    w.observe("保存", "push button", enabled=False)
    w.click("备份与恢复")
    w.observe("暂无备份。首次保存更改后，原文件会出现在这里。")
    w.observe("确认恢复备份", "push button", enabled=False)
    w.click("取消")
    w.click("分配日期")
    w.observe("排班预览")
    w.assert_size()
    w.observe("查找单元格", "entry", enabled=False)
    w.observe("复制范围", "entry", enabled=False)
    w.observe("复制", "push button", enabled=False)
    w.focused("取消")
    w.key("Tab")
    w.focused("确认分配日期")
    w.key("Tab")
    w.focused("首个值日日期", "entry")
    w.key("shift+Tab")
    w.focused("确认分配日期")
    w.replace("首个值日日期", "2026-02-30")
    w.observe("首日请按 YYYY-MM-DD 填写有效日期")
    w.observe("确认分配日期", "push button", enabled=False)
    w.replace("首个值日日期", "2026-12-31")
    w.observe("2026-12-31 周四")
    w.observe("2027-01-01 周五")
    w.click("周四")
    w.observe("2026-12-31 周四 至 2027-01-01 周五")
    w.click("周四")
    w.click("取消")
    assert duty.read_bytes() == original and not backups.exists() and not draft.exists()

    w.click("分配日期")
    w.replace("首个值日日期", "2026-12-31")
    w.observe("2026-12-31 周四")
    w.click("确认分配日期")
    w.wait(lambda: "2026-12-31~2027-01-01" in strings(duty), "reviewed schedule saved")
    planned = duty.read_bytes()
    assert [file.read_bytes() for file in backups.glob("*.xlsx")] == [original]
    w.click("备份与恢复")
    w.observe("确认恢复备份", "push button", enabled=False)
    w.click("选择备份 1")
    w.assert_size()
    w.click("确认恢复备份")
    w.wait(lambda: duty.read_bytes() == original, "exact original restored")
    assert planned in [file.read_bytes() for file in backups.glob("*.xlsx")]
    assert not draft.exists() and not Receiver.requests


def exercise(binary, home, url, size):
    (home / "Desktop").mkdir()
    w = Window(binary, home, size)
    try:
        w.focus()
        duty = w.data / "值日表.xlsx"
        draft = duty.with_suffix(".draft")
        config = w.data / "config.json"

        def configuration():
            return json.loads(config.read_text())

        assert not configuration()["autoNotify"]
        w.replace("消息模板", "{missing}")
        w.observe("模板中的 {missing} 找不到对应表头")
        w.observe("保存模板", "push button", enabled=False)
        w.click("还原已保存模板")
        w.observe("默认")
        assert not configuration()["dutyTemplate"]
        w.click("系统设置")
        w.observe("保存设置", "push button", enabled=False)
        w.replace("交接整点", "28")
        w.observe("交接时间需填写 0–23 的整数")
        w.observe("保存设置", "push button", enabled=False)
        w.click("还原更改")
        w.observe("设置已同步")
        assert configuration()["switchHour"] == 18
        w.replace("接收地址", "file:///tmp/invalid")
        w.observe("请输入有效的 HTTP 或 HTTPS 接收地址")
        w.observe("保存设置", "push button", enabled=False)
        assert not configuration()["apiUrl"] and not Receiver.requests
        w.replace("接收地址", url)
        w.replace("交接整点", "19")
        w.click("深色")
        w.click("保存设置")
        w.wait(lambda: configuration()["apiUrl"] == url, "saved settings")
        assert configuration()["switchHour"] == 19
        assert configuration()["theme"] == "dark"
        assert not Receiver.requests

        w.click("别名管理")
        w.observe("第 1 行 · 别名", "push button")
        w.click("值日安排")
        w.observe("已同步")
        review_workbooks(w, duty)
        w.click("第 1 行 · 扫")
        w.type("zs")
        w.wait(lambda: draft.exists() and "zs" in draft.read_text(), "alias draft")
        edits = len(draft.read_text().splitlines())
        w.click("撤销")
        w.wait(lambda: len(draft.read_text().splitlines()) == edits + 1, "undo")
        w.click("重做")
        w.wait(lambda: len(draft.read_text().splitlines()) == edits + 2, "redo")
        w.click("第 1 行 · 值日日期")
        w.type(DATE)
        w.wait(lambda: draft.exists() and DATE in draft.read_text(), "durable draft")
        w.click("备份与恢复")
        w.observe("有未保存的草稿，请先保存或归档草稿后再恢复。")
        w.observe("确认恢复备份", "push button", enabled=False)
        w.click("取消")
        backup_count = len(list((w.data / "backups" / "duty").glob("*.xlsx")))
        w.click("分配日期")
        w.observe("2026-06-02 周二")
        w.click("确认分配日期")
        w.wait(lambda: f"{DATE}~2026-06-02" in strings(duty), "date assignment")
        assert len(list((w.data / "backups" / "duty").glob("*.xlsx"))) == backup_count + 1
        w.click("填充姓名")
        w.click("确认填充姓名")
        w.wait(lambda: "zs" not in strings(duty), "alias expansion")
        assert "张三" in strings(duty) and not draft.exists()

        w.click("值日概览")
        w.replace("指定值日日期", DATE)
        w.click("复制消息")
        w.observe("消息已复制")
        assert w.clipboard() == BODY and not Receiver.requests
        w.replace("消息模板", "custom")
        w.click("保存模板")
        w.wait(lambda: configuration()["dutyTemplate"] == "custom", "saved template")
        w.replace("消息模板", "other")
        w.click("还原已保存模板")
        w.click("复制消息")
        assert w.clipboard() == "custom" and not Receiver.requests
        w.click("消息模板", "entry")
        w.key("ctrl+a")
        w.key("BackSpace")
        w.click("保存模板")
        w.wait(lambda: not configuration()["dutyTemplate"], "empty default template")
        w.click("手动发送")
        w.observe("确认发送内容", "entry")
        w.observe("指定值日日期", "entry", enabled=False)
        w.observe("消息模板", "entry", enabled=False)
        w.observe("复制消息", "push button", enabled=False)
        w.observe("手动发送", "push button", enabled=False)
        history = w.data / "history.json"
        assert not Receiver.requests and not history.exists()
        w.key("Escape")
        w.wait(lambda: not w.find("确认发送消息", "push button"), "dismissed confirmation")
        assert not Receiver.requests and not history.exists()

        # A saved workbook can change while the old text is still in the dialog.
        w.click("手动发送")
        w.observe("确认发送内容", "entry")
        external_change(duty, "张三", "示例甲")
        w.preview_is(BODY.replace("张三", "示例甲"))
        w.click("确认发送消息")
        w.observe("预览发生变化，请重新确认")
        assert not Receiver.requests and not history.exists()
        external_change(duty, "示例甲", "张三")
        w.preview_is(BODY)
        w.click("手动发送")
        w.click("确认发送消息")
        w.wait(history.exists, "manual delivery")
        expected = (TARGET, "application/x-www-form-urlencoded", BODY)
        assert Receiver.requests == [expected]
        raw = history.read_text()
        assert json.loads(raw)[0]["success"] and "204" in raw
        assert all(private not in raw for private in ["张三", "127.0.0.1", "test%2Bvalue"])

        Receiver.response = 307
        w.click("手动发送")
        w.click("确认发送消息")
        w.wait(lambda: len(json.loads(history.read_text())) == 2, "redirect refusal")
        raw = history.read_text()
        assert Receiver.requests == [expected, expected]
        assert not json.loads(raw)[0]["success"] and "307" in raw
        assert all(private not in raw for private in ["张三", "127.0.0.1", "test%2Bvalue"])
        w.click("查看发送记录")
        w.observe("共 2 条")
        w.click("发送失败")
        w.observe("共 1 条")
        w.click("发送成功")
        w.observe("共 1 条")

        # Clean books auto-refresh. Conflicting edits must remain recoverable.
        w.click("值日安排")
        w.observe("已同步")
        w.click("第 2 行 · 扫")
        w.click("删除当前行")
        w.observe("确认删除行", "push button")
        external_change(duty, "张三", "测试甲")
        w.wait(lambda: (cell := w.find("第 1 行 · 扫", "push button"))
               and cell.description == "测试甲", "external workbook refresh")
        w.click("确认删除行")
        w.observe("表格或选中行已变化，请重新确认")
        assert not draft.exists()
        w.observe("2 行   ·   8 列")
        w.click("第 2 行 · 扫")
        w.click("删除当前行")
        w.click("确认删除行")
        w.observe("1 行   ·   8 列")
        w.click("撤销")
        w.observe("2 行   ·   8 列")
        assert not draft.exists()
        w.click("第 1 行 · 扫")
        w.type("draft")
        w.wait(lambda: draft.exists() and "draft" in draft.read_text(), "edited cell")
        assert "测试甲" in draft.read_text().splitlines()[0]
        external_change(duty, "测试甲", "测试乙")
        w.observe("用草稿覆盖", "push button", enabled=True)
        w.observe("保存", "push button", enabled=False)
        assert "测试乙" in strings(duty) and draft.exists()
        w.close()
    finally:
        w.cleanup()

    reopened = Window(binary, home, size)
    try:
        reopened.focus()
        reopened.click("值日安排")
        reopened.click("用草稿覆盖")
        reopened.click("确认覆盖 Excel")
        reopened.wait(lambda: "draft" in strings(duty) and not draft.exists(), "conflict resolution")
        assert len(Receiver.requests) == 2
        reopened.close()
    finally:
        reopened.cleanup()
    log = (home / "Desktop" / "AutoDuty.log").read_text(encoding="utf-8")
    assert "启动 AutoDuty" in log and "进程结束" in log
    assert all(private not in log for private in ["张三", "示例甲", "127.0.0.1", "test%2Bvalue", BODY])


def arguments(doc, *, large=False):
    parser = argparse.ArgumentParser(description=doc)
    parser.add_argument("binary", type=lambda p: Path(p).resolve())
    parser.add_argument("--size", type=int, nargs=2, default=(1020, 700), metavar=("WIDTH", "HEIGHT"))
    if large:
        parser.add_argument("--rows", type=int, default=10000)
    args = parser.parse_args()
    if not os.environ.get("DISPLAY") or not os.environ.get("DBUS_SESSION_BUS_ADDRESS"):
        parser.error("Run within Xvfb and dbus-run-session. See README.md.")
    subprocess.run(["gdbus", "call", "--session", "-d", "org.a11y.Bus", "-o", "/org/a11y/bus",
                    "-m", "org.freedesktop.DBus.Properties.Set", "org.a11y.Status",
                    "IsEnabled", "<true>"], check=True, stdout=subprocess.DEVNULL, timeout=10)
    return args


if __name__ == "__main__":
    args = arguments(__doc__)
    with tempfile.TemporaryDirectory(prefix="autoduty-ui-") as root, HTTPServer(("127.0.0.1", 0), Receiver) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            exercise(args.binary, Path(root), f"http://127.0.0.1:{server.server_port}{TARGET}", tuple(args.size))
        finally:
            server.shutdown()
    print("Native window, settings, Excel, preview, loopback delivery, history and draft recovery passed.")
