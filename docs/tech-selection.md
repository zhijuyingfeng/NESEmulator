# NES 模拟器跨平台技术选型

- 日期：2026-12-19
- 目标平台（优先级从高到低）：macOS → Linux → Windows → Android → iOS → Web → HarmonyOS（最低，但需纳入架构考虑）
- 当前开发机：Raspberry Pi（aarch64，Debian 13），已安装 Rust 1.100.1 stable

---

## 1. 结论（TL;DR）

**推荐方案：Rust 全栈，纯 Rust 模拟器核心 + SDL3 平台层 + egui 界面（`egui-sdl3`，OpenGL/GLES 后端），一套代码覆盖全部目标。**

| 层 | 选型 | 理由 |
|---|---|---|
| 模拟器核心 | 纯 Rust 库 crate（`nes-core`，MSRV 1.85），当前使用 `std`，依赖 `serde`/`postcard` | 安全、无 GC、确定性、便于单元测试；可被任意前端/平台复用（`no_std + alloc` 仍是后续可选项） |
| 平台层 | SDL3（Rust `sdl3` 0.23，从源码静态构建；`egui-sdl3` 0.5 / egui 0.38 需要 Rust 1.95） | 同一套窗口/输入/音频/手柄/触摸代码覆盖 Win/macOS/Linux/Android/iOS，**并且 SDL3 上游已正式支持 HarmonyOS/OpenHarmony**；Web 采用 wasm-bindgen 薄壳（ADR 0002），不依赖 SDL3 |
| UI | egui（`egui-sdl3`，glow 后端） | 纯 Rust、即时模式、支持触屏；桌面/移动共用；Web 端为 HTML/Canvas 薄壳（`web/`），不共享 UI 代码；未来做 CRT shader 时再换成 SDL3 GPU / wgpu 渲染 |
| Web | Rust → `wasm32-unknown-unknown` + `wasm-bindgen`（F2 采用，见 ADR 0002）；Emscripten/SDL3 为后备 | 核心不变；`crates/nes-web` 导出 `WebEmulator`，`web/` 用 Canvas 2D/WebAudio/IndexedDB 薄壳；Emscripten+SDL3 的门槛（emsdk、主循环、glow 与 wasm-bindgen 目标不一致）见 ADR |
| HarmonyOS | SDL3 官方 `openharmony-project` 壳（ArkTS host）+ OHOS NDK CMake + Rust `aarch64-unknown-linux-ohos` | 上游 SDL3 已支持 HarmonyOS 5.0.4 (API 16)+；Rust 的 OHOS target 已是 Tier 2，`rustup` 可直接装 `rust-std` |
| 序列化 | serde + postcard（或 bincode） | 存档/回放/rewind，确定性 |
| 测试 | nestest、blargg 系列等测试 ROM + golden master | 用测试 ROM 作为准确度规范 |

**不推荐作为主方案：**

- **Flutter UI + Rust 核心**：UI 和移动端体验最好，但引入 Dart/Rust 双栈，视频纹理、低延迟音频需要逐平台插件；鸿蒙靠 OpenHarmony Flutter SIG 的社区分支（已有 3.41.9 适配），长期跟进成本高。适合 UI 精致度优先、团队熟悉 Flutter 的情况。
- **Tauri 2 + Web UI**：桌面/移动/Web 都能做，但游戏手柄、音频延迟、文件系统都隔着 WebView；**鸿蒙没有官方 Tauri 目标**，只有社区用 ArkWeb 的探索，无法真正“一次编写全端”。
- **winit + wgpu + egui**：现代 Rust 桌面/Web 组合（RustyNES 就是这个前端），但 **winit 的 OpenHarmony 支持还是 draft PR**，鸿蒙会变成另一套壳，违背“纳入架构考虑”的初衷。
- **C++ + SDL3 + Dear ImGui**：技术上最成熟、参考实现最多，但既然已经装了 Rust，且核心用 Rust 能少一整类内存安全问题，两套语言栈没必要。

---

## 2. 候选方案对比

评分：★★★★★ 最好，★ 最差；「鸿蒙」一列只看是否能以合理成本覆盖。

| 方案 | 技术栈 | 6 个主目标 | 鸿蒙 | UI/交互 | 性能/延迟 | 维护成本 | 总评 |
|---|---|---|---|---|---|---|---|
| **A. Rust + SDL3 + egui（推荐）** | Rust 单一语言 | SDL3 全支持 | SDL3 上游官方支持；需 ArkTS 壳 + 签名 | 即时模式 UI，需自绘触屏手柄 | 好，直接控制音频/手柄 | 低，一套代码 | ★★★★★ |
| B. Rust core + Flutter | Rust + Dart | Flutter 官方支持 | 社区 Flutter OHOS 分支 | 最好，原生质感/动画 | 中上（纹理/音频需插件） | 中高，多平台插件 | ★★★★ |
| C. Rust core + Tauri 2 | Rust + Web | 官方支持桌面/Android/iOS | 无官方支持，社区 ArkWeb 探索 | 好（Web 技术） | 中（WebView/WebAudio） | 中 | ★★★ |
| D. Rust + winit/wgpu/egui | Rust | winit 全支持 | 未合入（draft PR） | 好 | 好 | 中（鸿蒙另做壳） | ★★★☆ |
| E. C++ + SDL3 + ImGui | C++ | SDL3 全支持 | SDL3 上游支持 | 够用 | 最好 | 中（构建/安全） | ★★★★ |
| F. 复用 libretro 核心 + 前端 | C/C++/Rust | 取决于前端 | 取决于前端 | 取决于前端 | 成熟 | 低（但是“套壳”不是自研） | ★★★ |

### 关键事实核查（2026-12）

- **SDL3 鸿蒙**：上游 wiki 有 [README-harmonyos](https://wiki.libsdl.org/SDL3/README-harmonyos)，实测华为 Mate 80，支持 HarmonyOS 5.0.4（API 16）及以上；支持 GLES3、Vulkan、SDL3 GPU API、OHAudio、触摸/多点触控/键鼠、`SDL_GetPrefPath` 等。仍为 TODO：**Joystick（手柄）、Dialog（文件对话框）、Haptic、Orientation 事件**等。
- **Rust 鸿蒙目标**：`aarch64-unknown-linux-ohos` 为 **Tier 2**，[rustup components history](https://rust-lang.github.io/rustup-components-history/aarch64-unknown-linux-ohos.html) 显示 `rust-std` 每日可用（2026-12-18 仍 present），可直接 `rustup target add`。
- **Rust SDL3 绑定**：[`sdl3` crate](https://crates.io/crates/sdl3) 0.23.0（2026-11-28），有 `build-from-source`、`static-link`、`raw-window-handle`、`main` 等特性，仍在活跃维护。
- **UI 集成**：已有 [`imgui-sdl3`](https://github.com/SpaceManiac/imgui-sdl3)（imgui-rs + SDL3 GPU API 渲染）与 [`egui-sdl3`](https://github.com/abus-sh/egui-sdl3)（egui + SDL3，支持 OpenGL/Canvas/WebGPU 后端）。二者都是较新的小项目，需锁版本并隔离 UI 层（见风险）。
- **Flutter 鸿蒙**：[OpenHarmony Flutter SIG](https://developer.huawei.com/consumer/cn/forum/topic/0201223234884554700) 维护，已发布基于 Flutter 3.41.9 的 OpenHarmony 适配版本；不是 Flutter 官方上游。
- **KMP/CMP 鸿蒙**：华为官网 2026 年收录社区 [KMP/CMP for OpenHarmony 方案](https://developer.huawei.com/consumer/cn/blog/topic/03229562687698049)，`ohosArm64()` 目标 + 社区 Compose 渲染实现；同样不是 Kotlin 上游官方支持。
- **Tauri 鸿蒙**：2026-04 Eclipse 通讯有 [Ionic/Tauri 到 OpenHarmony 的社区探索](https://newsroom.eclipse.org/eclipse-newsletter/2026/april/bridging-ecosystem-divide-bringing-ionic-and-tauri-openharmony)，通过 ArkWeb 虚拟服务器绕过 CORS 限制，属于第三方方案。
- **winit 鸿蒙**：[winit PR #4117](https://github.com/rust-windowing/winit/pull/4117) 仍是 Draft；软渲染 `softbuffer` 的 OHOS PR 也在等 winit。
- **参考实现**：[RustyNES](https://github.com/doublegate/RustyNES) 是纯 Rust 周期精确 NES 模拟器，其 [ARCHITECTURE.md](https://raw.githubusercontent.com/doublegate/RustyNES/refs/heads/main/ARCHITECTURE.md) 对核心分层、调度模型、公开 API 有完整说明（它前端用 winit+wgpu+cpal+egui，不支持鸿蒙）；可用作核心设计的对照，但不应复制其前端选型。

---

## 3. 推荐架构

### 3.1 目录结构

```text
NESEmulator/
├── Cargo.toml                     # workspace
├── crates/
│   ├── nes-core/                  # 纯 Rust 模拟器核心，无平台依赖
│   │   ├── src/cpu/               # 2A03 CPU（6502，无 BCD）
│   │   ├── src/ppu/               # 2C02 PPU
│   │   ├── src/apu/               # APU + 音频采样输出
│   │   ├── src/mapper/            # Mapper trait + NROM/MMC1/UxROM/CNROM/MMC3...
│   │   ├── src/cartridge/         # iNES / NES 2.0 解析
│   │   ├── src/bus.rs             # 拥有 CPU/PPU/APU/mapper/RAM/open-bus
│   │   └── src/state.rs           # 序列化（存档/回退）
│   ├── nes-headless/              # 无头验证工具：测试 ROM/帧哈希/PNG/WAV 导出（无 UI 依赖）
│   ├── nes-app/                   # 共享 SDL3 前端（核心 v0.1 之后再做）
│   │   ├── src/main.rs
│   │   ├── src/ui/                # 菜单、ROM 列表、设置、触屏手柄
│   │   ├── src/audio.rs           # SPSC ring buffer + SDL audio
│   │   ├── src/video.rs           # framebuffer → egui texture / shader
│   │   └── src/input.rs           # 键盘/手柄/触屏映射
│   └── nes-ffi/                   # （可选）C ABI，给未来其他壳/平台复用
├── platforms/
│   ├── android/                   # Gradle + SDLActivity 工程
│   ├── ios/                       # Xcode 工程（链接 libSDL3 + Rust 静态库）
│   ├── harmonyos/                 # openharmony-project（ArkTS host + NDK CMake）
│   └── web/                       # wasm-bindgen 前端（index.html/app.js/pkg）
├── tests/                         # 单元测试 + 测试 ROM 运行器（ROM 不入库）
└── docs/
    ├── tech-selection.md          # 本文档
    ├── architecture.md            # 后续 ADR/设计
    └── adr/
```

### 3.2 核心边界（核心可独立运行在 Linux 上验证）

```rust
pub struct EmulatorConfig { pub region: Region, pub sample_rate: u32 }

pub struct Emulator { /* ... */ }

impl Emulator {
    pub fn new(rom: &[u8], cfg: EmulatorConfig) -> Result<Self, RomError>;
    pub fn reset(&mut self);
    pub fn run_frame(&mut self) -> &Frame;          // 256x240 RGBA8，自带缓冲区
    pub fn drain_audio(&mut self, out: &mut Vec<f32>); // 供前端按缓冲水位取用
    pub fn set_buttons(&mut self, port: u8, b: Buttons);
    pub fn save_state(&self) -> Vec<u8>;            // serde + postcard
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), StateError>;
}
```

关键约束：

- **核心是单线程、确定性的状态机**：不读系统时间、不使用线程/随机数；相同 ROM + 输入 ⇒ 逐帧、逐字节一致的画面与音频（存档/回退/回放/联机的基础）。
- **总线拥有全部可变状态**（PPU、APU、mapper、WRAM、手柄、open-bus），CPU 每周期通过总线访问；避免 CPU/PPU 互相持有导致借用冲突。
- **调度以 PPU dot 为时间基准的紧密锁步**（CPU 1 周期 = 3 个 PPU dot，NTSC）；NTSC/PAL/Dendy 时序参数用 `Region` 数据表达，不写死在热路径。
- **前端只处理**：窗口、输入、音频设备、文件选择、帧率控制（vsync / 音频驱动）、UI。不要让前端逻辑污染核心。
- **核心阶段不引入任何 UI 依赖**：CPU/PPU 从 C2 起按 PPU dot 锁步实现，避免先做简化调度再推倒重来；验证全部靠无头工具。

### 3.3 画面与音频

- 核心输出 256×240 RGBA8 帧缓冲（调色板 LUT 生成），前端上传为 egui 纹理，最近邻放大；CRT/扫描线滤镜作为后续可选 shader（egui paint callback 或 SDL3 GPU）。
- 音频：核心按 APU 时钟生成采样（直接输出 44.1/48 kHz，或先固定为内部频率再由前端重采样）；前端用 `SDL_AudioStream` 或环形缓冲 + SDL 音频回调；目标缓冲 5–15 ms，低端设备可放宽。
- 帧率：NES NTSC 为 60.0988 Hz，显示器可能 60/120 Hz，需**音频驱动节拍 + 动态速率控制**（丢补帧），不能简单 sleep 16.6 ms。
- 手柄：SDL3 GameController 映射到 8 键；键盘映射和手柄映射可配置；触屏虚拟手柄作为移动端默认输入。
- 存档/回退：核心状态序列化；回退用环形快照（每秒快照+键位距离优化，初期可做简单版）。

### 3.4 Mapper 与功能路线

- 先支持 NROM(0) → MMC1(1)、UxROM(2)、CNROM(3)、MMC3(4)，覆盖绝大多数商业游戏；后续再加 MMC5、VRC 系列、FDS 等。
- 准确度用测试 ROM 驱动：`nestest`（CPU + golden log）、blargg `cpu_instrs`、`ppu_vbl_nmi`、`apu_test`、sprite 0 hit/滚动测试等；CI 中跑回归。
- 明确“不做”的范围（如 netplay、内置 ROM、存档云同步）避免范围膨胀。

---

## 4. 各平台构建与工具链

| 平台 | Rust target | 平台壳/构建 | 注意事项 |
|---|---|---|---|
| Linux | `x86_64-unknown-linux-gnu` / `aarch64-unknown-linux-gnu` | `cargo build`，SDL3 用系统包或 `build-from-source` | 当前 Pi 可直接开发/测试 |
| Windows | `x86_64-pc-windows-msvc` | CI Windows runner 或 `cargo-xwin` 交叉编译 | SDL3 官方 CMake；MSVC 链接 Rust 静态库 |
| macOS | `aarch64-apple-darwin` / `x86_64-apple-darwin` | Xcode/CMake，SDL3 framework；可做 universal | **必须在 Mac 上构建/签名** |
| Android | `aarch64-linux-android`、`armv7-linux-androideabi`、`x86_64-linux-android` | `cargo-ndk` + Gradle + SDL3 的 SDLActivity 模板 | ROM 导入用 SAF；商店上架时用用户自选文件 |
| iOS | `aarch64-apple-ios`（+ 模拟器 target） | Rust 静态库 + Xcode 工程，链接 SDL3 静态库 | **需要 Mac + 签名**；文件导入走 Files/UTI；支持 MFi 手柄 |
| 打包 | Linux deb/AppImage、Windows zip + Inno Setup、macOS .app/dmg（可选签名/公证） | 脚本在 `scripts/package-*`；CI tag `v*` 发布 | 见 [f1-desktop.md](./f1-desktop.md) |
| Web | `wasm32-unknown-unknown` | `wasm-bindgen` 导出 `WebEmulator`，前端 JS 薄壳（Canvas 2D/WebAudio/IndexedDB）；见 ADR 0002 | 单线程即可（核心不需要线程，避免 COOP/COEP）；ROM 通过 `<input type=file>`；存档写 IndexedDB；音频需用户手势解锁；CI 用 Playwright 冒烟 Chromium/Firefox/WebKit |
| HarmonyOS | `aarch64-unknown-linux-ohos`（另有 armv7 / x86_64） | SDL3 `openharmony-project`：ArkTS host + hvigor + OHOS NDK CMake，Rust 编译成 aarch64 静态库/C 库，由 `libmain.so` 链接 | 需要 DevEco Studio（仅 Windows/macOS）处理签名证书；当前 SDL3 鸿蒙后端**无手柄/文件对话框**，先用触屏 + ArkTS 文件选择器（NAPI）；AppGallery 上架需华为开发者账号 |

**关于“考虑鸿蒙但最低优先级”的正确做法**：

1. 架构上不预留专有代码：核心不含平台分支；平台层全部走 SDL3 API，鸿蒙只是 SDL3 的一个后端。
2. 尽早做一次**跨编译 spike**（`rustup target add aarch64-unknown-linux-ohos` + 编译 SDL3 的 OHOS 端口 + 空窗口），成本很小，能提前暴露工具链问题；不需要真机也能验证到链接阶段。
3. 鸿蒙壳的 ArkTS 侧只做启动、文件导入、权限，**UI 与业务仍在共享 Rust 代码里**；避免为鸿蒙单独写第二套 UI。
4. 签名/发布放到最后；先保证“能编译、能跑同款核心”。

### CI 建议

GitHub Actions（或自建）矩阵：
`ubuntu-latest`（Linux + Web + Android 交叉编译）→ `macos-latest`（macOS + iOS 构建/测试）→ `windows-latest`（MSVC 构建）→ 独立 job 做 OHOS 交叉编译与 `wasm32` 构建。测试 ROM 不进仓库，CI 用私有 artifact/脚本下载；至少保证核心单元测试和 `cargo clippy`/`fmt` 在所有平台跑。

---

## 5. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| `egui-sdl3`/`imgui-sdl3` 是较新的第三方小项目，API 可能变 | 中 | 锁定 crate 版本；UI 通过薄封装隔离，必要时退回自绘 SDL3 UI 或 imgui-sdl3（渲染后端可切换） |
| SDL3 鸿蒙后端功能缺口（手柄、文件对话框、触觉、方向事件） | 鸿蒙体验受限（但最低优先级） | 触屏手柄为默认；文件选择用 ArkTS picker + NAPI；等上游补齐或后期自写小块原生代码 |
| iOS/macOS 必须在 Mac 上构建签名 | 当前 Pi 无法出 Apple 包 | 买/借 Mac，或用 GitHub Actions macOS runner；尽早做 iOS 模拟器验证 |
| Windows MSVC 交叉编译环境 | 构建麻烦 | 优先用 Windows runner/虚拟机；`cargo-xwin` 作为备选 |
| 音频延迟/卡顿 | 体验差 | SPSC 环形缓冲 + 音频驱动节拍 + 动态速率控制；在真机（尤其 Android 低端机、鸿蒙）实测 |
| Web 性能与体积 | 体验/加载慢 | LTO + `wasm-opt -O3`（约 121 KB wasm）；单线程 wasm 已足够 NES（Pi 4 上约 10–12 ms/帧，桌面/Apple Silicon 更快）；必要时切 Emscripten/SDL3 或加 WebGL 渲染 |
| 准确度实现拖垮进度 | 长期做不完 | 明确准确度目标（建议先对标“能正常跑大多数商业游戏 + 通过 nestest/blargg”），用测试 ROM 做门槛；Mapper 按优先级增量做 |
| ROM/版权 | 上架风险 | 不内置任何 ROM；只提供导入；文档与商店描述强调用户自备合法 ROM |
| Rust 版本迭代/OHOS 目标回归 | 构建中断 | 在 `Cargo.toml` 固定 `rust-version = "1.85"`；CI 使用 stable 并加 OHOS target 编译检查（尚未引入 `rust-toolchain.toml`） |

---

## 6. 建议里程碑

严格自底向上：**先核心（C0–C5，纯 Rust、无 UI），Core v0.1 之后再平台层与 UI（F0–F5）**。UI 不参与核心阶段，核心验收全部靠无头工具（nestest/blargg、帧哈希、PNG/WAV 导出、存档往返测试）。

- **C0–C5 核心**：地基/API → CPU → PPU+时序 → APU → Mapper → 系统精度与存档；产出 `nes-core` 库 + `nes-headless` 验证工具，Core v0.1 冻结 API。
- **F0**：共享桌面前端（SDL3 + egui）MVP。
- **F1–F5**：桌面发布 → Web → Android → iOS → 鸿蒙（最后）。
- **平台预检**（各 target + SDL3 空窗口交叉编译）在核心阶段并行限时完成，不写 UI。

> 完整阶段划分、每阶段工作项和退出标准见 [roadmap.md](./roadmap.md)。任何 UI 相关 crate 在核心阶段都不引入。

---

## 7. 待确认的问题

1. 是否接受 **Rust 全栈 + egui** 的 UI 风格，还是更看重 Flutter 那种成熟移动端 UI？
2. 第一个真正交付的目标平台是哪个？（建议 Linux 桌面 + Web，用于快速迭代和验证）
3. 功能范围：是否需要手柄支持、存档/回退、CRT 滤镜、金手指、回放、网络联机？（建议第一版只做：运行 + 音频 + 键位 + 存档）
4. 发布渠道：个人开源（itch/GitHub）还是上 App Store/Play/AppGallery/鸿蒙应用市场？
5. 准确度目标：以“大多数游戏可玩”还是“对标 Mesen 级周期精确”为验收线？

---

## 参考来源

- SDL3 HarmonyOS README: https://wiki.libsdl.org/SDL3/README-harmonyos
- rustup components history (aarch64-unknown-linux-ohos): https://rust-lang.github.io/rustup-components-history/aarch64-unknown-linux-ohos.html
- `sdl3` crate: https://crates.io/crates/sdl3
- `egui-sdl3`: https://github.com/abus-sh/egui-sdl3
- `imgui-sdl3`: https://github.com/SpaceManiac/imgui-sdl3
- RustyNES 架构文档: https://raw.githubusercontent.com/doublegate/RustyNES/refs/heads/main/ARCHITECTURE.md
- Flutter OpenHarmony 适配版本发布: https://developer.huawei.com/consumer/cn/forum/topic/0201223234884554700
- KMP/CMP for OpenHarmony: https://developer.huawei.com/consumer/cn/blog/topic/03229562687698049
- Tauri/OpenHarmony 社区探索: https://newsroom.eclipse.org/eclipse-newsletter/2026/april/bridging-ecosystem-divide-bringing-ionic-and-tauri-openharmony
- winit OpenHarmony PR: https://github.com/rust-windowing/winit/pull/4117
