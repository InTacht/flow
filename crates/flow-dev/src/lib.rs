//! Development tooling for flow apps.
//!
//! A dev server (in the `flow` CLI) watches the app sources, rebuilds on
//! change and pushes bundles over WebSocket to every connected dev host
//! (Mac Catalyst, simulators, devices). Hosts send their logs back so they
//! show up in the developer's terminal.
//!
//! - [`protocol`]: the wire format, shared by both sides.
//! - `client` (feature `client`): the host side.
//! - `server` (feature `server`): the CLI side, and [`SiteServer`]: a
//!   static site as a CDN would serve it (`flow package --target web --run`).

pub mod protocol;

#[cfg(feature = "server")]
mod attach;
#[cfg(feature = "client")]
mod client;
#[cfg(feature = "server")]
mod server;
#[cfg(feature = "server")]
mod site;

#[cfg(feature = "client")]
pub use crate::client::{DevClient, DevEvent, HostInfo};
#[cfg(feature = "server")]
pub use crate::{
    attach::{
        AttachReply, AttachRequest, AttachServer, Discovery, call, parse_addr, read_discovery,
        write_discovery,
    },
    server::{AppInfo, ClientEvent, ClientLog, DevServer, StepPort},
    site::SiteServer,
};
