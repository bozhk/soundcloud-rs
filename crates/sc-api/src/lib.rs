//! Client for the API the SoundCloud website itself uses (`api-v2`).
//!
//! It is undocumented, so everything that may break when SoundCloud changes
//! something lives in this crate: the `client_id` discovery and the JSON models.

mod client;
mod models;
mod webview;

pub use client::{Client, Error, Listing, Result, SearchKind};
pub use webview::Launch;
pub use models::{Comment, Extras, Fan, Item, Page, Playability, Playlist, Post, Shelf, Suggestion, Track, User, Waveform};
