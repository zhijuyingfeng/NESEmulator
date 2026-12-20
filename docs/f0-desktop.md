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
  D-pad = 方向）；均可在 Controls 页重新绑定、恢复默认。手柄左摇杆同样控制
  D-pad（死区 50%）。SDL 未识别为 Gamepad 的控制器回退为原始 joystick 布局
  （按钮 0/1 = A/B，Xbox 布局 Back/Start 在 6/7，PlayStation 布局在 8/9，
  hat 0 与左摇杆控制方向）；热插拔自动检测，Controls 页有 Refresh 按钮。
  支持同时连接两个手柄：第一个已连接的手柄驱动 NES 端口 0（与键盘合并），
  第二个驱动端口 1；连接期间分配保持稳定，Game/Controls 页分别显示 Player 1/2；
  按键映射表由两个手柄共用。macOS 上若手柄已连接但未列出，请在 系统设置 →
  隐私与安全性 → 输入监控 中允许本应用。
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
  libxi-dev libxss-dev libxtst-dev libxfixes-dev libxinerama-dev libxdamage-dev \
  libxrender-dev libx11-xcb-dev libxmu-dev libxt-dev \
  libwayland-dev libxkbcommon-dev wayland-protocols \
  libgl1-mesa-dev libegl1-mesa-dev \
  libasound2-dev libpulse-dev libudev-dev libdbus-1-dev libibus-1.0-dev
```

没有 root 权限时，可把 CMake 与上述 `-dev` 包解压到用户目录（如
`~/.local/opt/cmake-*` 与 `~/.local/sysroot`），然后设置：

```bash
export PATH="$HOME/.local/opt/cmake-3.31.6-linux-aarch64/bin:$PATH"
export PKG_CONFIG_PATH="$HOME/.local/sysroot/usr/lib/aarch64-linux-gnu/pkgconfig:$HOME/.local/sysroot/usr/share/pkgconfig"
export PKG_CONFIG_LIBDIR="$PKG_CONFIG_PATH"
export PKG_CONFIG_SYSROOT_DIR="$HOME/.local/sysroot"
export CMAKE_PREFIX_PATH="$HOME/.local/sysroot/usr"
# CMake 的 FindALSA 等直接按库名查找；把多架构 lib 目录链接到 sysroot/usr/lib。
for f in "$HOME/.local/sysroot/usr/lib/aarch64-linux-gnu/"*.so; do
  ln -sf "aarch64-linux-gnu/$(basename "$f")" "$HOME/.local/sysroot/usr/lib/$(basename "$f")"
done
# 只解压 -dev 包时 lib*.so 可能指向不存在的运行库；改指到系统的 lib*.so.N。
for f in "$HOME/.local/sysroot/usr/lib/aarch64-linux-gnu/"*.so; do
  if [ ! -e "$f" ]; then
    base="$(basename "${f%.so}")"
    target="$(ls /usr/lib/aarch64-linux-gnu/${base}.so.* 2>/dev/null | head -n 1)"
    [ -n "$target" ] && ln -sf "$target" "$f"
  fi
done
```

`cargo build -p nes-app`（debug）与 `cargo build --release -p nes-app` 都需要这些
环境变量；首次构建 SDL3/egui 较慢（Pi 4 上 release 约 10 分钟量级）。修改 sysroot
或开发包后需要删除 `target/*/build/sdl3-sys` 让 SDL3 重新配置/编译（CMake 会缓存
上一次探测结果）。

## 运行

```bash
cargo run --release -p nes-app -- game.nes
cargo run --release -p nes-app -- --help
```

无显示/音频环境下的冒烟模式（CI 使用）：

```bash
SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy NES_APP_DATA_DIR="$(mktemp -d)" \
  ./target/release/nes-app --smoke-frames 120 tests/roms/nestest.nes
# smoke: ui_frames=120 emulated_frames=120 rom_loaded=true texture=true audio_samples=... renderer=Canvas
```

`--smoke-frames N`（N ≥ 1）不按 60 Hz 休眠，运行 N 个 UI 帧后打印统计并退出；
冒烟模式下每个 UI 帧确定性推进一个模拟帧（不依赖 wall-clock），断言
`emulated_frames == N`，未加载 ROM 时返回非 0。dummy 视频驱动下渲染器自动回退到
SDL 软件 renderer（`renderer=Canvas`）。冒烟结束前还会对槽 6 执行一次“写存档 →
读档 → 重新序列化并与写前字节比较”的往返检查（`save_slot_bytes` 为存档大小）。
`NES_APP_DATA_DIR` 可把设置/存档目录重定向到临时目录，避免污染用户配置。

Pi 4 release 实测（nestest，dummy 视频/音频，120 个 UI 帧）：

```text
smoke: ui_frames=120 emulated_frames=120 rom_loaded=true texture=true
       audio_samples=95778 renderer=Canvas save_slot_bytes=14900
       events_ms=4 run_ms=955 paint_ms=2018
```

`run_ms` 含核心 120 帧、纹理上传和音频 drain（约 8 ms/帧，其中核心约
6.9 ms）；`paint_ms` 是 SDL 软件 renderer 在 dummy 驱动上的绘制成本（约
17 ms/帧），真机有 GLES3/GL 时使用 glow 后端，远低于此值。构建时若系统没有
ALSA/PulseAudio 开发包，SDL3 会静默关闭对应后端（只剩 dummy）；发布构建应确认
二进制包含目标平台的音频驱动。

## 测试

`cargo test -p nes-app` 覆盖：

- 设置 JSON 往返、顶层与嵌套缺省字段补全、越界值钳制、原子写入无残留临时文件；
- 默认键盘映射覆盖全部 8 个按键且键位互不重复；手柄映射每个按键都有条目；
  部分手柄映射会被补全；快捷键键位（F1/F5/F9）不可绑定；
- 存档路径按 ROM 哈希与槽号稳定区分；
- 键盘与手柄输入合并、空输入；两个手柄分别驱动端口 0/1（无设备时为空）；
- 音频单声道→立体声交错（含 NaN/越界样本）、音量钳制/非有限值静音、0.35 秒队列
  上限判定；
- 命令行参数解析（ROM、`--smoke-frames`（必须 ≥1）、`--help`/`--version`、非法参数）。

外部验证：

- `cargo test --workspace --exclude nes-app`（core/headless 全量测试，三平台 CI 矩阵）；
- `cargo test -p nes-app` + release 构建 + dummy 驱动 smoke（Linux CI 桌面 job）；
- 真机验收（F0 退出标准）：Linux 上用键盘和手柄完整玩一局、存档/读档、设置
  持久化。本机（Pi 4，无显示/音频/手柄）无法完成该项，需在有外设的会话中确认。

## 已知限制（F0）

- 仅 Linux 开发验证；Windows/macOS 打包与三平台 CI 构建属于 F1。
- 渲染后端默认只启用 glow（GLES3/GL32）与 SDL Canvas 回退；wgpu 后端未启用
  （可在 F1/F2 需要时开启 `wgpu-backend`）。
- 文件对话框以应用窗口为父窗口（macOS 上关闭选择器后焦点回到游戏窗口）；窗口焦点
  变化、ROM 加载/重置、热插拔、SDL 检测到手柄但槽位未分配、加载后首次收到手柄按键
  都会写入 `<数据目录>/nes-app.log`（超过 512 KiB 轮转为 `.log.1`）。若遇到手柄失效，
  可查看该日志。ROM 切换时会重新扫描手柄槽位（清理断开的设备、填充空槽；已连接的
  手柄句柄保持不变）。手柄热插拔通过 SDL 事件与约 1 秒一次轮询刷新；未处理 SDL 手柄映射数据库的
  自定义映射，仅使用 SDL 默认映射 + 应用内固定按键表；原始 joystick 回退按
  设备名（Xbox/其他）推断 Back/Start 索引；不支持连发与震动。
- 无触屏虚拟手柄（移动端阶段再加）。
- Nintendo Switch 2 手柄（Switch 2 Pro Controller、Joy-Con 2、Switch 2 GameCube
  手柄）暂不支持：它们使用 Nintendo 专有 BLE 协议，macOS 不会把它们暴露为标准
  HID/GameController；SDL 3.4.22 的 Switch 2 驱动只支持 USB 且需要 libusb（蓝牙
  路径明确返回 “not supported over Bluetooth”），而 macOS 打包构建未启用 libusb。
  Switch 1 Pro Controller/Joy-Con 1、Xbox、DualShock/DualSense 等标准 HID 手柄
  可正常使用两个。若第三方提供标准 HID/XInput 模式，或通过桥接工具把 Switch 2
  手柄映射成标准手柄，则可能可用。
- 电池备份 PRG RAM（`.sav`）尚未自动持久化；F0 只提供即时存档/读档（v4 状态）。
- 暂停状态不跨启动保存；加载 ROM/读档总是回到运行状态并清除旧画面（避免暂停时
  出现空白/旧首帧）。读档会清除队列中的旧音频。
- 快捷键键位（F1/F5/F9/F11）不可绑定为游戏按键；手柄映射固定为 SDL 默认映射下的
  物理按键表。
- 设置/存档使用临时文件 + 重命名写入；若写临时文件失败或进程在写入时被杀，
  可能留下 `.tmp` 文件，不影响原文件。
- 音频队列采用“超过 0.35 秒清空”的简单策略，无动态重采样/音频时钟同步。
- 帧缓冲读取自核心的 `run_frame` 返回值，存档不包含帧缓冲（与核心 v4 一致）。
- 只接受 `.nes` 文件，不直接读取压缩包。
