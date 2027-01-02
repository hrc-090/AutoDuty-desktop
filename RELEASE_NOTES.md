AutoDuty 2.1.1 修复版支持 Windows x64 和 Linux x86-64。新版界面使用 Rust 和 Slint 构建，无需安装 WebView2。

本版改进 Windows 安装器，可自选安装目录，默认沿用已发现的旧版路径。安装器会列出其他旧版副本；覆盖未登记目录前先确认，并在发现程序仍运行时提示保存、退出后重试。系统设置增加 duty:// 强制注册按钮，接管前备份原用户级协议设置，并在关闭注册或卸载时按条件恢复。应用不再在桌面写入 AutoDuty.log。Windows 分发包由 Windows/MSVC 工具链构建。

**升级前请退出旧版（包括托盘），备份数据目录和 Excel 原件。**

## 从 2.0 升级后的变化

- 值日表和别名表默认在停止输入 1.5 秒后自动保存。切换页面和关闭窗口时也会尝试保存。遇到文件冲突或日期错误时保留草稿，自动保存后仍可撤销和重做。
- 「值日日期」移到首列，旧表在保存更改时调整列序。可在日历中补排、按交接日批量分配日期、预览导入内容，或导出含排班日历和每日分工的 Excel 月表。
- 在「系统设置」中分别控制自动保存、开机自启、URL 发送、URL 调用、定时发送、启动检查更新和桌面通知。Windows 另有托盘选项。更改后请点「保存设置」。
- 换用薄荷绿日历图标，更新侧栏、窗口、Windows 托盘和安装程序，并为 Linux 应用菜单提供多尺寸图标。

## 选择下载文件

| 平台 | 文件 | 使用方式 |
| --- | --- | --- |
| Windows x64 | [AutoDuty-Setup-x64.exe](https://github.com/hrc-090/AutoDuty-desktop/releases/download/v2.1.1/AutoDuty-Setup-x64.exe) | 运行安装程序，安装到当前用户目录 |
| Windows x64 免安装 | [AutoDuty-Portable-x64.zip](https://github.com/hrc-090/AutoDuty-desktop/releases/download/v2.1.1/AutoDuty-Portable-x64.zip) | 完整解压后运行 `AutoDuty.exe` |
| Debian 12 amd64 | [autoduty-2.1.1-amd64.deb](https://github.com/hrc-090/AutoDuty-desktop/releases/download/v2.1.1/autoduty-2.1.1-amd64.deb) | 在下载目录运行 `sudo apt install ./autoduty-2.1.1-amd64.deb` |
| Linux x86-64 免安装 | [AutoDuty-2.1.1-linux-x86_64.tar.gz](https://github.com/hrc-090/AutoDuty-desktop/releases/download/v2.1.1/AutoDuty-2.1.1-linux-x86_64.tar.gz) | 解压后运行 `./AutoDuty/autoduty` |

Linux 需要 X11 或 XWayland，关闭窗口即退出。详见 [Linux 使用说明](https://github.com/hrc-090/AutoDuty-desktop/blob/v2.1.1/README-Linux.md)。Windows 安装包未签名。可用 [SHA256SUMS.txt](https://github.com/hrc-090/AutoDuty-desktop/releases/download/v2.1.1/SHA256SUMS.txt) 校验本页上传的安装包、免安装包、图标和源码压缩包。

## 升级与使用提醒

- 从 2.1 测试版升级时，先退出应用。Windows 安装版可直接覆盖安装，安装程序会更新开始菜单和桌面的快捷方式。Debian 可直接安装上方的 DEB 包。免安装版请解压到新目录，再检查自启和协议设置。
- 从 Windows 2.0 升级时，两个版本共用数据目录，旧程序可能仍保留在电脑上。请关闭旧版后台任务并退出托盘，再启动新版。
- Windows 备份 `%APPDATA%\com.hrc090.autoduty`，Linux 默认备份 `$HOME/com.hrc090.autoduty`。安装版和免安装版共用用户数据。请先在旧版中关闭定时发送、自启和协议注册，避免重复发送。
- **仅处理 Excel 第一张工作表的值。** 保存会重建工作簿，公式、样式和其他工作表不会保留。修改前自动备份，每种表保留最近 5 份。
- 开机自启、定时发送和 URL 调用默认关闭。启用 URL 调用和 URL 发送后，打开 `duty://send` 会直接发送，请只打开可信来源的链接。

[使用指南](https://github.com/hrc-090/AutoDuty-desktop/blob/v2.1.1/README.md) · [测试记录](https://github.com/hrc-090/AutoDuty-desktop/blob/v2.1.1/TEST_REPORT.md)

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev/)
