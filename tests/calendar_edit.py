"""Add a leap day from the calendar, recover the draft and save it once."""

from pathlib import Path
import tempfile

from desktop import Window, arguments, strings

DAY = "2028-02-29"


def exercise(binary, home, size):
    w = Window(binary, home, size)
    try:
        w.focus()
        duty = w.data / "值日表.xlsx"
        draft = duty.with_suffix(".draft")
        original = duty.read_bytes()
        w.replace("指定值日日期", "2028-01-31")
        w.observe("值日日期 2028-01-31")
        w.click("排班日历")
        w.observe("2028 年 1 月")
        w.click("下月")
        w.observe(DAY + " 周二")
        w.click("添加排班")
        w.observe("第 3 行 · 扫")
        w.focused("编辑单元格", "entry")
        w.observe("草稿未保存到 Excel")
        assert DAY in draft.read_text() and duty.read_bytes() == original
        w.click("撤销")
        w.observe("2 行   ·   8 列")
        w.observe("已同步")
        assert not draft.exists()
        w.click("重做")
        w.observe("3 行   ·   8 列")
        assert DAY in draft.read_text()
        w.click("撤销")
        w.observe("已同步")
        w.click("排班日历")
        w.observe(DAY + " 周二")
        w.click("添加排班")
        w.focused("编辑单元格", "entry")
        w.type("Luna")
        w.wait(lambda: "Luna" in draft.read_text(), "new person's draft")
        before = draft.read_bytes()
        w.click("排班日历")
        w.observe(DAY + " 周二")
        w.observe("有草稿，日历仅显示已保存内容")
        w.observe("未排 29 天")
        w.click("添加排班")
        w.observe("第 3 行 · 值日日期")
        w.observe("3 行   ·   8 列")
        assert before == draft.read_bytes() and duty.read_bytes() == original
        w.click("保存")
        w.observe("已同步")
        assert not draft.exists() and {DAY, "Luna"} <= set(strings(duty))
        assert [p.read_bytes() for p in (w.data / "backups/duty").glob("*.xlsx")] == [original]
        w.click("排班日历")
        w.observe(DAY + " 周二")
        w.observe("已排 1 天")
        w.observe("扫：Luna")
        # Editing in the calendar must leave the original manual date alone.
        w.click("值日概览")
        w.observe("值日日期 2028-01-31")
        w.click("排班日历")
        w.observe("2028 年 1 月")
        w.click("下月")
        w.observe(DAY + " 周二")
        w.assert_size()
        w.click("预览当天消息")
        w.observe("值日日期 " + DAY)
        w.preview_is("扫：Luna")
        assert not (w.data / "history.json").exists()
        w.close()
    finally:
        w.cleanup()


if __name__ == "__main__":
    args = arguments(__doc__)
    with tempfile.TemporaryDirectory(prefix="autoduty-calendar-edit-") as root:
        exercise(args.binary, Path(root), tuple(args.size))
    print("Calendar insertion, focus, undo, redo, draft reuse, save and preview passed.")
