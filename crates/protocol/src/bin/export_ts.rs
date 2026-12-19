//! 从 Rust 静态信封类型生成 TS 类型。
//!
//! 用法：`cargo run -p speedteam-protocol --bin export-ts -- <输出目录>`
//! 生成物必须入库；CI 重新生成后 `git diff --exit-code` 必须为零。
//!
//! - `FrameType.ts` / `CodecId.ts` 为手写输出：线上是数值枚举，ts-rs 只会生成字符串联合。
//! - 其余类型由 ts-rs 生成，依赖类型自动带出。

use std::path::{Path, PathBuf};

use speedteam_protocol::{CodecId, EndBody, ErrorBody, FrameType};
use ts_rs::TS;

const DEFAULT_OUT_DIR: &str = "web/packages/protocol-ts/src/generated";

const GENERATED_HEADER: &str = "// 本文件由 crates/protocol 的 export-ts 生成，请勿手改。\n";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_OUT_DIR));

    prepare_dir(&out_dir)?;

    write_frame_type(&out_dir)?;
    write_codec_id(&out_dir)?;
    // ts-rs 生成：ErrorBody（含 ErrorCode）、EndBody（含 EndReason）。
    ErrorBody::export_all_to(&out_dir)?;
    EndBody::export_all_to(&out_dir)?;

    println!("exported 6 TS types to {}", out_dir.display());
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

fn write_frame_type(dir: &Path) -> std::io::Result<()> {
    let mut body = String::from(GENERATED_HEADER);
    body.push('\n');
    body.push_str("export type FrameType = 1 | 2 | 3 | 4 | 5;\n\n");
    body.push_str("export const FRAME_TYPE = {\n");
    for (name, value) in [
        ("SCHEMA", FrameType::Schema),
        ("DATA", FrameType::Data),
        ("HEARTBEAT", FrameType::Heartbeat),
        ("ERROR", FrameType::Error),
        ("END", FrameType::End),
    ] {
        body.push_str(&format!("  {name}: {},\n", value.as_u16()));
    }
    body.push_str("} as const;\n");
    std::fs::write(dir.join("FrameType.ts"), body)
}

fn write_codec_id(dir: &Path) -> std::io::Result<()> {
    let mut body = String::from(GENERATED_HEADER);
    body.push('\n');
    body.push_str("export type CodecId = 1 | 2 | 3 | 4;\n\n");
    body.push_str("export const CODEC_ID = {\n");
    body.push_str(&format!("  PLAIN: {},\n", CodecId::Plain.as_u8()));
    body.push_str(&format!("  DICTIONARY: {},\n", CodecId::Dictionary.as_u8()));
    body.push_str(&format!("  DELTA: {},\n", CodecId::Delta.as_u8()));
    body.push_str("  /** rle：保留值，v1/v2 均禁用。 */\n");
    body.push_str(&format!("  RLE: {},\n", CodecId::Rle.as_u8()));
    body.push_str("} as const;\n");
    std::fs::write(dir.join("CodecId.ts"), body)
}
