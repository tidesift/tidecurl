//! Transport-agnostic WebSocket connection options, reconnect policy, frames, and concrete
//! `tungstenite` / `tokio-tungstenite` adapters.

mod options;
mod transport;

#[cfg(any(feature = "tungstenite", feature = "tokio-tungstenite"))]
mod tls;
#[cfg(feature = "tokio-tungstenite")]
mod tokio_tungstenite_client;
#[cfg(feature = "tungstenite")]
mod tungstenite_client;

#[cfg(test)]
mod tests;

pub use options::{
  DEFAULT_CONNECT_TIMEOUT, DEFAULT_EVENT_BUFFER, DEFAULT_RECONNECT_INITIAL_DELAY,
  DEFAULT_RECONNECT_MAX_DELAY, ReconnectBoundsError, ReconnectPolicy, ResolvedWsConnectOptions,
  WsConnectOptions, WsOptionsError, WsTimeoutField,
};
#[cfg(any(feature = "tungstenite", feature = "tokio-tungstenite"))]
#[cfg_attr(
  docsrs,
  doc(cfg(any(feature = "tungstenite", feature = "tokio-tungstenite")))
)]
pub use tls::shared_rustls_config;
#[cfg(feature = "tokio-tungstenite")]
#[cfg_attr(docsrs, doc(cfg(feature = "tokio-tungstenite")))]
pub use tokio_tungstenite_client::{TokioTungsteniteConnector, TokioTungsteniteTransport};
pub use transport::{
  AsyncWsConnector, AsyncWsTransport, BoxWsFuture, SyncWsConnector, SyncWsTransport, WsCloseFrame,
  WsEnd, WsFrame,
};
#[cfg(feature = "tungstenite")]
#[cfg_attr(docsrs, doc(cfg(feature = "tungstenite")))]
pub use tungstenite_client::{TungsteniteConnector, TungsteniteTransport};
