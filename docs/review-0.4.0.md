# 代码审查修复（0.4.0）

对应 2026-12-20 的 `nesemulator_code_review.md`（审查对象 v0.3.0）。本轮修复
**全部 P0 与 P1**；P2（周期级 CPU/DMA/中断仲裁、逐 dot PPU 移位寄存器流水线、
电池 SRAM API 等）保持原样，作为后续阶段。

## P0：正确性

1. **APU length counter 重载**（`crates/nes-core/src/apu/mod.rs`）：移除
   Pulse1/Pulse2/Triangle/Noise 触发时的 `&& self.length == 0` 守卫；通道
   `enabled` 时写 `$4003/$4007/$400B/$400F` 无条件重载 length。
2. **DMC 地址回卷**：`$FFFF` 递增后回卷到 `$8000`（不再是 `$0000`）。
3. **PPU 行缓存失效**：`$2000/$2001/$2005/$2006/$2007` 写入、`$2007` 读取（v 自增）
   以及任何 mapper 写入（CHR banking / mirroring 可能变化）都会清除
   `bg_line_valid` / `sprite_line_valid`；回退的逐像素路径改用当前 `v`/`fine_x`
   而不是 dot 0 快照，使行中寄存器修改立即生效。
4. **open bus**：`$4015` 读取保留 bit 5 的 open-bus 值，并且作为 2A03 内部寄存器
   不驱动外部数据总线（不更新 `Bus` 的 open-bus 锁存）；`$2007` 读调色板返回
   `(palette & grayscale_mask) | (io_bus & 0xC0)`。

每项均有回归测试（`apu::tests`、`ppu::tests`、`bus::p0_regression_tests`）。
nestest（8991 条指令）、17 个 NROM PPU 测试 ROM、全部 mapper 测试 ROM 仍通过。

## P1：性能

1. **静态 Mapper 分发**：`Box<dyn Mapper>` 改为 `enum Mapper`（Nrom/Mmc1/UxRom/
   CnRom/Mmc3），`MapperImpl` trait 仅在枚举内部静态调用；UxROM、CNROM、MMC1、
   MMC3 预计算 PRG/CHR 窗口字节偏移，写 bank 寄存器/复位/读档时重算。NROM 保持
   简单映射。
2. **APU 混音与降采样**：pulse 使用 31 项 `const` LUT；TND 使用共享的
   `16×16×128` LUT（`OnceLock` 构建一次，每个 APU 缓存表指针）。降采样改为在
   输出周期内对混音做盒式平均（每 CPU cycle 累加），再经过 90 Hz 高通/14 kHz
   低通滤波，减少点采样混叠。音频采样值与 v0.3.0 不同（v3 fixture 的黄金音频
   哈希已更新为 `0x83fc_895b_ffb3_197c`；帧哈希与时长不变）。盒式平均的挂起状态
   （`boxcar_sum`/`boxcar_count`）写入 APU chunk（版本 2），并兼容读取旧版本 1
   的 v4 存档；`save -> load -> 继续运行` 的音频与直接继续逐样本一致（回归测试
   `save_state_preserves_pending_boxcar_state` 覆盖多个帧边界）。
3. **PPU tick 快速路径**：NTSC/Dendy 的 3:1 比例跳过累加循环直接 tick 3 次；
   不可见扫描线（非 pre-render）和可见行 HBlank 走精简路径；不使用 A12 的
   mapper（NROM/MMC1/UxROM/CNROM）完全跳过 A12 采样与行首 `sprite_a12` 预计算；
   行内无精灵时跳过 `sprite_line` 的清零/构建。
4. **前端缓冲复用**：桌面 `AudioOutput` 复用立体声交错 `Vec<f32>`；帧图像通过
   `Arc<ColorImage>` 复用像素缓冲（纹理 delta 仍持有 Arc 时回退到新分配）；Web
   端 `drain_audio()` 写入内部缓冲并通过 `audio_ptr()/audio_len()` 暴露，JS 直接
   postMessage wasm 内存视图（不产生每帧 wasm/JS 缓冲分配），音量在
   `AudioWorklet` 内应用。

## 实测（Pi 4，release，nestest，3600 帧）

| 版本 | 耗时 | 单帧 |
|---|---|---|
| v0.3.0（审查基线，36000 帧） | ~277 s | ~7.7 ms |
| 0.4.0（3600 帧） | 22.25 s | 6.18 ms |

约 20% 提速。剩余时间主要在 PPU tick/像素合成与 CPU 指令解释；要实现审查中
“3–5 倍”的预期需要 P2 的架构级改动（逐 dot 移位寄存器流水线、按行批量推进等），
不在本轮范围。wasm 体积 118,495 字节（0.3.0 为 121,492 字节）。

## 测试

- `cargo test --workspace`：core 149（+9）、app 22（+1）、web 2、CLI 6 全部通过。
- `nes-headless --nestest`：8991 条指令匹配；17 个 NROM PPU ROM、全部 mapper ROM
  通过。
- 桌面 `--smoke-frames 30`、Web Playwright 冒烟（Chromium/Firefox/WebKit）通过。
