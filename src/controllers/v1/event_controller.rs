use std::convert::Infallible;

use axum::Router;
use axum::extract::State;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::routing::get;
use futures_util::{Stream, StreamExt};
use tokio_stream::wrappers::BroadcastStream;
use tokio_util::sync::CancellationToken;

use crate::models::Event;
use crate::services::MessageService;

/// Tells open pages about new, updated and deleted messages, with server-sent
/// events: an answer that never ends and gets a few lines per event.
#[derive(Clone)]
pub struct EventController {
    message_service: MessageService,
    shutdown: CancellationToken,
}

impl EventController {
    pub fn new(message_service: MessageService, shutdown: CancellationToken) -> EventController {
        EventController {
            message_service,
            shutdown,
        }
    }

    /// Returns the routes under `/v1`.
    pub fn routes(self) -> Router {
        Router::new()
            .route("/events", get(Self::index))
            .with_state(self)
    }

    // A Stream gives one value after the other, as a channel does in a Go range
    // loop. `impl Stream` means "some type that is a Stream".
    async fn index(
        State(controller): State<EventController>,
    ) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
        let receiver = controller.message_service.subscribe();
        let events = BroadcastStream::new(receiver)
            .map(|event| {
                let event = match event {
                    Ok(event) => write_event(event),
                    // this page was too slow and missed some: it must load again
                    Err(_) => SseEvent::default().event("messages_missed").data("{}"),
                };
                Ok(event)
            })
            // without this, an open page would keep the service from stopping
            .take_until(controller.shutdown.cancelled_owned());
        Sse::new(events).keep_alive(KeepAlive::default())
    }
}

fn write_event(event: Event) -> SseEvent {
    let (name, data) = match event {
        Event::MessageCreated { id } => ("message_created", format!("{{\"id\":\"{id}\"}}")),
        Event::MessageUpdated { id } => ("message_updated", format!("{{\"id\":\"{id}\"}}")),
        Event::MessageDeleted { id } => ("message_deleted", format!("{{\"id\":\"{id}\"}}")),
        Event::MessagesDeleted => ("messages_deleted", "{}".to_string()),
    };
    SseEvent::default().event(name).data(data)
}
