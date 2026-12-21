# 架构

> 状态：C5 已实现（加入区域调度、完整版本化存档/读档、迁移与 core v0.1 验收）。
> 范围与阶段见 [技术选型](./tech-selection.md) 和 [演进路线图](./roadmap.md)。

```text
nes-core（纯 Rust，无平台依赖）
   ├── nes-headless（无头验证工具，C0 起）
   └── nes-app（SDL3 + egui 前端，F0 起）
          └── platforms/{web,android,ios,harmonyos}
```

依赖方向固定为 `nes-core → nes-headless / nes-app → platforms/*`；核心没有窗口、
音频设备、文件系统或 UI 依赖（`#![forbid(unsafe_code)]`）。

## 核心模块（C5）

| 模块 | 职责 | 状态 |
|---|---|---|
| `address` | `CpuAddr` / `PpuAddr` 地址 newtype | 完成 |
| `region` | `Region`（NTSC/PAL/Dendy）：CPU 时钟、PPU/CPU dot 比例、scanline 数、odd-frame skip | 完成（APU 内部 rate/frame 表仍为 NTSC，见 C5 限制） |
| `buttons` | 手柄按键位图（A/B/Select/Start/Up/Down/Left/Right） | 完成 |
| `frame` | 256×240 RGBA8 帧缓冲 | 完成（由 PPU 每帧填充） |
| `cartridge` | iNES/NES 2.0 文件头解析、PRG/CHR、trainer、镜像、NES 2.0 PRG RAM/NVRAM 大小 | 完成（trainer 写入 PRG RAM `$7000`；部分扩展字段仍未使用） |
| `mapper` | `Mapper` trait + 工厂、PRG RAM/CHR 公共辅助、版本化 mapper 状态序列化 | 完成（NROM/MMC1/UxROM/CNROM/MMC3） |
| `mapper::mmc1` | MMC1：5 位串行寄存器、PRG/CHR banking、单屏/H/V 镜像 | 完成 |
| `mapper::uxrom` | UxROM：16 KiB PRG bank + 固定末 bank | 完成（未实现 bus conflicts） |
| `mapper::cnrom` | CNROM：8 KiB CHR bank、固定 PRG | 完成（未实现 bus conflicts） |
| `mapper::mmc3` | MMC3：PRG/CHR banking、镜像、PRG RAM protect、A12 扫描线 IRQ | 完成（已知子周期差异见“Mapper 已知限制”） |
| `bus` | CPU 地址空间、2 KiB RAM 镜像、open bus、手柄、PPU 寄存器窗口、OAM/DMC DMA 钩子、APU 与 mapper IRQ、mapper 路由 | 完成 |
| `emulator` | 对外 API：`new/reset/run_frame/drain_audio/set_buttons/save_state/load_state` | 完成；`run_frame` 运行到 VBlank，存档恢复配置与完整状态 |
| `cpu` | 2A03：256 个 opcode、寄存器/标志、周期计数、BRK/NMI/IRQ/Reset | 完成（nestest 8,991/8,991） |
| `ppu` | PPU 2C02：寄存器、Loopy 滚动、nametable/调色板、背景/精灵、VBlank/NMI、sprite 0、OAM DMA、A12、区域几何 | 完成（已知边界见“PPU 已知限制”） |
| `apu` | APU 2A03：双脉冲、三角、噪声、DMC、length/envelope/sweep、frame counter、混音、采样 | 完成（已知边界见“APU 已知限制”） |
| `state` | 分块版本化存档格式 v4、完整机器状态、冻结 v3 迁移、mapper 状态版本 | 完成 |

## 公开 API（C5 / core v0.1）

```rust
pub struct EmulatorConfig { pub region: Region, pub sample_rate: u32 }

impl Emulator {
    pub fn new(rom: &[u8], config: EmulatorConfig) -> Result<Self, RomError>;
    pub fn reset(&mut self);
    pub fn run_frame(&mut self) -> &Frame;              // 运行到 VBlank，返回完整可见帧
    pub fn step_instruction(&mut self);                // 执行一条 CPU 指令
    pub fn drain_audio(&mut self, out: &mut Vec<f32>);  // 追加自上次调用以来的 f32 采样
    pub fn set_buttons(&mut self, port: u8, buttons: Buttons);
    pub fn save_state(&self) -> Vec<u8>;               // 版本化完整状态（分块 v4）
    pub fn save_state_into(&self, out: &mut Vec<u8>);  // 复用输出缓冲
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), StateError>; // 恢复状态与配置
    pub fn buffered_audio_samples(&self) -> usize;     // 当前缓冲的音频采样数（上限 2 秒）
}
```

此外提供只读的 `config()` / `cartridge()` / `cpu()` / `bus()`，以及调试/测试用的
`cpu_mut()` / `bus_mut()`；前端和日志工具不直接依赖内部字段。
`Emulator::new` 会把 `sample_rate == 0` 归一化为 1，使保存的配置与 APU 状态一致。

### 稳定 API 面（core v0.1）

从 v0.1 起，只有 crate 根导出的类型是 semver 稳定面：`Emulator`、
`EmulatorConfig`、`Region`、`Buttons`、`Frame`、`CpuAddr`、`PpuAddr`、
`Cartridge`、`Header`、`HeaderFormat`、`Mirroring`、`RomError`、`StateError`、
`VERSION`。`cpu`/`ppu`/`apu`/`bus`/`mapper`/`state` 模块已改为私有；调试与测试
通过 `Emulator` 上的 `cpu()/cpu_mut()/bus()/bus_mut()` 等访问，其返回类型不再
属于稳定 API，可在 minor 版本变化。`StateError::NotImplemented` 已移除。

## CPU 地址空间（C5）

| 范围 | 行为 |
|---|---|
| `$0000-$1FFF` | 2 KiB 内部 RAM，镜像到 `$1FFF` |
| `$2000-$3FFF` | PPU 寄存器窗口，每 8 字节镜像；读写走 `Ppu::cpu_read/cpu_write` |
| `$4000-$4013`, `$4015` | APU 寄存器；`$4015` 读返回状态（bit 5 保留 open bus，且该读取不更新外部 open-bus 锁存）并清 frame IRQ，写启用/禁用通道并清 DMC IRQ |
| `$4014` | 写：发起 OAM DMA（CPU 在下一指令边界停顿 513/514 周期并搬运 256 字节）；读返回 open bus |
| `$4016` | 写：两个手柄的 strobe；读：手柄 1 移位寄存器（位 0 数据，位 1-7 保留 open bus） |
| `$4017` | 写：APU frame counter（4/5-step、IRQ inhibit）；读：手柄 2 移位寄存器 |
| `$4018-$401F` | 写入忽略、读返回 open bus（APU 测试寄存器区未建模） |
| `$4020-$5FFF` | 交给 mapper（NROM 未映射，返回 open bus） |
| `$6000-$7FFF` | 交给 mapper；NROM 映射 8 KiB PRG RAM |
| `$8000-$FFFF` | 交给 mapper；NROM 映射 PRG ROM |

PPU 总线：`$0000-$1FFF` 经 mapper 访问 CHR；`$2000-$3EFF` 为 nametable（按
mirroring 映射）；`$3F00-$3FFF` 为调色板 RAM（含 `$3F10` 等镜像）。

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
- NMI 为边沿触发，IRQ 为电平线；在指令边界检查，NMI 优先。NMI/IRQ 入口推入的 P
  清 B 位，BRK/PHP 推入的 P 设 B 位。
- PPU 的 NMI 输出先锁存在 PPU，再由 CPU 在每个 CPU 周期开始时采样（模拟 NMI
  边沿检测的采样相位）；因此 VBlank 与 NMI 响应之间可能相差一个 CPU 周期。
- `$4014` OAM DMA 在写指令之后的指令边界执行，占用 513/514 个 CPU 周期，期间
  逐字节把 `$xx00-$xxFF` 写入 OAM（从当前 OAMADDR 开始并回绕）。
- Reset：7 个周期后读取 `$FFFC/$FFFD`，P=0x24，SP=0xFD。
- 未文档化指令中 `KIL/JAM` 会把 CPU 置为 halted；其余按公开的稳定行为实现。
- `Emulator::new` 会执行一次 CPU reset；nestest 自动化模式由无头工具把 PC 强制设为
  `$C000`（跳过 RESET 向量）。

## PPU（C2）

- 寄存器：`$2000` PPUCTRL、`$2001` PPUMASK、`$2002` PPUSTATUS、`$2003` OAMADDR、
  `$2004` OAMDATA、`$2005` PPUSCROLL、`$2006` PPUADDR、`$2007` PPUDATA。
- 滚动：Loopy `v`/`t`/`x`/`w` 模型；渲染期间 dot 256 增加 coarse Y，dot 257 从 `t`
  复制水平位，预渲染行 280-304 复制垂直位；奇数帧启用渲染时跳过预渲染行 dot 340。
- 内存：4 KiB nametable 存储（horizontal/vertical/four-screen 映射）；32 字节调色板
  RAM（`$3F10/$3F14/$3F18/$3F1C` 镜像到 `$3F00/$3F04/$3F08/$3F0C`）；`$2007`
  读写带 1 字节读缓冲（调色板读立即返回）。
- 渲染：每个可见 scanline 起始 dot 0 快照滚动状态并评估最多 8 个精灵；dot 1-256
  逐像素合成背景与精灵，支持 8x8/8x16、翻转、优先级、左侧 8 像素裁剪、灰度、
  强调色、sprite 0 hit（x=255 不触发）。渲染关闭时支持 background palette hack：
  `v` 指向 `$3F00-$3FFF` 时输出对应调色板项，否则输出 backdrop。
- 时序：VBlank 在 scanline 241 dot 1 置位；预渲染 scanline 261 dot 1 清除 VBlank/
  sprite 0/overflow；当前实现还实现了“VBL 置位同一 PPU clock 读取 `$2002` 时抑制
  本帧 VBL/NMI”的边界情况。
- 帧循环：PPU 在 VBlank 开始时置 `frame_complete`；`Emulator::run_frame` 运行 CPU/
  PPU 直到该标志，返回刚完成的 256×240 可见帧。
- OAM DMA、`$2004` 读写、OAMADDR 自增均已实现；渲染期间 dots 257-320 会把
  OAMADDR 强制归零，精灵求值从当前 OAMADDR 开始。
- 每个 PPU dot 维护单调 cycle 计数并向 mapper 通知 A12 电平变化：有效渲染
  scanline（visible/pre-render）且渲染开启时，由 background/sprite pattern
  fetch 相位和 `$2000` 表选择产生；VBlank 或渲染关闭时由 `v` 的 bit 12 产生
  （支持 MMC3 测试 ROM 通过 `$2006/$2007` 手动 clock A12，且每个 dot 求值）。
- 渲染性能：调色板输出使用 16×64 RGBA 查表；背景在行首按 tile 缓存到
  `bg_line`（每 8 像素取一次 pattern），精灵在行首展开为 256 项 `sprite_line`；
  有效渲染 scanline 且渲染开启时 A12 只在 fetch 相位边界（`(dot-1)%8 == 0/4`，
  外加 dot 0）求值；VBlank 或渲染关闭时每个 dot 求值。逐行缓存由滚动快照派生，
  不写入存档；读档后当前行剩余部分回退到逐像素路径，下一行在 dot 0 重建缓存。
  行中写入 `$2000/$2001/$2005/$2006/$2007`、`$2007` 读取或任何 mapper 写入都会
  立即使两个行缓存失效，剩余像素改走逐像素路径并读取当前 `v`/`fine_x` 与当前
  mapper/CHR 状态（因此 mid-scanline 的 PPUCTRL/mapper/CHR 变化会立即反映；行首
  已构建的精灵槽位数据仍来自行首求值，属已记录近似）。

### PPU 已知限制（C2 记录）

- `$2002` 读取对 VBL/NMI 的精确 PPU-clock 级抑制/取消窗口只覆盖了主要情况；NMI
  采样相位与真实硬件的最后若干 PPU clock 仍有差异（见 `docs/ppu-tests.md`）。
- 背景采用“行首滚动快照 + 逐像素计算”，未实现硬件 shift-register 流水线；
  行中写入 `$2005/$2006`、渲染期间 `$2007` 访问的硬件特殊行为、sprite overflow
  的硬件 bug 行为尚未完整复现。
- PPU I/O open bus 只保存最后写入/读出的字节，尚未实现硬件位衰减（约 600 ms）。
- `power_up_palette` 的硬件特定上电值未建模（当前归零）。

## APU（C3）

- 通道：两个脉冲（duty 12.5/25/50/25% 反相、length、envelope、sweep、静音条件）、
  三角（32 级序列、linear counter、length）、噪声（15-bit LFSR、模式位、period 表）、
  DMC（rate 表、sample address/length、loop、IRQ、sample buffer、DMA 请求）。
- 时序：脉冲 timer 每 2 个 CPU cycle 时钟；三角/噪声/DMC 每 CPU cycle 时钟；
  frame counter 在 CPU cycle 上产生 quarter/half 事件（4-step 模式在 29828 周期置
  frame IRQ，29829 周期产生 half 事件；5-step 模式无 IRQ）；`$4017` 写 $80/$C0
  立即产生 quarter/half 事件。
- 采样：按 `EmulatorConfig.region` 的 CPU 时钟与 `sample_rate` 用整数累加器生成
  f32 采样，经 90 Hz 高通与 14 kHz 低通后进入音频缓冲；`drain_audio` 追加并清空。
- DMC DMA：APU 空闲时在指令边界发出 4 周期 DMA 近似（两次 idle、一次读取、一次
  idle），CPU 读取 16-bit 总线后回填 DMC sample buffer。
- IRQ：`Bus::irq_line = APU frame IRQ || DMC IRQ || mapper IRQ`，CPU 在指令边界按
  I 标志轮询。

### APU 已知限制（C3 记录）

- frame counter 使用固定阈值，没有实现真实硬件的 APU-cycle 相位抖动、power-on
  的 9-12 cycle 延迟和精确 `$4017` 重写时序；blargg `apu_test` 的 jitter/timing
  子项因此失败（详细结果见 [apu-tests.md](./apu-tests.md)）。
- `Emulator::reset` 目前把 APU 完全重初始化为上电状态；硬件 reset 会保留部分 APU
  状态（如 `$4017` 模式/上次写入值），`apu_reset` 记录到差异。
- DMC DMA 只在指令边界服务，未实现指令中途抢占、精确 halt/alignment 周期与
  DMC/OAM DMA 竞争；DMC 输出已实现 7-bit delta counter（±2、越界保持），DMA
  load/reload 时序仍为近似。
- 三角 timer 重载 period 值（P+1 CPU cycle 步进）；噪声/DMC 表值即完整 CPU 周期，
  重载 period-1；均未做逐周期 jitter 修正；混音使用 pulse 31 项常量表与共享的
  16×16×128 TND 表，降采样为输出周期内盒式平均后接 90 Hz 高通/14 kHz 低通。
- 区域：APU 的 CPU 时钟/采样率使用 `Region`，但噪声/DMC period 表、frame counter
  阈值和 DMC 采样速率仍为 NTSC 数据；PAL/Dendy 音频未做逐项验证。

## 卡带与 Mapper（C4）

- `Cartridge` 持有解析后的 PRG、CHR（ROM 或 RAM）、trainer 与头部元数据。
- 活动 mapper 是 `enum Mapper`（Nrom/Mmc1/UxRom/CnRom/Mmc3），`MapperImpl` trait
  的实现通过枚举静态分发（无 `Box<dyn Mapper>` 虚表调用）；每个实现每次访问都拿到
  `&mut Cartridge`，因此 mapper 不需要共享所有权或内部可变性；UxROM/CNROM/MMC1/
  MMC3 预计算 PRG/CHR 窗口字节偏移，写 bank 寄存器/复位/读档时重算。
- mirroring 存在 mapper 中（`mapper.mirroring()`），供 PPU 使用；NROM 直接
  采用头部声明并支持 `FourScreen`；MMC1 可动态选择单屏/H/V（FourScreen 由
  header 固定）；MMC3 可动态切换 H/V（FourScreen 由 header 固定）。
- 已实现的 mapper：
  - NROM (0)：16 KiB PRG 镜像或 32 KiB 直接映射，CHR ROM/RAM。
  - MMC1 (1)：5 位串行端口（地址 bits 14-13 选择寄存器）、PRG 32/16 KiB 模式、
    CHR 8/4 KiB 模式、单屏/H/V 镜像；`$8000` bit7 清 shift 并 OR `0x0C`（PRG mode 3）。
  - UxROM (2)：`$8000-$BFFF` 切换 16 KiB bank，`$C000-$FFFF` 固定最后 bank。
  - CNROM (3)：`$8000-$FFFF` 写选择 8 KiB CHR bank，PRG 固定。
  - MMC3 (4)：8/16 KiB PRG、1/2 KiB CHR banking、镜像、PRG RAM enable/protect、
    `$C000-$E001` IRQ latch/reload/enable/ack、10 PPU dot A12 low filter 与
    6 PPU dot IRQ 输出延迟。
- PRG RAM：所有已实现 mapper 在 `$6000-$7FFF` 提供 PRG RAM；NES 2.0 的 byte 10
  解码 volatile/NVRAM 大小，二者都声明为 0 时仍保留 8 KiB 兼容回退。iNES trainer
  在解析时装入 PRG RAM 的 `$7000-$71FF`。
- mapper 状态：`MapperImpl::save_state/load_state` 序列化各自的 bank/IRQ/shift 字段，
  每个 mapper 有往返单元测试；完整机器状态封装在 C5 的 `state` 中。
- MMC3 A12：每个可见/pre-render scanline 在渲染时产生一次有效上升（取决于
  `$2000` 模式与 8x16 精灵 tile LSB），通过 10-dot low filter 后 clock IRQ counter；`$2006/$2007`
  手动 VRAM 访问在非渲染期间通过 `v` 的 bit 12 产生 A12 变化。

### Mapper 已知限制（C4 记录）

- UxROM/CNROM 未实现总线冲突（bus conflicts）；测试 ROM 与常见兼容写法可通过。
- MMC3 未区分 revision A/B 的 reload/IRQ 细节；`6-MMC6`/alternate revision 类 ROM
  按设计失败。
- MMC3 A12 由渲染 fetch 相位近似产生（10 PPU dot low filter）且 IRQ 输出延迟
  6 个 PPU dot；`mmc3_test` v1/v2 的 1–5 项通过，alternate revision（MMC6/
  MMC3 rev B alt）按设计失败，详细记录在 [mapper-tests.md](./mapper-tests.md)。
- MMC1 上电/复位 control 从 iNES header mirroring 初始化（PRG mode 3、CHR mode 0），
  而不是完全复现芯片随机上电状态；串行端口 5 次写入和 bit7 reset 已实现。

## 区域时序（C5）

| Region | CPU clock | PPU dots / CPU cycle | scanlines / frame | VBlank/NMI line | odd-frame skip | PPU clock |
|---|---:|---:|---:|---:|---|---:|
| NTSC | 1,789,773 Hz | 3/1 | 262 | 241 | yes | 5,369,319 Hz |
| PAL | 1,662,607 Hz | 16/5 | 312 | 241 | no | 5,320,342 Hz |
| Dendy | 1,773,448 Hz | 3/1 | 312 | 291 | no | 5,320,344 Hz |

- `region` 保存上述数据；`Bus` 用整数累加器按 CPU cycle 推进 PPU（PAL 每 5 个 CPU
  cycle 推进 16 个 PPU dot），`Ppu` 使用配置的 scanline 数，预渲染行为最后一
  scanline；`odd_frame_skip` 只对 NTSC 生效；`vblank_scanline` 配置 VBlank/NMI
  起点（Dendy 为 291，NTSC/PAL 为 241）。
- APU 的 CPU 时钟和采样率来自 `region`；但噪声/DMC period 表和 frame counter
  阈值仍使用 NTSC 常量。NTSC 是完整验证目标；PAL/Dendy 已通过同一常量接口接入
  调度与几何，未做外部 ROM 逐项验证。

## 存档与读档（C5，格式 v4）

- 信封：4 字节 magic `NSSV` + 4 字节 little-endian version（当前 `4`），之后是
  连续的分块：`[id: u8][version: u8][length: u32 LE][payload]`。
- 分块（id）：1 `EmulatorConfig`、2 `Cpu`、3 `BusCoreState`（RAM、手柄、open bus、
  OAM DMA、PPU/CPU 时钟比例与 dot 累加器、cartridge 指纹）、4 `Ppu`、5 `Apu`、
  6 mapper 状态（`kind: u16 LE` + mapper 字节，块 version 即 mapper 状态版本）、
  7 PRG RAM、8 CHR RAM。1–5 使用 postcard 编码，7/8 为原始字节。
- 不存储 256×240 framebuffer（245,760 字节）和不可变 CHR ROM：下一帧渲染时
  重新填充 framebuffer，CHR ROM 由 cartridge 提供并通过缓存的 cartridge 指纹
  （header 运行时相关字段、PRG ROM、CHR ROM、trainer）校验。CHR RAM cartridge
  才写块 8；旧 v3 状态若带 CHR ROM 字节，仅在内容与 ROM 完全一致时接受。
- 未知分块 id 会被跳过（前向兼容）；已知分块版本不支持返回
  `UnsupportedVersion`；缺失/重复的必需分块返回 `Corrupt`。
- mapper 状态按 mapper 版本化：`Mapper::state_version()` 写入块 version，
  `Mapper::load_state(version, bytes)` 拒绝不支持的版本；当前各 mapper 版本为 1，
  布局变化时递增并在 `load_state` 中迁移。`Ppu::cycle` 与 MMC3 的绝对 PPU-cycle
  时间戳一起存档，保证 A12/IRQ 在恢复后时序一致。
- 版本迁移：v4 是当前格式；v3（由 `6c6d46d` 引入、沿用至 `14a9e9e`）使用冻结在
  `state::legacy_v3` 的独立结构体定义解码后迁移，仓库内附有由旧版核心实际生成
  的 `state_v3.rle` fixture，验证迁移后的帧/音频哈希与旧版继续运行一致。v1/v2
  是未发布开发格式，返回 `UnsupportedVersion`。v3 状态中 `sample_rate` 超过
  当前上限 `768000` 的病理输入会被拒绝（旧版无上限）。
- 校验与恢复：magic/载荷错误分别返回 `InvalidFormat`/`Corrupt`；加载前检查
  RAM/PRG RAM/CHR 长度、mapper kind、cartridge 指纹、PPU/APU 状态有效性、
  Region/采样率/PPU 几何一致性，并在新的 mapper 实例上验证 mapper 状态后才替换
  live state（失败时原状态不变）。`load_state` 恢复保存的 region/sample rate。
- `save_state_into(&mut Vec<u8>)` 复用调用方缓冲区；`save_state()` 是它的便捷
  包装。确定性：在帧边界（VBlank）保存时，`save → load → 运行 N 帧` 与直接继续
  N 帧的最终帧哈希、全部音频采样和 CPU cycle 相同。帧中途保存时 framebuffer 不
  在存档内，恢复后的第一帧只有当前行之后的像素被绘制（其余为空白）；从第二帧起
  在保存点附近没有依赖 mid-line PPUCTRL/mapper/CHR 变化的场景下完全一致（读档后
  当前行剩余部分走逐像素参考路径，与缓存路径对 mid-line 写入的处理不同，属已记录
  的 mid-scanline 近似范围）。随机字节与合法存档变异模糊测试不 panic。
- 实测（Pi 4，nestest/NROM 16 KiB PRG + 8 KiB CHR RAM）：v3 为 300,505 字节、
  保存 1.85 ms、读取 1.06 ms；v4 为 46,588 字节（-84%）、保存 0.117 ms、
  读取 0.112 ms。CHR ROM 游戏不存 CHR，体积更小。

## 确定性与 open bus

- 核心是单线程状态机：不使用系统时间、线程、随机数或网络。
- 每次 CPU 读/写都更新 open-bus 锁存器；未映射地址返回该值。
- `Emulator::reset` 复位手柄、mapper 和 open bus，保留内部 RAM（与硬件一致）。
- 帧边界由 `run_frame` 返回；音频采样由 `sample_rate` 与区域 CPU 时钟的整数
  累加器生成，`drain_audio` 负责取走。前端 pacing 不属于 core。
- 帧边界与 `$2002` VBL 抑制解耦：在 VBlank dot 读取 `$2002` 只抑制状态位/NMI，
  帧仍算完成；`run_frame` 进入时清除旧标志，保证调试器步进越过 VBlank 后仍运行
  完整一帧。
- 音频缓冲上限为 2 秒采样，宿主长期不 drain 时丢弃最旧样本；`Emulator::new`
  把 `sample_rate` 归一化到 `1..=768000`，`load_state` 同样校验该范围。
- `Mapper: Send`，因此 `Emulator`、`Bus`、`Cpu` 均为 `Send`，可移入独立线程或
  `Arc<Mutex<_>>`（F0 前端目前在主线程使用；后续音频线程或 Web Worker 可直接利用）。
- workspace 的 release profile 启用 `lto = "thin"` 与 `codegen-units = 1`。
- core v0.1 稳定 API 面见上文；`docs/core-v0.1.md` 汇总验收结果与已记录差异。

## 桌面前端（F0，`crates/nes-app`）

- 平台层：`sdl3` 0.23 负责窗口、事件循环、音频、Gamepad、文件对话框；
  `egui-sdl3` 0.5（egui 0.38）负责 SDL3 事件到 egui 的翻译与 UI 渲染，
  渲染器按 `GLES3 → GL32 → SDL renderer` 自动回退。应用不依赖 winit/eframe。
- 模块：`lib.rs` 事件循环与参数（`--smoke-frames N` 冒烟、`--help`、`--version`；
  `main.rs` 只是桌面入口，Android 由 `SDL_main` 调用同一个 `run()`）；
  `app.rs` 帧节拍（按 `Region::frames_per_second()` 的 wall-clock 累加器）、输入、
  纹理上传、面板（Game/Video/Controls/Saves/About）、6 个存档槽与设置保存；
  `audio.rs` SDL3 音频流（单声道→立体声，队列上限 0.35 s，超限清空）；
  `input.rs` 键盘/Gamepad 映射；`settings.rs` JSON 设置与 `SDL_GetPrefPath` 数据目录。
- 输入映射：默认键盘 方向键/Z/X/Enter/Tab，默认 Gamepad South/East/Back/Start/D-pad；
  可在 Controls 页重绑定并恢复默认。快捷键键位（F1/F5/F9/F11）不可绑定为游戏键。
- 音频：`SDL_AudioStream` 以应用侧 f32 立体声（采样率与核心一致）为源格式，由 SDL
  转换到硬件格式；队列超过 0.35 秒时清空以限制延迟。
- 存档：每 ROM 6 个槽，路径 `saves/<ROM FNV-1a 64>-slot<N>.state`，内容为 core v4
  存档；读档失败不破坏当前运行状态。设置与存档使用临时文件 + 重命名原子写入。
- 设置 JSON：`settings.json`，部分/旧文件由 serde 默认值补全并钳制；暂停状态不持久化
  （加载 ROM 总是从运行状态开始）。
- 快捷键：Ctrl+O 打开、F5/F9 快速存/读档（槽 1）、F11 全屏、Ctrl+R 重置、
  Ctrl+P 暂停、F1 About。
- 性能：核心帧耗时与 FPS 在顶栏以 ms/frame 显示；UI 固定 60 Hz 循环，
  `--smoke-frames N` 在 dummy 驱动下用于 CI 冒烟（确定性地每个 UI 帧推进一个
  模拟帧，断言 `emulated_frames == N`，并在结束时做一次槽 6 的存档/读档字节往返）。
- 打包（F1）：`assets/icon/`（`scripts/gen-icons.py` 生成的 PNG/ICO/ICNS/原始 RGBA）、
  `assets/linux/`（`.desktop` + MIME）、`assets/macos/Info.plist.in`、
  `assets/windows/nes-app.iss`；打包脚本 `scripts/package-{linux,macos}.sh`、
  `scripts/package-windows.ps1`，PE 导入检查 `scripts/check-pe-imports.py`。
  Windows exe 的图标/版本资源由 `crates/nes-app/build.rs`（`winresource`）嵌入；
  运行时窗口图标来自内嵌的 64×64 RGBA，应用标识符
  `io.github.zhijuyingfeng.nesemulator` 通过 `SDL_SetAppMetadata` 设置。
- 数据目录与文件关联：`SDL_GetPrefPath("NESEmulator", "nes-app")`（可用
  `NES_APP_DATA_DIR` 覆盖）；Linux `.desktop`/MIME `*.nes`、Windows 安装器注册表
  关联、macOS `CFBundleDocumentTypes`（Finder 打开经 SDL `DropFile` 进入应用）。
- 限制与验收清单见 [f0-desktop.md](./f0-desktop.md) 与 [f1-desktop.md](./f1-desktop.md)。

## Web 前端（F2，`crates/nes-web` + `web/`）

- 方案：ADR 0002；`wasm32-unknown-unknown` + `wasm-bindgen`（`cdylib`）导出
  `WebEmulator`；核心复用（F2 仅新增 `Emulator::set_audio_sample_rate` 加性 API）；
  DOM/Canvas/WebAudio/IndexedDB/输入/循环在 `web/` 的 JavaScript 薄壳中，不使用
  Emscripten、SDL3 或 egui。
- 数据流：`app.js` 的 `requestAnimationFrame` 累加器按区域帧率调用
  `emulator.run_frame()`；帧缓冲通过 `frame_ptr()` 指向 wasm 内存并复制到
  `ImageData`（`putImageData`）；`drain_audio()` 的 f32 采样经 `AudioWorklet` 播放；
  存档按 ROM FNV-1a 哈希 + 槽号存 IndexedDB；设置存 `localStorage`。
- 输入：键盘（方向键/WASD、Z/X、Enter、Tab/RightShift）、Gamepad API 标准映射 +
  左摇杆（前两个手柄分别驱动端口 0/1）、触屏虚拟按键；`window.__nes` 为测试钩子。
- 构建/测试：`scripts/build-web.sh`（wasm + wasm-bindgen + 可选 wasm-opt）、
  `scripts/serve-web.sh`；`web/test/smoke.mjs`（Playwright，Chromium/Firefox/
  WebKit）；CI 的 `web` job 构建并冒烟，`pages` job 在 main 上部署到 GitHub Pages。
- 限制见 [f2-web.md](./f2-web.md)。

## Android 前端（F3，`android/` + `crates/nes-app`）

- `android/`：Gradle 8.12 + AGP 8.9.1 工程；`NesActivity extends SDLActivity`
  （SDL 3.4.22 Java 绑定），`getLibraries()` 返回 `nes_app`。`loadLibraries()`
  在加载库后调用 Rust 的 `nativeInitSDLJNI`，转发 SDL 的 `JNI_OnLoad` 以注册
  SDLActivity 的 native 方法。
- Rust：`nes-app` 以 cdylib 输出 `libnes_app.so`，`SDL_main` 进入与桌面相同的
  主循环；`android.rs` 通过 JNI 调用 `takePendingUri`/
  `copyContentToAppStorage`；`build.rs` 在 Android 上静态链接 NDK 的
  `libc++_static`/`libc++abi`（SDL3 的 HIDAPI C++ 对象）并保证 `-lc` 解析到
  API 级别的动态 libc。
- ROM 导入：SDL3 Android SAF 对话框与 `ACTION_VIEW` intent 都返回/传入 URI，
  复制到应用私有 `files/roms/` 后按普通文件加载；最近 ROM 写入设置。
- 输入：触屏虚拟手柄（多指、归一化窗口坐标，Android 默认开启，可在 Controls
  关闭）、键盘、SDL3 手柄（两个端口）。侧栏在 Android 默认收起，`Menu` 按钮切换。
- 生命周期/音频：处理 SDL3 的 App 前后台事件；Android 8.0+ 用 AAudio 低延迟
  模式（`SDL_ANDROID_LOW_LATENCY_AUDIO=1`、`Game` 角色、1024 帧缓冲），旧设备
  回退 OpenSL ES；Android 应用侧音频队列上限 180 ms。
- 构建：`scripts/build-android.sh`（cargo-ndk + Gradle）输出 release APK/AAB；
  签名环境变量与 debug key 回退见 `android/app/build.gradle`；CI `android` job
  构建 arm64-v8a/armeabi-v7a/x86_64 并校验 APK。
- 限制与真机验收清单见 [f3-android.md](./f3-android.md)。

## 无头工具

```bash
cargo run -p nes-headless -- --nestest --rom tests/roms/nestest.nes
cargo run -p nes-headless -- --rom game.nes --frames 60 --out frames/
cargo run -p nes-headless -- --rom game.nes --frames 60 --hash
cargo run -p nes-headless -- --rom game.nes --frames 300 --expect 0x00F8=0x01
cargo run -p nes-headless -- --rom game.nes --frames 60 --wav audio.wav
```

普通模式打印头部信息并运行 `run_frame`；`--out` 会把每帧写成
`frame_000000.ppm`（P6，256×240 RGB，C2 起为真实渲染帧）。`--nestest` 会读取 ROM 与同名 `.log`
（可用 `--log` 指定），从 `$C000` 开始逐行比对 PC/A/X/Y/P/SP/PPU/CYC，全部匹配
时输出 `nestest: 8991 instructions matched`，否则打印首个差异并以非 0 退出。
`--hash` 输出最后一帧的 FNV-1a 64-bit 哈希；`--expect <ADDR>=<VALUE>` 在运行结束后
检查 CPU 地址空间中的字节（可重复），用于测试 ROM 的结果校验。测试 ROM 用
`scripts/fetch-test-roms.sh` / `scripts/fetch-ppu-test-roms.sh` /
`scripts/fetch-mapper-test-roms.sh` 下载到 `tests/roms/`（不入库）。`--wav` 把生成
的音频导出为单声道 16-bit PCM WAV（采样率取自配置）。

## 测试

- 单元测试在各模块内（`#[cfg(test)]`），覆盖地址/按键/帧缓冲、iNES/NES 2.0 解析、
  镜像与 trainer、NROM/PRG RAM 映射、总线映射/open bus/手柄移位寄存器、CPU 指令/
  标志/周期/BRK/NMI/IRQ、PPU 寄存器/调色板镜像/VBlank/NMI/背景渲染/sprite 0、
  背景 palette hack、OAMADDR 归零、滚动/裁剪、奇数帧跳帧、OAM DMA、NMI 运行帧、
  合成背景帧哈希、APU 通道/IRQ/混音/采样/WAV、NROM/MMC1/UxROM/CNROM/MMC3 banking
  与镜像、A12/IRQ、PRG RAM/trainer、mapper 状态往返、区域时序/分数 dot 调度、
  完整存档/读档、帧/音频哈希确定性、v3→v4 迁移（含旧版核心生成的 fixture）、
  分块格式/未知块/缺失块/mapper 版本校验、存档模糊测试与 API 行为。
- 无头 CLI 集成测试在 `crates/nes-headless/tests/cli.rs`（`CARGO_BIN_EXE` 运行真实
  二进制，校验 PPM 输出、nestest 匹配/不匹配与错误路径）。
- CI 在 `.github/workflows/ci.yml`：
  - `lint`：`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`；
  - `test`：Ubuntu / Windows / macOS 三平台矩阵跑 `cargo test --workspace`；
  - `targets`：`nes-core` 对 `wasm32-unknown-unknown`、`aarch64-linux-android`、
    `aarch64-unknown-linux-ohos` 做 `cargo check`（平台预检，不链接）；
  - `rom-smoke`：用 `scripts/fetch-test-roms.sh` 下载 nestest（SHA-256 校验、镜像回退），
    再运行 `nes-headless --nestest`，要求 8,991 行全部匹配。
  - `ppu-rom-tests`：用 `scripts/fetch-ppu-test-roms.sh` 下载 17 个 NROM PPU 测试 ROM，
    再用 `scripts/run-ppu-test-roms.sh` 运行 300 帧，要求 `$F8 == 1`，并对其中 3 个
    ROM 校验最终帧哈希。
  - `mapper-rom-tests`：用 `scripts/fetch-mapper-test-roms.sh` 下载 MMC1/CNROM/MMC3
    测试 ROM 子集，再用 `scripts/run-mapper-test-roms.sh` 运行，要求 `$6000 == 0`。
  - `android`：安装 SDK 35 / NDK r28c / cargo-ndk，构建 arm64-v8a、armeabi-v7a、
    x86_64 的 release APK 与 AAB，校验 APK 内的 `libnes_app.so` 与签名。
- 更完整的 PPU ROM 测试结果（含未在 CI 运行的项）记录在 [ppu-tests.md](./ppu-tests.md)。
- APU 测试记录与已知差异见 [apu-tests.md](./apu-tests.md)。
- Mapper ROM 测试记录与已知差异见 [mapper-tests.md](./mapper-tests.md)。
- core v0.1 验收矩阵与全部已记录差异见 [core-v0.1.md](./core-v0.1.md)。

## 下一阶段入口

- F0：SDL3 + egui 桌面前端；core v0.1 API 已冻结。
