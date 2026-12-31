"""Verify automatic Excel saves, edit continuity, dialogs and external conflicts."""
import ctypes as ct
from pathlib import Path
import json
import tempfile
import time
from desktop import Window, arguments, strings, external_change


def close_window(w):
    # Send WM_DELETE_WINDOW even if Xvfb has no window manager.
    x11 = ct.CDLL('libX11.so.6')
    x11.XOpenDisplay.restype = ct.c_void_p
    display = ct.c_void_p(x11.XOpenDisplay(None))
    assert display.value
    class ClientMessage(ct.Structure):
        _fields_ = [('type', ct.c_int), ('serial', ct.c_ulong), ('send_event', ct.c_int),
                    ('display', ct.c_void_p), ('window', ct.c_ulong), ('message_type', ct.c_ulong),
                    ('format', ct.c_int), ('data', ct.c_long * 5)]
    client = ClientMessage(33, 0, 0, display, int(w.id), x11.XInternAtom(display, b'WM_PROTOCOLS', 0), 32)
    client.data[0] = x11.XInternAtom(display, b'WM_DELETE_WINDOW', 0)
    assert x11.XSendEvent(display, ct.c_ulong(int(w.id)), 0, 0, ct.byref(client))
    x11.XSync(display, 0)
    x11.XCloseDisplay(display)
    assert w.process.wait(timeout=15) == 0


def exercise(binary, home, size):
    w = Window(binary, home, size, manual_save=False)
    try:
        w.focus()
        assert json.loads((w.data / 'config.json').read_bytes())['autoSave']
        book = w.data / '值日表.xlsx'
        draft = book.with_suffix('.draft')
        original = book.read_bytes()
        assert strings(book)[: 6] == ['值日日期', '星期', '扫', '拖', '倒', '伞']
        w.click('值日安排')
        w.observe('已同步')
        def left(label):
            return w.observe('第 1 行 · ' + label, 'push button').queryComponent().getExtents(0)[0]
        assert left('值日日期') < left('星期') < left('扫')
        w.click('第 1 行 · 扫')
        w.type('Ada')
        w.observe('等待自动保存')
        time.sleep(0.8)
        w.type('1')
        time.sleep(0.9)
        assert draft.exists() and book.read_bytes() == original
        w.wait(lambda: not draft.exists() and 'Ada1' in strings(book), 'automatic Excel commit')
        w.observe('已同步')
        w.focused('编辑单元格', 'entry')
        assert [p.read_bytes() for p in (w.data / 'backups/duty').glob('*.xlsx')] == [original]
        w.key('ctrl+z')
        w.wait(lambda: not draft.exists() and 'Ada' in strings(book), 'undo after autosave')
        w.key('ctrl+y')
        w.wait(lambda: not draft.exists() and 'Ada1' in strings(book), 'redo after autosave')
        w.click('第 1 行 · 值日日期')
        w.type('2026-02-30')
        w.observe('草稿未保存到 Excel')
        assert draft.exists() and '2026-02-30' not in strings(book)
        w.replace('编辑单元格', '2026-02-28')
        w.click('分配日期')
        w.observe('排班预览')
        time.sleep(1.9)
        assert draft.exists() and '2026-02-28' not in strings(book)
        w.click('取消')
        w.wait(lambda: not draft.exists() and '2026-02-28' in strings(book), 'resume after review')
        w.click('第 2 行 · 扫')
        w.type('Bob')
        w.click('别名管理')
        w.observe('已同步')
        assert 'Bob' in strings(book) and not draft.exists()
        alias = w.data / 'aliases.xlsx'
        w.click('第 1 行 · 别名')
        w.type('saved-alias')
        w.wait(lambda: 'saved-alias' in strings(alias), 'alias autosave')
        w.click('第 2 行 · 别名')
        w.type('before-close')
        close_window(w)
        assert 'before-close' in strings(alias) and not alias.with_suffix('.draft').exists()
    finally:
        w.cleanup()
    w = Window(binary, home, size, manual_save=False)
    try:
        w.focus()
        w.click('值日安排')
        w.click('第 1 行 · 扫')
        w.type('local-only')
        w.observe('等待自动保存')
        external_change(book, 'Ada1', 'external')
        w.observe('版本冲突')
        time.sleep(1.8)
        assert draft.exists() and 'local-only' in draft.read_text() and 'external' in strings(book)
        w.close()
        assert 'external' in strings(book) and draft.exists()
    finally:
        w.cleanup()


if __name__ == '__main__':
    args = arguments(__doc__)
    with tempfile.TemporaryDirectory(prefix='autoduty-save-') as tmp:
        exercise(args.binary, Path(tmp), tuple(args.size))
    print('Auto-save, undo, redo, validation, review, navigation, close and conflict passed.')
