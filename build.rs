fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=icons/icon.ico");
        winresource::WindowsResource::new()
            .set_icon("icons/icon.ico")
            .set("ProductName", "AutoDuty")
            .set("FileDescription", "AutoDuty")
            .set("OriginalFilename", "AutoDuty.exe")
            .compile()
            .expect("unable to embed Windows resources");
    }
    slint_build::compile_with_config(
        "ui/main.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent".into()),
    )
    .unwrap();
}
