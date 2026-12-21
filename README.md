# NESEmulator

跨平台 NES 模拟器（Rust 核心 + SDL3/egui 前端）。核心 **C0–C5** 已完成，
core API 保持兼容（0.2.0 新增音频采样率切换 API；0.3.0 改输入/前端；0.4.0 修复审查 P0 并做性能优化）：iNES/NES 2.0、NROM/UxROM/CNROM/MMC1/MMC3、2A03 CPU、
2C02 PPU、APU 2A03、区域调度（NTSC/PAL/Dendy）、完整版本化存档/读档与帧循环。
**F0 桌面前端 MVP** 已实现（`crates/nes-app`，SDL3 窗口/输入/音频 + egui UI，
打开 ROM、暂停、重置、全屏、缩放、音量、键位/手柄映射、存档/读档、设置持久化）。
桌面端会在数据目录写入 `nes-app.log` 诊断日志（ROM 加载、重置、手柄热插拔）；
桌面端支持键盘与最多两个 SDL3 手柄（分别驱动 NES 两个控制器端口；Web 端同样支持
两个 Gamepad）。**F1 桌面发布** 已实现：图标、Linux deb/AppImage、Windows zip/Inno Setup 安装器
（含 `.nes` 文件关联）、macOS `.app`/dmg（可选签名与公证），以及三平台 CI 构建与
tag 发布流程。**F2 Web** 已实现：`crates/nes-web`（wasm-bindgen 导出）+ `web/`
静态前端（Canvas、WebAudio、IndexedDB 存档、键盘/手柄/触屏输入），CI 用
Chromium/Firefox/WebKit 冒烟并部署到 GitHub Pages。浏览器下限为 Safari/iOS 15+、
Chrome 96+、Firefox 79+。**F3 Android** 已实现（本地 arm64 构建验证；真机验收待完成）：
`android/` Gradle + SDLActivity 工程、`cargo-ndk` 构建脚本、SAF 文件导入、触屏
虚拟手柄、生命周期处理、AAudio 低延迟、APK/AAB 签名与 CI 产物；详见
[docs/f3-android.md](docs/f3-android.md)。

## 构建与测试

```bash
cargo test --workspace
cargo run -p nes-headless -- --nestest --rom tests/roms/nestest.nes
cargo run -p nes-headless -- --rom tests/roms/nestest.nes --frames 1 --out /tmp/frames
cargo run -p nes-headless -- --rom tests/roms/nestest.nes --frames 60 --wav /tmp/audio.wav

# 桌面前端（首次构建 SDL3/egui 较慢，Linux 需要 cmake 与 X11/Wayland 开发头）
cargo run --release -p nes-app -- game.nes

# 本地打包
./scripts/package-linux.sh        # deb + AppImage
pwsh scripts/package-windows.ps1  # zip + Inno Setup 安装器
bash scripts/package-macos.sh     # .app + zip + dmg（可选签名/公证）

# Web 前端（需要 wasm32-unknown-unknown 与 wasm-bindgen CLI 0.2.130）
./scripts/build-web.sh            # 输出 dist/web
./scripts/serve-web.sh            # http://localhost:8080/

# Android（需要 JDK 17+、Android SDK/NDK、cargo-ndk 与 Rust Android 目标）
./scripts/build-android.sh        # 输出 dist/android 的 release APK + AAB
```

发布：推送 `v*` tag 触发 CI 打包并创建 GitHub Release（三平台产物 + Web 静态包 +
Android APK/AAB +
`SHA256SUMS`）；当前版本见 [v0.4.0](https://github.com/zhijuyingfeng/NESEmulator/releases/tag/v0.4.0)。
产物要求：Linux glibc ≥ 2.35（在 Ubuntu 22.04 上构建）、Windows 10+ x64（随包携带
`vcruntime140.dll`）、macOS 11+ arm64（Intel 需在 x86_64 主机上构建）。

## 测试 ROM

第三方测试 ROM 不提交到仓库，用脚本下载并校验：

```bash
./scripts/fetch-test-roms.sh
./scripts/fetch-ppu-test-roms.sh
./scripts/fetch-mapper-test-roms.sh
```

## 文档

- [技术选型](docs/tech-selection.md)
- [演进路线图](docs/roadmap.md)
- [架构](docs/architecture.md)
- [PPU 测试记录](docs/ppu-tests.md)
- [APU 测试记录](docs/apu-tests.md)
- [Mapper 测试记录](docs/mapper-tests.md)
- [Core v0.1 验收记录](docs/core-v0.1.md)
- [F0 桌面前端](docs/f0-desktop.md)
- [F1 桌面发布](docs/f1-desktop.md)
- [F2 Web 前端](docs/f2-web.md)
- [F3 Android](docs/f3-android.md)
- [代码审查修复（0.4.0）](docs/review-0.4.0.md)
- [ADR 0002：Web 前端选型](docs/adr/0002-web-frontend.md)
- [ADR 0001：F0 前端选型](docs/adr/0001-f0-desktop-frontend.md)
