//! One capture of the X display, shared by every stream and still. GStreamer's `ximagesrc` grabs
//! the X server for each frame and, inside the grab, takes Xlib's process-wide lock (XFixes for
//! the pointer, XShm for the image). A second `ximagesrc` opening its display at that moment holds
//! the same lock while it waits for the server's answer, which the grab holds back: neither moves
//! again, and the X server serves no other client (every app on that desktop freezes). So there is
//! one `ximagesrc` per display, fanned out to an `appsrc` per pipeline, and a new one opens only
//! once the previous one has stopped.

use anyhow::{Context, Result, anyhow};
use gst::glib::WeakRef;
use gst::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

type Outputs = Arc<Mutex<Vec<WeakRef<gst_app::AppSrc>>>>;

pub(super) struct Capture {
    pipeline: gst::Pipeline,
    /// The pipelines' sources; one dropped with its pipeline is pruned at the next frame.
    outputs: Outputs,
    /// Its pipeline failed (the X server went away, say): it serves nothing more and the next stream starts another.
    failed: Arc<AtomicBool>,
}

impl Capture {
    /// The whole screen of `display` with its pointer, at 30 fps. ponytail: each frame copies the
    /// full screen (no damage tracking); follow the viewers' `maxFramerate` if 60 is ever needed.
    pub(super) fn start(display: &str) -> Result<Self> {
        let missing =
            || anyhow!("GStreamer's X11 capture (ximagesrc, gstreamer1.0-plugins-good) is missing");
        let src = gst::ElementFactory::make("ximagesrc")
            .property("display-name", display)
            .property("use-damage", false)
            .property("show-pointer", true)
            .build()
            .map_err(|_| missing())?;
        let rate = gst::ElementFactory::make("capsfilter")
            .property(
                "caps",
                gst::Caps::builder("video/x-raw")
                    .field("framerate", gst::Fraction::new(30, 1))
                    .build(),
            )
            .build()?;
        let sink = gst_app::AppSink::builder()
            .sync(false)
            .max_buffers(1)
            .drop(true)
            .build();
        let pipeline = gst::Pipeline::new();
        pipeline.add_many([&src, &rate, sink.upcast_ref()])?;
        gst::Element::link_many([&src, &rate, sink.upcast_ref()])
            .context("can't capture this X display")?;
        let outputs = Outputs::default();
        let to = outputs.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if let (Some(frame), Some(caps)) = (sample.buffer(), sample.caps()) {
                        fan_out(&to, frame, caps);
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        let failed = Arc::<AtomicBool>::default();
        // Its own bus, which no stream reads: its failure becomes each of theirs, as their source's error.
        crate::bus::watch(&pipeline, {
            let (outputs, failed) = (outputs.clone(), failed.clone());
            move |_| fail(&outputs, &failed)
        });
        pipeline
            .set_state(gst::State::Playing)
            .context("can't start the X display's capture")?;
        Ok(Self {
            pipeline,
            outputs,
            failed,
        })
    }

    /// A live source of this capture's frames for one pipeline. It keeps no more than the newest
    /// two frames, so a slow encoder drops frames rather than memory piling up.
    pub(super) fn output(&self) -> gst::Element {
        let src = gst_app::AppSrc::builder()
            .is_live(true)
            .format(gst::Format::Time)
            .do_timestamp(true)
            .max_buffers(2)
            .leaky_type(gst_app::AppLeakyType::Downstream)
            .build();
        self.outputs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(src.downgrade());
        src.upcast()
    }

    /// Whether it can stop: no pipeline takes its frames any more, or it failed.
    pub(super) fn idle(&self) -> bool {
        self.failed() || live(&self.outputs).is_empty()
    }

    /// Fails every stream it feeds, as its own failure does: the X server went away.
    pub(super) fn fail(&self) {
        fail(&self.outputs, &self.failed);
    }

    pub(super) fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
}

impl Drop for Capture {
    /// Stopped before the next capture opens its display.
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// The capture stopped: each stream it feeds gets an error from its source, which ends it.
fn fail(outputs: &Mutex<Vec<WeakRef<gst_app::AppSrc>>>, failed: &AtomicBool) {
    failed.store(true, Ordering::Release);
    for out in live(outputs) {
        gst::element_error!(
            out,
            gst::ResourceError::Read,
            ["the X display's capture stopped"]
        );
    }
}

/// The outputs whose pipelines are still there; the others are pruned.
fn live(outputs: &Mutex<Vec<WeakRef<gst_app::AppSrc>>>) -> Vec<gst_app::AppSrc> {
    let mut outputs = outputs.lock().unwrap_or_else(PoisonError::into_inner);
    outputs.retain(|o| o.upgrade().is_some());
    outputs.iter().filter_map(WeakRef::upgrade).collect()
}

/// `frame` into every started output, stamped by each output's own pipeline clock. One still in `Ready` (its viewer
/// negotiating, which can take seconds) gets nothing: a frame queued there would go out stale once it plays. From
/// `Paused` on it gets them, since its pipeline reaches `Playing` only with a first frame.
fn fan_out(
    outputs: &Mutex<Vec<WeakRef<gst_app::AppSrc>>>,
    frame: &gst::BufferRef,
    caps: &gst::CapsRef,
) {
    for out in live(outputs)
        .into_iter()
        .filter(|o| o.current_state() >= gst::State::Paused)
    {
        if out.caps().is_none_or(|c| c.as_ref() != caps) {
            out.set_caps(Some(&caps.to_owned()));
        }
        // Shares the frame's memory; only the timestamps are its own.
        let mut buffer = frame.copy();
        let b = buffer.make_mut();
        b.set_pts(gst::ClockTime::NONE);
        b.set_dts(gst::ClockTime::NONE);
        let _ = out.push_buffer(buffer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture() -> Capture {
        gst::init().unwrap();
        Capture {
            pipeline: gst::Pipeline::new(),
            outputs: Outputs::default(),
            failed: Arc::default(),
        }
    }

    fn caps() -> gst::Caps {
        gst::Caps::builder("video/x-raw")
            .field("format", "BGRx")
            .field("width", 2)
            .field("height", 2)
            .field("framerate", gst::Fraction::new(30, 1))
            .build()
    }

    /// A pipeline taking `capture`'s frames into an appsink, prepared but not playing, and its source.
    fn stream(capture: &Capture) -> (gst::Pipeline, gst_app::AppSink, gst::Element) {
        let src = capture.output();
        let sink = gst_app::AppSink::builder().build();
        let pipeline = gst::Pipeline::new();
        pipeline.add_many([&src, sink.upcast_ref()]).unwrap();
        src.link(&sink).unwrap();
        pipeline.set_state(gst::State::Ready).unwrap();
        (pipeline, sink, src)
    }

    #[test]
    fn a_stream_gets_only_the_frames_captured_once_it_plays_until_none_is_left() {
        let capture = capture();
        assert!(capture.idle());
        let (pipeline, sink, src) = stream(&capture);
        assert!(!capture.idle());
        let caps = caps();
        fan_out(
            &capture.outputs,
            &gst::Buffer::from_slice(vec![0u8; 16]),
            &caps,
        );
        pipeline.set_state(gst::State::Playing).unwrap();
        // Until the source has started: the frame before is the one a stream mustn't get.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while src.current_state() < gst::State::Paused {
            assert!(
                std::time::Instant::now() < deadline,
                "the source never started"
            );
            std::thread::yield_now();
        }
        fan_out(
            &capture.outputs,
            &gst::Buffer::from_slice(vec![1u8; 16]),
            &caps,
        );
        let sample = sink
            .try_pull_sample(gst::ClockTime::from_seconds(2))
            .expect("the output got the frame");
        assert_eq!(sample.caps(), Some(&*caps));
        let map = sample.buffer().unwrap().map_readable().unwrap();
        assert_eq!(
            map.as_slice(),
            [1u8; 16],
            "the frame captured while it played, not the one before"
        );
        drop(map);
        assert!(
            sink.try_pull_sample(gst::ClockTime::from_mseconds(200))
                .is_none(),
            "nothing older follows"
        );

        pipeline.set_state(gst::State::Null).unwrap();
        drop((pipeline, sink, src));
        assert!(capture.idle(), "its pipeline gone, the capture can stop");
    }

    #[test]
    fn a_failed_capture_fails_each_stream_it_feeds() {
        let capture = capture();
        let (pipeline, _sink, _src) = stream(&capture);
        let (tx, rx) = std::sync::mpsc::channel();
        crate::bus::watch(&pipeline, move |failure| tx.send(failure).unwrap());
        fail(&capture.outputs, &capture.failed);
        assert_eq!(
            rx.try_recv(),
            Ok(codync_screen_protocol::StreamFailure::Capture)
        );
        assert!(
            capture.failed() && capture.idle(),
            "it stops, and the next stream starts another"
        );
        pipeline.set_state(gst::State::Null).unwrap();
    }
}
