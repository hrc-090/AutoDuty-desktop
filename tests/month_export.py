"""Drive calendar export with an isolated save picker and inspect the actual XLSX."""

from pathlib import Path
import tempfile
import xml.etree.ElementTree as ET
import zipfile

from desktop import BODY, DATE, Window, arguments, external_change, strings


def exercise(binary, home, size):
    picker = home / "bin"
    picker.mkdir()
    script = picker / "zenity"
    script.write_text('''#!/bin/sh
set -eu
printf '%s\\n' "$@" > "$HOME/args"
case " $* " in *" --save "*) ;; *) exit 2 ;; esac
if ! test -f "$HOME/target"; then exit 1; fi
if test -e "$HOME/pause"; then
    touch "$HOME/dialog-open"
    while test -e "$HOME/pause"; do sleep 0.05; done
fi
cat "$HOME/target"
''', encoding="utf-8")
    script.chmod(0o700)
    w = Window(binary, home, size, picker_dir=picker)
    pause = home / "pause"
    try:
        w.focus()
        duty = w.data / "值日表.xlsx"
        aliases = w.data / "aliases.xlsx"
        draft = duty.with_suffix(".draft")
        w.click("值日安排")
        w.observe("已同步")
        w.click("第 1 行 · 值日日期")
        w.type(DATE)
        w.wait(lambda: draft.exists() and DATE in draft.read_text(), "typed date")
        w.click("保存")
        w.wait(lambda: not draft.exists() and DATE in strings(duty), "saved date")
        w.observe("已同步")
        w.click("第 1 行 · 扫")
        w.type("never-export-this")
        w.wait(lambda: draft.exists() and "never-export-this" in draft.read_text(), "unsaved edits")
        originals = {p: p.read_bytes() for p in (duty, draft, aliases)}
        copies = list((w.data / "backups/duty").iterdir())
        w.click("值日概览")
        w.replace("指定值日日期", DATE)
        w.observe("可复制")
        w.click("排班日历")
        w.observe("已排 1 天")
        w.observe("有草稿，日历仅显示已保存内容")
        w.click("导出月表")
        w.wait((home / "args").exists, "save picker cancellation")
        w.observe("导出月表", "push button", enabled=True)
        assert "--filename=值日安排-2026-06.xlsx" in (home / "args").read_text()
        target = home / "target"
        report = home / "六月排班.xlsx"
        assert not report.exists()
        target.write_text(str(report.with_suffix("")))
        w.click("导出月表")
        w.observe("已导出 2026-06 月表和每日分工")
        assert report.exists()
        assert BODY in strings(report) and not any("never-export-this" in s for s in strings(report))
        with zipfile.ZipFile(report) as file:
            assert file.testzip() is None
            workbook = ET.fromstring(file.read("xl/workbook.xml"))
            assert [s.attrib["name"] for s in workbook.findall(".//{*}sheet")] == ["排班日历", "每日分工"]
            for i in [1, 2]:
                page = ET.fromstring(file.read(f"xl/worksheets/sheet{i}.xml"))
                assert not page.findall(".//{*}f")
                setup = page.find("{*}pageSetup")
                assert setup.attrib["paperSize"] == "9"
                assert setup.attrib["orientation"] == ("landscape" if i == 1 else "portrait")
        assert all(p.read_bytes() == data for p, data in originals.items())
        assert copies == list((w.data / "backups/duty").iterdir())
        old = report.read_bytes()
        w.click("导出月表")
        w.observe("同名文件已存在，请换一个文件名，原文件已保留")
        assert old == report.read_bytes()

        # File events during the picker must invalidate the export and reload
        # the visible month. Keep the unsaved draft intact through both cases.
        other = home / "another.xlsx"
        target.write_text(str(other))
        pause.touch()
        w.click("导出月表")
        w.wait((home / "dialog-open").exists, "open save picker")
        w.observe("下月", "push button", enabled=False)
        external_change(aliases, "张三", "姓名已变")
        pause.unlink()
        w.observe("排班或别名已变化，请刷新日历后再导出")
        w.observe("导出月表", "push button", enabled=True)
        assert not other.exists()
        external_change(duty, DATE, "2026-06-31")
        w.observe("待核对 30 天")
        w.assert_size()
        (home / "args").unlink()
        w.click("导出月表")
        w.observe("请先处理日历中待核对的日期，再导出月表")
        assert not (home / "args").exists() and not other.exists()
        assert draft.read_bytes() == originals[draft]
        assert not (w.data / "history.json").exists()
        w.close()
    finally:
        pause.unlink(missing_ok=True)
        w.cleanup()


if __name__ == "__main__":
    args = arguments(__doc__)
    with tempfile.TemporaryDirectory(prefix="autoduty-export-") as root:
        exercise(args.binary, Path(root), tuple(args.size))
    print("Monthly export, print setup, stale workbooks, drafts, cancellation and file preservation passed.")
