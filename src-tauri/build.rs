fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        if let Ok(ndk) = std::env::var("NDK_HOME").or_else(|_| std::env::var("ANDROID_NDK_HOME")) {
            let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
            let triple = match arch.as_str() {
                "aarch64" => Some("aarch64-linux-android"),
                "arm" => Some("arm-linux-androideabi"),
                "x86_64" => Some("x86_64-linux-android"),
                "x86" => Some("i686-linux-android"),
                _ => None,
            };
            if let Some(t) = triple {
                let api26 = std::path::PathBuf::from(&ndk)
                    .join("toolchains/llvm/prebuilt/windows-x86_64/sysroot/usr/lib")
                    .join(t)
                    .join("26");
                if api26.exists() {
                    println!("cargo:rustc-link-search=native={}", api26.display());
                }
            }
        }
    }
    tauri_build::build()
}
