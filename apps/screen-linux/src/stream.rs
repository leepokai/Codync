//! Video: a display's capture source (PipeWire or X11, see `backend.rs`) encoded as H.264
//! and sent over GStreamer `webrtcbin` with negotiated trickle ICE, plus one-off JPEG stills.

use crate::backend::{Backend, Display};
use crate::encoding::{Encoding, encoder, set_bitrate};
use crate::negotiation::ice_uri;
use crate::video::{h264_format, h264_payload};
use crate::{Helper, input};
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use futures_util::StreamExt;
use gst::prelude::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::mpsc;

pub struct Session {
    pub(super) pipeline: gst::Pipeline,
    pub(super) webrtc: gst::Element,
    /// The phone's candidates so far; `None` for a complete-SDP session.
    pub(super) incoming: Option<Mutex<crate::candidates::Candidates>>,
    /// Applies the viewer's messages (`spawn_messages`); None in a bare session.
    pub(super) task: Option<tokio::task::JoinHandle<()>>,
    /// Into that task: the host's `tune`.
    messages: mpsc::UnboundedSender<Incoming>,
    /// ICE connected once already (`Sessions::connected`).
    pub(super) connected: std::sync::atomic::AtomicBool,
    /// Consumes the pipeline bus so its queue never overflows. None in a bare session.
    bus_task: Option<tokio::task::JoinHandle<()>>,
}

impl Session {
    /// A session around `pipeline` and `webrtc` with nothing applying messages, for tests.
    #[cfg(test)]
    pub(crate) fn bare(
        pipeline: gst::Pipeline,
        webrtc: gst::Element,
        incoming: Option<Mutex<crate::candidates::Candidates>>,
    ) -> Self {
        Self {
            pipeline,
            webrtc,
            incoming,
            task: None,
            messages: mpsc::unbounded_channel().0,
            connected: std::sync::atomic::AtomicBool::default(),
            bus_task: None,
        }
    }

    pub fn new(
        id: String,
        display: &Display,
        src: &gst::Element,
        helper: &Arc<Helper>,
        config: &Value,
    ) -> Result<Self> {
        let payload = h264_payload(config["sdp"].as_str().context("missing offer")?)?;
        let pipeline = gst::Pipeline::new();
        // Capture and keepalive timestamps use the system clock. pipewiresrc only gained a
        // switch for this (`provide-clock`) in PipeWire 1.6; Ubuntu 24.04 ships 1.0.
        pipeline.use_clock(Some(&gst::SystemClock::obtain()));
        let convert = make("videoconvert")?;
        let crop = make("videocrop")?;
        let scale = make("videoscale")?;
        let size = make("capsfilter")?;
        let rate = make("videorate")?;
        let encoding = Encoding::new(config);
        rate.set_property("max-rate", encoding.fps);
        rate.set_property("drop-only", true);
        let convert2 = make("videoconvert")?;
        let format = h264_format()?;
        let queue = make("queue")?;
        queue.set_property_from_str("leaky", "downstream");
        queue.set_property("max-size-buffers", 2u32);
        queue.set_property("max-size-time", gst::ClockTime::from_mseconds(200));
        let encoder = encoder(encoding.bitrate_kbps)?;
        let encoder_sink = encoder.static_pad("sink");
        let parse = make("h264parse")?;
        let pay = make("rtph264pay")?;
        // Tailscale's tun MTU is 1280. A 1400-byte RTP packet becomes two IPv6 fragments,
        // and losing either fragment loses the whole RTP packet. Keep each packet under it.
        pay.set_property("mtu", 1180u32);
        pay.set_property("config-interval", -1i32);
        pay.set_property_from_str("aggregate-mode", "zero-latency");
        pay.set_property("pt", u32::try_from(payload)?);
        let rtp_caps = make("capsfilter")?;
        rtp_caps.set_property(
            "caps",
            gst::Caps::builder("application/x-rtp")
                .field("media", "video")
                .field("encoding-name", "H264")
                .field("payload", payload)
                .field("clock-rate", 90000i32)
                .build(),
        );
        let webrtc = make("webrtcbin")?;
        webrtc.set_property_from_str("bundle-policy", "max-bundle");
        if let Some(servers) = config["iceServers"].as_array() {
            for server in servers {
                for url in server["urls"].as_array().context("missing ICE URLs")? {
                    let url = url.as_str().context("invalid ICE URL")?;
                    let uri = ice_uri(
                        url,
                        server["username"].as_str(),
                        server["credential"].as_str(),
                    )?;
                    if url.starts_with("stun:") {
                        webrtc.set_property("stun-server", &uri);
                    } else if !webrtc.emit_by_name::<bool>("add-turn-server", &[&uri]) {
                        bail!("couldn't configure screen relay");
                    }
                }
            }
        }
        let chain = [
            src, &convert, &crop, &scale, &size, &rate, &convert2, &format, &queue, &encoder,
            &parse, &pay, &rtp_caps, &webrtc,
        ];
        pipeline.add_many(chain)?;
        gst::Element::link_many(chain)?;

        // Input from the phone, applied in order.
        let (tx, rx) = mpsc::unbounded_channel::<Incoming>();
        observe_frame(&convert, tx.downgrade())?;
        let view = View {
            // Weak: the pipeline holds this task's sender, through webrtcbin's data channels.
            pipeline: pipeline.downgrade(),
            src: src.clone(),
            convert: convert.clone(),
            crop: crop.clone(),
            size: size.clone(),
            display: display.clone(),
            frame: None,
            shown: None,
            fit: None,
            encoder_sink: encoder_sink.clone(),
            encoder: encoder.clone(),
            rate: rate.clone(),
            encoding,
        };
        let channels: Arc<Mutex<Vec<gst_webrtc::WebRTCDataChannel>>> = Arc::default();
        let task = spawn_messages(helper.clone(), id.clone(), view, channels.clone(), rx);
        let messages = tx.clone();
        webrtc.connect("on-data-channel", false, {
            let channels = channels.clone();
            move |values| {
                let channel = values[1].get::<gst_webrtc::WebRTCDataChannel>().ok()?;
                let tx = tx.clone();
                channel.connect("on-message-string", false, move |v| {
                    if let Some(msg) = v[1]
                        .get::<Option<String>>()
                        .ok()
                        .flatten()
                        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    {
                        let _ = tx.send(Incoming::Viewer(msg));
                    }
                    None
                });
                if let Ok(mut list) = channels.lock() {
                    list.push(channel);
                }
                None
            }
        });
        let trickle = config["trickle"] == true;
        if trickle {
            crate::candidates::observe(&webrtc, &id, helper);
        }
        crate::connection::observe(&webrtc, id.clone(), helper, encoder_sink.clone());
        let mut session = Self {
            pipeline,
            webrtc,
            incoming: trickle.then(Mutex::default),
            task: Some(task),
            messages,
            connected: AtomicBool::default(),
            bus_task: None,
        };
        let bus = session.pipeline.bus().context("pipeline has no bus")?;
        session
            .pipeline
            .set_state(gst::State::Ready)
            .context("preparing the video pipeline")?;
        let bus_helper = Arc::downgrade(helper);
        let reported = Arc::new(AtomicBool::default());
        session.bus_task = Some(spawn_bus(&bus, move |message| {
            observe_bus_message(message, &bus_helper, &id, &reported);
        }));
        Ok(session)
    }

    /// The host's encoding for the path this session found.
    pub fn tune(&self, encoding: Encoding) {
        let _ = self.messages.send(Incoming::Tune(encoding));
    }

    pub fn close(self) {
        drop(self);
    }
}

/// Applies the viewer's messages in order. Its data channels' handlers hold its sender and it
/// holds the channels, so it never ends by itself: it stops with its session, letting go of them
/// and of the capture source.
fn spawn_messages(
    helper: Arc<Helper>,
    owner: String,
    mut view: View,
    channels: Arc<Mutex<Vec<gst_webrtc::WebRTCDataChannel>>>,
    mut rx: mpsc::UnboundedReceiver<Incoming>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(incoming) = rx.recv().await {
            let msg = match incoming {
                Incoming::Frame(frame) => {
                    view.frame = Some(frame);
                    view.resize();
                    continue;
                }
                Incoming::Tune(encoding) => {
                    view.tune(encoding);
                    continue;
                }
                Incoming::Viewer(msg) => msg,
            };
            let reply = if msg["type"] == "view" {
                Some(
                    view.view(&helper, &msg)
                        .await
                        .unwrap_or_else(|e| error_msg(&e)),
                )
            } else {
                apply(&helper, &view.display, &owner, &msg)
                    .await
                    .err()
                    .as_ref()
                    .map(error_msg)
            };
            if let Some(reply) = reply {
                send(&channels, &reply);
            }
        }
    })
}

impl Drop for Session {
    fn drop(&mut self) {
        // Stop watching the bus before Null teardown so clean closes never emit failure notices.
        if let Some(task) = &self.bus_task {
            task.abort();
        }
        // Negotiation failure must stop capture too, before the session enters the helper's map.
        let _ = self.pipeline.set_state(gst::State::Null);
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

/// Drains every bus message into a log, so the default 1024-message queue never overflows.
/// The stream owns a sync handler; aborting its task on `Session::drop` drops the stream and unsets it.
fn spawn_bus(
    bus: &gst::Bus,
    mut observe: impl FnMut(&gst::MessageRef) + Send + 'static,
) -> tokio::task::JoinHandle<()> {
    let mut messages = bus.stream();
    tokio::spawn(async move {
        while let Some(message) = messages.next().await {
            observe(&message);
        }
    })
}

fn observe_bus_message(
    message: &gst::MessageRef,
    helper: &Weak<Helper>,
    session_id: &str,
    reported: &AtomicBool,
) {
    log_message(message);
    let category = match message.view() {
        gst::MessageView::Error(_) => Some(bus_error_category(message.src())),
        gst::MessageView::Eos(_) => Some("eos"),
        _ => None,
    };
    if let Some(category) = category
        && !reported.swap(true, Ordering::SeqCst)
        && let Some(helper) = helper.upgrade()
    {
        helper.failed(session_id, category);
    }
}

/// Maps a GStreamer bus error source to a fixed, privacy-safe category (never error text or element paths).
fn bus_error_category(src: Option<&gst::Object>) -> &'static str {
    let mut current = src.cloned();
    while let Some(obj) = current {
        if let Some(factory) = obj
            .downcast_ref::<gst::Element>()
            .and_then(gst::Element::factory)
        {
            match factory.name().as_str() {
                "ximagesrc" | "pipewiresrc" | "appsrc" => return "capture",
                "x264enc" | "vaapih264enc" | "vah264enc" | "nvh264enc" | "openh264enc"
                | "h264parse" | "rtph264pay" => return "encode",
                "webrtcbin" | "nicesrc" | "nicesink" | "dtlssrtpdec" | "dtlssrtpenc"
                | "dtlsdec" | "dtlsenc" | "srtpdec" | "srtpenc" => return "webrtc",
                _ => {}
            }
        }
        current = obj.parent();
    }
    "pipeline"
}

fn log_message(message: &gst::MessageRef) {
    match message.view() {
        gst::MessageView::Error(err) => tracing::error!(
            error = %err.error(),
            debug = ?err.debug(),
            source = ?message.src(),
            "screen pipeline error"
        ),
        gst::MessageView::Warning(warn) => tracing::warn!(
            warning = %warn.error(),
            debug = ?warn.debug(),
            source = ?message.src(),
            "screen pipeline warning"
        ),
        gst::MessageView::Eos(_) => tracing::debug!("screen pipeline ended"),
        gst::MessageView::StateChanged(changed) => tracing::debug!(
            source = ?message.src(),
            old = ?changed.old(),
            current = ?changed.current(),
            pending = ?changed.pending(),
            "screen pipeline state"
        ),
        _ => {} // QoS, Tag and every other message are consumed here too.
    }
}

/// Ask the encoder for an IDR carrying fresh SPS/PPS. Without it the viewer can stay black
/// after ICE connects (the first parameter set was lost to DTLS setup) or after `resize()`
/// changes the caps and x264 renegotiates a different SPS.
pub(super) fn force_key_unit(pad: Option<&gst::Pad>) -> bool {
    let Some(pad) = pad else { return false };
    let structure = gst::Structure::builder("GstForceKeyUnit")
        .field("timestamp", gst::ClockTime::NONE)
        .field("stream-time", gst::ClockTime::NONE)
        .field("running-time", gst::ClockTime::NONE)
        .field("all-headers", true)
        .field("count", 0u32)
        .build();
    pad.send_event(gst::event::CustomDownstream::new(structure))
}

/// What the session's task handles, in order.
enum Incoming {
    /// A message from the viewer.
    Viewer(Value),
    /// The capture source's frame size, sent whenever the source (re)negotiates.
    Frame((f64, f64)),
    /// The host's encoding for the session's path.
    Tune(Encoding),
}

/// Reports each frame size the capture source negotiates into `convert`. Weak: `View` holds
/// `convert`, so a strong sender here would keep the session's task alive forever.
fn observe_frame(convert: &gst::Element, tx: mpsc::WeakUnboundedSender<Incoming>) -> Result<()> {
    let pad = convert
        .static_pad("sink")
        .context("videoconvert has no sink")?;
    pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
        if let Some(gst::PadProbeData::Event(event)) = &info.data
            && let gst::EventView::Caps(caps) = event.view()
            && let Some(s) = caps.caps().structure(0)
            && let (Ok(w), Ok(h)) = (s.get::<i32>("width"), s.get::<i32>("height"))
            && let Some(tx) = tx.upgrade()
        {
            let _ = tx.send(Incoming::Frame((f64::from(w), f64::from(h))));
        }
        gst::PadProbeReturn::Ok
    });
    Ok(())
}

/// The display a viewer sees and controls, and the crop and output size it's shown at (see the
/// iOS `ScreenViewport`).
struct View {
    pipeline: gst::glib::WeakRef<gst::Pipeline>,
    /// The display's capture source, feeding `convert`.
    src: gst::Element,
    convert: gst::Element,
    crop: gst::Element,
    size: gst::Element,
    display: Display,
    /// The source's frame size, larger than the display's logical size on HiDPI; `None` until
    /// the current source negotiates.
    frame: Option<(f64, f64)>,
    /// The display region shown (x, y, width, height in logical points); `None` for all of it.
    shown: Option<(f64, f64, f64, f64)>,
    /// The longest and shortest side the viewer shows the picture at, once it said.
    fit: Option<(f64, f64)>,
    encoder_sink: Option<gst::Pad>,
    encoder: gst::Element,
    rate: gst::Element,
    encoding: Encoding,
}

impl View {
    /// A `view` message: moves to the display it names, else takes its crop; its size, when given, either way.
    async fn view(&mut self, helper: &Helper, msg: &Value) -> Result<Value> {
        if let (Some(long), Some(short)) = (msg["long"].as_f64(), msg["short"].as_f64()) {
            self.fit = Some((long, short));
        }
        match msg["display"]
            .as_u64()
            .filter(|&id| id != u64::from(self.display.id))
        {
            // Shown whole until the viewer crops the new display's picture.
            Some(id) => self.switch(helper, id).await?,
            None => {
                self.shown = msg["crop"].as_array().and_then(|c| {
                    let v: Vec<f64> = c.iter().filter_map(Value::as_f64).collect();
                    (v.len() == 4 && v[2] >= 16.0 && v[3] >= 16.0)
                        .then(|| (v[0].max(0.0), v[1].max(0.0), v[2], v[3]))
                });
            }
        }
        self.resize();
        Ok(json!({
            "type": "view",
            "display": self.display.id,
            "crop": self.shown.map(|(x, y, w, h)| json!([x, y, w, h])),
        }))
    }

    /// Moves capture and input to display `id`, shown whole.
    async fn switch(&mut self, helper: &Helper, id: u64) -> Result<()> {
        let backend = helper.backend().await?;
        let display = backend.display(Some(id))?;
        let src = backend.source(&display).await?;
        let pipeline = self
            .pipeline
            .upgrade()
            .context("the screen session ended")?;
        replace_source(&pipeline, &self.src, &src, &self.convert)?;
        self.src = src;
        self.display = display;
        self.frame = None;
        self.shown = None;
        Ok(())
    }

    fn tune(&mut self, encoding: Encoding) {
        self.rate.set_property("max-rate", encoding.fps);
        set_bitrate(&self.encoder, encoding.bitrate_kbps);
        self.encoding = encoding;
        self.resize();
    }

    /// Sets the crop and output size for the shown region, the frame size, the viewer's size and the
    /// host's long-edge cap.
    fn resize(&self) {
        let (dw, dh) = (self.display.width, self.display.height);
        let (fw, fh) = self.frame.unwrap_or((dw, dh));
        let factor = fw / dw;
        let (x, y, w, h) = self.shown.unwrap_or((0.0, 0.0, dw, dh));
        let px = |v: f64| to_i32(v * factor);
        self.crop.set_property("left", px(x));
        self.crop.set_property("top", px(y));
        self.crop
            .set_property("right", (to_i32(fw) - px(x + w)).max(0));
        self.crop
            .set_property("bottom", (to_i32(fh) - px(y + h)).max(0));
        let (width, height) = output_size(
            (w * factor, h * factor),
            self.fit,
            self.encoding.max_long_edge,
        );
        self.size.set_property(
            "caps",
            gst::Caps::builder("video/x-raw")
                .field("width", width)
                .field("height", height)
                .build(),
        );
        force_key_unit(self.encoder_sink.as_ref());
    }
}

/// The size a `width`×`height` crop is sent at: within the viewer's `fit` (long, short; 4K until it says),
/// the host's long-edge `cap` and the crop itself, in even pixels for 4:2:0.
fn output_size((cw, ch): (f64, f64), fit: Option<(f64, f64)>, cap: Option<f64>) -> (i32, i32) {
    let (long, short) = fit.unwrap_or((3840.0, 2160.0));
    let long = long.min(3840.0).min(cap.unwrap_or(f64::INFINITY));
    let scale = (long / cw.max(ch))
        .min(short.min(2160.0) / cw.min(ch))
        .min(1.0);
    let even = |v: f64| (to_i32(v * scale) / 2 * 2).max(2);
    (even(cw), even(ch))
}

/// Swaps `old` for `new` in front of `convert`; on failure the old source is put back.
fn replace_source(
    pipeline: &gst::Pipeline,
    old: &gst::Element,
    new: &gst::Element,
    convert: &gst::Element,
) -> Result<()> {
    let attach = |src: &gst::Element| -> Result<()> {
        pipeline.add(src)?;
        src.link(convert)?;
        src.sync_state_with_parent()?;
        Ok(())
    };
    // Stopped first, so the old source never pushes into an unlinked pad.
    old.set_state(gst::State::Null)?;
    // A source a failed earlier swap couldn't put back is already out.
    if old.parent().is_some() {
        pipeline.remove(old)?;
    }
    let Err(error) = attach(new) else {
        return Ok(());
    };
    let _ = new.set_state(gst::State::Null);
    if new.parent().is_some() {
        pipeline.remove(new)?;
    }
    attach(old).with_context(|| format!("{error:#}; couldn't go back to the previous display"))?;
    Err(error)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "float to integer, which std can't check: clamped to i32"
)]
fn to_i32(v: f64) -> i32 {
    v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// A clipboard or input message from `owner`'s viewer, on the current backend.
async fn apply(helper: &Helper, display: &Display, owner: &str, msg: &Value) -> Result<()> {
    let backend = helper.backend().await?;
    if msg["type"] == "clipboard" {
        return set_clipboard(&backend, msg["text"].as_str().unwrap_or_default()).await;
    }
    helper
        .input(&backend, display, Some(owner), input::Event::parse(msg)?)
        .await
}

fn error_msg(e: &anyhow::Error) -> Value {
    json!({"type": "error", "message": format!("{e:#}")})
}

fn send(channels: &Mutex<Vec<gst_webrtc::WebRTCDataChannel>>, msg: &Value) {
    let Ok(list) = channels.lock() else { return };
    if let Some(ch) = list.iter().find(|c| c.label().as_deref() == Some("input"))
        && let Err(error) = ch.send_string_full(Some(&msg.to_string()))
    {
        tracing::debug!(%error, "couldn't reply on the data channel");
    }
}

/// Wayland first, then X11.
async fn set_clipboard(backend: &Backend, text: &str) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    for (cmd, args) in [
        ("wl-copy", &[][..]),
        ("xclip", &["-selection", "clipboard"][..]),
    ] {
        let Ok(mut child) = backend
            .command(cmd)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes()).await?;
        }
        if child.wait().await?.success() {
            return Ok(());
        }
    }
    Err(anyhow!(
        "Install wl-clipboard (or xclip) on this computer to paste from your phone."
    ))
}

pub(crate) fn make(name: &str) -> Result<gst::Element> {
    gst::ElementFactory::make(name)
        .build()
        .with_context(|| format!("GStreamer element {name} is missing"))
}

/// One still for agents: `width`×`height` JPEG, base64.
pub async fn screenshot(src: gst::Element, width: u32, height: u32) -> Result<String> {
    let still = gst::parse::bin_from_description(
        &format!(
            "videoconvert ! videoscale ! video/x-raw,width={width},height={height} ! jpegenc quality=80 ! appsink name=sink max-buffers=1"
        ),
        true,
    )?;
    let pipeline = gst::Pipeline::new();
    pipeline.add_many([&src, still.upcast_ref()])?;
    src.link(&still)?;
    let sink = still
        .by_name("sink")
        .ok_or_else(|| anyhow!("no sink"))?
        .downcast::<gst_app::AppSink>()
        .map_err(|_| anyhow!("no sink"))?;
    pipeline.set_state(gst::State::Playing)?;
    let sample =
        tokio::task::spawn_blocking(move || sink.try_pull_sample(gst::ClockTime::from_seconds(3)))
            .await?;
    let _ = pipeline.set_state(gst::State::Null);
    let sample = sample.ok_or_else(|| anyhow!("the screen sent no frame"))?;
    let buffer = sample.buffer().ok_or_else(|| anyhow!("empty frame"))?;
    let map = buffer.map_readable()?;
    Ok(base64::engine::general_purpose::STANDARD.encode(map.as_slice()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::candidates::Candidate;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn the_long_edge_cap_bounds_the_picture_before_the_viewer_says_its_size() {
        let crop = (2560.0, 1600.0);
        assert_eq!(output_size(crop, None, None), (2560, 1600));
        assert_eq!(output_size(crop, None, Some(1600.0)), (1600, 1000));
        assert_eq!(
            output_size(crop, Some((1280.0, 800.0)), Some(1600.0)),
            (1280, 800)
        );
        assert_eq!(
            output_size((1200.0, 750.0), None, Some(1600.0)),
            (1200, 750),
            "never scales up"
        );
    }

    #[tokio::test]
    async fn a_dropped_session_stops_its_message_task() {
        gst::init().unwrap();
        let held = Arc::new(());
        let mut session = Session::bare(
            gst::Pipeline::new(),
            gst::ElementFactory::make("webrtcbin").build().unwrap(),
            None,
        );
        let guard = held.clone();
        session.task = Some(tokio::spawn(async move {
            std::future::pending::<()>().await;
            drop(guard);
        }));
        drop(session);
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while Arc::strong_count(&held) > 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the task lets go of what it holds");
    }

    #[tokio::test]
    async fn a_bus_watch_drains_messages_and_stops_with_its_session() {
        gst::init().unwrap();
        let bus = gst::Bus::new();
        let held = Arc::new(());
        let seen = Arc::new(AtomicUsize::new(0));
        let mut session = Session::bare(
            gst::Pipeline::new(),
            gst::ElementFactory::make("webrtcbin").build().unwrap(),
            None,
        );
        let count = seen.clone();
        let guard = held.clone();
        session.bus_task = Some(spawn_bus(&bus, move |message| {
            let _ = message.view();
            let _keep = guard.clone();
            count.fetch_add(1, Ordering::SeqCst);
        }));
        for _ in 0..2048 {
            bus.post(gst::message::Application::new(gst::Structure::new_empty(
                "drain",
            )))
            .unwrap();
        }
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while seen.load(Ordering::SeqCst) < 2048 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the watcher consumed every message");
        drop(session);
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while Arc::strong_count(&held) > 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("dropping the session stops the bus watcher");
    }

    #[tokio::test]
    async fn a_forced_key_unit_asks_for_all_headers() {
        gst::init().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let pipeline = gst::parse::launch("videotestsrc ! fakesink name=idr_sink")
            .unwrap()
            .downcast::<gst::Pipeline>()
            .unwrap();
        let sink = pipeline.by_name("idr_sink").unwrap();
        let pad = sink.static_pad("sink").unwrap();
        pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            if let Some(gst::PadProbeData::Event(event)) = &info.data
                && event.type_() == gst::EventType::CustomDownstream
                && let Some(structure) = event.structure()
                && structure.name() == "GstForceKeyUnit"
            {
                let _ = tx.send((
                    structure.get::<bool>("all-headers").unwrap_or(false),
                    structure.get::<u32>("count").unwrap_or(1),
                ));
            }
            gst::PadProbeReturn::Ok
        });
        pipeline.set_state(gst::State::Playing).unwrap();
        force_key_unit(Some(&pad));
        let (headers, count) = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::task::spawn_blocking(move || rx.recv().unwrap())
                .await
                .unwrap()
        })
        .await
        .unwrap();
        assert!(headers, "the IDR must carry SPS/PPS");
        assert_eq!(count, 0);
        let _ = pipeline.set_state(gst::State::Null);
    }

    #[tokio::test]
    async fn trickle_answer_does_not_wait_for_candidate_gathering() {
        gst::init().unwrap();
        let pipeline = gst::parse::launch(
            "videotestsrc is-live=true ! videoconvert ! video/x-raw,format=I420 \
             ! x264enc tune=zerolatency ! h264parse ! rtph264pay pt=96 \
             ! application/x-rtp,media=video,encoding-name=H264,payload=96,clock-rate=90000 \
             ! webrtcbin name=peer",
        )
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        let webrtc = pipeline.by_name("peer").unwrap();
        pipeline.set_state(gst::State::Ready).unwrap();
        let session = Session::bare(pipeline, webrtc, Some(Mutex::default()));
        let offer = "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\n\
            m=video 9 UDP/TLS/RTP/SAVPF 96\r\nc=IN IP4 0.0.0.0\r\n\
            a=mid:0\r\na=recvonly\r\na=rtcp-mux\r\na=setup:actpass\r\n\
            a=ice-ufrag:test\r\na=ice-pwd:testpasswordforthevideooffer\r\n\
            a=fingerprint:sha-256 00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00\r\n\
            a=rtpmap:96 H264/90000\r\n\
            a=fmtp:96 packetization-mode=1;profile-level-id=42e01f\r\n";
        // A silent local STUN endpoint keeps gathering active deterministically.
        let silent_stun = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = silent_stun.local_addr().unwrap().port();
        session
            .webrtc
            .set_property("stun-server", format!("stun://127.0.0.1:{port}"));
        let answer_result =
            tokio::time::timeout(std::time::Duration::from_secs(2), session.answer(offer)).await;
        let answer_result = answer_result.expect("the answer must not wait for STUN gathering");
        let answer = answer_result.unwrap();
        let sdp = gst_sdp::SDPMessage::parse_buffer(answer.as_bytes()).unwrap();
        let video = sdp.media(0).unwrap();
        assert_ne!(video.port(), 0, "the H.264 video offer must be accepted");
        assert_eq!(video.formats().collect::<Vec<_>>(), ["96"]);
        assert!(video.attributes().any(|a| a.key() == "sendonly"));
        assert_eq!(session.pipeline.current_state(), gst::State::Playing);
        assert_ne!(
            session
                .webrtc
                .property::<gst_webrtc::WebRTCICEGatheringState>("ice-gathering-state"),
            gst_webrtc::WebRTCICEGatheringState::Complete
        );
        assert!(
            !answer.contains("a=candidate:"),
            "trickle returns the original SDP, not a gathered snapshot"
        );
        let host = Candidate::Candidate {
            candidate: "candidate:1 1 UDP 1 192.0.2.1 5000 typ host".into(),
            sdp_m_line_index: 0,
        };
        session.candidate(&host).unwrap();
        session.candidate(&Candidate::Complete).unwrap();
        assert!(session.candidate(&Candidate::Complete).is_err());
    }

    fn test_helper() -> (Arc<Helper>, mpsc::UnboundedReceiver<Value>) {
        let (out, events) = mpsc::unbounded_channel();
        let helper = Arc::new(Helper {
            backend: Arc::new(tokio::sync::Mutex::new(None)),
            portals: AtomicBool::new(true),
            held: std::sync::Mutex::default(),
            last_status: tokio::sync::Mutex::new(None),
            sessions: crate::sessions::Sessions::default(),
            out,
            rt: tokio::runtime::Handle::current(),
        });
        (helper, events)
    }

    fn sample_offer() -> &'static str {
        "v=0
o=- 0 0 IN IP4 127.0.0.1
s=-
t=0 0
         m=video 9 UDP/TLS/RTP/SAVPF 96
c=IN IP4 0.0.0.0
         a=mid:0
a=recvonly
a=rtcp-mux
a=setup:actpass
         a=ice-ufrag:test
a=ice-pwd:testpasswordforthevideooffer
         a=fingerprint:sha-256 00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00
         a=rtpmap:96 H264/90000
         a=fmtp:96 packetization-mode=1;profile-level-id=42e01f
"
    }

    #[tokio::test]
    async fn failed_ready_starts_no_bus_watcher_and_cleans_up_session() {
        gst::init().unwrap();
        let (helper, mut events) = test_helper();
        let bin = gst::Bin::new();
        let vtest = make("videotestsrc").unwrap();
        let tee = make("tee").unwrap();
        let queue = make("queue").unwrap();
        let bad_sink = make("filesink").unwrap();
        bad_sink.set_property("location", "/nonexistent_codync_dir/fail.raw");
        bin.add_many([&vtest, &tee, &queue, &bad_sink]).unwrap();
        gst::Element::link_many([&vtest, &tee]).unwrap();
        gst::Element::link_many([&tee, &queue, &bad_sink]).unwrap();
        let pad = tee.request_pad_simple("src_%u").unwrap();
        let ghost = gst::GhostPad::with_target(&pad).unwrap();
        bin.add_pad(&ghost).unwrap();

        let display = Display {
            id: 0,
            x: 0,
            y: 0,
            width: 320.0,
            height: 240.0,
        };
        let config = json!({"sdp": sample_offer(), "trickle": true});
        let err = Session::new(
            "ready-fail".into(),
            &display,
            bin.upcast_ref(),
            &helper,
            &config,
        )
        .err()
        .expect("filesink in a missing directory must fail Null -> Ready");
        assert!(err.to_string().contains("preparing the video pipeline"));

        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while Arc::strong_count(&helper) > 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("failed Ready leaves no bus watcher or message task holding Helper");
        assert!(events.try_recv().is_err());
    }

    #[tokio::test]
    async fn bus_errors_emit_one_categorized_failure_notification() {
        gst::init().unwrap();
        assert_eq!(
            bus_error_category(Some(make("ximagesrc").unwrap().upcast_ref())),
            "capture"
        );
        assert_eq!(
            bus_error_category(Some(make("x264enc").unwrap().upcast_ref())),
            "encode"
        );
        assert_eq!(
            bus_error_category(Some(make("webrtcbin").unwrap().upcast_ref())),
            "webrtc"
        );
        assert_eq!(
            bus_error_category(Some(make("videoconvert").unwrap().upcast_ref())),
            "pipeline"
        );

        let (helper, mut events) = test_helper();
        let src = gst::ElementFactory::make("videotestsrc")
            .property("is-live", true)
            .build()
            .unwrap();
        let display = Display {
            id: 0,
            x: 0,
            y: 0,
            width: 320.0,
            height: 240.0,
        };
        let config = json!({"sdp": sample_offer(), "trickle": true});
        let session = Session::new("bus-err".into(), &display, &src, &helper, &config).unwrap();
        let bus = session.pipeline.bus().unwrap();
        let webrtc = session.webrtc.clone();
        let encoder = session
            .pipeline
            .iterate_elements()
            .into_iter()
            .flatten()
            .find(|e| e.factory().is_some_and(|f| f.name() == "x264enc"))
            .unwrap();
        helper
            .sessions
            .answer("bus-err".into(), sample_offer(), async {
                Ok((session, "answer".into()))
            })
            .await
            .unwrap();

        let secret = "secret-local-path-/home/test/private";
        bus.post(
            gst::message::Error::builder(gst::CoreError::Failed, secret)
                .src(&encoder)
                .build(),
        )
        .unwrap();
        bus.post(
            gst::message::Error::builder(gst::CoreError::Failed, secret)
                .src(&webrtc)
                .build(),
        )
        .unwrap();

        let notice = tokio::time::timeout(std::time::Duration::from_secs(2), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            notice,
            json!({
                "jsonrpc": "2.0",
                "method": "session",
                "params": {"session": "bus-err", "state": "failed", "error": "encode"}
            })
        );
        assert!(!notice.to_string().contains(secret));
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(
            events.try_recv().is_err(),
            "a second bus error for the same session must not emit a duplicate notice"
        );
        assert!(!helper.sessions.is_live("bus-err", &webrtc).await);
    }

    #[tokio::test]
    async fn loopback_webrtc_delivers_h264_frames_with_mtu_cap() {
        gst::init().unwrap();
        let (helper, mut events) = test_helper();

        // Build a real receiving GStreamer webrtcbin peer to verify the full RTP/DTLS/SRTP/ICE path.
        let viewer_pipe = gst::Pipeline::new();
        let viewer = make("webrtcbin").unwrap();
        viewer.set_property_from_str("bundle-policy", "max-bundle");
        viewer_pipe.add(&viewer).unwrap();
        let transceiver = viewer.emit_by_name::<gst_webrtc::WebRTCRTPTransceiver>(
            "add-transceiver",
            &[
                &gst_webrtc::WebRTCRTPTransceiverDirection::Recvonly,
                &gst::Caps::builder("application/x-rtp")
                    .field("media", "video")
                    .field("encoding-name", "H264")
                    .field("clock-rate", 90000i32)
                    .field("payload", 96i32)
                    .field("packetization-mode", "1")
                    .build(),
            ],
        );
        drop(transceiver);

        let (frame_tx, mut frame_rx) = mpsc::unbounded_channel::<(usize, String)>();
        viewer.connect_pad_added(move |_, pad| {
            if pad.direction() != gst::PadDirection::Src {
                return;
            }
            let Some(parent) = pad.parent_element().and_then(|e| e.parent()) else {
                return;
            };
            let Ok(pipeline) = parent.downcast::<gst::Pipeline>() else {
                return;
            };
            let depay = make("rtph264depay").unwrap();
            let parse = make("h264parse").unwrap();
            let sink = gst_app::AppSink::builder().sync(false).build();
            let tx = frame_tx.clone();
            sink.set_callbacks(
                gst_app::AppSinkCallbacks::builder()
                    .new_sample(move |sink| {
                        let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                        let len = sample.buffer().map_or(0, gst::BufferRef::size);
                        let caps = sample
                            .caps()
                            .map_or_else(String::new, std::string::ToString::to_string);
                        let _ = tx.send((len, caps));
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
            pipeline
                .add_many([&depay, &parse, sink.upcast_ref()])
                .unwrap();
            gst::Element::link_many([&depay, &parse, sink.upcast_ref()]).unwrap();
            pad.link(&depay.static_pad("sink").unwrap()).unwrap();
            for elem in [&depay, &parse, sink.upcast_ref()] {
                elem.sync_state_with_parent().unwrap();
            }
        });

        let (viewer_cand_tx, mut viewer_cand_rx) = mpsc::unbounded_channel::<(u32, String)>();
        viewer.connect("on-ice-candidate", false, move |values| {
            let mline = values[1].get::<u32>().unwrap();
            let cand = values[2].get::<String>().unwrap();
            let _ = viewer_cand_tx.send((mline, cand));
            None
        });

        viewer_pipe.set_state(gst::State::Playing).unwrap();
        let (offer_tx, offer_rx) = tokio::sync::oneshot::channel::<String>();
        let offer_tx = Mutex::new(Some(offer_tx));
        let viewer_for_offer = viewer.clone();
        let promise = gst::Promise::with_change_func(move |res| {
            let Ok(Some(reply)) = res else { return };
            let offer = reply
                .value("offer")
                .unwrap()
                .get::<gst_webrtc::WebRTCSessionDescription>()
                .unwrap();
            viewer_for_offer
                .emit_by_name::<()>("set-local-description", &[&offer, &None::<gst::Promise>]);
            if let Some(tx) = offer_tx.lock().unwrap().take() {
                let _ = tx.send(offer.sdp().as_text().unwrap());
            }
        });
        viewer.emit_by_name::<()>("create-offer", &[&None::<gst::Structure>, &promise]);
        let offer_sdp = tokio::time::timeout(std::time::Duration::from_secs(5), offer_rx)
            .await
            .unwrap()
            .unwrap();

        let src = gst::ElementFactory::make("videotestsrc")
            .property("is-live", true)
            .build()
            .unwrap();
        let display = Display {
            id: 0,
            x: 0,
            y: 0,
            width: 320.0,
            height: 240.0,
        };
        let config = json!({"sdp": offer_sdp, "trickle": true});
        let session = Session::new("loopback".into(), &display, &src, &helper, &config).unwrap();
        let max_rtp_bytes = Arc::new(AtomicUsize::new(0));
        let pay = session
            .pipeline
            .iterate_elements()
            .into_iter()
            .flatten()
            .find(|e| e.factory().is_some_and(|f| f.name() == "rtph264pay"))
            .unwrap();
        assert_eq!(pay.property::<u32>("mtu"), 1180);
        let max_seen = max_rtp_bytes.clone();
        pay.static_pad("src")
            .unwrap()
            .add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                if let Some(gst::PadProbeData::Buffer(buf)) = &info.data {
                    max_seen.fetch_max(buf.size(), Ordering::SeqCst);
                }
                gst::PadProbeReturn::Ok
            });

        let answer_sdp = helper
            .sessions
            .answer("loopback".into(), &offer_sdp, async {
                let answer = session.answer(&offer_sdp).await?;
                Ok((session, answer))
            })
            .await
            .unwrap();
        let answer_msg = gst_sdp::SDPMessage::parse_buffer(answer_sdp.as_bytes()).unwrap();
        let remote_desc = gst_webrtc::WebRTCSessionDescription::new(
            gst_webrtc::WebRTCSDPType::Answer,
            answer_msg,
        );
        viewer.emit_by_name::<()>(
            "set-remote-description",
            &[&remote_desc, &None::<gst::Promise>],
        );

        let mut connected = false;
        let mut first_frame = None;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            while let Ok((mline, cand)) = viewer_cand_rx.try_recv() {
                let _ = helper
                    .sessions
                    .candidate(
                        "loopback",
                        &Candidate::Candidate {
                            candidate: cand,
                            sdp_m_line_index: mline,
                        },
                    )
                    .await;
            }
            while let Ok(msg) = events.try_recv() {
                if msg["method"] == "candidate"
                    && let Some(cand) = msg["params"]["candidate"]["candidate"].as_str()
                    && let Some(mline) = msg["params"]["candidate"]["sdpMLineIndex"].as_u64()
                {
                    let mline = u32::try_from(mline).unwrap();
                    viewer.emit_by_name::<()>("add-ice-candidate", &[&mline, &cand]);
                } else if msg["method"] == "session" && msg["params"]["state"] == "connected" {
                    connected = true;
                }
            }
            if first_frame.is_none() {
                while let Ok(sample) = frame_rx.try_recv() {
                    if sample.0 > 0 {
                        first_frame = Some(sample);
                        break;
                    }
                }
            }
            if connected && first_frame.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(connected, "loopback WebRTC ICE must connect");
        let (len, caps) =
            first_frame.expect("viewer webrtcbin must receive parsed H.264 video frames");
        assert!(len > 0);
        assert!(caps.contains("video/x-h264"), "unexpected caps: {caps}");
        let peak_rtp = max_rtp_bytes.load(Ordering::SeqCst);
        assert!(
            peak_rtp > 0 && peak_rtp <= 1180,
            "peak RTP {peak_rtp} exceeded MTU 1180"
        );

        helper.sessions.close("loopback").await;
        viewer_pipe.set_state(gst::State::Null).unwrap();
    }
}

#[cfg(test)]
#[path = "video_tests.rs"]
mod video_tests;
