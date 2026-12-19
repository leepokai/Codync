//! What the host asks a helper.

use crate::Candidate;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A request the host sends: its JSON-RPC method and what the helper answers.
pub trait Call: Serialize {
    const METHOD: &'static str;
    type Reply: DeserializeOwned;
}

/// Declares [`Request`], as a helper reads it, and each request's [`Call`].
macro_rules! requests {
    ($($(#[$doc:meta])* $name:ident($method:literal, $params:ty) -> $reply:ty,)*) => {
        /// A request as the helper reads it: `{"method", "params"}`.
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(tag = "method", content = "params")]
        #[cfg_attr(test, derive(schemars::JsonSchema))]
        pub enum Request {
            $($(#[$doc])* #[serde(rename = $method)] $name($params),)*
        }

        $(impl Call for $params {
            const METHOD: &'static str = $method;
            type Reply = $reply;
        })*

        /// Every request's method with the schema of its reply.
        #[cfg(test)]
        pub(crate) fn replies(schemas: &mut schemars::SchemaGenerator) -> Vec<(&'static str, schemars::Schema)> {
            vec![$(($method, schemas.subschema_for::<$reply>()),)*]
        }

        /// Whether `reply` is exactly what `method` answers: read and written back, for the fixtures.
        #[cfg(test)]
        pub(crate) fn reread_reply(method: &str, reply: Value) -> serde_json::Result<Value> {
            match method {
                $($method => serde_json::to_value(serde_json::from_value::<$reply>(reply)?),)*
                other => panic!("no request {other}"),
            }
        }
    };
}

requests! {
    /// Shows the system's permission dialog or settings; a person answers it.
    RequestPermission("requestPermission", RequestPermission) -> Done,
    /// Answers a viewer's offer: incremental ICE with `trickle`, complete SDP otherwise.
    Answer("answer", Answer) -> Answered,
    /// Applies one of the viewer's candidates, after answering.
    Candidate("candidate", PutCandidate) -> Done,
    /// The encoding for the session's path and bandwidth.
    Tune("tune", Tune) -> Done,
    Close("close", Close) -> Done,
    CloseAll("closeAll", CloseAll) -> Done,
    /// macOS: the focused control of an app, for `type_login`.
    FocusedField("focusedField", FocusedField) -> FocusedFieldReply,
    /// macOS: the computer-use driver's MCP `tools/list`; Codync Screen runs it on a pipe only it holds.
    DriverTools("driverTools", DriverTools) -> ToolList,
    /// macOS: the driver's MCP `tools/call`, answered with its `CallToolResult`.
    DriverCall("driverCall", DriverCall) -> Value,
    /// Linux, for bots on desktops the driver doesn't support: one still.
    Screenshot("screenshot", Screenshot) -> ScreenshotReply,
    /// Linux, as `screenshot`: one action.
    Input("input", Input) -> Done,
    /// Linux, as `screenshot`: the frontmost app's accessibility tree.
    UiTree("uiTree", UiTree) -> UiTreeReply,
    /// Linux, as `screenshot`: opens an app or brings it to the front.
    OpenApp("openApp", OpenApp) -> Done,
}

/// An empty answer: it worked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Done {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum Permission {
    /// macOS: Screen Recording.
    Capture,
    /// macOS: Accessibility.
    Input,
    /// Linux: the desktop's screen-sharing dialog, for both.
    Portal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct RequestPermission {
    pub permission: Permission,
}

/// The encoding a session gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Encoding {
    pub max_bitrate_bps: u32,
    pub max_framerate: u32,
    /// Longest side of the frames sent, in pixels; 0 = no cap.
    pub max_long_edge: u32,
}

/// A WebRTC ICE server. Credentials are memory-only and must not be logged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct IceServer {
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

impl std::fmt::Debug for IceServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IceServer").field("urls", &self.urls).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Answer {
    pub session: String,
    pub sdp: String,
    #[serde(default)]
    pub trickle: bool,
    /// The main display when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<u32>,
    pub ice_servers: Vec<IceServer>,
    #[serde(flatten)]
    pub encoding: Encoding,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Answered {
    pub sdp: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PutCandidate {
    pub session: String,
    pub candidate: Candidate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Tune {
    pub session: String,
    #[serde(flatten)]
    pub encoding: Encoding,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Close {
    pub session: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct CloseAll {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct FocusedField {
    /// The frontmost app when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct FocusedFieldReply {
    #[serde(default)]
    pub app: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<i64>,
    /// The web page the control sits in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub secure: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct DriverTools {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ToolList {
    pub tools: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct DriverCall {
    pub name: String,
    pub arguments: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Screenshot {
    pub display: u32,
    /// The image is exactly this size.
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ScreenshotReply {
    /// A JPEG, base64.
    pub data: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Input {
    pub display: u32,
    pub event: InputEvent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum Modifier {
    /// Super.
    Cmd,
    Option,
    Ctrl,
    Shift,
}

/// One of a bot's actions, in display points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum InputEvent {
    Move {
        x: f64,
        y: f64,
    },
    Click {
        x: f64,
        y: f64,
        button: MouseButton,
        count: u8,
        modifiers: Vec<Modifier>,
    },
    Drag {
        x: f64,
        y: f64,
        to_x: f64,
        to_y: f64,
    },
    /// Scrolls by `dx`/`dy` lines (positive = right/down) with the pointer at `x`,`y`.
    Scroll {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
    },
    Text {
        text: String,
    },
    Key {
        key: String,
        modifiers: Vec<Modifier>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct UiTree {
    pub display: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct UiTreeReply {
    pub app: String,
    /// `{role, title?, description?, frame: [x, y, w, h], children?}`, frames in display points.
    pub tree: Value,
    /// It stopped at the most controls it reads.
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct OpenApp {
    pub name: String,
}
