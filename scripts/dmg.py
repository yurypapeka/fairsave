#!/usr/bin/env python3
"""Образ диска: приложение, ссылка на «Программы» и раскладка окна.

    scripts/dmg.py <FairSave.app> <образ.dmg>

Раскладку Finder читает из .DS_Store. Tauri просит записать её сам Finder (AppleScript): на раннере GitHub это
работает через раз, на своём Mac требует разрешения. Поэтому файл пишем сами: заголовок, таблица блоков и один
лист B-дерева с записями.
"""

import plistlib
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

WINDOW = (540, 380)
ICON_SIZE = 128
ICON_Y = 160


def u32(*values):
    return struct.pack(f">{len(values)}I", *values)


def blob(data):
    return b"blob" + u32(len(data)) + data


def plist(**values):
    return blob(plistlib.dumps(values, fmt=plistlib.FMT_BINARY))


def place(x, y):
    return blob(u32(x, y, 0xFFFFFFFF, 0xFFFF0000))


def ds_store(app_name):
    window = plist(
        WindowBounds=f"{{{{240, 240}}, {{{WINDOW[0]}, {WINDOW[1]}}}}}",
        ShowPathbar=False, ShowSidebar=False, ShowStatusBar=False, ShowTabView=False, ShowToolbar=False,
        ContainerShowSidebar=False,
    )
    # backgroundType 0 — обычный фон окна: в тёмной теме он тёмный
    icons = plist(
        viewOptionsVersion=1, arrangeBy="none", iconSize=float(ICON_SIZE), textSize=13.0, labelOnBottom=True,
        showIconPreview=True, showItemInfo=False, gridSpacing=100.0, gridOffsetX=0.0, gridOffsetY=0.0,
        scrollPositionX=0.0, scrollPositionY=0.0, backgroundType=0,
        backgroundColorRed=1.0, backgroundColorGreen=1.0, backgroundColorBlue=1.0,
    )
    # Записи дерева — по имени без учёта регистра, потом по коду
    records = [
        (".", b"bwsp", window),
        (".", b"icvl", b"typeicnv"),
        (".", b"icvp", icons),
        (".", b"vSrn", b"long" + u32(1)),
        ("Applications", b"Iloc", place(WINDOW[0] - 140, ICON_Y)),
        (app_name, b"Iloc", place(140, ICON_Y)),
    ]
    assert app_name.lower() > "applications"
    leaf = u32(0, len(records))
    for name, code, value in records:
        leaf += u32(len(name)) + name.encode("utf-16-be") + code + value

    # Адрес блока — смещение, в младших пяти битах — степень двойки его размера
    root, tree, page = 0x800 | 11, 0x20 | 5, 0x1000 | 12
    table = u32(3, 0) + u32(root, tree, page).ljust(4 * 256, b"\0")
    table += u32(1) + b"\x04DSDB" + u32(1)
    for power in range(32):
        free = [1 << power] if 6 <= power <= 10 or 13 <= power <= 30 else []
        table += u32(len(free), *free)

    body = bytearray(0x2000)
    body[:32] = b"Bud1" + u32(0x800, 0x800, 0x800) + bytes.fromhex("0000100c000000870000200b00000000")
    for at, size, data in ((0x20, 32, u32(2, 0, len(records), 1, 0x1000)), (0x800, 0x800, table), (0x1000, 0x1000, leaf)):
        assert len(data) <= size
        body[at : at + len(data)] = data
    return u32(1) + bytes(body)


def main():
    app, image = Path(sys.argv[1]), Path(sys.argv[2])
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp, "image")
        root.mkdir()
        # ditto, а не shutil: подпись приложения держится и на расширенных атрибутах
        subprocess.run(["ditto", app, root / app.name], check=True)
        (root / "Applications").symlink_to("/Applications")
        (root / ".DS_Store").write_bytes(ds_store(app.name))
        image.parent.mkdir(parents=True, exist_ok=True)
        create = ["hdiutil", "create", "-quiet", "-ov", "-volname", app.stem, "-fs", "HFS+", "-format", "ULMO"]
        # На раннерах hdiutil изредка застаёт образ занятым: его читает XProtect
        for left in (2, 1, 0):
            if subprocess.run([*create, "-srcfolder", root, image]).returncode == 0:
                return
            if left:
                time.sleep(10)
    sys.exit(f"hdiutil did not create {image}")


if __name__ == "__main__":
    main()
