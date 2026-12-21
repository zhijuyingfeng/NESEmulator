# Android 平台壳

F3 阶段实现：Gradle + SDLActivity、`cargo-ndk`、SAF 文件导入、触屏手柄、
生命周期、AAudio 低延迟、APK/AAB 签名。完整说明见
[docs/f3-android.md](../../docs/f3-android.md)。

```bash
export ANDROID_HOME="$HOME/Android/Sdk"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"
./scripts/build-android.sh        # dist/android/NES-Emulator-<version>.apk + .aab
```

`android/app/src/main/jniLibs/` 是构建脚本生成的目录（不提交）。
