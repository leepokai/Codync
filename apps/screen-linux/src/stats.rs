//! A session's `stats` for the host (see `host/src/screen/quality.rs`): the selected ICE pair, RTT, loss
//! and keyframe requests, once connected and every 5 seconds after. `webrtcbin` has no frame rate or size.

use crate::Helper;
use gst::prelude::*;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Reports while `peer` is still `id`'s live session.
pub(super) fn watch(helper: Arc<Helper>, id: String, peer: gst::Element) {
    tokio::spawn(async move {
        while helper.sessions.is_live(&id, &peer).await {
            if let Some(mut sample) = sample(&peer).await {
                sample["session"] = json!(id);
                if helper.notify("stats", sample).is_err() {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

async fn sample(peer: &gst::Element) -> Option<Value> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let promise = gst::Promise::with_change_func(move |reply| {
        let _ = tx.send(reply.ok().flatten().map(ToOwned::to_owned));
    });
    peer.emit_by_name::<()>("get-stats", &[&None::<gst::Pad>, &promise]);
    let report = tokio::time::timeout(Duration::from_secs(2), rx)
        .await
        .ok()?
        .ok()??;
    Some(read(&report))
}

/// The host's fields from one `get-stats` reply.
pub(crate) fn read(report: &gst::StructureRef) -> Value {
    use gst_webrtc::WebRTCStatsType as Type;
    let all: Vec<gst::Structure> = report
        .iter()
        .filter_map(|(_, v)| v.get::<gst::Structure>().ok())
        .collect();
    let of = |kind: Type| {
        all.iter()
            .find(|s| s.get::<Type>("type").ok() == Some(kind))
    };
    let by_id = |id: Option<String>| {
        let id = id?;
        all.iter()
            .find(|s| s.get::<String>("id").ok().as_deref() == Some(&id))
    };
    let mut out = Map::new();
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            out.insert(key.into(), value);
        }
    };
    // webrtcbin keeps a candidate pair only for the selected one.
    if let Some(pair) = of(Type::CandidatePair) {
        if let Some(local) = by_id(text(pair, "local-candidate-id")) {
            put("localType", text(local, "candidate-type").map(Value::from));
            put("localAddress", text(local, "address").map(Value::from));
            put(
                "localProtocol",
                text(local, "relay-protocol")
                    .or_else(|| text(local, "protocol"))
                    .map(Value::from),
            );
        }
        if let Some(remote) = by_id(text(pair, "remote-candidate-id")) {
            put(
                "remoteType",
                text(remote, "candidate-type").map(Value::from),
            );
            put("remoteAddress", text(remote, "address").map(Value::from));
        }
    }
    if let Some(rtp) = of(Type::OutboundRtp) {
        put("packetsSent", number(rtp, "packets-sent"));
        put("pli", number(rtp, "pli-count"));
    }
    if let Some(rr) = of(Type::RemoteInboundRtp) {
        put("packetsLost", number(rr, "packets-lost"));
        put("fractionLost", number(rr, "fraction-lost"));
        put(
            "rttMs",
            number(rr, "round-trip-time")
                .and_then(|s| s.as_f64())
                .map(|s| Value::from(s * 1000.0)),
        );
    }
    Value::Object(out)
}

/// A string field, or an enum's nick (`host`, `srflx`, `udp`, …).
fn text(s: &gst::StructureRef, name: &str) -> Option<String> {
    let v = s.value(name).ok()?;
    v.get::<String>().ok().or_else(|| {
        let nick = gst::glib::EnumValue::from_value(v)?.1.nick().to_owned();
        Some(nick)
    })
}

/// A numeric field as JSON: counters stay integers.
fn number(s: &gst::StructureRef, name: &str) -> Option<Value> {
    let v = s.value(name).ok()?;
    v.get::<u64>()
        .ok()
        .map(Value::from)
        .or_else(|| v.get::<i64>().ok().map(Value::from))
        .or_else(|| v.get::<u32>().ok().map(Value::from))
        .or_else(|| v.get::<i32>().ok().map(Value::from))
        .or_else(|| v.get::<f64>().ok().map(Value::from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::Session;
    use std::sync::Mutex;

    fn wait_reply(promise_of: impl FnOnce(&gst::Promise)) -> gst::Structure {
        let promise = gst::Promise::new();
        promise_of(&promise);
        assert_eq!(promise.wait(), gst::PromiseResult::Replied);
        promise.get_reply().expect("a reply").to_owned()
    }

    /// Two `webrtcbin`s on this machine: the report names the selected pair's host candidates.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_connected_session_reports_its_selected_pair() {
        gst::init().unwrap();
        let sending = gst::parse::launch(
            "videotestsrc is-live=true ! videoconvert ! video/x-raw,format=I420 \
             ! x264enc tune=zerolatency ! h264parse ! rtph264pay pt=96 \
             ! application/x-rtp,media=video,encoding-name=H264,payload=96,clock-rate=90000 \
             ! webrtcbin name=peer",
        )
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        let webrtc = sending.by_name("peer").unwrap();
        sending.set_state(gst::State::Ready).unwrap();
        let session = Session::bare(sending, webrtc.clone(), Some(Mutex::default()));

        let viewer = gst::Pipeline::new();
        let recv = gst::ElementFactory::make("webrtcbin").build().unwrap();
        viewer.add(&recv).unwrap();
        recv.connect_pad_added({
            let viewer = viewer.clone();
            move |_, pad| {
                let sink = gst::ElementFactory::make("fakesink").build().unwrap();
                viewer.add(&sink).unwrap();
                sink.sync_state_with_parent().unwrap();
                pad.link(&sink.static_pad("sink").unwrap()).unwrap();
            }
        });
        let caps = gst::Caps::builder("application/x-rtp")
            .field("media", "video")
            .field("encoding-name", "H264")
            .field("payload", 96i32)
            .field("clock-rate", 90000i32)
            .build();
        recv.emit_by_name::<gst_webrtc::WebRTCRTPTransceiver>(
            "add-transceiver",
            &[&gst_webrtc::WebRTCRTPTransceiverDirection::Recvonly, &caps],
        );
        viewer.set_state(gst::State::Playing).unwrap();
        for (from, to) in [(&webrtc, &recv), (&recv, &webrtc)] {
            let to = to.clone();
            from.connect("on-ice-candidate", false, move |v| {
                let index = v[1].get::<u32>().unwrap();
                let candidate = v[2].get::<String>().unwrap();
                to.emit_by_name::<()>("add-ice-candidate", &[&index, &candidate]);
                None
            });
        }
        let offer =
            wait_reply(|p| recv.emit_by_name::<()>("create-offer", &[&None::<gst::Structure>, p]))
                .get::<gst_webrtc::WebRTCSessionDescription>("offer")
                .unwrap();
        recv.emit_by_name::<()>("set-local-description", &[&offer, &None::<gst::Promise>]);
        let answer = session
            .answer(&offer.sdp().as_text().unwrap())
            .await
            .unwrap();
        let answer = gst_webrtc::WebRTCSessionDescription::new(
            gst_webrtc::WebRTCSDPType::Answer,
            gst_sdp::SDPMessage::parse_buffer(answer.as_bytes()).unwrap(),
        );
        recv.emit_by_name::<()>("set-remote-description", &[&answer, &None::<gst::Promise>]);

        let mut report = Value::Null;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            report = sample(&webrtc).await.unwrap_or_default();
            if report.get("localType").is_some() {
                break;
            }
        }
        assert_eq!(report["localType"], "host", "{report}");
        assert_eq!(report["remoteType"], "host", "{report}");
        assert!(report["localAddress"].is_string(), "{report}");
        assert!(
            report["packetsSent"].is_u64(),
            "counters stay integers: {report}"
        );
        let _ = viewer.set_state(gst::State::Null);
    }
}
