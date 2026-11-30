use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder};
use std::io::Cursor;
use tokio::sync::Semaphore;

const SOURCE_LIMIT: usize = 10 * 1024 * 1024;
pub(super) const FRAME_LIMIT: usize = 64 * 1024;
static DECODERS: Semaphore = Semaphore::const_new(2);

fn encode(bytes: &[u8]) -> Result<String, ()> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ())?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::Gif | ImageFormat::WebP)
    ) {
        return Err(());
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| ())?;
    for size in [256, 128] {
        let rgb = image.thumbnail(size, size).to_rgb8();
        let mut output = Vec::new();
        JpegEncoder::new_with_quality(&mut output, 72)
            .encode_image(&rgb)
            .map_err(|_| ())?;
        let encoded = STANDARD.encode(output);
        if encoded.len() + 1024 <= FRAME_LIMIT {
            return Ok(encoded);
        }
    }
    Err(())
}

pub(super) async fn fetch(chat: &Router, path: &str, file: &str) -> Result<String, ()> {
    if file.is_empty()
        || file.len() > 128
        || !file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(());
    }
    let permit = DECODERS.acquire().await.map_err(|_| ())?;
    let res = chat
        .clone()
        .oneshot(
            Request::get(format!("{path}/attachments/{file}"))
                .body(Body::empty())
                .map_err(|_| ())?,
        )
        .await
        .unwrap();
    if !res.status().is_success() {
        return Err(());
    }
    let bytes = to_bytes(res.into_body(), SOURCE_LIMIT)
        .await
        .map_err(|_| ())?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        encode(&bytes)
    })
    .await
    .map_err(|_| ())?
}
