# NES 模拟器演进路线图（自底向上：核心优先）

- 日期：2026-12-19
- 配套文档：[技术选型](./tech-selection.md)
- 说明：时间估算按“单人全职、熟悉 Rust、模拟器经验一般”给出，仅用于排优先级。

## 0. 原则

1. **严格按依赖方向搭建**：`nes-core（纯 Rust，无平台依赖） → 平台层（SDL3）/ 无头验证工具 → UI（egui） → 各平台壳/打包`。UI 是核心的消费者，不能反过来影响核心设计。
2. **核心阶段不做任何 UI**：用无头（headless）工具验证——测试 ROM、内存签名、帧哈希、PNG/WAV 导出。截图/窗口留到前端阶段。
3. **先定义核心 API，再写实现**：前端只管“给我一帧、给我音频、我按键、我存档”，核心不出现窗口、路径、线程、GPU 类型。
4. **“核心完成”是分阶段可玩，不是 100% 完美**：先达到“nestest + blargg + 常见 Mapper 可玩”的 Core v0.1，再做 UI；之后精度提升和 UI 迭代可以并行继续。
5. **平台工具链预检可并行**（只验证能不能编译，不写功能），不改变“核心先完成”的顺序。

## 1. 依赖关系

```text
                    ┌──────────────────────────────┐
                    │  nes-core（纯 Rust，无 I/O）  │
                    │                              │
                    │  cartridge/iNES ── mappers   │
                    │        │                     │
                    │  bus/memory ── CPU 2A03      │
                    │        │                     │
                    │        ├── PPU 2C02（帧缓冲）│
                    │        └── APU 2A03（采样）  │
                    │                              │
                    │  时序/区域/输入/存档/确定性    │
                    └──────────────┬───────────────┘
                                   │
                 ┌─────────────────┴─────────────────┐
                 │                                   │
        nes-headless（测试/验证）            nes-app（SDL3 + egui）
        nestest/帧哈希/PNG/WAV                窗口/输入/音频/UI
                 │                                   │
               CI 门禁                     ┌────────┴────────┐
                                    平台壳：Web / Android / iOS / HarmonyOS
                                    桌面打包：Linux / Windows / macOS
```

依赖细节：CPU 通过总线访问 PPU 寄存器，所以在 C1 阶段 PPU 先以**最小 stub** 参与总线，让 CPU 能独立跑 nestest；真正的 PPU 在 C2 实现，C2 再把 CPU/PPU 接到同一条时间线上。

---

## 2. 核心阶段（C0–C5）

### C0：核心地基（约 2–4 天）

目标：把“不依赖任何 UI 的骨架”和验证手段搭好。

- workspace：`crates/nes-core`、`crates/nes-headless`（**此时不建 `nes-app`**，或只留空目录）。
- 基础类型：地址 newtype（CpuAddr/PpuAddr）、`Region`、`Buttons`、`Mirroring`、`Frame`、核心错误类型。
- 总线与内存：2KB CPU RAM、$2000–$2007 寄存器占位、$4016/$4017 手柄占位、open-bus 字段、OAM/APU DMA 钩子。
- 卡带：iNES（先）、NES 2.0 头识别、`Mapper` trait、NROM 映射。
- 核心 API 定型（先空实现）：
  ```rust
  pub struct EmulatorConfig { pub region: Region, pub sample_rate: u32 }

  impl Emulator {
      pub fn new(rom: &[u8], cfg: EmulatorConfig) -> Result<Self, RomError>;
      pub fn reset(&mut self);
      pub fn run_frame(&mut self) -> &Frame;          // 自带缓冲区，不逐帧分配
      pub fn drain_audio(&mut self, out: &mut Vec<f32>); // 前端按自身缓冲水位取用
      pub fn set_buttons(&mut self, port: u8, b: Buttons);
      pub fn save_state(&self) -> Vec<u8>;
      pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), StateError>;
  }
  ```
- `nes-headless` 雏形：`nes-headless --rom x.nes --frames N [--out frames/]`；测试 ROM 的 pass/fail 通过读 RAM 签名判定；后续加 PNG/WAV 导出。
- 测试 ROM 下载脚本（ROM 不入库）+ 无头测试框架（`cargo test` 可调用）。

退出标准：iNES 头解析、镜像模式单测通过；核心 API 编译通过；无头程序能加载 ROM 跑空循环；CI 跑 `cargo test`。

### C1：CPU 2A03（约 1–2 周）

- 寄存器 A/X/Y/SP/PC/P；全部官方指令、寻址方式、页跨越、周期数；NMI/IRQ/Reset/BRK（无 BCD 模式）。
- 测试：每条指令/寻址方式的单元测试 + **nestest golden log**（通过 `nes-headless --nestest` 逐行比对 PC/寄存器/周期/PPU 列）。注意：
  - 自动化模式：把 PC 直接设为 `$C000`（跳过 RESET 向量），约 8,991 条指令（到 `$C66E`、栈下溢）后停止；
  - golden log 共 8,991 行，从第 5,260 行起有 **146 条未文档化指令**（行首带 `*`）；只实现官方指令只能对上前 5,259 行；
  - 日志每行还带 PPU dot/scanline 列：C1 可只比对 CPU 列，或让 stub 以正确初始相位逐 dot 计数；
  - **推荐把未文档化指令提前到 C1 末尾**，直接以完整 8,991 行作为 C1 门禁；若想控制范围，则 C1 先比对官方部分（前 5,259 行）+ blargg `official_only.nes`，完整日志放到 C5 解锁。
- nestest 只验证 CPU 语义（NROM/CPU 指令），**不验证** PPU 渲染、APU、Mapper。
- CPU 只依赖总线接口；PPU 仍为最小 stub（只需能响应 $2002 等读取）。

退出标准：nestest golden log 官方指令部分（前 5,259 行）零差异；若已实现未文档化指令，则完整 8,991 行零差异；同一输入两次运行 trace 完全一致。

### C2：PPU 2C02 + CPU/PPU 时序（约 2–4 周）

- PPU 寄存器与 Loopy 滚动模型；VRAM/nametable 镜像；pattern table/attribute；调色板；背景渲染。
- 精灵（8x8/8x16、优先级、翻转、8 精灵限制）、精灵 0 命中、OAM DMA、VBlank/NMI、逐 dot 时序、奇数帧跳帧、渲染关闭行为、灰度/强调色、调色板镜像、PPU open-bus。
- CPU/PPU 以 PPU dot 为基准的锁步调度（先 NTSC）；为后续 APU 接入留出 master clock。
- 无头验证：`nes-headless --out frames/` 导出 PPM/PNG + 帧哈希；跑 blargg `ppu_vbl_nmi`、`sprite_hit`、`oam_read` 等。
- 此时仍不需要窗口、SDL、egui；画面正确性完全由导出图片和哈希判断。

退出标准：blargg PPU 测试套件通过（或明确记录未过项）；2–3 个 NROM ROM 的标题/画面在无头导出中正确且稳定；帧哈希纳入回归测试。

#### C2 遗留精度问题（已确认，后续修复）

以下问题是 C2 验收时确认的**实际精度偏差**，不是 NES 硬件的预期行为；C2 允许先记录，
但应在 C5 之前或单独的精度专项中修复（优先级从高到低）：

1. **NMI 采样与 `$2002` 取消窗口**：`vbl_nmi_timing` 的 `5.nmi_suppression`、
   `6.nmi_disable`、`7.nmi_timing` 仍有 1–2 个 PPU clock 的偏差。根因是当前
   CPU 以 3 个 PPU dot 为一批推进、NMI 在 CPU 周期起点采样，尚未做到逐 PPU dot
   的采样相位；会影响依赖精确 NMI 时序的测试和少数游戏。
2. **sprite overflow 硬件 bug**：`sprite_overflow_tests` 的 `2.Details`、`3.Timing`、
   `4.Obscure` 未通过；当前只实现了“超过 8 个精灵置 overflow”，未复现硬件的错误
   计数行为。基础溢出检测（`1.Basics`）和 `5.Emulator` 已通过。
3. **PPU open-bus 衰减**：`ppu_open_bus` 的测试期望 open-bus 位在约 600ms 内衰减，
   当前只保存最后一个字节，未实现衰减。
4. **渲染管线近似**：当前采用“行首滚动快照 + 逐像素合成”，未实现硬件的
   shift-register 背景流水线；行中写入 `$2005/$2006`、渲染期间访问 `$2007` 等
   特殊行为属于已知近似。

明确不作为缺陷处理：

- `power_up_palette`：比较的是某一台 NES 的上电随机调色板值，模拟器归零是合理选择，
  不要求匹配。
- `ppu_vbl_nmi`、`ppu_read_buffer` 未能运行：分别因为 ROM 使用 MMC1（mapper 1）
  和 CNROM（mapper 3），等待 C4 的 mapper 支持后再运行；这不是 PPU 已通过。

### C3：APU 2A03（约 1–2 周）

- 方波 ×2、三角波、噪声、DMC 通道；length/envelope/sweep；frame counter 与 IRQ；DMC DMA；非线性和混音表；高通/低通滤波。
- 采样输出：核心按 `sample_rate` 生成 f32/i16 采样；提供每帧采样数与时间基准，供前端做音频驱动节拍。
- 无头验证：导出 WAV；跑 blargg `apu_test`、`apu_reset`；对采样进行能量/长度/确定性检查。

退出标准：采样确定（同输入同哈希）；APU 测试 ROM 通过或记录差异；连续无头运行 10 分钟无异常，帧数/采样数关系稳定。

### C4：Mapper（约 1–2 周）

- MMC1(1)、UxROM(2)、CNROM(3)、MMC3(4，含扫描线 IRQ)；后续 MMC5/VRC/FDS 按需。
- Mapper 边界：mapper 持有自己的寄存器/IRQ 逻辑，接收 CPU 总线访问与 PPU A12 边沿；mapper 状态必须可序列化（供存档）。
- 无头验证：Mapper 测试 ROM、bank 切换/IRQ 单测。

退出标准：常见 Mapper 的测试 ROM 通过；无头运行自备 ROM 集合不崩；存档字段覆盖 mapper 状态。

### C5：系统精度、区域、手柄、存档与核心验收（约 1–2 周）

- （若 C1 未提前完成）CPU 未文档化指令；DMA 周期、open-bus、总线冲突；手柄 strobe/shift 读取。
- PPU/NMI/APU 边界个例补齐；区域时序（NTSC/PAL/Dendy）作为数据；先完成 NTSC，PAL/Dendy 用同一套常量接口接入。
- 存档/读档：全状态序列化（版本号 + 简单迁移）；`save → load → 跑 N 帧` 与直接跑 N 帧的**帧哈希和音频哈希一致**；确定性/回归/fuzz 测试。
- 音频驱动节拍所需接口：核心提供帧完成标志、采样时钟关系；具体 pacing 属前端。
- **Core v0.1 验收**：nestest + blargg CPU/PPU/APU 通过（或文档化未过项）；存档往返一致；用用户合法 ROM 无头跑 10 分钟稳定；API 冻结为 v0.1。

> 此时可以把 `nes-core` 独立发布成 crate/库，完全不需要任何 GUI。

### 测试 ROM：来源、使用与授权

- **nestest**：Kevin Horton（kevtris），V1.00（2004），NROM（mapper 0），24,592 字节。
  - 文档（玩法与失败码）：<https://www.qmtpro.com/~nes/misc/nestest.txt>
  - ROM 与 golden log 可从 <https://www.qmtpro.com/~nes/misc/nestest.nes> 和 <https://github.com/christopherpow/nes-test-roms> 的 `other/` 获取（2026-12-19 核对，两处 ROM 完全相同）。
  - 已核对的 SHA-256：
    - `nestest.nes`：`f67d55fd6b3cf0bad1cc85f1df0d739c65b53e79cecb7fea8f77ec0eadab0004`
    - `nestest.log`：`442c4dd5539c7e88b3fd73c7b732a7eadbd22b47c2cd9e58397ef147f64f6f8f`
  - 自动化模式把 PC 设为 `$C000`，约 8,991 条指令后停止；最终测试结果也写入 `$02/$03`（全部通过为 0）。
  - **授权**：作者未声明许可证（"No licence stated"）→ **不提交进仓库**；放在 `tests/roms/` 并 gitignore，由 `scripts/fetch-test-roms.sh` 按清单 + SHA-256 下载校验。
- **其他阶段的测试 ROM**（同样不入库，逐一下载并记录来源/授权/SHA-256）：
  - C1 补充：blargg `instr_test-v5`（`official_only.nes`、`all_instrs.nes`）、`cpu_timing_test6`、`branch_timing_tests`。
  - C2：blargg `ppu_vbl_nmi`、`sprite_hit_tests`、`sprite_overflow_tests`、`oam_read`、`ppu_open_bus`、`ppu_read_buffer` 等。
  - C3：blargg `apu_test`、`apu_reset`。
  - C4：Mapper 相关测试（如 MMC3 IRQ 测试）、`cpu_interrupts_v2`。
  - 汇总清单见 NESdev wiki「Emulator tests」：<https://www.nesdev.org/wiki/Emulator_tests> 与 <https://github.com/christopherpow/nes-test-roms>。
- 各 ROM 授权不同，逐一确认；CI 只下载测试，发布物/仓库中不附带 ROM。

---

## 3. 前端与平台阶段（F0–F5，核心 v0.1 之后）

### F0：共享桌面前端 MVP（SDL3 + egui）

- 状态：**已实现**（2026-12-19，见 [f0-desktop.md](./f0-desktop.md) 与
  [ADR 0001](./adr/0001-f0-desktop-frontend.md)）；Linux 构建、单元测试与 dummy
  驱动冒烟通过，真机键盘/手柄完整游玩待有外设的会话确认。
- 新建 `crates/nes-app`：SDL3 窗口、键盘/手柄输入、音频流（SDL_AudioStream 队列，0.35 秒上限）、egui UI（打开 ROM、暂停、重置、全屏、缩放、音量、键位/手柄映射、存档/读档菜单）。
- 帧缓冲上传为 egui 纹理；最近邻放大；配置/存档目录抽象统一。
- 性能验证：核心无头耗时 + 前端开销；低端设备留余量。

退出标准：Linux 上用键盘和手柄完整玩一局；存档/读档、设置持久化可用。

### F1：桌面发布（Linux/Windows/macOS）

- 状态：**已实现**（2026-12-19，见 [f1-desktop.md](./f1-desktop.md)）：图标
  （PNG/ICO/ICNS/运行时窗口图标）、文件关联与默认路径、Linux deb/AppImage、
  Windows zip/Inno Setup 安装器、macOS `.app`/dmg 与可选签名/公证、三平台
  `desktop-smoke` 与打包 CI、tag 发布流程；Linux 产物在 Ubuntu 22.04 上构建并冒烟
  （glibc 2.35 下限），macOS 产物已在 macOS 15 arm64 上验证启动与文件打开，Windows
  安装器/运行时随包发布，仍需在干净机器上验收；tag 发布流程已由 `v0.1.0`/`v0.1.1`/`v0.1.2` 验证。
- 打包、图标、文件关联、默认路径、macOS 签名/公证、Windows 安装器、Linux AppImage/deb；CI 三平台构建；smoke test。

退出标准：三个平台各有干净机器可安装运行的产物。

### F2：Web（wasm32-unknown-unknown + wasm-bindgen）

- 状态：**实现完成**（2026-12-19，见 [f2-web.md](./f2-web.md) 与
  [ADR 0002](./adr/0002-web-frontend.md)）：评估 Emscripten/SDL3/egui 方案成本后
  采用路线图允许的退化方案——核心复用（仅新增加性采样率 API）、`crates/nes-web`（wasm-bindgen 导出）、
  `web/` 静态前端（Canvas 2D、WebAudio AudioWorklet、IndexedDB 存档、键鼠/
  Gamepad/触屏输入、音量/区域/全屏），CI 用 Playwright 在 Chromium/Firefox/
  WebKit 上冒烟，部署到 GitHub Pages。WASM 约 121 KB（wasm-opt -O3）。
- 退出标准证据：Chrome/Firefox 由 Playwright 冒烟和 GitHub Pages 线上站点验证；
  Safari 由 CI 的现代 WebKit 验证；Safari 真机与持续 60 fps 的验收仍待人工确认
  （Pi 4 上核心约 10–12 ms/帧，60 fps 有余量）。
- 原计划：`wasm32-unknown-emscripten` + SDL3 Emscripten 端口；若集成成本高则退化
  为 `wasm32-unknown-unknown` + wasm-bindgen + web-sys 薄壳（核心不变）并写 ADR。
  该备选条件已触发并记录在 ADR 0002。

退出标准：Chrome/Firefox/Safari 可玩、60fps、存档可用。

### F3：Android

- 状态：**实现完成，真机验收待完成**（2026-12-21，见
  [f3-android.md](./f3-android.md)）：`android/` Gradle + SDLActivity 工程、
  `scripts/build-android.sh`（cargo-ndk）、SAF 文件导入与 `ACTION_VIEW` 打开、
  触屏虚拟手柄、生命周期、AAudio 低延迟、release APK/AAB 与可选签名、CI
  `android` job。本地已验证 arm64-v8a 交叉编译、debug/release APK 与 AAB；
  CI 配置为构建 arm64-v8a/armeabi-v7a/x86_64（待 CI 运行）。当前环境没有 Android 真机/模拟器，
  真机（含低端机）可玩性、音频延迟与生命周期仍需人工验收。
- 原计划：Gradle + SDLActivity、`cargo-ndk`、SAF 导入、触屏手柄、生命周期、
  AAudio 延迟、APK/AAB 签名。

退出标准：真机（含低端机）可玩、可存档、可导入 ROM。

### F4：iOS

- Xcode 工程 + Rust 静态库、Files 导入、MFi 手柄、AVAudioSession、安全区、App Store 合规（不内置 ROM/不提供 ROM 下载）。

退出标准：TestFlight 真机可完整使用。

### F5：HarmonyOS（最后）

- SDL3 `openharmony-project`（ArkTS host + NDK CMake）；Rust `aarch64-unknown-linux-ohos`；ArkTS 文件选择器经 NAPI 接入；触屏手柄；DevEco 生成签名；hvigorw 打包。
- 已知缺口：SDL3 鸿蒙后端无手柄、无文件对话框，先按触屏 + ArkTS picker 实现。

退出标准：签名 HAP 安装到 HarmonyOS 5.0.4+ 设备，能导入 ROM、玩、存档；缺口写入文档。

### F6：长期打磨（可选）

CRT/扫描线 shader、整数缩放、回退优化、手柄震动、金手指、录像/TAS、联机、成就、云存档、多语言、游戏库、兼容性数据库/自动测试。

> 前端阶段里，核心的精度修补和新 Mapper 仍可继续做，但必须有 UI 回归测试兜底；不要再让 UI 需求反向侵入核心。

---

## 4. 并行事项：平台预检（不算开发阶段）

在核心阶段任意时候（建议 C0 末尾/C2 期间）各做一次，限时 1–3 天：

- 安装/验证 `wasm32-unknown-emscripten`、Android targets、`aarch64-unknown-linux-ohos`；核心 `cargo check --target` 通过。
- 用 SDL3 的空窗口工程分别验证 Web(Emscripten)、Android、鸿蒙交叉编译与运行；iOS/macOS 在有 Mac 的 CI runner 上验证。
- 记录工具链版本和踩坑到 `docs/platform-notes.md`，避免 F2–F5 才暴露环境问题。
- 这只验证“平台壳能编译”，**不写任何 UI**，不阻塞核心进度。

---

## 5. 节奏估算与优先级

- C0–C5（核心 v0.1）约 **2–3 个月**（单人全职）。
- F0–F5（桌面 UI + 三端 + Web + 鸿蒙）约 **2 个月**；平台预检并行 2–4 天。
- 准确度长尾（MMC5/FDS、周期精确边界、性能优化）是持续投入。
- 任何时候时间紧就**砍功能范围**（Mapper、滤镜、联机），**不砍测试门禁**。
- 平台优先级：核心 > 桌面 > Web > Android > iOS > 鸿蒙。

## 6. 这一版明确“先不做”

- 核心阶段不引入 SDL3、egui、winit、wasm-bindgen 等平台/渲染依赖。
- 不做滤镜/CRT、金手指、联机、成就、主题、多语言。
- 不做移动端/鸿蒙壳；只做工具链编译预检。
- UI 阶段之前不做“好看的界面”；核心先以正确性与确定性为唯一目标。
