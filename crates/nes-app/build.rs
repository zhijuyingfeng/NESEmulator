//! Embeds the application icon and version metadata into the Windows
//! executable. No-op on other platforms.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/nes-app.ico");
    println!("cargo:rerun-if-env-changed=CARGO_NDK_SYSROOT_LIBS_PATH");
    println!("cargo:rerun-if-env-changed=ANDROID_NDK_HOME");
    // On Android SDL3 is linked statically into libnes_app.so; SDL's Java
    // bindings are registered by JNI_OnLoad, which the linker would otherwise
    // drop because nothing in Rust references it.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        // Keep SDL's JNI_OnLoad in the link. Use -Wl, so the arguments work
        // both with cargo-ndk's clang driver and with a direct lld linker.
        println!("cargo:rustc-link-arg=-Wl,-u,JNI_OnLoad");
        // Try to export the SDL JNI entry point; rustc's cdylib version script
        // still makes it local, so NesActivity calls the exported
        // nativeInitSDLJNI() shim (android.rs) which forwards to it.
        println!("cargo:rustc-link-arg=-Wl,--export-dynamic-symbol=JNI_OnLoad");
        // Android 15+ supports 16 KB page-size devices; keep every PT_LOAD
        // segment aligned for them (also for x86_64, whose lld default is 4 KB).
        println!("cargo:rustc-link-arg=-Wl,-z,max-page-size=16384");
        // SDL3's Android build contains C++ (HIDAPI/libusb) objects, so the
        // final link needs the C++ runtime. Link it statically so the APK does
        // not have to ship libc++_shared.so.
        let ndk_libs = std::env::var_os("CARGO_NDK_SYSROOT_LIBS_PATH")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                let ndk = std::env::var_os("ANDROID_NDK_HOME")?;
                let host = if cfg!(target_os = "macos") {
                    "darwin-x86_64"
                } else if cfg!(windows) {
                    "windows-x86_64"
                } else {
                    "linux-x86_64"
                };
                let triple = match std::env::var("CARGO_CFG_TARGET_ARCH").ok()?.as_str() {
                    "aarch64" => "aarch64-linux-android",
                    "arm" => "arm-linux-androideabi",
                    "x86_64" => "x86_64-linux-android",
                    "x86" => "i686-linux-android",
                    _ => return None,
                };
                Some(
                    std::path::PathBuf::from(ndk)
                        .join("toolchains/llvm/prebuilt")
                        .join(host)
                        .join("sysroot/usr/lib")
                        .join(triple),
                )
            });
        if let Some(libs) = ndk_libs {
            // Keep the API-level directory ahead of the NDK's top-level lib
            // directory: `-lc` must resolve to the API-21 stub libc.so, not
            // the static libc.a (which would embed bionic in the cdylib).
            let api_dir = libs.join("21");
            if api_dir.is_dir() {
                println!("cargo:rustc-link-search=native={}", api_dir.display());
            }
            println!("cargo:rustc-link-search=native={}", libs.display());
        }
        println!("cargo:rustc-link-lib=static=c++_static");
        println!("cargo:rustc-link-lib=static=c++abi");
    }
    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut resource = winresource::WindowsResource::new();
            resource.set_icon("../../assets/icon/nes-app.ico");
            resource.set("FileDescription", "NES Emulator");
            resource.set("ProductName", "NES Emulator");
            resource.set("CompanyName", "NES Emulator contributors");
            resource.set("LegalCopyright", "NES Emulator contributors");
            resource.set("OriginalFilename", "nes-app.exe");
            resource.set("ProductVersion", env!("CARGO_PKG_VERSION"));
            resource.set("FileVersion", env!("CARGO_PKG_VERSION"));
            resource
                .compile()
                .expect("failed to compile Windows resources");
        }
    }
}
