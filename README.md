# AutoDuty 桌面版

这个分支包含 [AutoDuty Preview 2.0.0-alpha.1](#rust-试用版) 和原有的 Electron 1.0.6。两版沿用 Vue 和 WinUIonWeb 界面，使用本地 Excel 工作簿。试用版由 Rust 负责排班、表格读写和通知。

## 排班和发送

- 交接区间从起日的切换时刻开始，在结束日的切换时刻前结束。以 18 点为例，`6.1-6.2` 对应 6 月 1 日 18 点到 6 月 2 日 18 点前，查询 6 月 2 日时显示这组。单日期直接按目标日期查询。
- 续排从上一组的结束时刻接班。已有表格可用短日期，跨学年请优先写完整年份，如 `2026-12-31~2027-01-01`。自动分配会写完整年份。
- 首页的发送按钮使用当前预览中的日期和内容。手选日期不影响定时、托盘或协议触发，修改模板则会同步到定时发送。重名未确认、日期重叠或实际内容与预览不一致时不会发送。
- 在值日表点“自动填充姓名”可选择重名候选，选好后保存。日期分配或姓名填充会先保存当前表格，保存失败时保留草稿。
- 点击单元格后可粘贴从 Excel 复制的多行多列。Enter 和 Shift+Enter 在同列移动，Ctrl+S 保存。草稿只保存在本机，发送使用已保存的表格。导入会替换当前表格，导入前请保留原始工作簿，程序主要使用首张工作表的值。
- 发送记录保留最近 100 次的目标日期、触发时间、来源和结果，可按是否发送成功筛选。成功以接收端返回 HTTP 成功状态为准。

## Electron 1.0.6 构建和测试

使用 Node.js 24 和 npm。前端依赖由锁文件指定，图标字体来自项目原有产物。项目不再需要单独检出 WinUIonWeb。

在仓库根目录执行以下命令。构建会重新生成 `resources/app/dist`。

```sh
npm ci --prefix resources/app
npm ci --prefix frontend
npm run build --prefix frontend
npm test --prefix resources/app
```

首次运行界面测试时，在 frontend 目录安装 Playwright 的 Chromium 浏览器。

```sh
cd frontend
npx playwright install chromium
npm run test:ui
```

界面测试打开实际构建的页面，使用临时 Excel 文件，模拟 Electron 的进程通信和通知接收端。测试不使用班级名单，也不会发送真实通知。运行完整桌面程序还需要 Electron 运行时，主入口为 `resources/app/main.js`。推送 `v1.0.6` 标签后，GitHub Actions 会构建 Windows 安装包与便携版，并发布到 GitHub Release。

## Rust 试用版

### Windows x64 快速试用

1. 运行安装程序，或将免安装 ZIP 完整解压到固定目录后运行 `autoduty.exe`。保留同目录的 `WebView2Loader.dll`。系统需要 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。本次试用包从 Linux 交叉构建，未做代码签名，尚未经过 Windows 实机验证。
2. 首次启动会生成示例表。进入“值日表”，点击“分配日期”并确认，回到“首页”选择分配到的日期，即可查看预览。无需填写 API 地址。
3. 安装版和免安装版共用 `%APPDATA%\com.hrc090.autoduty.preview`，与 Electron 版数据分开。要沿用旧数据，请先备份原始文件，在“值日表”和“别名表”中分别点击“导入 Excel”。导入只取首张工作表的值。保存时会生成新的工作簿，不保留原有格式、公式和其他工作表。
4. 试用版初始 API 地址为空，定时发送、开机启动、隐藏启动和 `duty://` 协议注册默认关闭。建议先用测试接收地址手动发送。切换到正式接收地址前，请确认原版已关闭定时发送，避免重复通知。
5. 关闭主窗口会释放 WebView，Rust 进程继续在托盘中运行。点击托盘图标或再次启动程序可重新打开窗口。要完全退出，请右键点击托盘图标并选择“退出”。移动或删除免安装版之前，请先关闭已启用的协议注册和开机启动。

### 构建和验证

使用 Node.js 24、Rust 1.94 或更新的稳定版本，以及 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)。在仓库根目录运行以下命令。前端产物写入 `frontend/dist`，原 Electron 版的 `resources/app/dist` 保持不变。

```sh
npm ci --prefix frontend
npm run build:rust --prefix frontend
cargo test --manifest-path src-tauri/Cargo.toml --locked --workspace --features custom-protocol
cargo clippy --manifest-path src-tauri/Cargo.toml --locked --workspace --all-targets --features custom-protocol -- -D warnings
cargo build --manifest-path src-tauri/Cargo.toml --locked --features custom-protocol
```

在 Windows x64 上安装 Visual Studio C++ 生成工具和 Windows SDK 后，运行 `npm run tauri --prefix frontend -- build` 生成 NSIS 安装程序。开发时可用 `npm run tauri --prefix frontend -- dev`。单独测试业务逻辑可运行 `cargo test --manifest-path src-tauri/Cargo.toml --locked -p autoduty-core`。

Linux 上的桌面集成测试需要 Python 3、WebKitWebDriver、Xvfb、D-Bus、Openbox 和 xdotool。在普通用户下运行，测试使用临时数据目录、独立的图形会话和本机 HTTP 回环接收端。它会验证 Vue 到 Rust 的调用、外部改表时的草稿保护、通知和记录，以及隐藏启动和两次关闭后重开。

```sh
xvfb-run -a dbus-run-session -- sh -c 'openbox >/dev/null 2>&1 & python3 frontend/test/tauri.py src-tauri/target/debug/autoduty'
```

### 代码分工和更新

- `src-tauri/core` 提供排班、姓名匹配、Excel 读写、配置、发送记录和定时判断，独立于 Tauri。
- `src-tauri/src` 管理窗口、托盘、单实例、文件选择、系统设置和 IPC。耗时任务在工作线程执行。
- `frontend/src/autoduty/useAutoduty.js` 对接 Tauri 和原 Electron preload。两套宿主可分别构建。
- 当前试用包只提供 GitHub 发布页入口。Windows 签名更新需要在构建时同时提供 `AUTODUTY_UPDATE_PUBLIC_KEY` 和 HTTPS 地址 `AUTODUTY_UPDATE_ENDPOINT`，发布端另需提供对应的已签名更新包。仓库原有的发布工作流仍用于 Electron 版。
