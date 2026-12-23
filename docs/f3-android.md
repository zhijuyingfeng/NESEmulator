# F3：Android

- 状态：**实现完成，真机验收待完成**（2026-12-21）。本地已交叉编译 arm64-v8a
  `libnes_app.so` 并构建/校验 debug 与 release APK、release AAB；CI 的 `android`
  job 配置为构建 arm64-v8a、armeabi-v7a、x86_64（尚未在 CI 运行）。当前环境没有 Android 真机/模拟器，
  下面的真机清单尚未执行。
- 目标：真机（含低端机）可玩、可存档、可导入 ROM。
- 范围：`android/` Gradle 工程、`scripts/build-android.sh`、CI `android` job、
  本文件；Rust 侧 `crates/nes-app` 的 Android 入口、SAF 辅助与触屏输入。

## 功能

- 启动/渲染：`NesActivity` 继承 SDL3 的 `SDLActivity`，`libnes_app.so` 静态链接
  SDL3，由 `SDL_main` 进入与桌面相同的 SDL3 + egui 主循环；默认横屏、全屏主题，
  画面按最近邻缩放。侧栏在 Android 默认收起，顶部 `Menu` 按钮可展开/收起，
  触屏手柄在侧栏展开、未加载 ROM 时隐藏。Android 默认全屏启动；egui 的顶栏/
  侧栏和触屏手柄使用 `SDL_GetWindowSafeArea` 限制在安全区内，避开状态栏/通知栏、
  导航栏和屏幕挖孔，避免系统栏拦截应用点击。
- ROM 导入：
  - 应用内 `Open ROM...` 走 SDL3 的 Android SAF 对话框（`ACTION_OPEN_DOCUMENT`），
    返回的 `content://` URI 由 `NesActivity.copyContentToAppStorage` 复制到
    应用私有目录 `files/roms/` 后按普通文件加载；
  - 文件管理器“打开方式”通过 `ACTION_VIEW` intent 传入 URI，`NesActivity`
    在 `onCreate`/`onNewIntent` 捕获，Rust 侧每帧 `poll_android_intent` 取出并
    走同一条复制/加载路径；
  - 复制到 `files/` 而不是 `cache/`，因此最近 ROM 在缓存清理和重启后仍可恢复；
    复制后路径写入 `settings.json` 的 `recent_rom`。
- 输入：
  - 触屏虚拟手柄（默认开启，可在 Controls 页关闭）：左侧 D-pad、右侧 A/B、
    底部 Select/Start，支持多指同时按下；手指坐标使用 SDL3 的归一化窗口坐标；
  - 键盘与 SDL3 手柄沿用桌面实现（最多两个手柄分别驱动 NES 两个端口）；
  - 触摸点只映射到按钮区域，不会把整个屏幕当成手柄。
- 音频：Android 8.0+（API 26+）使用 SDL3 的 AAudio 后端并默认低延迟模式；
  启动时设置 `SDL_ANDROID_LOW_LATENCY_AUDIO=1`、
  `SDL_AUDIO_DEVICE_STREAM_ROLE=Game`、`SDL_AUDIO_DEVICE_SAMPLE_FRAMES=1024`
  （48 kHz 约 21 ms 设备缓冲）；旧设备回退到 OpenSL ES。Android 上应用侧队列
  上限为 180 ms（桌面 350 ms），超限时丢弃旧队列以限制延迟。
- 生命周期：SDK 通过 SDL3 的 `AppWillEnterBackground`/`AppDidEnterBackground`/
  `AppWillEnterForeground`/`AppDidEnterForeground` 事件通知；进入后台时清空
  触屏点与音频队列并停止推进帧，回前台时重置帧计时。SDL3 自身会在后台阻塞
  主循环并暂停音频设备。
- 存档/设置：沿用核心的版本化存档与 `DataDirs`（`SDL_GetPrefPath` 在 Android
  指向应用私有目录）；6 个存档槽、`settings.json`、`nes-app.log` 均在应用私有
  目录，不需要存储权限。
- 产物：release APK 与 release AAB；`scripts/build-android.sh` 默认输出到
  `dist/android/NES-Emulator-<version>.apk` 与 `.aab`。

## 架构

```text
android/app/src/main/java/io/github/zhijuyingfeng/nesemulator/NesActivity.java
        │  extends org.libsdl.app.SDLActivity（SDL 3.4.22 Java 绑定）
        │  - getLibraries(): ["nes_app"]
        │  - loadLibraries(): 显式调用 nativeInitSDLJNI()
        │  - SAF 辅助：takePendingUri / copyContentToAppStorage
        ▼
crates/nes-app (cdylib libnes_app.so)
        │  SDL_main → run_with_args()（与桌面同一主循环）
        │  android.rs：JNI 调用 SAF 辅助 + 转发 SDL JNI_OnLoad
        ▼
crates/nes-core（不变）
```

关键实现点：

- **JNI_OnLoad**：SDL3 的 Java 绑定依赖 `JNI_OnLoad` 注册 `SDLActivity` 的
  `native*` 方法。Rust cdylib 的版本脚本只导出 Rust 的 `#[no_mangle]` 符号，
  会把 SDL 的 `JNI_OnLoad` 变成局部符号，`System.loadLibrary` 因而不会调用它。
  `NesActivity.loadLibraries()` 在加载库后调用 `nativeInitSDLJNI()`，Rust 侧
  取当前 `JavaVM` 后转发给 SDL 的 `JNI_OnLoad`。`build.rs` 同时用
  `-Wl,-u,JNI_OnLoad` 保证该符号被静态库拉入。
- **C++ 运行时**：SDL3 的 Android 构建包含 C++ 对象（HIDAPI/libusb），
  `build.rs` 在 Android 上静态链接 NDK 的 `libc++_static.a` 与 `libc++abi.a`，
  APK 不需要额外携带 `libc++_shared.so`；同时把 API 级别目录放在 NDK 顶层
  `lib/` 之前，避免 `-lc` 误选静态 `libc.a`。
- **启动参数**：Android 上 `std::env::args()` 是 app_process 的参数，不是应用的；
  `SDL_main` 把 SDL 传入的 argv 交给 `run_with_args`，避免启动时误把进程参数
  当成 ROM 路径。
- **16 KB 页**：构建时用 `-Wl,-z,max-page-size=16384` 把 `libnes_app.so` 的
  `PT_LOAD` 对齐设为 0x4000（16 KB），满足 Android 15+ 的 16 KB 页要求。
- **SDL3 Java 文件**：`android/app/src/main/java/org/libsdl/app/` 来自 SDL 3.4.22
  （与 `sdl3-src` crate 一致），版本常量在 `SDLActivity.java` 中校验。

## 构建

前置：

- JDK 17+；
- Android SDK：`platforms;android-35`、`build-tools;35.0.1`；
- Android NDK r28c（`28.2.13676358`，与 `android/app/build.gradle` 的
  `ndkVersion` 一致）；
- Rust 目标：`aarch64-linux-android`、`armv7-linux-androideabi`，可选
  `x86_64-linux-android`；
- `cargo-ndk` 4.1.2（`cargo install cargo-ndk --version 4.1.2 --locked`）。

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
export ANDROID_HOME="$HOME/Android/Sdk"       # 或你本机的 SDK 路径
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"
export JAVA_HOME=/path/to/jdk-17

./scripts/build-android.sh                     # 默认 arm64-v8a + armeabi-v7a
ANDROID_ABIS="arm64-v8a armeabi-v7a x86_64" ./scripts/build-android.sh
BUILD_AAB=0 ./scripts/build-android.sh         # 只出 APK
```

脚本先用 `cargo ndk` 为每个 ABI 构建 `nes-app` 的 cdylib 并复制到
`android/app/src/main/jniLibs/<abi>/libnes_app.so`，再执行
`./gradlew :app:assembleRelease :app:bundleRelease`，最后把产物复制到
`dist/android/`。`jniLibs/` 是生成目录，不提交到仓库（见 `.gitignore`）。

签名：

```bash
export NES_ANDROID_KEYSTORE=/path/to/release.jks
export NES_ANDROID_KEYSTORE_PASSWORD=...
export NES_ANDROID_KEY_ALIAS=...
export NES_ANDROID_KEY_PASSWORD=...
./scripts/build-android.sh
```

未设置 `NES_ANDROID_KEYSTORE` 时 release 构建回退到 debug key，便于安装测试
（产物会显示 Android Debug 证书）。AAB 上传 Google Play 前应使用正式签名。

## CI

`.github/workflows/ci.yml` 的 `android` job：

- 安装 Android SDK 35、build-tools 35.0.1、NDK 28.2.13676358；
- 安装 cargo-ndk 4.1.2；
- 以 `ANDROID_ABIS="arm64-v8a armeabi-v7a x86_64"` 执行
  `./scripts/build-android.sh`；
- 用 `aapt2 dump badging` 与 `unzip -l` 校验 APK 内的 `lib/<abi>/libnes_app.so`；
- 上传 `android-packages`（APK + AAB），并纳入 tag 发布的 `SHA256SUMS`。

## 测试与验收

本地（Raspberry Pi 4，arm64，无 Android 设备）：

- `cargo build --release --lib --target aarch64-linux-android -p nes-app` 通过；
- 生成并校验 `android/app/build/outputs/apk/debug/app-debug.apk`、
  `apk/release/app-release.apk`、`bundle/release/app-release.aab`；
- `aapt2 dump badging`：包名 `io.github.zhijuyingfeng.nesemulator`，minSdk 21，
  targetSdk 35，versionName 0.5.0；
- `apksigner verify`：release APK 通过 v1/v2 签名校验（debug 证书回退）；
- `llvm-readelf`：`libnes_app.so` 的 `NEEDED` 为 libm/libOpenSLES/libdl/liblog/
  libandroid/libGLESv1_CM/libGLESv2/libc，无 `libc++_shared.so`；`PT_LOAD`
  对齐 0x4000（16 KB）；导出 `SDL_main` 与
  `Java_io_github_zhijuyingfeng_nesemulator_NesActivity_nativeInitSDLJNI`；
- 未发现未解析的 C++ 运行时符号。

真机手动验收（待执行）：

1. `adb install -r dist/android/NES-Emulator-<version>.apk`，启动应用；
2. `Open ROM...` 选择 `.nes`，确认加载、画面、声音；
3. 文件管理器“打开方式”选择本应用，确认 ROM 直接加载；
4. 触屏 D-pad/A/B/Select/Start 多指操作，`Controls` 页可关闭触屏；
5. 蓝牙/USB 手柄（含两个手柄）分别驱动端口 0/1；
6. 存档/读档、重启后最近 ROM 与设置恢复；
7. Home 切后台再回前台，音频恢复、无重复声音/卡死；
8. 旋转（sensorLandscape）与刘海/挖孔屏布局；
9. 低端机（armv7/低端 arm64）帧率、输入延迟与 AAudio 延迟；
10. 退出应用后进程无残留。

## 已知限制

- 没有在真机/模拟器上运行过；以上真机清单仍需人工确认。
- 触屏手柄布局是固定比例，没有按键大小/透明度/位置自定义。
- 应用内文件选择器只用于导入 ROM；存档写在应用私有目录，不提供 SAF 导出。
- 不处理 `ACTION_SEND` 的 `EXTRA_STREAM`（只处理 `ACTION_VIEW` 的 data URI）。
- 没有震动、金手指、云存档等 F6 功能。
- Release 构建默认不混淆（`minifyEnabled = false`）；未接入 Play App Bundle
  上传/签名自动化。
