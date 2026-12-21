# scripts

测试与构建辅助脚本。

## build-android.sh

构建 Android 前端（F3）：用 `cargo-ndk` 为 `arm64-v8a`/`armeabi-v7a` 等 ABI
构建 `crates/nes-app` 的 cdylib，写入 `android/app/src/main/jniLibs/`，再执行
Gradle 生成 release APK 与 AAB，输出到 `dist/android/`：

```bash
export ANDROID_HOME="$HOME/Android/Sdk"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"
./scripts/build-android.sh
ANDROID_ABIS="arm64-v8a armeabi-v7a x86_64" ./scripts/build-android.sh
BUILD_AAB=0 ./scripts/build-android.sh
```

前置：JDK 17+、Android SDK platform 35 / build-tools 35.0.1、NDK r28c、
Rust Android 目标、`cargo-ndk` 4.1.2。正式签名通过 `NES_ANDROID_KEYSTORE`、
`NES_ANDROID_KEYSTORE_PASSWORD`、`NES_ANDROID_KEY_ALIAS`、
`NES_ANDROID_KEY_PASSWORD` 配置；未配置时 release 回退 debug 证书。
详见 [docs/f3-android.md](../docs/f3-android.md)。

## fetch-test-roms.sh

下载第三方 nestest 测试 ROM 与 golden log 到 `tests/roms/`，带 SHA-256
校验和多镜像回退；文件不入库（见 `.gitignore`）。

```bash
./scripts/fetch-test-roms.sh            # 缺什么下什么；已有且校验通过则跳过
./scripts/fetch-test-roms.sh --force    # 强制重新下载
./scripts/fetch-test-roms.sh --out-dir /tmp/roms
https_proxy=http://proxy.example.com:8080 ./scripts/fetch-test-roms.sh  # 走代理
```

镜像：qmtpro.com（作者原始站点）、christopherpow/nes-test-roms 镜像、
RustyNES 镜像。`nestest.log` 会先去除 CR（统一为 LF）再校验，因此各镜像
的换行差异不影响结果。

## fetch-ppu-test-roms.sh / run-ppu-test-roms.sh

下载并运行 CI 使用的 NROM PPU 测试 ROM 集合（sprite_hit 01–11、
vbl_nmi_timing 1–4、sprite_overflow 1/5）。文件下载到
`tests/roms/ppu/`（已加入 `.gitignore`），每个文件都校验 SHA-256：

```bash
./scripts/fetch-ppu-test-roms.sh
cargo build --release -p nes-headless
./scripts/run-ppu-test-roms.sh
```

`run-ppu-test-roms.sh` 对每个 ROM 运行 300 帧，要求 `$F8 == 1`；其中
`sprite_hit_01`、`vbl_1.frame_basics`、`overflow_1.Basics` 还校验最终帧的
FNV-1a 哈希。

## fetch-mapper-test-roms.sh / run-mapper-test-roms.sh

下载并运行 CI 使用的 mapper 测试子集：MMC1 的 APU 单项（1-len_ctr/2-len_table/
3-irq_flag）、CNROM 的 `ppu_read_buffer`、MMC3 的 `1-clocking`/`2-details`/
`3-A12_clocking`/`4-scanline_timing`。文件位于 `tests/roms/mapper/`（已加入
`.gitignore`），每个 ROM 校验 SHA-256：

```bash
./scripts/fetch-mapper-test-roms.sh
cargo build --release -p nes-headless
./scripts/run-mapper-test-roms.sh
```
