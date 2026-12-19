# F0：共享桌面前端（SDL3 + egui）MVP

- 状态：实现完成（Linux 构建、单元测试、dummy 驱动冒烟通过；真机键盘/手柄完整游玩需在有显示/音频/手柄的机器上验收）
- 范围：`crates/nes-app`（core 不变，仍为 core v0.1）
- 相关：[架构决策 0001](./adr/0001-f0-desktop-frontend.md)、[路线图](./roadmap.md)

## 功能

- SDL3 窗口与事件循环（`egui-sdl3` 0.5，egui 0.38），渲染器按
  `Gles3 → Gl32 → SDL renderer` 自动回退（`Renderer::FALLBACK_CHAIN`）。
- 核心帧缓冲（256×240 RGBA8）每帧上传为 egui 纹理，最近邻缩放；可切换整数倍缩放。
- 键盘映射（默认：方向键 = D-pad，Z = A，X = B，Enter = Start，Tab = Select）与
  SDL3 Gamepad 映射（默认：South = A，East = B，Back = Select，Start = Start，
  D-pad = 方向）；均可在 Controls 页重新绑定、恢复默认。
- SDL3 音频流（`SDL_AudioStream`，f32 立体声；核心输出单声道复制到左右声道）。
  每帧从核心 drain 音频并按音量缩放；队列超过 0.35 秒时清空以限制延迟；无音频
  设备时自动静音降级。
- 菜单/面板：
  - Game：ROM 信息（mapper、格式、PRG/CHR 大小、mirroring、battery）、帧数、
    CPU cycle、音频状态；
  - Video：区域（NTSC/PAL/Dendy，切换即重载 ROM）、整数缩放、音量、全屏；
  - Controls：键盘/手柄绑定、设备名、恢复默认；
  - Saves：6 个存档槽（每 ROM 独立，文件名由 ROM 内容 FNV-1a 哈希 + 槽号组成）；
  - About：版本与快捷键。
- 顶栏：Open ROM、Pause/Resume、Reset、Save/Load（槽 1）、Fullscreen、FPS 与
  ms/frame。
- 输入方式：Ctrl+O 打开 ROM（SDL3 文件对话框，支持 `.nes`）、拖放 `.nes` 到窗口、
  命令行传入路径、启动时自动恢复最近 ROM。
- 快捷键：F5 快速存档（槽 1）、F9 快速读档（槽 1）、F11 全屏、Ctrl+R 重置、
  Ctrl+P 暂停、F1 About。
- 设置持久化：JSON（`serde_json`）存于 `SDL_GetPrefPath("NESEmulator", "nes-app")`
  下的 `settings.json`；每次修改即保存，退出时再保存一次。存档位于同目录 `saves/`。
- 帧节拍：按区域帧率（`Region::frames_per_second()`）用 wall-clock 累加器驱动核心
  `run_frame`，UI 以 60 Hz 运行；大暂停时钳制累加器避免快进。
- 暂停时停止推进核心（不消耗输入），继续时重置计时器。

## 构建

依赖由 Cargo 自动构建（SDL3 3.4.x 从源码静态编译并链接，不需要系统安装 SDL3）：

- `egui-sdl3 = 0.5`（`glow-backend`、`canvas-backend`、`sdl3-bundled`、
  `sdl3-static-link`、`default_fonts`、`links`）
- `sdl3 = 0.23`（`unsafe_textures`）
- `serde` / `serde_json`

Linux 上从源码构建 SDL3 需要 CMake 与 X11/Wayland 开发头文件，例如 Debian/Ubuntu：

```bash
sudo apt-get install -y cmake libx11-dev libxext-dev libxrandr-dev libxcursor-dev \
  libxi-dev libxss-dev libxtst-dev libwayland-dev libxkbcommon-dev wayland-protocols \
  libgl1-mesa-dev libegl1-mesa-dev
```

没有 root 权限时，可把 CMake 与上述 `-dev` 包解压到用户目录（如
`~/.local/opt/cmake-*` 与 `~/.local/sysroot`），然后设置：

```bash
export PATH="$HOME/.local/opt/cmake-3.31.6-linux-aarch64/bin:$PATH"
export PKG_CONFIG_PATH="$HOME/.local/sysroot/usr/lib/aarch64-linux-gnu/pkgconfig:$HOME/.local/sysroot/usr/share/pkgconfig"
export PKG_CONFIG_LIBDIR="$PKG_CONFIG_PATH"
export CMAKE_PREFIX_PATH="$HOME/.local/sysroot/usr"
```

`cargo build -p nes-app`（debug）与 `cargo build --release -p nes-app` 都需要这些
环境变量；首次构建 SDL3/egui 较慢（Pi 4 上 release 约 10 分钟量级）。

## 运行

```bash
cargo run --release -p nes-app -- game.nes
cargo run --release -p nes-app -- --help
```

无显示/音频环境下的冒烟模式（CI 使用）：

```bash
SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy \
  ./target/release/nes-app --smoke-frames 120 tests/roms/nestest.nes
# smoke: ui_frames=120 emulated_frames=... rom_loaded=true texture=true audio_samples=... renderer=Canvas
```

`--smoke-frames N` 不按 60 Hz 休眠，运行 N 个 UI 帧后打印统计并退出；未加载 ROM
或未执行任何模拟帧时返回非 0。dummy 视频驱动下渲染器自动回退到 SDL 软件
renderer（`renderer=Canvas`）。冒烟结束前还会对槽 6 执行一次“写存档 → 读档 →
重新序列化并与写前字节比较”的往返检查（`save_slot_bytes` 为存档大小）。
`NES_APP_DATA_DIR` 可把设置/存档目录重定向到临时目录，避免污染用户配置。

Pi 4 release 实测（nestest，dummy 视频/音频，120 个 UI 帧）：

```text
smoke: ui_frames=120 emulated_frames=243 rom_loaded=true texture=true
       audio_samples=194016 renderer=Canvas save_slot_bytes=14902
       events_ms=4 run_ms=1880 paint_ms=2034
```

`run_ms` 含核心 243 帧、纹理上传和音频 drain（约 7.7 ms/帧，其中核心约
6.9 ms）；`paint_ms` 是 SDL 软件 renderer 在 dummy 驱动上的绘制成本（约
17 ms/帧），真机有 GLES3/GL 时使用 glow 后端，远低于此值。

## 测试

`cargo test -p nes-app` 覆盖：

- 设置 JSON 往返、缺省字段补全与越界值钳制；
- 键盘/手柄默认映射完整性、每个 NES 按键都有手柄映射；
- 存档路径按 ROM 哈希与槽号稳定区分；
- 键盘与手柄输入合并、空输入；
- 音频单声道→立体声交错、音量/非有限值处理、0.35 秒队列上限判定；
- 命令行参数解析（ROM、`--smoke-frames`、`--help`/`--version`、非法参数）。

外部验证：

- `cargo test --workspace --exclude nes-app`（core/headless 全量测试，三平台 CI 矩阵）；
- `cargo test -p nes-app` + release 构建 + dummy 驱动 smoke（Linux CI 桌面 job）；
- 真机验收（F0 退出标准）：Linux 上用键盘和手柄完整玩一局、存档/读档、设置
  持久化。本机（Pi 4，无显示/音频/手柄）无法完成该项，需在有外设的会话中确认。

## 已知限制（F0）

- 仅 Linux 开发验证；Windows/macOS 打包与三平台 CI 构建属于 F1。
- 渲染后端默认只启用 glow（GLES3/GL32）与 SDL Canvas 回退；wgpu 后端未启用
  （可在 F1/F2 需要时开启 `wgpu-backend`）。
- 手柄热插拔通过约 1 秒一次轮询刷新；未处理 SDL 手柄映射数据库的自定义映射，
  仅使用 SDL 默认映射 + 应用内固定按键表；不支持摇杆模拟 D-pad/连发/震动。
- 无触屏虚拟手柄（移动端阶段再加）。
- 电池备份 PRG RAM（`.sav`）尚未自动持久化；F0 只提供即时存档/读档（v4 状态）。
- 音频队列采用“超过 0.35 秒清空”的简单策略，无动态重采样/音频时钟同步。
- 帧缓冲读取自核心的 `run_frame` 返回值，存档不包含帧缓冲（与核心 v4 一致）。
- 只接受 `.nes` 文件，不直接读取压缩包。
