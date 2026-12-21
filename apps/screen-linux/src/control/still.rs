//! One still of a display, for a bot.

use crate::source;
use anyhow::{Result, anyhow};
use base64::Engine as _;

/// `width`×`height` JPEG of `src`'s display, base64.
pub async fn screenshot(src: gst::Element, width: u32, height: u32) -> Result<String> {
    let convert = format!(
        "videoconvert ! videoscale ! video/x-raw,width={width},height={height} ! jpegenc quality=80"
    );
    let sample = source::frame(src, &convert).await?;
    let buffer = sample.buffer().ok_or_else(|| anyhow!("empty frame"))?;
    let map = buffer.map_readable()?;
    Ok(base64::engine::general_purpose::STANDARD.encode(map.as_slice()))
}
