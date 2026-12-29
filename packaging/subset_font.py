"""Regenerate the bundled font with python3-fonttools and Debian fonts-noto-cjk."""
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

source = "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"
font = TTFont(source, fontNumber=2)
assert font["name"].getDebugName(1) == "Noto Sans CJK SC"

# Keep the UI, ASCII and common Simplified Chinese names on minimal installations.
chars = set(chr(code) for code in range(32, 127))
for lead in range(0xA1, 0xF8):
    for trail in range(0xA1, 0xFF):
        chars.update(bytes([lead, trail]).decode("gb2312", errors="ignore"))
for folder in ["src", "core/src", "ui"]:
    for path in Path(folder).rglob("*"):
        if path.suffix in (".rs", ".slint"):
            chars.update(path.read_text(encoding="utf-8"))

options = subset.Options()
options.name_IDs += [13, 14]
options.layout_features = []
options.hinting = False
subsetter = subset.Subsetter(options)
subsetter.populate(text="".join(sorted(chars)))
subsetter.subset(font)
# The subset uses its own family name to avoid collisions with full system fonts.
for entry in font["name"].names:
    if entry.nameID in (1, 3, 4, 6):
        name = "AutoDutyFallback-Regular" if entry.nameID == 6 else "AutoDuty Fallback"
        entry.string = name.encode(entry.getEncoding())
top = font["CFF "].cff
top.fontNames[0] = "AutoDutyFallback-Regular"
top[0].FamilyName = "AutoDuty Fallback"
top[0].FullName = "AutoDuty Fallback Regular"
font.save("fonts/AutoDutyFallback.otf")
