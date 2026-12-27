# 功能测试记录

- `cargo test --workspace` 通过。核心业务与迁移、发送、工作簿测试共 22 项通过。
- 新增 `src/grid.rs` 测试覆盖草稿日志恢复、撤销、重做、编辑边界和外部版本冲突。
- `cargo clippy --workspace --all-targets -- -D warnings` 通过。
- Linux 软件渲染窗口实际运行并截图，首页和值日安排表均已检查。
- Windows x64 Release 交叉编译通过，NSIS 安装包和便携可执行文件已生成并写入 `release/SHA256SUMS.txt`。
- Windows Server 2022 VM 本次停在登录锁屏，SSH 不可达，因此托盘、通知、单实例、RDP 运行结果没有冒充通过。
