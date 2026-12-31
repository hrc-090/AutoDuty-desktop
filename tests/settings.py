"""Toggle user-scoped desktop features, launch via GIO, and only POST to loopback."""
from datetime import date, timedelta
from http.server import HTTPServer
import json
from pathlib import Path
from shutil import copyfile
import subprocess
import tempfile
import threading
import time
from desktop import APP, BODY, Receiver, TARGET, Window, arguments, descendants, strings, xdo


def toggle(w, name):
    def bounds():
        for item in descendants(w.tree):
            if item.name == name and item.getRoleName() == 'toggle button':
                return item.queryComponent().getExtents(1)
    for _ in range(16):
        rect = bounds()
        scroll_up = name in ('URL 发送', '定时发送', '表格自动保存')
        if rect:
            x, y, width, height = rect
            if y >= 98 and y + height <= w.height - 92:
                xdo('mousemove', '--window', w.id, x + 20, y + height // 2, 'click', 1)
                return
            scroll_up = y < 98
        xdo('mousemove', '--window', w.id, 530, 280, 'click', 4 if scroll_up else 5)
        time.sleep(.22)
    raise AssertionError(('off screen', name, rect))


def exercise(binary, home, size, url):
    # Include whitespace and non-ASCII characters in the registered executable path.
    app = home / '值日 表' / 'autoduty'
    app.parent.mkdir()
    copyfile(binary, app)
    app.chmod(0o700)
    config = home / '.config'
    config.mkdir()
    defaults = config / 'mimeapps.list'
    before = '[Default Applications]\ntext/plain=original.desktop;\nx-scheme-handler/duty=prior.desktop;\n'
    defaults.write_text(before)
    startup = config / 'autostart/autoduty.desktop'
    handler = home / '.local/share/applications/autoduty-url.desktop'
    folder = home / APP
    settings = folder / 'config.json'
    book = folder / '值日表.xlsx'
    notifier = home / 'notify-send'
    notifier.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> "$HOME/alerts"\n')
    notifier.chmod(0o700)

    def cfg():
        return json.loads(settings.read_bytes())

    def save():
        w.click('保存设置')
        w.observe('设置已同步')

    def launch(*args):
        return subprocess.check_output(args, env=w.env, text=True, timeout=10)

    def check(count):
        w.wait(lambda: len(Receiver.requests) == count, 'protocol delivery')
        assert Receiver.requests == [(TARGET, 'application/x-www-form-urlencoded', BODY)] * count

    w = Window(app, home, size, manual_save=False, picker_dir=home)
    try:
        w.focus()
        assert cfg()['urlEnabled'] and cfg()['autoSave']
        assert not any(cfg()[k] for k in ['autoStart', 'registerProtocol', 'desktopNotify', 'autoUpdate', 'autoNotify'])
        w.click('值日安排')
        w.click('第 1 行 · 值日日期')
        day = str(date.today() + timedelta(days=1))
        w.type(day)
        w.click('系统设置')
        w.wait(lambda: day in strings(book), 'saved day')
        toggle(w, 'URL 发送')
        toggle(w, '定时发送')
        toggle(w, '表格自动保存')
        w.click('还原更改')
        w.observe('设置已同步')
        # Check persistence, then disable startup checks before any relaunch.
        toggle(w, '定时发送')
        toggle(w, '启动时检查更新')
        save()
        assert cfg()['autoNotify'] and cfg()['autoUpdate'] and not cfg()['apiUrl']
        toggle(w, '启动时检查更新')
        toggle(w, '定时发送')
        save()
        assert not cfg()['autoNotify'] and not cfg()['autoUpdate']
        w.replace('交接整点', '0')
        w.replace('接收地址', url)
        for item in ['URL 发送', '表格自动保存', '开机自启', '桌面通知', 'URL 调用']:
            toggle(w, item)
        # A foreign entry must block the entire change, including auto-start.
        handler.parent.mkdir(parents=True, exist_ok=True)
        handler.write_text('owned by another application')
        w.click('保存设置')
        w.observe('保存设置', 'push button', enabled=True)
        assert not startup.exists() and defaults.read_text() == before and not cfg()['autoStart']
        assert handler.read_text() == 'owned by another application'
        handler.unlink()
        save()
        assert cfg()['autoStart'] and cfg()['registerProtocol'] and cfg()['desktopNotify']
        assert not cfg()['urlEnabled'] and not cfg()['autoSave'] and cfg()['apiUrl'] == url
        assert f'Exec="{app}" --autostart' in startup.read_text()
        assert f'Exec="{app}" %u' in handler.read_text()
        assert 'autoduty-url.desktop;prior.desktop;' in defaults.read_text()
        assert 'autoduty-url.desktop' in launch('gio', 'mime', 'x-scheme-handler/duty').splitlines()[0]
        launch('gio', 'launch', startup)
        launch(app, '--autostart')
        launch(app, 'duty://send')
        time.sleep(.4)
        w.click('值日概览')
        w.observe('URL 发送已关闭')
        w.observe('发送设置', 'push button')
        assert not Receiver.requests
        w.click('系统设置')
        toggle(w, 'URL 发送')
        save()
        assert cfg()['urlEnabled'] and cfg()['apiUrl'] == url
        for args in [('duty://send?bad',), ('duty://send', 'extra'), ('duty://send-later',)]:
            launch(app, *args)
        assert not Receiver.requests
        launch('gio', 'open', 'duty://send')
        check(1)
        w.wait(lambda: (home / 'alerts').exists() and '204' in (home / 'alerts').read_text(), 'desktop notify shim')
        w.click('值日安排')
        w.click('第 1 行 · 扫')
        w.type('draft-only')
        time.sleep(1.9)
        assert book.with_suffix('.draft').exists() and 'draft-only' not in strings(book)
        w.close()
        launch(app, 'duty://send/')
        assert Receiver.requests == [(TARGET, 'application/x-www-form-urlencoded', BODY)] * 2
        assert not (folder / 'native.sock').exists()
    finally:
        w.cleanup()
    w = Window(app, home, size, manual_save=False, picker_dir=home)
    try:
        w.focus()
        w.click('系统设置')
        for item in ['表格自动保存', '开机自启', '桌面通知', 'URL 调用']:
            toggle(w, item)
        save()
        assert not handler.exists() and not startup.exists() and defaults.read_text() == before
        assert cfg()['autoSave'] and not any(cfg()[k] for k in ['autoStart', 'registerProtocol', 'desktopNotify'])
        launch(app, 'duty://send')
        w.click('值日安排')
        w.observe('草稿未保存到 Excel')
        time.sleep(1.8)
        assert 'draft-only' not in strings(book) and book.with_suffix('.draft').exists()
        w.click('保存')
        w.wait(lambda: 'draft-only' in strings(book), 'reviewed draft')
        w.close()
        launch(app, 'duty://send')
        assert len(Receiver.requests) == 2
        history = json.loads((folder / 'history.json').read_bytes())
        assert len(history) == 2 and all(entry['source'] == '协议' and entry['success'] for entry in history)
    finally:
        w.cleanup()


if __name__ == '__main__':
    args = arguments(__doc__)
    with tempfile.TemporaryDirectory(prefix='autoduty-settings-') as root, HTTPServer(('127.0.0.1', 0), Receiver) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            exercise(args.binary, Path(root), tuple(args.size), f'http://127.0.0.1:{server.server_port}{TARGET}')
        finally:
            server.shutdown()
    print('Switches, external handler preservation, GIO, single instance, cold and warm loopback passed.')
