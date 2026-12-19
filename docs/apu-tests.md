# APU 测试记录（C3）

- 日期：2026-12-19
- ROM 来源：<https://github.com/christopherpow/nes-test-roms>（第三方测试 ROM，不提交进仓库）
- 运行方式：`nes-headless --rom ... --frames 300 --expect 0x6000=...`；`apu_reset` 的
  结果字节在 `$6000`（`$00` 通过，`$81` 表示需要按下复位键，`$02` 等为失败码）。

## 自动化测试（仓库内）

`cargo test --workspace` 覆盖：
- 通道 enable/disable 与 length counter 重载规则；
- `$4017` 写 `$80` 立即时钟、4-step/5-step frame counter 与 frame IRQ；
- quarter/half frame 对 length counter 的时钟；
- 脉冲 envelope/sweep、三角 linear counter、噪声 LFSR、DMC DMA 请求/IRQ；
- 采样率/采样数、`drain_audio` 清空、reset/configure 与音频确定性（同输入两次
  生成逐样本相同）。

`crates/nes-headless/tests/cli.rs` 检查 `--wav` 输出为 48 kHz 单声道 16-bit PCM。

## 外部 ROM 结果

### `apu_test`

主 ROM 使用 mapper 1（MMC1）；C4 加入 MMC1 后可运行。主 ROM 在 `4-jitter` 失败
（`Frame irq is set too soon`），与下面的 frame counter 时序限制一致。

`rom_singles` 逐项结果（3000 帧，`$6000` 状态码）：

| ROM | 结果 | 诊断 |
|---|---|---|
| `1-len_ctr.nes` | `$00` 通过 | `1-len_ctr..Passed.` |
| `2-len_table.nes` | `$00` 通过 | `2-len_table..Passed.` |
| `3-irq_flag.nes` | `$00` 通过 | `3-irq_flag..Passed.` |
| `4-jitter.nes` | `$02` 失败 | `Frame irq is set too soon` (#2) |
| `5-len_timing.nes` | `$02` 失败 | `First length of mode 0 is too soon` (#2) |
| `6-irq_flag_timing.nes` | `$02` 失败 | `Flag first set too soon` (#2) |
| `7-dmc_basics.nes` | `$13` 失败 | `There should be a one-byte buffer...` (#19) |
| `8-dmc_rates.nes` | `$02` 失败 | `Rate 0's period is too short` (#2) |

这些失败来自 C3 已记录的简化 frame counter/DMC DMA 语义；`7-dmc_basics` 与
`8-dmc_rates` 表明 DMC sample buffer/status 与 DMA 服务时机仍需在 C5 精度项中细化。

### `apu_reset`（NROM，300 帧）

| ROM | `$6000` | 备注 |
|---|---|---|
| `4015_cleared.nes` | `$81` | 上电部分通过；等待复位键 |
| `4017_timing.nes` | `$02` | 失败：frame counter 上电/reset 时序 |
| `4017_written.nes` | `$02` | 失败：reset 重写最后一次 `$4017` 值 |
| `irq_flag_cleared.nes` | `$02` | 失败：reset 后 IRQ 状态/时序 |
| `len_ctrs_enabled.nes` | `$81` | 上电部分通过；等待复位键 |
| `works_immediately.nes` | `$02` | 失败：reset 后 APU 可立即工作 |

这些差异来自 C3 的简化 reset 语义（完全重初始化为上电状态，未保留/重写
`$4017`，也未实现上电 9-12 cycle 延迟和 frame counter 相位抖动），已列入
[architecture.md](./architecture.md) 的“APU 已知限制（C3 记录）”。

## 确定性与 WAV

- `audio_generation_is_deterministic` 用相同寄存器写入和 CPU cycle 数运行两次 APU，
  断言采样向量完全相等。
- 无头模式在未指定 `--wav` 时也会每帧清空 APU 采样缓冲，避免长时间运行内存增长；
  指定 `--wav` 时输出单声道 16-bit PCM，帧数与采样数由采样率/CPU 时钟整数累加器
  决定。

## 长跑稳定性

- 2026-12-19：release 构建执行
  `nes-headless --rom tests/roms/nestest.nes --frames 36000`（60 fps 下约 10 分钟）
  退出码 0，耗时约 277 秒（v0.3.0 基线；0.4.0 的 LUT/盒式平均/PPU 快速路径后
  约 6.2 ms/帧，见 [review-0.4.0.md](./review-0.4.0.md)），未出现 panic/错误；
  APU 缓冲每帧被清空，长时间运行内存不随音频采样累积。帧数与采样数关系由采样率/CPU 时钟整数累加器及 CLI WAV 测试
  覆盖。
