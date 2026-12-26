AutoDuty 2.0 正式版已改用 Rust 和 Tauri 2。升级前请备份 Excel，关闭旧版定时发送和开机启动。

## 新版变化

- 沿用 Vue 和 WinUIonWeb 界面。排班、Excel 读写和通知由 Rust 处理，关闭主窗口后释放 WebView，托盘和定时任务继续运行。
- 手动发送前重新核对预览。表格已被其他程序修改时，保留编辑草稿并提示处理冲突。
- 发送记录在本机保留最近 100 条结果摘要，不记录通知正文或 API 地址。

## Windows x64 下载

- **安装版** · 运行 `AutoDuty-Setup-2.0.0.exe`。
- **免安装版** · 将 `AutoDuty-Portable-v2.0.0.zip` 完整解压到固定目录，运行根目录中的 `AutoDuty.exe`。
- 需要 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。程序未做 Windows 代码签名，请从本页下载并用 `SHA256SUMS.txt` 核对文件。后续更新请在「设置」中打开 GitHub 发布页。

## 从旧版升级

使用 1.0.0 或 1.0.1 时，旧版更新器只下载第一个附件。请在本页手动选择合适的安装版或免安装版。

1. 在 1.x 或 Preview 中保存草稿，关闭定时发送和开机启动，再从系统托盘退出。如果使用了 `duty://`，请先在旧版中取消注册。旧版可能仍保留在电脑上。
2. 安装版与免安装版共用 `%APPDATA%\com.hrc090.autoduty`。首次启动时，若此目录没有新版数据且检测到 `%APPDATA%\AutoDuty\值日表.xlsx`，程序会复制 1.x 工作簿、常用设置和最近 100 条有效发送记录，保留旧版文件。未保存的草稿不迁移。
3. Preview 的数据单独存放在 `%APPDATA%\com.hrc090.autoduty.preview`。如需使用，先备份，再在新版的「值日表」「别名表」中分别导入。导入会替换对应表格，只读取首张工作表的值。
4. **定时发送、开机启动和协议注册默认关闭。** 核对排班、模板、切换时间与接收地址后，再按需启用。请避免两个版本同时发送。
