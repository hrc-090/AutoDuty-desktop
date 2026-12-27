# AutoDuty 原生桌面版

`feature/slint-native` 使用 Rust 2024 与 Slint 1.19，业务层复用 `autoduty-core`。桌面运行时不包含 Vue、Tauri、WebView2、HTML、CSS、JavaScript、Node.js 或 .NET 依赖。Excel、排班、别名匹配、模板渲染、发送前预览校验、发送记录及 1.x 迁移逻辑保留在 `core/`。

## 构建

```sh
cargo fmt --all
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run
```

发布构建使用 `cargo build --release`。Slint 采用 GPU 加速并保留软件渲染后端。Windows 数据目录为 `%APPDATA%\\com.hrc090.autoduty`，旧版文件不会覆盖。

`core/` 提供业务服务，`src/main.rs` 绑定 Slint 事件，预览和发送在工作线程执行，`ui/main.slint` 提供 Fluent 风格导航和首页控制面板。

Linux 环境可执行核心测试和软件渲染验证。Windows 安装包、托盘、单实例、开机启动、通知和 RDP 需要 Windows runner。性能指标必须在目标 Windows 设备采集，未测得的数值不在报告中虚构。Slint 许可文件随依赖提供，发布页面需要提供 Slint attribution。

## 启动诊断

从进程入口开始，程序向当前用户桌面的 `AutoDuty.log` 追加 UTF-8 日志。每行包含本地时间和进程号。普通启动与软件渲染模式共用一个文件。排查启动问题时，请查找最后一次“启动 AutoDuty”及其后的记录。若程序在进入 Rust 主函数前被系统阻止，或桌面不可写，可能没有日志。无需保留时可在退出后删除该文件。
