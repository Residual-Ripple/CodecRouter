//! 测试用假播放器：把收到的参数与工作目录追加写入日志，然后退出。
fn main() {
    use std::io::Write;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let log = std::env::var("FAKEPLAYER_LOG")
        .unwrap_or_else(|_| r"F:/project/vedio/.workbuddy/fake/fakeplayer.log".to_string());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
    {
        let _ = writeln!(
            f,
            "ARGS: {:?} | CWD: {:?}",
            args,
            std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .ok()
        );
    }
}
