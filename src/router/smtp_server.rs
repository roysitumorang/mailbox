use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::smtp_session::SmtpSession;
use crate::controllers::v1::EmailController;

const MAX_CONNECTIONS: usize = 100;

/// Accepts the connections of programs that send email.
pub struct SmtpServer {
    listener: TcpListener,
    email_controller: EmailController,
    shutdown: CancellationToken,
}

impl SmtpServer {
    pub fn new(
        listener: TcpListener,
        email_controller: EmailController,
        shutdown: CancellationToken,
    ) -> SmtpServer {
        SmtpServer {
            listener,
            email_controller,
            shutdown,
        }
    }

    /// Accepts connections until the shutdown, then waits for the open ones.
    pub async fn run(self) {
        // TaskTracker is what sync.WaitGroup is in Go. The semaphore holds one
        // permit per connection; Arc shares it between the tasks and frees it
        // after the last one.
        let sessions = TaskTracker::new();
        let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));

        loop {
            // with 100 connections open, the next one waits here
            let permit = tokio::select! {
                permit = permits.clone().acquire_owned() => permit.expect("never closed"),
                _ = self.shutdown.cancelled() => break,
            };
            let stream = tokio::select! {
                accepted = self.listener.accept() => match accepted {
                    Ok((stream, _)) => stream,
                    Err(error) => {
                        // such as too many open files: try again a bit later
                        tracing::error!("accept an SMTP connection: {error}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                },
                _ = self.shutdown.cancelled() => break,
            };

            let session =
                SmtpSession::new(stream, self.email_controller.clone(), self.shutdown.clone());
            // spawn is `go func() {...}()`. `move` gives the task its own values.
            sessions.spawn(async move {
                if let Err(error) = session.run().await {
                    // the other side went away, which is no fault of ours
                    tracing::debug!("SMTP connection: {error}");
                }
                drop(permit); // lets the next connection in
            });
        }

        sessions.close();
        sessions.wait().await;
    }
}
