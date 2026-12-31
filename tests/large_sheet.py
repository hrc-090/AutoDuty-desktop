"""Measure a real AutoDuty window with a large synthetic, undated roster."""

from datetime import date, timedelta
import json
from pathlib import Path
import re
import tempfile
import time
import zipfile

from desktop import Window, arguments, strings


def grow(path, rows):
    """Keep AutoDuty's own sample headers, relationships and cell types."""
    tmp = path.with_suffix(".tmp")
    with zipfile.ZipFile(path) as source, zipfile.ZipFile(tmp, "w") as dest:
        for info in source.infolist():
            data = source.read(info)
            if info.filename == "xl/worksheets/sheet1.xml":
                xml = data.decode()
                first = xml.index('<row r="2"')
                last = xml.index("</sheetData>", first)
                sample = xml[first:xml.index("</row>", first)]
                assert 'r="C2"' in sample and 'r="H2"' not in sample
                header = xml[:first].replace('ref="A1:H3"', f'ref="A1:H{rows + 1}"')
                body = []
                for i in range(2, rows + 2):
                    row = re.sub(r'r="([A-H]?)2"', rf'r="\g<1>{i}"', sample)
                    body.append(row + f'<c r="H{i}"><v>{i - 1}</v></c></row>')
                data = (header + "".join(body) + xml[last:]).encode()
            dest.writestr(info, data)
    tmp.replace(path)


def rss_mib(pid):
    status = Path(f"/proc/{pid}/status").read_text()
    return round(int(re.search(r"^VmRSS:\s+(\d+) kB", status, re.M)[1]) / 1024, 1)


def elapsed_ms(start):
    return round((time.perf_counter() - start) * 1000, 1)


def exercise(binary, home, size, rows):
    fixture = Window(binary, home, size)
    try:
        fixture.focus()
        fixture.close()
    finally:
        fixture.cleanup()
    book = fixture.data / "值日表.xlsx"
    grow(book, rows)
    draft = book.with_suffix(".draft")
    original = book.read_bytes()
    metrics = {"rows": rows, "width": size[0], "height": size[1], "xlsx_bytes": len(original)}
    start = time.perf_counter()
    w = Window(binary, home, size)
    try:
        w.focus()
        w.observe("当天没有值日安排")
        metrics["dashboard_ms"] = elapsed_ms(start)
        start = time.perf_counter()
        w.click("值日安排")
        w.observe("第 1 行 · 扫", "push button", enabled=True)
        metrics["first_row_ms"] = elapsed_ms(start)
        w.observe(f"{rows} 行   ·   8 列")
        metrics["sheet_rss_mib"] = rss_mib(w.process.pid)

        w.replace("查找单元格", f"#{rows}")
        start = time.perf_counter()
        w.key("Return")
        cell = f"第 {rows} 行 · 扫"
        w.observe(cell, "push button")
        metrics["last_row_lookup_ms"] = elapsed_ms(start)
        w.click(cell)
        w.type("edited-last")
        w.wait(lambda: draft.exists() and "edited-last" in draft.read_text(), "last row draft")
        start = time.perf_counter()
        w.click("保存")
        w.wait(lambda: not draft.exists() and "edited-last" in strings(book), "last row saved")
        w.observe("已同步")
        w.observe("筛选结果  1 行   ·   8 列")
        assert w.observe(cell, "push button").description == "edited-last"
        metrics["save_ms"] = elapsed_ms(start)
        assert [p.read_bytes() for p in (w.data / "backups/duty").glob("*.xlsx")] == [original]
        saved = book.read_bytes()

        w.replace("查找单元格", "absent-text")
        w.click("筛选")
        w.observe("没有匹配的行")
        entry = w.observe("编辑单元格", "entry", enabled=False)
        assert not entry.queryText().getText(0, -1)
        w.click("清除筛选")
        w.observe("第 1 行 · 扫", "push button")
        start = time.perf_counter()
        w.click("分配日期")
        w.observe("确认分配日期", "push button", enabled=True)
        metrics["plan_ms"] = elapsed_ms(start)
        metrics["plan_rss_mib"] = rss_mib(w.process.pid)
        # A midnight or switch-hour rollover can affect the automatic date.
        w.wait(lambda: any(w.find(f"从自动日期 {d} 开始，共 {rows} 组", "label")
                           for d in (date.today(), date.today() + timedelta(days=1))), "all groups planned")
        w.assert_size()
        w.click("取消")
        w.observe("分配日期", "push button", enabled=True)
        assert book.read_bytes() == saved and not draft.exists()

        # Commit a separate plan with a known Monday start. The last handover
        # must be available through the calendar, even far outside the viewport.
        monday = date(2026, 6, 1)
        weeks, offset = divmod(rows - 1, 5)
        last = monday + timedelta(days=7 * weeks + offset)
        w.click("分配日期")
        w.replace("首个值日日期", str(monday))
        w.observe(f"从 {monday} 开始，共 {rows} 组")
        start = time.perf_counter()
        w.click("确认分配日期")
        w.wait(lambda: book.read_bytes() != saved, "all dates saved")
        w.observe("已同步")
        metrics["commit_plan_ms"] = elapsed_ms(start)
        assert any(s.endswith("~" + str(last)) for s in strings(book))
        assert saved in [p.read_bytes() for p in (w.data / "backups/duty").glob("*.xlsx")]
        w.click("值日概览")
        w.replace("指定值日日期", str(last))
        w.observe("可复制")
        w.preview_is("扫：edited-last、拖：李四、倒：王五、伞：赵六")
        start = time.perf_counter()
        w.click("排班日历")
        w.observe(f"{last} 周{'一二三四五六日'[last.weekday()]}")
        metrics["calendar_ms"] = elapsed_ms(start)
        start = time.perf_counter()
        w.click("编辑排班")
        w.observe("已同步")
        w.observe(f"第 {rows} 行 · 值日日期")
        w.observe(cell, "push button", enabled=True)
        metrics["calendar_jump_ms"] = elapsed_ms(start)
        w.click(cell)
        value = w.observe("编辑单元格", "entry").queryText().getText(0, -1)
        assert value == "edited-last" and not draft.exists()
        assert not (w.data / "history.json").exists()
        w.close()
    finally:
        w.cleanup()
    return metrics


if __name__ == "__main__":
    args = arguments(__doc__, large=True)
    if not 2 <= args.rows < 1048576:
        raise SystemExit("--rows must be between 2 and 1048575")
    with tempfile.TemporaryDirectory(prefix="autoduty-large-") as root:
        print(json.dumps(exercise(args.binary, Path(root), tuple(args.size), args.rows)))
