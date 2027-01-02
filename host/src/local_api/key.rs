//! The key a program of this computer calls the host with.
use super::{Unreached, direct};
use reqwest::{RequestBuilder, Response};
use std::sync::Arc;
use std::time::Duration;

/// Proves to a host that a call is its user's. It can only be sent, never read: [`Key::send`] asks first whose program
/// would get the call (`repo-lint`'s `local-key` keeps every other way closed).
#[derive(Clone)]
pub(crate) struct Key {
    text: Arc<str>,
    /// Typed by the user for the host `--url` names, which may be on another computer. Any other key is this one's.
    given: bool,
}

impl Key {
    /// A key for this computer alone.
    fn local(text: &str) -> Self {
        Self { text: text.trim().into(), given: false }
    }

    /// This computer's, which its host writes; none before one ran here, or when this user can't read it: either way there
    /// is no host of theirs to call.
    pub fn own() -> Option<Self> {
        let text = std::fs::read_to_string(crate::service::data_dir().join("token")).ok()?;
        Some(Self::local(&text)).filter(|key| !key.text.is_empty())
    }

    /// [`Key::own`], for a call to the host at `base`; without one, why there is no host to call.
    pub async fn own_for(base: &str) -> Result<Self, Unreached> {
        match Self::own() {
            Some(key) => Ok(key),
            None => Err(direct::without_key(base).await),
        }
    }

    /// A tool server's: a sandboxed session's own (`sandbox::TOKEN_ENV`; the data folder is hidden there), else this
    /// computer's. Without either it is empty, and the host says so.
    pub fn of_tools() -> Self {
        let session = std::env::var(crate::sandbox::TOKEN_ENV).ok().filter(|text| !text.trim().is_empty());
        session.map(|text| Self::local(&text)).or_else(Self::own).unwrap_or_else(|| Self::local(""))
    }

    /// The one typed with `--token`.
    pub fn given(text: &str) -> Self {
        Self { text: text.into(), given: true }
    }

    /// Calls `method` of the host on `port` of this computer, once.
    pub async fn post(
        &self,
        port: u16,
        method: &str,
        body: &serde_json::Value,
        limit: Duration,
    ) -> Result<Response, Unreached> {
        self.send(crate::http().post(format!("http://127.0.0.1:{port}/api/{method}")).json(body).timeout(limit)).await
    }

    /// Makes `call` with this key: on this computer only to a program this user runs, and directly, past any proxy. With a
    /// time limit the answer is whole when it comes; without one it is a stream.
    pub async fn send(&self, call: RequestBuilder) -> Result<Response, Unreached> {
        self.send_over(direct::shared(), call).await
    }

    /// [`Key::send`] over a connection of its own: for a caller that can't count on the ones already open.
    pub async fn send_apart(&self, call: RequestBuilder) -> Result<Response, Unreached> {
        self.send_over(&direct::connections(), call).await
    }

    async fn send_over(&self, connections: &direct::Connections, call: RequestBuilder) -> Result<Response, Unreached> {
        let (client, call) = call.bearer_auth(&self.text).build_split();
        let call = call.map_err(|e| Unreached::NotListening(e.to_string()))?;
        if direct::here(call.url()).is_some() {
            return direct::send(connections, call).await;
        }
        if !self.given {
            return Err(Unreached::NotListening(format!("{} isn't this computer", call.url())));
        }
        client.execute(call).await.map_err(|e| match e {
            e if e.is_connect() => Unreached::NotListening(e.to_string()),
            e if e.is_timeout() => Unreached::TimedOut,
            e => Unreached::BrokeOff(e.to_string()),
        })
    }

    /// `text` without this key, for what a command prints.
    pub fn redact(&self, text: &str) -> String {
        text.replace(&*self.text, "[redacted]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// This computer's own key, as its file would give it.
    fn own() -> Key {
        Key::local("made-up")
    }

    fn call(port: u16) -> RequestBuilder {
        crate::http().get(format!("http://127.0.0.1:{port}/health"))
    }

    /// A program of this user on a free port, which answers each connection with `answer` and hangs up.
    async fn program(answer: &'static str) -> (u16, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind a free port");
        let port = listener.local_addr().expect("a bound address").port();
        let (calls, received) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut caller, _)) = listener.accept().await {
                let mut call = [0; 4096];
                let read = caller.read(&mut call).await.unwrap_or_default();
                let _ = calls.send(String::from_utf8_lossy(&call[..read]).into_owned());
                let _ = caller.write_all(answer.as_bytes()).await;
            }
        });
        (port, received)
    }

    #[tokio::test]
    async fn a_program_of_this_user_gets_the_call_with_the_key() {
        let (port, mut received) = program("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nhi").await;
        let answer = own().send(call(port).timeout(Duration::from_secs(20))).await.expect("an answer");
        assert_eq!(answer.text().await.expect("its text"), "hi");
        assert!(received.recv().await.expect("the call").contains("authorization: Bearer made-up"));
    }

    #[tokio::test]
    async fn a_call_without_a_time_limit_streams_its_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind a free port");
        let port = listener.local_addr().expect("a bound address").port();
        // It answers, and leaves the connection open for more.
        let answers = async {
            let (mut caller, _) = listener.accept().await.expect("a caller");
            assert_ne!(caller.read(&mut [0; 4096]).await.expect("its call"), 0);
            caller.write_all(b"HTTP/1.1 200 OK\r\n\r\ndata: 1").await.expect("it listens");
            caller
        };
        let key = own();
        let answer = tokio::time::timeout(Duration::from_secs(20), key.send(call(port)));
        let (answer, _open) = tokio::join!(answer, answers);
        let mut answer = answer.expect("before its end").expect("an answer");
        assert_eq!(answer.chunk().await.expect("it goes on").expect("what came first"), "data: 1");
    }

    #[tokio::test]
    async fn localhost_reaches_what_listens_on_its_ipv6_address_alone() {
        let Ok(listener) = TcpListener::bind("[::1]:0").await else {
            return eprintln!("skipped: this computer has no IPv6");
        };
        let port = listener.local_addr().expect("a bound address").port();
        let answers = async {
            let (mut caller, _) = listener.accept().await.expect("a caller");
            assert_ne!(caller.read(&mut [0; 4096]).await.expect("its call"), 0);
            caller.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nhi").await.expect("it listens");
        };
        let call = crate::http().get(format!("http://localhost:{port}/health")).timeout(Duration::from_secs(20));
        let key = own();
        let (answer, ()) =
            tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(key.send(call), answers) })
                .await
                .expect("it is called");
        assert_eq!(answer.expect("an answer").text().await.expect("its text"), "hi");
    }

    #[tokio::test]
    async fn a_call_nobody_listens_to_was_not_made() {
        let free = TcpListener::bind("127.0.0.1:0").await.and_then(|listener| listener.local_addr());
        let refused = own().send(call(free.expect("a free port").port())).await.expect_err("nobody listens");
        assert!(matches!(refused, Unreached::NotListening(_)) && !refused.may_have_arrived(), "{refused:?}");
    }

    #[tokio::test]
    async fn an_answer_that_breaks_off_or_never_comes_may_be_to_a_call_that_arrived() {
        let (port, _) = program("HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\nhi").await;
        let broken = own().send(call(port).timeout(Duration::from_secs(20))).await.expect_err("half an answer");
        assert!(matches!(broken, Unreached::BrokeOff(_)) && broken.may_have_arrived(), "{broken:?}");
        let silent = TcpListener::bind("127.0.0.1:0").await.expect("bind a free port");
        let port = silent.local_addr().expect("a bound address").port();
        let late = own().send(call(port).timeout(Duration::from_millis(50))).await.expect_err("no answer");
        assert!(late == Unreached::TimedOut && late.may_have_arrived(), "{late:?}");
    }

    #[tokio::test]
    async fn this_computers_key_stays_on_this_computer() {
        for elsewhere in ["http://192.0.2.1/", "https://127.0.0.1/", "http://localhost.example.com/"] {
            let refused = own().send(crate::http().get(elsewhere)).await.expect_err("not made");
            assert_eq!(refused, Unreached::NotListening(format!("{elsewhere} isn't this computer")));
        }
    }

    #[test]
    fn what_a_command_prints_leaves_the_key_out() {
        assert_eq!(own().redact("token made-up refused"), "token [redacted] refused");
    }
}
