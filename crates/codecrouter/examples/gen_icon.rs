//! 生成多尺寸应用图标 assets/app.ico（供 exe 资源嵌入）。
//! 用法: cargo run -p codecrouter --example gen_icon
fn main() {
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 128, 256];
    let ico = codec_core::brand::ico_file(&sizes);
    let out = std::path::Path::new("assets").join("app.ico");
    std::fs::create_dir_all("assets").ok();
    std::fs::write(&out, &ico).expect("写入 assets/app.ico 失败");
    println!(
        "已生成 {}（{} 字节，{} 个尺寸）",
        out.display(),
        ico.len(),
        sizes.len()
    );
}
