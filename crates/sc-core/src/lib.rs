//! Everything the app does apart from drawing it.
//!
//! [`Core`] is a handle to one actor that owns the queue and the player. The UI
//! and the integrations are equal clients of it: they send [`Command`]s and watch
//! [`State`], and never talk to each other.

mod account;
mod config;
mod controller;
mod integrations;
mod login;
mod playback;
mod queue;

pub use account::Account;
pub use config::Config;
pub use controller::{Command, Core, State, Status};
pub use integrations::DiscordStatus;
pub use queue::{Queue, Repeat};
pub use sc_api as api;
