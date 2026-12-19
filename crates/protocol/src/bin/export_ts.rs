//! 从 Rust 静态信封类型生成 TS 类型。
//!
//! 用法：`cargo run -p speedteam-protocol --bin export-ts -- <输出目录>`
//! 生成物必须入库；CI 重新生成后 `git diff --exit-code` 必须为零。

use std::path::{Path, PathBuf};

use speedteam_protocol::{CodecId, EndBody, ErrorBody};
use ts_rs::TS;

const DEFAULT_OUT_DIR: &str = "web/packages/protocol-ts/src/generated";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_OUT_DIR));

    prepare_dir(&out_dir)?;

    // 顺序固定，保证生成结果可复现；export_all_to 会连同依赖类型一起导出。
    // FrameType 线上是 u16，TS 侧在 wire/header.ts 手写数值常量（见 frame.rs 注释）。
    CodecId::export_all_to(&out_dir)?;
    ErrorBody::export_all_to(&out_dir)?;
    EndBody::export_all_to(&out_dir)?;

    println!("exported 5 TS types to {}", out_dir.display());
    Ok(())
}

/// 清空旧生成物，避免类型重命名后残留文件造成 diff 噪音。
fn prepare_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("ts") {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}
