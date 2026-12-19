//! Embeds the application icon and version metadata into the Windows
//! executable. No-op on other platforms.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/nes-app.ico");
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
