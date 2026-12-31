"""Check calendar navigation, saved data, conflict handling and offline copy."""

from datetime import date
from pathlib import Path
import tempfile

import pyatspi

from desktop import BODY, DATE, Window, arguments, external_change, strings

NEXT = "2026-06-02"
SECOND = "扫：钱七、拖：孙八、倒：周九、伞：吴十"


def exercise(binary, home, size):
    w = Window(binary, home, size)
    try:
        w.focus()
        w.click("值日安排")
        w.observe("已同步")
        duty = w.data / "值日表.xlsx"
        draft = duty.with_suffix(".draft")
        for i, day in enumerate((DATE, NEXT), 1):
            w.click(f"第 {i} 行 · 值日日期")
            w.type(day)
            w.wait(lambda: draft.exists() and day in draft.read_text(), "typed date")
        w.click("保存")
        w.wait(lambda: not draft.exists() and NEXT in strings(duty), "saved dates")
        w.observe("已同步")
        saved = duty.read_bytes()
        w.click("值日概览")
        w.replace("指定值日日期", DATE)
        w.observe("可复制")
        w.click("排班日历")
        w.observe("2026 年 6 月")
        w.observe("已排 2 天")
        w.observe("未排 28 天")
        w.observe("2026-06-01 周一")
        assert w.observe("查看 " + DATE, "push button").description == BODY
        w.click("查看 " + NEXT)
        w.observe("2026-06-02 周二")
        w.observe(SECOND)
        w.click("预览当天消息")
        w.observe("值日日期 " + NEXT)
        w.preview_is(SECOND)
        w.click("复制消息")
        assert w.clipboard() == SECOND
        assert not w.find("手动发送", "push button")

        # Six calendar rows must fit without covering the details or toolbar.
        w.click("排班日历")
        w.observe("2026-06-02 周二")
        w.click("下月")
        w.observe("2026 年 7 月")
        w.click("下月")
        w.observe("2026 年 8 月")
        w.click("查看 2026-08-31")
        label = w.observe("2026-08-31 周一")
        tile = w.observe("查看 2026-08-31", "push button")
        box = tile.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        assert box.height >= 40 and box.y + box.height < label.queryComponent().getExtents(pyatspi.WINDOW_COORDS).y
        w.assert_size()
        w.click("上月")
        w.observe("2026-07-31 周五")
        w.click("今天")
        today = date.today()
        w.observe(f"{today} 周{'一二三四五六日'[today.weekday()]}")
        w.click("值日概览")
        w.replace("指定值日日期", "2028-01-31")
        w.observe("值日日期 2028-01-31")
        w.click("排班日历")
        w.observe("2028 年 1 月")
        w.click("下月")
        w.observe("2028-02-29 周二")
        w.observe("未排 29 天")
        w.click("预览当天消息")
        w.observe("值日日期 2028-02-29")
        w.observe("复制消息", "push button", enabled=False)

        # Opening the calendar leaves drafts alone and reads the saved version.
        w.replace("指定值日日期", NEXT)
        w.observe("可复制")
        w.click("排班日历")
        w.observe("2026-06-02 周二")
        w.click("编辑排班")
        w.observe("已同步")
        w.observe("第 2 行 · 值日日期")
        entry = w.observe("编辑单元格", "entry")
        assert entry.queryText().getText(0, -1) == NEXT
        w.click("第 2 行 · 扫")
        w.type("draft")
        w.wait(lambda: draft.exists() and "draft" in draft.read_text(), "unsaved names")
        before = draft.read_bytes()
        w.click("排班日历")
        w.observe("有草稿，日历仅显示已保存内容")
        w.observe(SECOND)
        assert saved == duty.read_bytes()
        external_change(duty, NEXT, DATE)
        w.observe("待核对 1 天")
        w.observe("已排 0 天")
        w.observe("未排 29 天")
        w.click("查看 " + DATE)
        error = "值日日期重叠，请检查 Excel 第 2、3 行"
        w.observe(error)
        w.click("预览当天消息")
        w.observe("值日日期 " + DATE)
        w.preview_is(error)
        w.observe("复制消息", "push button", enabled=False)
        assert before == draft.read_bytes() and not (w.data / "history.json").exists()
        w.close()
    finally:
        w.cleanup()


if __name__ == "__main__":
    args = arguments(__doc__)
    with tempfile.TemporaryDirectory(prefix="autoduty-month-") as root:
        exercise(args.binary, Path(root), tuple(args.size))
    print("Calendar, six-week layout, leap month, copy, drafts and external conflicts passed.")
