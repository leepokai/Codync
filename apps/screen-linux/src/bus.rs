//! A pipeline's errors, which GStreamer only posts on its bus: without reading them a stream whose capture or
//! encoder broke still counts as live. Each error is told as one of a few fixed kinds, never its text, which can
//! hold paths and device names.

use crate::encoding::ENCODERS;
use gst::prelude::*;

/// What broke a session's pipeline: the host's `ScreenError` (`host/src/screen/mod.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The screen's capture: PipeWire, the X display, or the shared X capture feeding this stream.
    Capture,
    /// The H.264 encoder.
    Encode,
    /// Any other element of the stream.
    Pipeline,
}

impl Failure {
    pub fn name(self) -> &'static str {
        match self {
            Self::Capture => "capture",
            Self::Encode => "encode",
            Self::Pipeline => "pipeline",
        }
    }
}

/// Calls `failed` once, from a GStreamer thread, for the first error `pipeline` posts that ends its stream.
pub fn watch(pipeline: &gst::Pipeline, failed: impl Fn(Failure) + Send + Sync + 'static) {
    let Some(bus) = pipeline.bus() else { return };
    let once = std::sync::Once::new();
    bus.set_sync_handler(move |_, message| {
        if let gst::MessageView::Error(error) = message.view()
            && let Some(failure) = failure(error.src())
        {
            tracing::warn!(kind = failure.name(), "screen pipeline error");
            once.call_once(|| failed(failure));
        }
        gst::BusSyncReply::Drop
    });
}

/// The kind of an error posted by `src`; None for one that ends nothing. An SCTP error only follows its peer going
/// away (a viewer that left posts "SCTP association went into error state"): the connection's own state reports
/// that, so it isn't the stream failing.
fn failure(src: Option<&gst::Object>) -> Option<Failure> {
    // The shared X capture's outputs are built without a factory (`x11/capture.rs`).
    if src.is_some_and(ObjectExt::is::<gst_app::AppSrc>) {
        return Some(Failure::Capture);
    }
    let factory = src
        .and_then(|o| o.downcast_ref::<gst::Element>())
        .and_then(gst::Element::factory)
        .map(|f| f.name().to_string());
    // Inside webrtcbin, the elements' parents' names are all its own: look at the element itself.
    Some(match factory.as_deref() {
        Some(name) if name.starts_with("sctp") => return None,
        Some(name) if ENCODERS.contains(&name) => Failure::Encode,
        Some("pipewiresrc" | "ximagesrc" | "appsrc") => Failure::Capture,
        _ => Failure::Pipeline,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(name: &str) -> gst::Object {
        gst::ElementFactory::make(name).build().unwrap().upcast()
    }

    #[test]
    fn each_error_is_told_by_the_element_that_posted_it() {
        gst::init().unwrap();
        assert_eq!(failure(Some(&element("x264enc"))), Some(Failure::Encode));
        assert_eq!(failure(Some(&element("appsrc"))), Some(Failure::Capture));
        let output = gst_app::AppSrc::builder().build().upcast::<gst::Object>();
        assert_eq!(
            failure(Some(&output)),
            Some(Failure::Capture),
            "a capture output has no factory"
        );
        assert_eq!(
            failure(Some(&element("videoconvert"))),
            Some(Failure::Pipeline)
        );
        assert_eq!(failure(None), Some(Failure::Pipeline));
        assert_eq!(
            failure(Some(&element("sctpenc"))),
            None,
            "a viewer leaving isn't a failure"
        );
    }

    #[test]
    fn a_failing_element_is_reported_once() {
        gst::init().unwrap();
        let pipeline = gst::Pipeline::new();
        let src = gst::ElementFactory::make("appsrc").build().unwrap();
        pipeline.add(&src).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        watch(&pipeline, move |failure| tx.send(failure).unwrap());
        for _ in 0..2 {
            gst::element_error!(src, gst::ResourceError::Read, ["the display went away"]);
        }
        assert_eq!(rx.try_recv(), Ok(Failure::Capture));
        assert!(rx.try_recv().is_err(), "only the first error counts");
    }
}
