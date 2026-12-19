# Mapper 测试记录（C4）

- 日期：2026-12-19
- ROM 来源：<https://github.com/christopherpow/nes-test-roms>（第三方测试 ROM，不提交进仓库）
- 结果协议：较新的 blargg 测试在 `$6000` 写状态码（`$00` 通过、`$80` 运行中），
  文本诊断在 `$6004`；`mmc3_test` 的 4-scanline 等单项同样使用该协议。

## 自动化测试

仓库内单元测试覆盖：
- NROM/MMC1/UxROM/CNROM/MMC3 的 PRG/CHR bank、镜像、PRG RAM、MMC3 protect；
- MMC1 串行写入、bit7 reset、PRG 32/16 KiB 模式、CHR 8/4 KiB 模式；
- MMC3 IRQ latch/reload/enable/ack、A12 10-dot low filter、IRQ 延迟与状态往返；
- NES 2.0 PRG RAM/NVRAM 大小、trainer 装入 `$7000`、单屏镜像映射；
- 每个 mapper 的 `save_state/load_state` 往返和非法长度拒绝。

CI 的 `mapper-rom-tests` job 使用下列通过项：

| ROM | Mapper | 帧数 | 结果 |
|---|---|---:|---|
| `apu_test/rom_singles/1-len_ctr.nes` | 1 | 300 | `$6000 = 0` |
| `apu_test/rom_singles/2-len_table.nes` | 1 | 300 | `$6000 = 0` |
| `apu_test/rom_singles/3-irq_flag.nes` | 1 | 300 | `$6000 = 0` |
| `ppu_read_buffer/test_ppu_read_buffer.nes` | 3 | 2000 | `$6000 = 0` |
| `mmc3_test/1-clocking.nes` | 4 | 120 | `$6000 = 0` |
| `mmc3_test/2-details.nes` | 4 | 120 | `$6000 = 0` |
| `mmc3_test/3-A12_clocking.nes` | 4 | 120 | `$6000 = 0` |
| `mmc3_test/4-scanline_timing.nes` | 4 | 400 | `$6000 = 0`（帧边界修复后 300 次 `run_frame` 严格等于 300 帧，脚本由 300 调到 400） |

运行方式：`scripts/fetch-mapper-test-roms.sh` 与 `scripts/run-mapper-test-roms.sh`；
全部通过时输出 `All mapper test ROMs passed.`。运行脚本额外要求 `$6001/$6002` 为
blargg 签名 `$DE/$B0`，避免 ROM 尚未开始就因 PRG RAM 默认 `$00` 而假通过。

## 额外手动验证（2026-12-19）

### MMC1

- `apu_test.nes`（主 ROM）：运行到 `4-jitter` 失败（frame IRQ 时序），与 C3 的
  APU 已知限制一致；`apu_test/rom_singles` 的 1/2/3 项通过，4–8 项均失败，详见
  [apu-tests.md](./apu-tests.md)。
- `ppu_vbl_nmi.nes`：MMC1 可正常加载；在 `5-nmi_timing` 失败，属于 C2 已记录的
  NMI 采样相位精度限制。
- `cpu_interrupts_v2/cpu_interrupts.nes`：在 `2-nmi_and_brk` 失败；NMI/BRK
  hijack 与更精确的 CPU 中断轮询是 C5 的系统精度项。

### MMC3

- `mmc3_test` v1：`1-clocking`、`2-details`、`3-A12_clocking`、
  `4-scanline_timing`、`5-MMC3` 全部通过；`6-MMC6` 在 alternate revision 断言
  （`IRQ shouldn't occur when reloading after counter normally reaches 0`）失败。
- `mmc3_test_2`：1/2/3/4-scanline/5 通过；`6-MMC3_alt` 按设计失败
  （alternate revision）。
- 手动 A12 clock 测试（`$2006/$2007` 切换 bit 12）与 IRQ latch/reload/ack 测试通过；
  A12 low filter 使用 10 PPU dot（近似 three M2 falling edges），IRQ 输出延迟
  6 PPU dot（约 2 CPU cycle）。
- `mmc3_test` 的 alternate revision 项（MMC3 rev A/B 差异）未实现。

### UxROM / CNROM

- UxROM 没有找到合适的独立第三方测试 ROM；bank/固定末 bank/状态往返由单元测试覆盖。
- CNROM 由 `ppu_read_buffer` 完整通过（含 PRG RAM、PPU 读缓冲、open bus、DMA 相关
  综合测试）。

## 已知限制（C4 记录）

- 未实现 UxROM/CNROM 的 bus conflicts；需要 bus conflict 的旧 ROM 可能写入错误 bank。
- MMC3 未区分 revision A/B；alternate revision 测试按设计失败。
- MMC3 A12 采用“渲染 fetch 相位 + 非渲染期间 v bit12 + 10 dot low filter”的近似
  模型，IRQ 输出延迟为 6 PPU dot；`mmc3_test` v1 的 scanline timing 已通过，
  但 A12 模型仍是 fetch 相位近似而非完整 PPU 流水线。
- MMC1/MMC3 的 PRG RAM 在 `$6000-$7FFF` 始终可用（MMC3 仍遵守 enable/protect）；
  NES 2.0 声明 0 大小时保留 8 KiB 兼容回退。
- MMC3 `ppu_read` 采用 1 KiB CHR bank 映射，尚未模拟 MMC3 对 CHR RAM 的写保护之外
  的板级细节。
