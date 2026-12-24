/// What open pages hear about.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    MessageCreated {
        id: i64,
    },
    MessageUpdated {
        id: i64,
    },
    MessageDeleted {
        id: i64,
    },
    /// All messages were deleted.
    MessagesDeleted,
}
