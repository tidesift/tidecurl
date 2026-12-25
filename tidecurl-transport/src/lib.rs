#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, allow(unused_attributes))]

/// The version of this crate, as `Cargo.toml` declares it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default `User-Agent` header value attached to outgoing HTTP and WebSocket requests
/// (`tidecurl/<version>`).
pub const DEFAULT_USER_AGENT: &str = concat!("tidecurl/", env!("CARGO_PKG_VERSION"));

/// Re-exported standard allocator trait and error type from `core::alloc`.
pub use core::alloc::{AllocError, Allocator};
/// Re-exported default global allocator from `std::alloc`.
pub use std::alloc::Global;

/// Re-exported `http` crate types (`HeaderMap`, `HeaderName`, `HeaderValue`, `Method`, `Response`,
/// `StatusCode`, `Uri`, `Version`).
pub use ::http as http_types;
/// Re-exported compact byte and UTF-8 string handles shared across the TideSift `*curl` family.
pub use packvec::{Bytes, BytesMut, Utf8Bytes, Utf8BytesMut};

/// Transport-agnostic HTTP client configuration, wire messages, and sync/async drivers.
pub mod http;
/// Transport-agnostic WebSocket connection options, reconnect policy, frames, and sync/async drivers.
pub mod ws;

#[cfg(feature = "reqwest")]
#[cfg_attr(docsrs, doc(cfg(feature = "reqwest")))]
pub use http::ReqwestTransport;
#[cfg(feature = "ureq")]
#[cfg_attr(docsrs, doc(cfg(feature = "ureq")))]
pub use http::UreqTransport;
pub use http::{
  AsyncHttpTransport, BoxHttpFuture, FailedResponse, HttpClientOptions, HttpOptionsError,
  RawHttpRequest, RawHttpResponse, ResolvedHttpClientOptions, SyncHttpTransport, TimeoutField,
  apply_default_headers, to_http_method,
};
#[cfg(any(feature = "tungstenite", feature = "tokio-tungstenite"))]
#[cfg_attr(
  docsrs,
  doc(cfg(any(feature = "tungstenite", feature = "tokio-tungstenite")))
)]
pub use ws::shared_rustls_config;
pub use ws::{
  AsyncWsConnector, AsyncWsTransport, BoxWsFuture, DEFAULT_CONNECT_TIMEOUT, DEFAULT_EVENT_BUFFER,
  DEFAULT_RECONNECT_INITIAL_DELAY, DEFAULT_RECONNECT_MAX_DELAY, ReconnectBoundsError,
  ReconnectPolicy, ResolvedWsConnectOptions, SyncWsConnector, SyncWsTransport, WsConnectOptions,
  WsFrame, WsOptionsError, WsTimeoutField,
};
#[cfg(feature = "tokio-tungstenite")]
#[cfg_attr(docsrs, doc(cfg(feature = "tokio-tungstenite")))]
pub use ws::{TokioTungsteniteConnector, TokioTungsteniteTransport};
#[cfg(feature = "tungstenite")]
#[cfg_attr(docsrs, doc(cfg(feature = "tungstenite")))]
pub use ws::{TungsteniteConnector, TungsteniteTransport};
