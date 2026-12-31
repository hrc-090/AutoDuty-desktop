"""Exercise Excel import and backup recovery with a deterministic file picker."""

from pathlib import Path
import tempfile

from desktop import Window, arguments, external_change, strings


def exercise(binary, home, size):
    picker = home / "bin"
    picker.mkdir()
    script = picker / "zenity"
    script.write_text('''#!/bin/sh
if ! test -e "$HOME/导入示例.xlsx"; then
    touch "$HOME/picker-cancelled"
    exit 1
fi
echo "$HOME/导入示例.xlsx"
''', encoding="utf-8")
    script.chmod(0o700)
    w = Window(binary, home, size, picker_dir=picker)
    try:
        w.focus()
        w.click("值日安排")
        w.observe("已同步")
        duty = w.data / "值日表.xlsx"
        draft = duty.with_suffix(".draft")
        copies = w.data / "backups" / "duty"
        original = duty.read_bytes()
        selected = home / "导入示例.xlsx"

        # Cancel in the picker, then reject an unreadable source.
        w.click("导入")
        w.wait((home / "picker-cancelled").exists, "cancelled file picker")
        w.wait(lambda: not w.find("确认导入表格", "push button"), "closed import dialog")
        w.observe("导入", "push button", enabled=True)
        selected.write_bytes(b"invalid workbook")
        w.click("导入")
        w.observe("无法识别工作簿，请选择有效的 .xls 或 .xlsx 文件")
        w.observe("确认导入表格", "push button", enabled=False)
        w.click("取消")
        assert duty.read_bytes() == original and not copies.exists()

        selected.write_bytes(original)
        external_change(selected, "张三", "示例甲")
        w.click("第 1 行 · 扫")
        w.type("unsaved")
        w.wait(lambda: draft.exists() and "unsaved" in draft.read_text(), "local draft")
        edited = draft.read_bytes()
        w.click("导入")
        w.observe("导入示例.xlsx")
        w.observe("2 行  ·  8 列")
        w.observe("表头")
        w.assert_size()
        w.click("取消")
        assert duty.read_bytes() == original and draft.read_bytes() == edited and not copies.exists()

        # An externally changed source must never replace the user's data.
        w.click("导入")
        w.observe("确认导入表格", "push button", enabled=True)
        external_change(selected, "示例甲", "示例乙")
        w.click("确认导入表格")
        w.observe("源文件已更改，请重新预览导入内容")
        assert duty.read_bytes() == original and draft.read_bytes() == edited and not copies.exists()

        w.click("导入")
        w.click("确认导入表格")
        w.observe("导入成功，共 2 条记录")
        w.observe("已同步")
        assert "示例乙" in strings(duty) and "unsaved" not in strings(duty)
        assert not draft.exists()
        assert [p.read_bytes() for p in w.data.glob("*.draft.bak")] == [edited]
        assert [p.read_bytes() for p in copies.glob("*.xlsx")] == [original]

        w.click("备份与恢复")
        w.click("选择备份 1")
        w.click("确认恢复备份")
        w.wait(lambda: duty.read_bytes() == original, "restored before import")
        assert not (w.data / "history.json").exists()
        w.close()
    finally:
        w.cleanup()


if __name__ == "__main__":
    args = arguments(__doc__)
    with tempfile.TemporaryDirectory(prefix="autoduty-import-") as root:
        exercise(args.binary, Path(root), tuple(args.size))
    print("Excel selection, validation, preview, conflict, draft archiving and recovery passed.")
