//! Wires the layers together and serves them. It holds no rules and reads no
//! environment.

mod smtp_server;
mod smtp_session;

use std::net::SocketAddr;

use anyhow::Context;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;
use axum::{Router, middleware};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::config::{App, Database};
use crate::controllers::PageController;
use crate::controllers::v1::{EmailController, EventController, MessageController};
use crate::helper;
use crate::middlewares;
use crate::models::AppError;
use crate::repositories::MessageRepository;
use crate::services::MessageService;
use smtp_server::SmtpServer;

/// The wired service, with its two ports open.
pub struct Service {
    pub http_address: SocketAddr,
    pub smtp_address: SocketAddr,
    app: App,
    http_listener: TcpListener,
    handler: Router,
    smtp_server: SmtpServer,
    shutdown: CancellationToken,
}

impl Service {
    /// Wires the layers and opens the ports. Port 0 takes any free one, which
    /// the tests use.
    pub async fn bind(
        app: App,
        database: Database,
        shutdown: CancellationToken,
    ) -> anyhow::Result<Service> {
        let message_service = MessageService::new(database, MessageRepository, app.max_messages);

        let http_listener = TcpListener::bind((app.host, app.port_http))
            .await
            .with_context(|| format!("open the HTTP port {}", app.port_http))?;
        let smtp_listener = TcpListener::bind((app.host, app.port_smtp))
            .await
            .with_context(|| format!("open the SMTP port {}", app.port_smtp))?;

        Ok(Service {
            http_address: http_listener.local_addr()?,
            smtp_address: smtp_listener.local_addr()?,
            handler: new_handler(&app, message_service.clone(), shutdown.clone()),
            smtp_server: SmtpServer::new(
                smtp_listener,
                EmailController::new(message_service),
                shutdown.clone(),
            ),
            app,
            http_listener,
            shutdown,
        })
    }

    /// Serves HTTP and SMTP until the shutdown, then waits a while for what is
    /// still running.
    pub async fn run(self) -> anyhow::Result<()> {
        tracing::info!(http = %self.http_address, smtp = %self.smtp_address, "listening");
        if !self.app.host.is_loopback() && self.app.credentials.is_none() {
            tracing::warn!("the network can read all emails: set AUTH_USERNAME and AUTH_PWD");
        }

        let http = axum::serve(self.http_listener, self.handler)
            .with_graceful_shutdown(self.shutdown.clone().cancelled_owned());
        let smtp = self.smtp_server.run();
        // An async block does nothing until someone awaits it. join! runs both
        // parts at the same time and waits for both.
        let servers = async {
            let (http_result, ()) = tokio::join!(async { http.await }, smtp);
            http_result
        };
        // needed to await the same block twice, below
        tokio::pin!(servers);

        tokio::select! {
            result = &mut servers => return result.context("serve"),
            _ = self.shutdown.cancelled() => {}
        }
        match tokio::time::timeout(self.app.shutdown_timeout, servers).await {
            Ok(result) => result.context("serve"),
            Err(_) => {
                tracing::warn!("stopped before everything was finished");
                Ok(())
            }
        }
    }
}

fn new_handler(app: &App, message_service: MessageService, shutdown: CancellationToken) -> Router {
    let v1 = Router::new()
        .merge(MessageController::new(message_service.clone()).routes())
        .merge(EventController::new(message_service.clone(), shutdown).routes());
    let pages = PageController::new(message_service).routes();
    Router::new()
        .nest("/v1", v1)
        .merge(pages)
        // layer adds a middleware to all routes above it
        .layer(middleware::from_fn_with_state(
            app.credentials.clone(),
            middlewares::authenticate,
        ))
        .route("/ping", get(ping))
        .fallback(async || AppError::route_not_found())
        .method_not_allowed_fallback(async || AppError::method_not_allowed())
        .layer(middleware::from_fn(middlewares::handle_request))
}

async fn ping() -> Response {
    helper::write::<()>(StatusCode::OK, None)
}
