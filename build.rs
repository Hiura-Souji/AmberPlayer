fn main() {
    // 內嵌 manifest：Common Controls v6、Per-Monitor V2 DPI、UTF-8
    // 檔案內容裡的版本（檔案總管「內容 › 詳細資料」）跟著 Cargo.toml 的 version
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=res/app.manifest");
    println!("cargo:rerun-if-changed=res/app.ico");
    println!("cargo:rerun-if-changed=res/app_acg.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let mut nums: Vec<u32> = ver.split(['.', '-', '+']).take(3).map(|s| s.parse().unwrap_or(0)).collect();
    nums.resize(3, 0);
    let res = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("res");
    let rc = std::fs::read_to_string(res.join("app.rc")).expect("res/app.rc");
    // 產生的 rc 放在 OUT_DIR，裡面引用的檔案改成絕對路徑
    let abs = |name: &str| format!("\"{}\"", res.join(name).to_string_lossy().replace('\\', "/"));
    let rc = rc
        .replace("@VER_NUM@", &format!("{},{},{},0", nums[0], nums[1], nums[2]))
        .replace("@VER_STR@", &ver)
        .replace("\"app.manifest\"", &abs("app.manifest"))
        .replace("\"app.ico\"", &abs("app.ico"))
        .replace("\"app_acg.ico\"", &abs("app_acg.ico"));
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.rc");
    std::fs::write(&out, rc).expect("write app.rc");
    embed_resource::compile(&out, embed_resource::NONE).manifest_optional().unwrap();
}
