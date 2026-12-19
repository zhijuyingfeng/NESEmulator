# PPU 测试记录（C2）

- 日期：2026-12-19
- ROM 来源：<https://github.com/christopherpow/nes-test-roms>（第三方测试 ROM，不提交进仓库）
- 运行方式：无头模拟器（`nes-headless --frames --expect --hash`；部分旧测试用临时探针
  读取 `$6000`/`$6004` 或画面），ROM 放在本地测试目录。
- 结果中的数字是测试 ROM 的失败码；`1`/`Passed` 表示该 ROM 通过。

## 通过

| 测试 | 结果 |
|---|---|
| nestest（CPU + PPU 列，8,991 行） | 全部匹配 |
| `vbl_nmi_timing`: `1.frame_basics` | 1（通过） |
| `vbl_nmi_timing`: `2.vbl_timing` | 1（通过） |
| `vbl_nmi_timing`: `3.even_odd_frames` | 1（通过） |
| `vbl_nmi_timing`: `4.vbl_clear_timing` | 1（通过） |
| `sprite_hit_tests_2005.10.05`: `01`–`11` | 全部 1（通过） |
| `oam_read` | 屏幕输出 `Passed` |
| `blargg_ppu_tests_2005.09.15b`: `palette_ram` | 屏幕 `$01`（通过） |
| `blargg_ppu_tests_2005.09.15b`: `sprite_ram` | 屏幕 `$01`（通过） |
| `blargg_ppu_tests_2005.09.15b`: `vram_access` | 屏幕 `$01`（通过） |
| `blargg_ppu_tests_2005.09.15b`: `vbl_clear_time` | 屏幕 `$01`（通过） |
| `sprite_overflow_tests`: `1.Basics` | 1（通过） |
| `sprite_overflow_tests`: `5.Emulator` | 1（通过） |

## 未通过或未运行（已记录）

| 测试 | 结果 | 原因 |
|---|---|---|
| `vbl_nmi_timing`: `5.nmi_suppression` | 失败，码 3 | `$2002` 读取在 VBL 刚置位时对 NMI 的精确取消窗口未完全建模 |
| `vbl_nmi_timing`: `6.nmi_disable` | 失败，码 2 | NMI 采样相位与禁用 NMI 的 PPU-clock 相对时序仍有差异 |
| `vbl_nmi_timing`: `7.nmi_timing` | 失败，码 3 | NMI 采样与 PPU 时钟对齐仍有差距（部分对齐已通过） |
| `sprite_overflow_tests`: `2.Details` / `3.Timing` / `4.Obscure` | 失败，码 5 / 5 / 2 | 只实现简单的 8 精灵溢出检测，未复现硬件 overflow bug 行为 |
| `ppu_open_bus` | 失败，码 3 | 未实现 PPU open-bus 位的约 600 ms 衰减行为 |
| `ppu_vbl_nmi`（新版全套） | 未运行 | ROM 使用 mapper 1（MMC1），C4 才支持 |
| `ppu_read_buffer` | 未运行 | ROM 使用 mapper 3（CNROM），C4 才支持 |
| `blargg_ppu_tests_2005.09.15b`: `power_up_palette` | 预计不通过 | 上电调色板值是硬件特定且不唯一的，当前初始化为 0 |

## 备注

- 为了让这些测试 ROM 能通过 `$6000` 报告结果，C2 提前加入了 NROM 的 8 KiB PRG RAM 映射；
  完整的 PRG RAM/NES 2.0 字段与更多 mapper 仍在 C4。
- PPU 渲染采用“行首滚动快照 + 逐像素合成”，尚未实现硬件 shift-register 流水线；
  行中滚动写入、渲染期间 `$2007` 访问和 sprite overflow 硬件 bug 属于 C2 已知限制。
- 自动化：CI 的 `ppu-rom-tests` job 会下载并运行上表通过项中的 17 个 NROM ROM
  （sprite_hit 01–11、vbl_nmi_timing 1–4、sprite_overflow 1/5），用
  `nes-headless --expect 0x00F8=0x01` 检查结果，并对其中的 3 个 ROM 校验最终帧哈希：

  | ROM（300 帧） | 最终帧 FNV-1a 哈希 |
  |---|---|
  | `sprite_hit_01.nes` | `0x4d415fb98dc47a71` |
  | `vbl_1.frame_basics.nes` | `0xfca89f12905c8805` |
  | `overflow_1.Basics.nes` | `0x85c240bfc17a69e5` |

  运行脚本：`scripts/fetch-ppu-test-roms.sh`、`scripts/run-ppu-test-roms.sh`。
  PPU 的核心行为同时由 `cargo test` 中的单元/集成测试覆盖。

## 问题性质判定（开发文档记录）

从“与 NES 硬件一致”的角度，上表的未通过项分为三类：

| 项目 | 判定 | 处理方式 |
|---|---|---|
| `vbl_nmi_timing` 5/6/7 | **真实精度 bug**（NMI 采样/取消窗口差 1–2 个 PPU clock） | 后续精度修复，优先级最高；可配合逐 dot 调度重构 |
| `sprite_overflow_tests` 2/3/4 | **真实精度 bug**（缺少硬件 sprite overflow bug 行为） | 后续精度修复 |
| `ppu_open_bus` | **未实现的硬件行为**（open-bus 位衰减） | 后续精度修复，优先级较低 |
| `ppu_vbl_nmi`、`ppu_read_buffer` 未运行 | **依赖未实现**（MMC1/CNROM 在 C4） | C4 后运行并重新评估 |
| `power_up_palette` 预计失败 | **非缺陷**（硬件上电随机值，机器间不一致） | 不要求通过 |

结论：C2 的“功能完整”目标已达到，但上述精度 bug 必须在宣称周期精确之前修复；
在此之前，本模拟器不应被描述为 Mesen 级周期精确。
