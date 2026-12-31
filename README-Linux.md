# AutoDuty 2.1.0-beta.4 · Linux x86-64

适用于带 X11 图形桌面的 64 位 x86 电脑。在 Debian 12 amd64 上验证。Wayland 桌面需要启用 XWayland，本构建没有原生 Wayland 后端。ARM64 和 Alpine 等 musl 环境不适用。

## 安装版

在下载目录打开终端，运行以下命令。安装后可以从应用菜单打开 AutoDuty，也可以用普通用户运行 `autoduty`。

```sh
sudo apt install ./autoduty-2.1.0-beta.4-amd64.deb
```

卸载可用 `sudo apt remove autoduty`，用户数据会保留。Debian 包管理器显示的版本为 `2.1.0~beta.4`，以保证它排在正式版之前。

## 免安装版

在有写入权限的空目录里解压。免安装版同样需要系统运行库。

```sh
tar -xzf AutoDuty-2.1.0-beta.4-linux-x86_64.tar.gz
cd AutoDuty
./autoduty
```

如果窗口黑屏或显卡初始化失败，请使用 `./autoduty --software`。安装版可运行 `autoduty --software`。两种模式都需要可用的图形会话。

此构建需要 glibc 2.35 或更高版本、OpenSSL 3、Fontconfig、X11、XKB 和图形运行库。导入和导出通过 Zenity 或 KDialog 选择文件。Debian 12 的免安装用户如缺少运行库，可执行以下命令。已有 KDialog 时可省去 zenity。

```sh
sudo apt install libc6 libgcc-s1 libfontconfig1 libssl3 libx11-6 libx11-xcb1 libxcb1 libxcursor1 libxi6 libxkbcommon-x11-0 libgl1 ca-certificates xdg-utils zenity libnotify-bin
```

## 第一次使用

- 在「值日安排」中编辑示例或导入 .xls / .xlsx 名单。第一行是表头。请保留原件，编辑保存只写回第一张表的值，不保留公式、样式和其他工作表。
- 在「排班日历」选择空白日期，点击「添加排班」，填入姓名后可直接返回日历。点击「导出月表」可生成含排班日历、每日分工的 Excel 文件。导出需选新文件名。
- 两种包共用 `$HOME/com.hrc090.autoduty`。如果设置了 `APPDATA`，程序优先使用 `$APPDATA/com.hrc090.autoduty`。免安装仅指程序，数据保存在用户目录。升级前退出程序并备份整个数据目录。配置可能包含接收地址，请妥善保管。
- 值日日期显示在首列，旧表在保存更改时才会调整列序。两张表默认在停止输入 1.5 秒后自动保存，切换页面或关闭窗口时也会尝试保存。可在「系统设置」关闭「表格自动保存」，改用 Ctrl+S。文件冲突或校验失败时保留草稿，恢复草稿后请核对并手动保存一次。
- 同一数据目录仅运行一个实例。Linux 版关闭窗口会退出，没有托盘。定时发送默认关闭，开启后需保持程序运行。
- 两个包均包含第三方许可声明 `NOTICE.txt`。安装版文档位于 `/usr/share/doc/autoduty/`。

## 系统设置

更改开关后点「保存设置」。开机自启、URL 调用、定时发送、桌面通知和启动时检查更新默认关闭。

- 「开机自启」在当前用户登录支持 XDG Autostart 的桌面时启动。对应文件为 `$XDG_CONFIG_HOME/autostart/autoduty.desktop`。
- 「URL 发送」是接收地址的总开关。关闭后仍保留地址，暂停手动、定时和协议发送，仍可预览、复制和导出。
- 「URL 调用」允许其他应用打开 `duty://send` 或 `duty://send/`，直接使用自动日期和已保存模板发送，无二次确认。请仅从可信来源打开链接。程序未运行时处理一次就退出。已有窗口时由原进程处理。快捷调用不支持附加参数。
- 协议注册使用 `$XDG_DATA_HOME/applications/autoduty-url.desktop` 和 `$XDG_CONFIG_HOME/mimeapps.list`。关闭时移除本程序的关联，保留其他程序。未设置这两个 XDG 变量时分别使用 `~/.local/share` 和 `~/.config`。移动程序或卸载前请先关闭「开机自启」和「URL 调用」，保存设置后再退出。
- 「桌面通知」通过 libnotify-bin 的 notify-send 显示发送结果，需桌面通知服务。桌面环境可能另有通知和默认应用策略。
