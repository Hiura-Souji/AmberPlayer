fn main() {
    // 內嵌 manifest：Common Controls v6、Per-Monitor V2 DPI、UTF-8
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=res/app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("res/app.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
