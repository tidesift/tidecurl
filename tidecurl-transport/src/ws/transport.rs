use core::{future::Future, pin::Pin, time::Duration};

use vitrina::View;

use super::ResolvedWsConnectOptions;

/// Transport-agnostic WebSocket frame exchanged between venue clients and a backing transport
/// (`tungstenite`, `tokio-tungstenite`, future `fulmar-ws`, or test mocks).
#[derive(Debug, Clone, PartialEq, Eq, Hash, View)]
#[view(is(attrs(inline)), unwrap(attrs(inline)), try_unwrap(attrs(inline)))]
pub enum WsFrame {
  /// UTF-8 text message frame.
  Text(String),
  /// Binary message frame.
  Binary(Vec<u8>),
  /// RFC 6455 Ping control frame.
  Ping(Vec<u8>),
  /// RFC 6455 Pong control frame.
  Pong(Vec<u8>),
  /// RFC 6455 Close control frame.
  Close,
}

/// Synchronous WebSocket transport abstraction consumed by blocking venue WebSocket clients.
pub trait SyncWsTransport {
  /// Transport-specific error type.
  type Error;

  /// Transmits a single WebSocket frame.
  fn send_frame(&mut self, frame: WsFrame) -> Result<(), Self::Error>;

  /// Reads the next WebSocket frame, waiting at most `timeout` if provided.
  ///
  /// Returning `Ok(None)` signals that `timeout` elapsed without a frame so the client driver can
  /// advance Sans-I/O heartbeat, timeout, or rate-limit state.
  fn read_frame(&mut self, timeout: Option<Duration>) -> Result<Option<WsFrame>, Self::Error>;

  /// Initiates a clean WebSocket close handshake.
  fn close(&mut self) -> Result<(), Self::Error>;
}

/// Factory establishing synchronous [`SyncWsTransport`] connections from
/// [`ResolvedWsConnectOptions`].
pub trait SyncWsConnector {
  /// Connected transport produced by [`connect`](Self::connect).
  type Transport: SyncWsTransport;

  /// Establishes a new synchronous WebSocket connection.
  fn connect(
    &self,
    options: &ResolvedWsConnectOptions,
  ) -> Result<Self::Transport, <Self::Transport as SyncWsTransport>::Error>;
}

/// Boxed `Send` future returned by [`AsyncWsTransport`] and [`AsyncWsConnector`] methods.
pub type BoxWsFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Asynchronous WebSocket transport abstraction consumed by async venue WebSocket clients
/// (`tokio-tungstenite`, future `fulmar-ws` drivers, or custom async backends).
pub trait AsyncWsTransport: Send {
  /// Transport-specific error type.
  type Error: Send + 'static;

  /// Transmits a single WebSocket frame asynchronously.
  fn send_frame(&mut self, frame: WsFrame) -> BoxWsFuture<'_, Result<(), Self::Error>>;

  /// Reads the next WebSocket frame asynchronously.
  ///
  /// Returning `Ok(None)` signals EOF / clean stream termination.
  fn read_frame(&mut self) -> BoxWsFuture<'_, Result<Option<WsFrame>, Self::Error>>;

  /// Initiates a clean WebSocket close handshake asynchronously.
  fn close(&mut self) -> BoxWsFuture<'_, Result<(), Self::Error>>;
}

/// Factory establishing asynchronous [`AsyncWsTransport`] connections from
/// [`ResolvedWsConnectOptions`].
pub trait AsyncWsConnector: Send + Sync + 'static {
  /// Connected transport produced by [`connect`](Self::connect).
  type Transport: AsyncWsTransport + 'static;

  /// Establishes a new asynchronous WebSocket connection.
  fn connect<'a>(
    &'a self,
    options: &'a ResolvedWsConnectOptions,
  ) -> BoxWsFuture<'a, Result<Self::Transport, <Self::Transport as AsyncWsTransport>::Error>>;
}
