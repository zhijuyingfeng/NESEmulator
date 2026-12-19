# ADR 0001：F0 桌面前端的窗口/UI/音频/输入选型

- 日期：2026-12-19
- 状态：已采纳（F0）

## 背景

`docs/tech-selection.md` 推荐 Rust 全栈：核心 `nes-core` + SDL3 平台层 +
egui UI（`egui-sdl3`，glow 后端），一套代码覆盖桌面/移动/Web/鸿蒙。F0 需要落地
共享桌面前端 MVP：SDL3 窗口、键盘/手柄输入、音频流、egui UI、存档/读档菜单、
设置持久化。

实现 F0 前考察了两种集成方式：

1. **eframe（winit + glow）做窗口/事件循环/egui，SDL3 只做音频、手柄和文件对话框**
   （已做编译验证：`sdl3 0.19` + `eframe 0.32` 可构建运行）。
2. **`egui-sdl3` 做窗口/事件/egui，SDL3 同时负责音频、手柄、文件对话框**。

## 决策

采用方案 2：`egui-sdl3 0.5`（egui 0.38，sdl3 0.23）：

- SDL3 窗口与事件循环由应用自己持有（`main.rs` 的 `poll_iter` 循环），窗口事件
  交给 `EguiWindow::on_event`，UI 通过 `run_ui` 在 egui 根 `Ui` 中绘制，最后
  `paint` 呈现。
- 渲染器用 `Renderer::FALLBACK_CHAIN`（GLES3 → GL32 → SDL 2D renderer）；
  SDL3 的 Canvas/GL 后端已启用，wgpu 后端暂不启用。
- 音频用 `SDL_AudioStream`（应用侧 f32 立体声、采样率与核心一致；核心单声道复制
  左右声道，SDL 负责转换到硬件格式），队列上限 0.35 秒，超限清空以限制延迟；
  无设备时自动降级静音。设备通过 `SDL_OpenAudioDeviceStream` 的默认播放设备打开，
  由流拥有并在销毁时关闭。
- 手柄用 SDL3 Gamepad 轮询（约 1 秒刷新设备列表），键位/手柄映射存在应用设置中。
- 文件对话框用 `SDL_ShowOpenFileDialog`；回调可能在 SDL 事件循环中或由平台线程
  调用，用 mpsc 通道把结果（成功/取消/错误）交回 UI 线程处理。
- 设置用 JSON（`serde_json`）写入 `SDL_GetPrefPath("NESEmulator", "nes-app")`；
  存档按 ROM 内容 FNV-1a 哈希 + 槽号存放在其 `saves/` 目录。
- SDL3 以 `sdl3-bundled`（从源码构建）+ `sdl3-static-link` 方式静态编译，避免
  依赖系统 SDL3 开发包；Linux 构建需要 CMake 与 X11/Wayland 开发头文件。

## 理由

- 与 `tech-selection.md` 的架构原则一致：平台层全部走 SDL3 API，不引入 winit
  作为第二套窗口/事件系统；后续 Web（Emscripten）、Android/iOS、鸿蒙的移植路径
  与文档一致。
- 若用 eframe，窗口和事件循环由 winit 持有，SDL3 只能做非窗口子系统，和
  “平台层全部走 SDL3”及鸿蒙路线（winit 鸿蒙支持仍是 draft PR）冲突，未来需要
  重写窗口层。
- `egui-sdl3` 提供 GL/Canvas/wgpu 多后端和自动回退，低端设备无可用 GL 时仍能
  显示 UI（SDL 软件 renderer）。

## 代价与后续

- `egui-sdl3` / `egui` 是较新的小项目，API 变动风险较高；升级时需按
  `docs/f0-desktop.md` 的构建/冒烟流程回归。必要时可退回自绘 SDL3 UI 或
  imgui-sdl3（渲染后端可切换）。
- SDL3 从源码静态构建使首次编译较慢（Pi 4 release 约 10 分钟量级），CI 中仅
  Ubuntu job 构建桌面应用；Windows/macOS 构建放到 F1 的三平台发布 job。
- 没有 root 权限且系统缺少 SDL3 开发包时，需要用户目录内的 CMake + X11/Wayland
  开发包 sysroot（环境变量见 `docs/f0-desktop.md`）。
- 未启用 `wgpu-backend`；如果 F1/F2 需要 wgpu，可在 `nes-app/Cargo.toml` 加
  `wgpu-backend` 特性并调整渲染器顺序。
- 不使用 eframe 的持久化/主题/图标等设施：设置 JSON、图标、打包都在应用/后续
  阶段自行处理。

## 备选方案

- **eframe 0.32 + sdl3 0.19**：编译验证通过，但窗口层是 winit，与平台层统一
  SDL3 的目标不符，未采用。
- **纯 SDL3 + 自绘 UI（imgui-sdl3）**：依赖更少但 UI 代码量更大，且
  `tech-selection.md` 已选择 egui，未采用。
