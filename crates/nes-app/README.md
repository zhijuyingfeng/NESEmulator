# nes-app

共享桌面前端（SDL3 + egui），F0 MVP。核心仍为 `nes-core`（core v0.1 API），
本 crate 负责窗口、事件循环、键盘/手柄输入、SDL3 音频流、egui UI、存档/读档
与设置持久化。

- 入口：`src/main.rs`（SDL3 窗口/事件循环、参数解析、`--smoke-frames`）
- `src/app.rs`：帧节拍、输入应用、纹理上传、面板/菜单、存档槽、设置保存
- `src/audio.rs`：SDL3 `AudioStream` 输出与队列上限
- `src/input.rs`：键盘映射、SDL3 Gamepad（最多两个手柄，映射到 NES 端口 0/1）与原始 joystick 回退
- `src/settings.rs`：设置 JSON、键位/手柄映射、数据目录与存档路径

构建需要 CMake 与 Linux X11/Wayland/音频/手柄开发头文件（SDL3 从源码静态构建），
详见 [docs/f0-desktop.md](../../docs/f0-desktop.md)。

打包（F1）：图标与资源在 `assets/`，`scripts/package-linux.sh`、
`scripts/package-windows.ps1`、`scripts/package-macos.sh` 生成各平台产物，
详见 [docs/f1-desktop.md](../../docs/f1-desktop.md)。
