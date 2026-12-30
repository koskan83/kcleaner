fn main() {
    // Otherwise the program needs VCRUNTIME140.dll, which a new Windows does not have.
    let is_static = std::env::var("CARGO_CFG_TARGET_FEATURE").is_ok_and(|f| f.split(',').any(|f| f == "crt-static"));
    if std::env::var("PROFILE").is_ok_and(|p| p == "release") && !is_static {
        println!("cargo:warning=This kcleaner.exe will not open on a new Windows. See the build command in README.md.");
    }
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/main.slint", config).unwrap();
    embed_resource::compile("kcleaner.rc", embed_resource::NONE).manifest_required().unwrap();
}
