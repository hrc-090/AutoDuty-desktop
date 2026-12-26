# AutoDuty 桌面版

AutoDuty 2.0.0 使用 Rust 和 Tauri 2 处理排班、Excel 工作簿和通知，保留 Vue 与 WinUIonWeb 界面。值日表、别名表、配置和发送记录保存在本机。

[下载 Windows x64 正式版](https://github.com/hrc-090/AutoDuty-desktop/releases/latest) · [发行说明](RELEASE_NOTES.md)

## 安装和升级

- 运行 `AutoDuty-Setup-2.0.0.exe`，或把 `AutoDuty-Portable-v2.0.0.zip` 完整解压后运行根目录的 `AutoDuty.exe`。两种方式都需要 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。
- 从 1.x 升级前请保存草稿、备份表格、停用旧版的定时发送、开机启动及协议注册，再从托盘退出旧版。新版使用 `%APPDATA%\com.hrc090.autoduty`。当新版数据尚未创建，且 `%APPDATA%\AutoDuty` 中有值日表时，首次启动会复制旧工作簿、有效的 API 地址、切换时间、主题、模板及最多 100 条发送结果摘要。旧版文件保持原样。
- Preview 使用 `%APPDATA%\com.hrc090.autoduty.preview`。如需沿用其中的工作簿，请分别在「值日表」和「别名表」中导入。若自动迁移失败，请在确认旧文件无误后手动导入并核对设置。
- 新版默认关闭定时发送、开机启动、隐藏启动和 `duty://` 协议注册。启用前请核对表格与通知接收地址，避免重复发送。关闭主窗口后程序保留在托盘，点击图标可恢复界面，右键选择「退出」可完全关闭。移动或移除免安装版前请先关闭协议注册和开机启动。

## 开始使用

首次全新安装会生成示例表。进入「值日表」，点击「分配日期」并确认，回到「首页」选择对应日期即可预览。预览无需填写 API 地址。需要发送时，在「设置」中填写接收端地址并保存。程序以 UTF-8 原文发送 HTTP POST，沿用 `application/x-www-form-urlencoded` 内容类型，不自动跟随重定向。

## 排班和发送

- 交接区间从起日的切换时刻开始，在结束日的切换时刻前结束。以 18 点为例，`6.1-6.2` 对应 6 月 1 日 18 点到 6 月 2 日 18 点前，查询 6 月 2 日时显示这组。单日期直接按目标日期查询。
- 续排从上一组的结束时刻接班。已有表格可用短日期，跨学年请优先写完整年份，如 `2026-12-31~2027-01-01`。自动分配会写完整年份。
- 首页的发送按钮使用当前预览中的日期和内容。手选日期不影响定时、托盘或协议触发，修改模板则会同步到定时发送。重名未确认、日期重叠或实际内容与预览不一致时不会发送。
- 在值日表点“自动填充姓名”可选择重名候选，选好后保存。日期分配或姓名填充会先保存当前表格，保存失败时保留草稿。
- 点击单元格后可粘贴从 Excel 复制的多行多列。Enter 和 Shift+Enter 在同列移动，Ctrl+S 保存。草稿只保存在本机，发送使用已保存的表格。导入会替换当前表格，导入前请保留原始工作簿，程序主要使用首张工作表的值。
- 发送记录保留最近 100 次的目标日期、触发时间、来源和结果，可按是否发送成功筛选。成功以接收端返回 HTTP 成功状态为准。

## 构建与测试

需要 Node.js 22.12 以上或 24、Rust 1.94 以上稳定版，以及 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)。以下命令均从仓库根目录执行。

```sh
npm ci --prefix frontend
npm run build:rust --prefix frontend
cargo test --manifest-path src-tauri/Cargo.toml --locked --workspace --features custom-protocol
cargo clippy --manifest-path src-tauri/Cargo.toml --locked --workspace --all-targets --features custom-protocol -- -D warnings
cargo build --manifest-path src-tauri/Cargo.toml --locked --features custom-protocol
```

使用 `npm run tauri --prefix frontend -- dev` 启动开发环境。仅测试业务逻辑时可单独运行 `cargo test --manifest-path src-tauri/Cargo.toml --locked -p autoduty-core`。

### Windows x64 打包

安装 Visual Studio C++ 生成工具、Windows SDK 和 Rust MSVC x64 工具链。执行以下命令以运行兼容性测试并构建安装程序与免安装目录。

```sh
npm ci --prefix resources/app
npm test --prefix resources/app
npm run dist:win --prefix resources/app
```

`scripts/package-windows.cjs` 检查版本、构建前端、运行 Rust 测试并生成 NSIS 安装程序。输出位于 `release/`。已有的 Windows 发布工作流将 `release/win-unpacked` 中的内容打包，保留根目录中的 `AutoDuty.exe` 以兼容 1.x 更新器。GitHub 托管的 Windows 构建机会在全新环境中安装并启动两个版本，验证 WebView2 界面、配置和表格读取。

### 桌面及兼容性测试

Linux 桌面测试需要 Python 3、WebKitWebDriver、Xvfb、D-Bus、Openbox 和 xdotool。用普通用户在独立图形会话中运行。测试使用临时数据目录及本机 HTTP 回环接收端，覆盖实际窗口操作、Excel 冲突处理、发送、隐藏启动和窗口重开。

```sh
xvfb-run -a dbus-run-session -- sh -c 'openbox >/dev/null 2>&1 & python3 frontend/test/tauri.py src-tauri/target/debug/autoduty'
```

原有 Electron 代码保留用于回归测试。安装两套 npm 依赖后，`npm run build --prefix frontend` 会重新生成 `resources/app/dist`。随后可在 `frontend` 目录中运行 `npx playwright install chromium` 和 `npm run test:ui`。测试使用模拟的 Electron 接口和临时数据。

## 代码结构

- `src-tauri/core` 提供排班、姓名匹配、Excel 读写、一次性数据迁移、配置、通知和发送记录。
- `src-tauri/src` 管理窗口、托盘、单实例、系统设置和 IPC。耗时操作在工作线程运行。
- `frontend/src/autoduty/useAutoduty.js` 负责前端通信。Rust 版前端写入 `frontend/dist`。
- 2.0.0 通过设置页打开 GitHub 最新正式版下载页。要部署签名更新，构建时需同时提供 `AUTODUTY_UPDATE_PUBLIC_KEY` 和 HTTPS 地址 `AUTODUTY_UPDATE_ENDPOINT`，发布端需配套生成签名和更新清单。
