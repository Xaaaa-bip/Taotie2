//! WebSocket endpoints: `/ws/events` (broadcast) and `/ws/terminal/{id}` (line-based command console).

pub mod events;
pub mod terminal;

pub use events::events_ws;
pub use terminal::terminal_ws;
