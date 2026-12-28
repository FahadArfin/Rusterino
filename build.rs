fn main() {
    println!("cargo:rerun-if-changed=assets/rusterino.ico");
    println!("cargo:rerun-if-env-changed=RUSTERINO_BUILD");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let build = std::env::var("RUSTERINO_BUILD")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or_default();
        let version = format!("0.2.{build}");
        let packed = (2u64 << 32) | (u64::from(build) << 16);
        winresource::WindowsResource::new()
            .set_icon("assets/rusterino.ico")
            .set("FileDescription", "Rusterino")
            .set("ProductName", "Rusterino")
            .set("FileVersion", &version)
            .set("ProductVersion", &version)
            .set_version_info(winresource::VersionInfo::FILEVERSION, packed)
            .set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed)
            .compile()
            .expect("Embed the Rusterino application icon");
    }
}
