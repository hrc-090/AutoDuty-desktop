# 性能验证记录

测试日期 2026-12-27。Linux 验证使用 Xvfb 1200x800、Slint software renderer，Windows x64 工件使用 GNU 交叉编译。以下数据来自本次执行，不代表所有 Windows 硬件。

| 项目 | 实测或状态 |
|---|---|
| Windows x64 Release 主程序 | 26,768,384 bytes，约 25.53 MiB |
| 安装包 | 8,653,418 bytes，约 8.25 MiB，NSIS 压缩成功 |
| 软件渲染窗口 | 1000x680 窗口成功创建，截图已保存 `AutoDuty-native-screenshot.png` |
| 可见表格首次显示 | 示例工作簿 2 行，成功显示。万行目标未在本环境测量 |
| Windows 启动和 RDP | Windows Server 2022 虚拟机处于锁屏状态，SSH 服务未连通，未宣称通过 |
| 冷启动、内存、CPU、FPS | 未完成目标 Windows 设备测量，未填入虚构数值 |

正式发布前应在 Windows 10、Windows 11、Windows Server 2022 x64 各采集 10 次冷启动、空闲内存、托盘内存、空闲 CPU、表格首次可见耗时和交互延迟。
