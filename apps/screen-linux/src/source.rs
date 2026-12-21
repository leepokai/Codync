//! Frames of a portal stream, for viewers' pipelines and bots' stills alike.

use anyhow::{Context, Result, anyhow};
use gst::prelude::*;
use std::os::fd::{IntoRawFd, OwnedFd};

/// The PipeWire source for one portal stream. Only properties every supported PipeWire has
/// (Ubuntu 22.04's 0.3.48 onward) go in the builder: an unknown one panics there.
pub fn pipewire(fd: OwnedFd, node: u32) -> Result<gst::Element> {
    let src = gst::ElementFactory::make("pipewiresrc")
        .property("fd", fd.into_raw_fd())
        .property("path", node.to_string())
        .property("do-timestamp", true)
        .build()
        .context("GStreamer's PipeWire plugin (gstreamer1.0-pipewire) is missing")?;
    if src.has_property("keepalive-time") {
        // A still screen keeps sending frames now and then, so keyframe requests get answered.
        src.set_property("keepalive-time", 1000i32);
    }
    Ok(src)
}

/// The first frame of `src` after `convert`, a chain of elements in `gst-launch` form.
pub async fn frame(src: gst::Element, convert: &str) -> Result<gst::Sample> {
    let chain = gst::parse::bin_from_description(
        &format!("{convert} ! appsink name=sink max-buffers=1"),
        true,
    )?;
    let pipeline = gst::Pipeline::new();
    pipeline.add_many([&src, chain.upcast_ref()])?;
    src.link(&chain)?;
    let sink = chain
        .by_name("sink")
        .ok_or_else(|| anyhow!("no sink"))?
        .downcast::<gst_app::AppSink>()
        .map_err(|_| anyhow!("no sink"))?;
    let playing = pipeline.set_state(gst::State::Playing);
    let sample =
        tokio::task::spawn_blocking(move || sink.try_pull_sample(gst::ClockTime::from_seconds(3)))
            .await;
    let _ = pipeline.set_state(gst::State::Null);
    playing?;
    sample?.ok_or_else(|| anyhow!("the screen sent no frame"))
}

/// The size of the pictures `src` sends.
pub async fn size(src: gst::Element) -> Result<(i32, i32)> {
    let sample = frame(src, "videoconvert").await?;
    let caps = sample.caps().context("a frame without a size")?;
    let video = caps.structure(0).context("a frame without a size")?;
    Ok((video.get("width")?, video.get("height")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_frame_says_how_large_it_is() {
        gst::init().unwrap();
        let src = gst::parse::bin_from_description(
            "videotestsrc ! capsfilter caps=video/x-raw,width=2560,height=1600",
            true,
        )
        .unwrap();
        assert_eq!(size(src.upcast()).await.unwrap(), (2560, 1600));
    }
}
