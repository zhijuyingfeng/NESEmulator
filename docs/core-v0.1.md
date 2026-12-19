# NES Core v0.1 验收记录（C5）

- 日期：2026-12-19
- 范围：`nes-core`（不含前端）。对外 API 在 C5 冻结为 core v0.1。
- 目标平台核心：NTSC；PAL/Dendy 通过 `Region` 常量接口接入 CPU/PPU 调度与帧几何
  （Dendy 的 VBlank/NMI 为 scanline 291）；APU 内部 rate/frame 表仍为 NTSC 数据
  （见“已记录限制”）。

## 自动化门禁

- `cargo test --workspace --exclude nes-app`：138 个 core 单元测试 + 6 个无头 CLI 集成测试通过；
  `cargo test -p nes-app`：17 个前端单元测试通过（CI 中桌面应用在独立的 Linux job 运行，
  需要 CMake 与 X11/Wayland/音频/手柄开发包）。
- `cargo fmt --all -- --check`、`cargo clippy --workspace --exclude nes-app --all-targets -- -D warnings`、
  `cargo clippy -p nes-app --all-targets -- -D warnings` 通过（本地 `--workspace` 也可通过）。
- `nes-headless --nestest`：`nestest: 8991 instructions matched`。
- 外部 ROM CI 子集：
  - `ppu-rom-tests`：17 个 NROM PPU 测试 ROM（sprite_hit 01–11、vbl_nmi_timing 1–4、
    sprite_overflow 1/5）通过，3 个帧哈希一致；
  - `mapper-rom-tests`：8 个 MMC1/CNROM/MMC3 测试 ROM 通过（含 `$6001/$6002` 签名
    检查，避免 `$6000` 默认值假通过）。
- 存档测试：在帧边界保存时，`save → load → 继续运行` 的帧哈希、音频采样和 CPU
  cycle 与直接继续运行一致；mapper、PPU、APU、控制器、PRG RAM、CHR RAM 和配置
  都被恢复。帧中途保存时第一帧只有剩余行被绘制（framebuffer 不入档，已记录）。
- 存档版本测试：v3→v4 迁移用旧版核心实际生成的 fixture 验证（帧/音频哈希与旧版
  继续运行一致）；v1/v2 返回 `UnsupportedVersion`；未知块跳过，缺失/重复/截断块、
  错误 mapper kind/版本、错误 PRG ROM/指纹均返回错误且不修改当前机器；随机字节
  与合法存档变异模糊测试不 panic。
- 区域测试：NTSC/PAL/Dendy 时钟常量、PPU/CPU dot 比例、scanline 数和 odd-frame
  skip 数据；PAL 分数 dot 调度与更长帧通过单元测试。
- 确定性测试：相同输入的两个 emulator 在帧哈希、音频和 CPU cycle 上完全一致。
- 性能/健壮性回归：PPU 逐行缓存与逐像素背景输出一致、VBlank 被抑制时帧边界仍
  完成、`Emulator: Send`、音频缓冲上限、`sample_rate` 归一化/上界、步进越过
  VBlank 后 `run_frame` 仍运行完整一帧、直接反序列化 `Apu` 后派生字段重建。

## 性能基线（C5 后优化）

- 主机：Raspberry Pi 4 (Cortex-A72, 1.5 GHz)，release + `lto="thin"` +
  `codegen-units=1`，3000 帧平均，音频每帧 drain。
- 优化前/后（ms/帧）：

  | 场景 | 优化前 | 优化后 | 变化 |
  |---|---:|---:|---:|
  | nestest（渲染开启） | 7.97 | 6.91 | -13% |
  | 空转 ROM，渲染开启 | 8.02 | 6.90 | -14% |
  | 空转 ROM，渲染关闭 | 4.58 | 4.39 | -4% |
  | KIL（仅 PPU+APU tick），渲染开启 | 6.90 | 5.89 | -15% |

  nestest 约 145 fps（实时 60 fps 的 2.4 倍余量）。渲染部分（开启-关闭）成本从
  约 3.4 ms/帧降到约 2.5 ms/帧（-27%）。
- 优化手段：调色板 RGBA 查表；背景按行缓存（每 8 像素取一次 tile/pattern）；
  精灵按行展开为 256 项 line buffer；mapper bank/CHR 索引在 2 的幂长度上用掩码
  代替取模；渲染期间 A12 只在 fetch 相位边界求值；热路径 `#[inline]`；release
  启用 thin LTO 与 `codegen-units=1`；`--hash` 未指定时不再逐帧计算 FNV。
- 剩余热点（按 3000 帧测量）：PPU+APU tick 约 3.6 ms/帧、CPU 约 0.8 ms/帧、
  渲染约 2.5 ms/帧。进一步优化需要更大的结构改动（如 mapper 由 trait object
  改为枚举以消除虚调用、PPU 逐 dot 状态机化）。—— 其中 mapper 静态枚举、PPU
  快速路径与 APU LUT/盒式平均已在 0.4.0 实现（见 [review-0.4.0.md](./review-0.4.0.md)），
  逐 dot 状态机化仍留待后续。
- 已知代价：`run_frame` 的帧边界不再受 `$2002` VBL 抑制影响，因此 `mmc3_test`
  的 4-scanline 脚本从 300 帧调整为 400 帧（300 次调用现在严格等于 300 帧）。

## 外部 ROM 结果

详细逐项记录见 [ppu-tests.md](./ppu-tests.md)、[apu-tests.md](./apu-tests.md)、
[mapper-tests.md](./mapper-tests.md)。

### CPU

| ROM | 结果 | 备注 |
|---|---|---|
| nestest | 通过 | 8,991 行全部匹配 |
| `instr_test-v5/official_only.nes` | 通过 | All 16 tests passed |
| `cpu_timing_test6/cpu_timing_test.nes` | 通过 | `$6000 = 0` |
| `branch_timing_tests` 1–3 | 通过 | 三个 ROM 均 `$6000 = 0`，`$F8 = 1` |
| `instr_test-v5/all_instrs.nes` | 失败 | 在 `03-immediate` 的 `AB ATX #n`（LXA/未文档化组合）失败；未文档化 opcode 在 2A03 上的不稳定行为为已知差异 |
| `cpu_interrupts_v2/cpu_interrupts.nes` | 失败 | 在 `2-nmi_and_brk` 失败；NMI/BRK hijack 与更精确的中断轮询未实现 |

### PPU

| ROM | 结果 | 备注 |
|---|---|---|
| `sprite_hit_tests_2005.10.05` 01–11 | 通过 | CI |
| `vbl_nmi_timing` 1–4 | 通过 | CI |
| `sprite_overflow_tests` 1/5 | 通过 | CI |
| `ppu_read_buffer` | 通过 | CNROM，CI |
| `ppu_vbl_nmi` | 失败 | 在 `5-nmi_timing` 失败（C2 NMI 采样精度限制） |
| `vbl_nmi_timing` 5–7 | 失败（3/2/3） | NMI 取消/禁用窗口精度 |
| `sprite_overflow_tests` 2–4 | 失败（5/5/2） | 未复现硬件 overflow bug |
| `ppu_open_bus` | 失败（code 3） | 未实现 I/O 位衰减 |
| `power_up_palette` | 按设计不匹配 | 上电调色板值硬件特定 |

### APU

| ROM | 结果 | 备注 |
|---|---|---|
| `apu_test/rom_singles/1-len_ctr`、`2-len_table`、`3-irq_flag` | 通过 | CI |
| `apu_test` 主 ROM | 失败 | 止于 `4-jitter`（frame IRQ 时序） |
| `apu_test/rom_singles/4-jitter`、`5-len_timing`、`6-irq_flag_timing` | 失败（code 2） | frame counter 固定阈值/无 APU-cycle 抖动 |
| `apu_test/rom_singles/7-dmc_basics` | 失败（code 19） | DMC one-byte buffer/DMA 服务时机 |
| `apu_test/rom_singles/8-dmc_rates` | 失败（code 2） | DMC rate/status 时序 |
| `apu_reset` | 差异记录 | reset 语义为上电式重置，未复现 `$4017` 重写/上电延迟 |

### Mapper

| ROM | 结果 | 备注 |
|---|---|---|
| `mmc3_test` 1-clocking/2-details/3-A12_clocking/4-scanline_timing/5-MMC3 | 通过 | CI 覆盖前 4 项；v2 对应 1–5 也通过 |
| `mmc3_test` 6-MMC6 / `mmc3_test_2` 6-MMC3_alt | 按设计失败 | MMC3 revision A/B 未区分 |
| `ppu_read_buffer`（CNROM） | 通过 | 见 PPU 表 |
| `apu_test` 单项（MMC1） | 部分通过 | 见表 |
| UxROM | 单元测试通过 | 未找到合适的独立第三方 ROM |

## 存档格式与迁移（v4）

- 信封 `NSSV` + version 4，之后是分块 `[id][version][len u32 LE][payload]`：
  config、CPU、BusCore、PPU、APU、mapper（kind + 版本化字节）、PRG RAM、CHR RAM。
  未知块跳过；已知块版本不支持返回 `UnsupportedVersion`。
- 不存 framebuffer（245,760 字节）和不可变 CHR ROM；CHR ROM 通过缓存的 cartridge
  身份指纹校验（header 运行时字段、PRG ROM、CHR ROM、trainer）。`save_state_into`
  复用调用方缓冲区。
- mapper 状态按 mapper 版本化（`state_version()` + `load_state(version, bytes)`）；
  PPU 的绝对 cycle 与 MMC3 的 A12/IRQ 时间戳一起存储，恢复后时序一致。
- v3（由 `6c6d46d` 引入、沿用至 `14a9e9e`）迁移：使用冻结的
  `state::legacy_v3` 独立结构体解码；仓库 fixture
  `crates/nes-core/tests/fixtures/state_v3.rle` 由旧版核心实际生成，迁移后继续
  运行 30 帧的帧哈希/音频哈希/CPU cycle 与旧版记录一致。v1/v2 是未发布开发格式，
  返回 `UnsupportedVersion`；v3 状态中超过 `768000` 的 `sample_rate` 会被拒绝。
- 校验：RAM/PRG RAM/CHR 长度、mapper kind、cartridge 指纹、PPU/APU 状态有效性、
  Region/采样率/PPU 几何；mapper 状态先在新建 mapper 上验证成功后才替换 live
  state。
- 实测（Pi 4，nestest）：v3 状态 300,505 字节、保存 1.85 ms、读取 1.06 ms；v4
  46,588 字节（-84%）、保存 0.117 ms、读取 0.112 ms。

## 10 分钟无头运行

- 2026-12-19：release 构建执行
  `nes-headless --rom tests/roms/nestest.nes --frames 36000`（60 fps 下约 10 分钟），
  退出码 0，未出现 panic/错误；frame 数与音频采样数由 `sample_rate`/CPU 时钟整数
  累加器决定，音频缓冲由 `Emulator::run_frame`/headless 每帧管理。
- 未使用用户合法 ROM（仓库未提供）；上述长跑使用第三方测试 ROM。C3 阶段的同一
  长跑记录也保留在 [apu-tests.md](./apu-tests.md)。

## 已记录限制（core v0.1）

- CPU：NMI/BRK hijack、精确中断采样与部分未文档化/不稳定 opcode（`AB` 等）与硬件
  存在差异；`cpu_interrupts_v2` 与 `all_instrs` 未通过。
- PPU：VBL/NMI 精确到 PPU clock 的取消窗口、sprite overflow 硬件 bug、I/O open-bus
  衰减、上电调色板值未完整复现。
- APU：frame counter 无 APU-cycle 抖动/上电延迟；reset 语义为上电式；DMC DMA 只在
  指令边界服务，DMC sample buffer/rate 时序与硬件有差异；噪声/DMC/frame 表未按
  PAL/Dendy 区域化。
- Mapper：UxROM/CNROM 无 bus conflicts；MMC3 revision A/B 未区分。
- 区域：NTSC 为完整验证目标；PAL/Dendy 的 CPU/PPU 调度与帧几何已接入，但没有
  外部 PAL/Dendy ROM 验收，APU 区域表未完成。

core v0.1 API（`Emulator`、`EmulatorConfig`、`Region`、`Buttons`、`Frame` 等）
在本阶段冻结；后续功能通过新 API 或版本化状态格式扩展。

## 稳定 API 面（core v0.1）

- 只有 crate 根导出是 semver 稳定面：`Emulator`、`EmulatorConfig`、`Region`、
  `Buttons`、`Frame`、`CpuAddr`、`PpuAddr`、`Cartridge`、`Header`、
  `HeaderFormat`、`Mirroring`、`RomError`、`StateError`、`VERSION`。
- `cpu`/`ppu`/`apu`/`bus`/`mapper`/`state` 模块为私有；调试与测试通过
  `Emulator` 上的 `cpu()/cpu_mut()/bus()/bus_mut()` 等访问，返回类型不属稳定 API。
- `Emulator` 公开方法：`new/reset/run_frame/step_instruction/drain_audio/
  buffered_audio_samples/set_buttons/save_state/save_state_into/load_state`，以及
  `config/cartridge/cpu/cpu_mut/bus/bus_mut`。
- `StateError::NotImplemented` 已移除；当前变体为 `InvalidFormat`、
  `UnsupportedVersion(u32)`、`Corrupt`。
