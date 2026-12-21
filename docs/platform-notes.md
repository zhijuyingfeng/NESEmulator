# 平台预检记录

记录 Android / Web / HarmonyOS / iOS / macOS / Windows 交叉编译验证时所用的
工具链版本与踩坑。见 [roadmap.md](./roadmap.md) 的“平台预检”一节。

## F2 Web 工具链（2026-12-19）

- Rust: `wasm32-unknown-unknown` target（rustc 1.100.1）。
- wasm-bindgen CLI 0.2.130（与 `crates/nes-web` 的 `wasm-bindgen` crate 版本一致，
  预编译包 `wasm-bindgen-0.2.130-<host>.tar.gz`）。
- binaryen 134 的 `wasm-opt`（`-O3 --enable-bulk-memory
  --enable-nontrapping-float-to-int`），把 wasm 从约 153 KB 降到约 121 KB。
- Playwright 1.66.1 + Chromium 1260 / Firefox 1589 / WebKit 2413（Node 22.14）。
- 本机（Pi 4，arm64，无 GPU/音频设备）测试：
  - Chromium 加 `--autoplay-policy=no-user-gesture-required` 时 AudioContext 可运行；
    headless Firefox 没有音频后端，即使有用户手势 AudioContext 也保持 `suspended`
    （不是页面逻辑问题）；headless WebKit (WPE) 需要 EGL/DRM，在无 GPU 的无头
    Pi 上无法创建 EGL display，Safari/WebKit 以 CI 的 `--with-deps` 环境或 macOS
    真机为准（CI 的 web job 已用 Playwright WebKit 跑通）。
  - wasm 特性（`wasm-opt --print-features`）：reference-types、bulk-memory、
    nontrapping-float-to-int、multivalue、sign-ext；因此浏览器下限为
    Safari/iOS 15+、Chrome 96+、Firefox 79+（不是 AudioWorklet 的 14.1）。
  - `web/test/node_modules` 是本地开发用的符号链接，不纳入版本库（`.gitignore`
    使用不带斜杠的 `node_modules` 以同时匹配目录和符号链接）。
  - 核心帧耗时（nestest，release + wasm-opt，headless）：Chromium 约 9.9 ms/帧，
    Firefox 约 11.7 ms/帧，约 100 fps 预算，60 fps 有余量。
- Emscripten 路线未采用（原因见 ADR 0002）：需要 emsdk 与 Emscripten 主循环重构，
  且 `egui-sdl3`/glow 的 Web 支持面向 `wasm32-unknown-unknown`。

## F3 Android 工具链（2026-12-21）

- Gradle 8.12 + Android Gradle Plugin 8.9.1，JDK 17（Temurin 17.0.21.1）。
- Android SDK：`platforms;android-35`、`build-tools;35.0.1`；NDK r28c
  （`28.2.13676358`）。
- `cargo-ndk` 4.1.2；Rust 1.100.1，目标 `aarch64-linux-android`、
  `armv7-linux-androideabi`、`x86_64-linux-android`；最低 API 21（Android 5.0）。
- 本机（Raspberry Pi 4，arm64，Debian 13，无 Android 设备）：
  - Android SDK/NDK 只有 x86_64 预编译包；NDK 的 clang/lld 通过 `qemu-x86_64`
    运行，Rust 链接器使用一个转发到 NDK lld 的 cc shim；Gradle 的 aapt2 同样
    通过 qemu 运行（`-Pandroid.aapt2FromMavenOverride=...`）。这些是本机环境
    适配，普通 x86_64 主机直接用 `scripts/build-android.sh`（cargo-ndk）即可。
  - Rust cdylib 的版本脚本会把 SDL 的 `JNI_OnLoad` 隐藏为局部符号；必须由
    `NesActivity.loadLibraries()` 调用 Rust 侧的 `nativeInitSDLJNI` 再转发给
    SDL 的 `JNI_OnLoad`，否则 `SDLActivity` 的 native 方法未注册，
    `nativeGetVersion` 会直接失败。
  - SDL3 的 Android 构建带 C++（HIDAPI/libusb）对象；最终链接需静态链接 NDK 的
    `libc++_static.a`/`libc++abi.a`。同时必须把 NDK 的 API 级别 lib 目录放在
    顶层 `lib/` 之前，否则 `-lc` 会选中静态 `libc.a`，把 bionic 打进 .so。
  - 校验结果：`libnes_app.so` 的 `PT_LOAD` 对齐为 0x4000（16 KB 页）；
    `NEEDED` 为 libm/libOpenSLES/libdl/liblog/libandroid/libGLESv1_CM/libGLESv2/libc；
    导出 `SDL_main` 与 `Java_io_github_zhijuyingfeng_nesemulator_NesActivity_nativeInitSDLJNI`；
    无未解析的 C++ 运行时符号。
  - 本地构建了 arm64-v8a debug/release APK 与 release AAB；`apksigner verify`
    通过（未配置正式 key 时 release 回退 debug 证书）。armv7/x86_64 由 CI 配置构建
    （尚未在 CI 运行）。
  - 没有 Android 真机或模拟器，真机验收清单见
    [f3-android.md](./f3-android.md)。
