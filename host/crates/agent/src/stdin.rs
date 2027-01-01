//! An agent's stdin, written on a task of its own: one that stops reading (it hangs) never holds up whoever writes to
//! it, and with them the Stop that would end it.

use std::io::{Error, ErrorKind, Result};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::ChildStdin;
use tokio::sync::{mpsc, oneshot};

/// How long [`Stdin::write`] waits for a line to be read. An agent that reads takes it at once.
const READ_WITHIN: Duration = Duration::from_secs(2);

/// A line, and where the outcome of writing it goes.
type Queued = (String, oneshot::Sender<Result<()>>);

/// Dropped, it closes the agent's stdin once what was sent is written.
pub(crate) struct Stdin(mpsc::UnboundedSender<Queued>);

impl Stdin {
    pub(crate) fn new(mut stdin: ChildStdin) -> Self {
        let (tx, mut lines) = mpsc::unbounded_channel::<Queued>();
        tokio::spawn(async move {
            while let Some((mut line, written)) = lines.recv().await {
                line.push('\n');
                let write = async {
                    stdin.write_all(line.as_bytes()).await?;
                    stdin.flush().await
                };
                let done = write.await;
                let gone = done.is_err();
                // Whoever sent it may not wait to hear.
                let _ = written.send(done);
                if gone {
                    break;
                }
            }
        });
        Self(tx)
    }

    /// Writes `line` behind what was sent before it, without waiting. `None` once the agent stopped reading for good; else
    /// where the outcome goes.
    pub(crate) fn send(&self, line: String) -> Option<oneshot::Receiver<Result<()>>> {
        let (written, outcome) = oneshot::channel();
        self.0.send((line, written)).ok().map(|()| outcome)
    }

    /// Writes `line` behind what was sent before it. One the agent doesn't read in time is left to be read later, as
    /// everything after it: only an agent that is gone fails it.
    pub(crate) async fn write(&self, line: String) -> Result<()> {
        let gone = || Error::from(ErrorKind::BrokenPipe);
        let outcome = self.send(line).ok_or_else(gone)?;
        let Ok(written) = tokio::time::timeout(READ_WITHIN, outcome).await else {
            tracing::warn!("the agent doesn't read what it is sent; it stays in line");
            return Ok(());
        };
        written.map_err(|_| gone())?
    }
}
