# 架构

> 状态：C1 已实现（在 C0 基础上加入 2A03 CPU、nestest 8,991 行全量比对）。
> 范围与阶段见 [技术选型](./tech-selection.md) 和 [演进路线图](./roadmap.md)。

```text
nes-core（纯 Rust，无平台依赖）
   ├── nes-headless（无头验证工具，C0 起）
   └── nes-app（SDL3 + egui 前端，F0 起）
          └── platforms/{web,android,ios,harmonyos}
```

依赖方向固定为 `nes-core → nes-headless / nes-app → platforms/*`；核心没有窗口、
音频设备、文件系统或 UI 依赖（`#![forbid(unsafe_code)]`）。

## 核心模块（C1）

| 模块 | 职责 | 状态 |
|---|---|---|
| `address` | `CpuAddr` / `PpuAddr` 地址 newtype | 完成 |
| `region` | `Region`（NTSC/PAL/Dendy） | 类型已定义，时序数据在 C2 填入 |
| `buttons` | 手柄按键位图（A/B/Select/Start/Up/Down/Left/Right） | 完成 |
| `frame` | 256×240 RGBA8 帧缓冲 | 完成（由 PPU 填充前为空帧） |
| `cartridge` | iNES/NES 2.0 文件头解析、PRG/CHR、trainer、镜像 | 完成（PRG RAM 与部分 NES 2.0 扩展字段待 C4） |
| `mapper` | `Mapper` trait + 工厂 | 完成（仅 NROM） |
| `mapper::nrom` | NROM：16 KiB PRG 镜像、CHR ROM/RAM | 完成 |
| `bus` | CPU 地址空间、2 KiB RAM 镜像、open bus、手柄移位寄存器、mapper 路由 | 完成；PPU/APU 寄存器为占位 |
| `emulator` | 对外 API：`new/reset/run_frame/drain_audio/set_buttons/save_state/load_state` | CPU 已接入（`step_instruction`）；`run_frame` 仍返回空帧（C2） |
| `cpu` | 2A03：256 个 opcode、寄存器/标志、周期计数、BRK/NMI/IRQ/Reset | 完成（nestest 8,991/8,991） |
| `ppu` | PPU 2C02 | 最小 timing stub（scanline/dot）；渲染与寄存器待 C2 |
| `apu` | APU 2A03 | 占位（C3） |
| `state` | 存档格式 | 占位（C5） |

## 公开 API（C1）

```rust
pub struct EmulatorConfig { pub region: Region, pub sample_rate: u32 }

impl Emulator {
    pub fn new(rom: &[u8], config: EmulatorConfig) -> Result<Self, RomError>;
    pub fn reset(&mut self);
    pub fn run_frame(&mut self) -> &Frame;              // C1：仍返回空帧（C2 接入 PPU）
    pub fn step_instruction(&mut self);                // 执行一条 CPU 指令
    pub fn drain_audio(&mut self, out: &mut Vec<f32>);  // 不产生采样（C3）
    pub fn set_buttons(&mut self, port: u8, buttons: Buttons);
    pub fn save_state(&self) -> Vec<u8>;               // 空缓冲（C5）
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), StateError>; // NotImplemented（C5）
}
```

此外提供只读的 `config()` / `cartridge()` / `cpu()` / `bus()`，以及调试/测试用的
`cpu_mut()` / `bus_mut()`；前端和日志工具不直接依赖内部字段。

## CPU 地址空间（C1 已实现部分）

| 范围 | 行为 |
|---|---|
| `$0000-$1FFF` | 2 KiB 内部 RAM，镜像到 `$1FFF` |
| `$2000-$3FFF` | PPU 寄存器窗口（C0 占位：读返回 open bus，写忽略；C2 接入） |
| `$4000-$4013`, `$4015` | APU 寄存器（C0 占位；C3 接入） |
| `$4014` | OAM DMA 写触发占位钩子；读返回 open bus（C2 实现周期与 PPU 搬运） |
| `$4016` | 写：两个手柄的 strobe；读：手柄 1 移位寄存器（位 0 数据，位 1-7 保留 open bus） |
| `$4017` | 写：APU frame counter 占位；读：手柄 2 移位寄存器 |
| `$4018-$401F` | 占位（APU 测试寄存器区） |
| `$4020-$FFFF` | 交给 mapper；未映射时返回 open bus |

PPU 总线 `$0000-$1FFF` 经 mapper 访问 CHR 内存（NROM 已实现）；`$2000-$3FFF`
的 nametable/调色板在 C2 由 PPU 接管。

## 手柄

控制器采用 NES 标准移位顺序 A、B、Select、Start、Up、Down、Left、Right。写
`$4016` 的最低位控制 strobe；strobe 为高时读取总是返回 A，为低时每读一次右移
并在高位补 1（读到 8 位后保持 1）。两个手柄共享 strobe。

## CPU（C1）

- 2A03（6502，无 BCD）：A/X/Y/SP/PC/P 寄存器，151 条官方指令 + 105 条
  未文档化 opcode 全部可解码；官方与常用未文档化指令均已实现。
- 每条指令通过 `Bus::cpu_read` / `cpu_write` 访问总线；每次总线访问、每个
  internal/dummy 周期都调用一次 `Bus::tick_cpu_cycle`，因此 `CPU cycles × 3`
  恰好等于 PPU dot 数（NTSC）。
- 周期行为覆盖页面跨越、索引寻址 dummy read、RMW 的 read/write-old/write-new、
  JSR/RTS、分支额外周期、BRK 推栈与 NMI/IRQ 向量。
- NMI 为边沿锁存（`Cpu::request_nmi`），IRQ 为电平线（`Cpu::set_irq_line`）；
  在指令边界检查，NMI 优先。NMI/IRQ 入口推入的 P 清 B 位，BRK/PHP 推入的 P 设 B 位。
- Reset：7 个周期后读取 `$FFFC/$FFFD`，P=0x24，SP=0xFD。
- 未文档化指令中 `KIL/JAM` 会把 CPU 置为 halted；其余按公开的稳定行为实现。
- `Emulator::new` 会执行一次 CPU reset；nestest 自动化模式由无头工具把 PC 强制设为
  `$C000`（跳过 RESET 向量）。

## 卡带与 Mapper 边界

- `Cartridge` 持有解析后的 PRG、CHR（ROM 或 RAM）、trainer 与头部元数据。
- `Mapper` trait 每次访问都拿到 `&mut Cartridge`，因此 mapper 不需要共享所有权或
  内部可变性；`Nrom` 只做映射，不持有 ROM 数据。
- mirroring 存在 mapper 中（`mapper.mirroring()`），供 C2 的 PPU 使用；NROM 直接
  采用头部声明并支持 `FourScreen`。
- `iNES` 的 `$6000-$7FFF`（PRG RAM）和 trainer 映射尚未实现；NROM 目前不映射该
  区域（读取返回 open bus），在 C4 视 mapper 需要补齐。

## 确定性与 open bus

- 核心是单线程状态机：不使用系统时间、线程、随机数或网络。
- 每次 CPU 读/写都更新 open-bus 锁存器；未映射地址返回该值。
- `Emulator::reset` 复位手柄、mapper 和 open bus，保留内部 RAM（与硬件一致）。

## 无头工具

```bash
cargo run -p nes-headless -- --nestest --rom tests/roms/nestest.nes
cargo run -p nes-headless -- --rom game.nes --frames 60 --out frames/
```

普通模式打印头部信息并运行 `run_frame`；`--out` 会把每帧写成
`frame_000000.ppm`（P6，256×240 RGB）。`--nestest` 会读取 ROM 与同名 `.log`
（可用 `--log` 指定），从 `$C000` 开始逐行比对 PC/A/X/Y/P/SP/PPU/CYC，全部匹配
时输出 `nestest: 8991 instructions matched`，否则打印首个差异并以非 0 退出。
测试 ROM 用 `scripts/fetch-test-roms.sh` 下载到 `tests/roms/`（不入库）。

## 测试

- 单元测试在各模块内（`#[cfg(test)]`），覆盖地址/按键/帧缓冲、iNES/NES 2.0 解析、
  镜像与 trainer、NROM 映射、总线映射/open bus/手柄移位寄存器、CPU 指令/标志/
  周期/BRK/NMI/IRQ、PPU timing stub、API 桩行为。
- 无头 CLI 集成测试在 `crates/nes-headless/tests/cli.rs`（`CARGO_BIN_EXE` 运行真实
  二进制，校验 PPM 输出、nestest 匹配/不匹配与错误路径）。
- CI 在 `.github/workflows/ci.yml`：
  - `lint`：`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`；
  - `test`：Ubuntu / Windows / macOS 三平台矩阵跑 `cargo test --workspace`；
  - `targets`：`nes-core` 对 `wasm32-unknown-unknown`、`aarch64-linux-android`、
    `aarch64-unknown-linux-ohos` 做 `cargo check`（平台预检，不链接）；
  - `rom-smoke`：用 `scripts/fetch-test-roms.sh` 下载 nestest（SHA-256 校验、镜像回退），
    再运行 `nes-headless --nestest`，要求 8,991 行全部匹配。

## 下一阶段入口

- C2：`ppu` 模块与 `Bus` 的 PPU 寄存器/nametable/调色板接入。
- C3：`apu` 模块与 `drain_audio`。
- C4：更多 mapper 与 PRG RAM。
- C5：`state` 序列化及确定性回归。
