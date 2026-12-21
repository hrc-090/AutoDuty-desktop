# AutoDuty 桌面版

基于 Electron、Vue 和 WinUIonWeb。业务数据使用本地 Excel 表，定时通知由 Electron 主进程执行。当前版本为 1.0.6。

## 排班和发送

- 交接区间从起日的切换时刻开始，在结束日的切换时刻前结束。以 18 点为例，`6.1-6.2` 对应 6 月 1 日 18 点到 6 月 2 日 18 点前，查询 6 月 2 日时显示这组。单日期直接按目标日期查询。
- 续排从上一组的结束时刻接班。已有表格可用短日期，跨学年请优先写完整年份，如 `2026-12-31~2027-01-01`。自动分配会写完整年份。
- 首页的发送按钮使用当前预览中的日期和内容。手选日期不影响定时、托盘或协议触发，修改模板则会同步到定时发送。重名未确认、日期重叠或实际内容与预览不一致时不会发送。
- 在值日表点“自动填充姓名”可选择重名候选，选好后保存。日期分配或姓名填充会先保存当前表格，保存失败时保留草稿。
- 点击单元格后可粘贴从 Excel 复制的多行多列。Enter 和 Shift+Enter 在同列移动，Ctrl+S 保存。草稿只保存在本机，发送使用已保存的表格。导入会替换当前表格，导入前请保留原始工作簿，程序主要使用首张工作表的值。
- 发送记录保留最近 100 次的目标日期、触发时间、来源和结果，可按是否发送成功筛选。成功以接收端返回 HTTP 成功状态为准。

## 构建和测试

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
