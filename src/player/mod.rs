//! Lecteur Spotify dans l'espace libre à côté du Dock. Vient de Ponton.

pub mod app;
mod backdrop;
mod board;
pub mod dock;
pub mod layout;
mod library;
mod panel;
mod picker;
#[cfg(debug_assertions)]
pub mod sample;
pub mod settings;
mod shelf;
mod spotify;
