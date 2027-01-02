//! Isolated HTTPS server and browser UI for Centola Coder.
//!
//! The crate owns authentication, binding, a self-signed TLS certificate, routing,
//! and the embedded static assets. It talks to the desktop backend only through
//! [`CommandBridge`]: callers hand it the shared dispatcher command sender and
//! publish completion events back with [`CommandBridge::publish`].

mod assets;
mod bridge;
mod config;
mod http;
mod server;
mod theme;
mod tls;

pub use bridge::{CommandBridge, WEB_REQUEST_ID_BASE, WebError, WebNotice, is_web_request_id};
pub use config::WebBindConfig;
pub use server::{WebServer, generate_token};
pub use theme::{CssColor, ThemePalette};
