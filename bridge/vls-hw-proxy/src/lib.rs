//! `vls-hw-proxy`: Drop-in Core Lightning (`CLN`) `hsmd` replacement and Noise XK TCP/Serial
//! host bridge for BTC VLS Hardware Box.
//!
//! Incorporates fixes for upstream VLS issues `#575` (`clap v4` `get_flag("version")`),
//! `#597` (1 MiB reply buffer, zero 128 KiB panics), and `#596` (bounded frame decoding).

pub mod admin;
pub mod cln_hsmd;
pub mod frontend;
pub mod transport_client;
