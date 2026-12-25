use core::{
  alloc::{AllocError, Allocator},
  fmt,
  future::Future,
  hash::{Hash, Hasher},
  pin::Pin,
  time::Duration,
};
use std::alloc::Global;

use packvec::{Bytes, Utf8Bytes};
use vitrina::View;

use super::ResolvedWsConnectOptions;

/// Transport-agnostic WebSocket frame exchanged between venue clients and a backing transport
/// (`tungstenite`, `tokio-tungstenite`, future `fulmar-ws`, or test mocks).
///
/// All payload variants store compact [`packvec`] handles ([`Utf8Bytes`] for text and [`Bytes`] for
/// binary and control frames) so short frames stay inline and larger frames allocate through `A`.
///
/// `Debug` output prints only the frame kind and payload byte length so authentication frames or
/// private payloads are never leaked to logs.
///
/// [`SyncWsTransport`] and [`AsyncWsTransport`] currently take and return `WsFrame<Global>`; those
/// traits can gain a defaulted allocator parameter in a future release without breaking callers.
#[derive(View)]
#[view(is(attrs(inline)), unwrap(attrs(inline)), try_unwrap(attrs(inline)))]
pub enum WsFrame<A: Allocator = Global> {
  /// UTF-8 text message frame.
  Text(Utf8Bytes<A>),
  /// Binary message frame.
  Binary(Bytes<A>),
  /// RFC 6455 Ping control frame.
  Ping(Bytes<A>),
  /// RFC 6455 Pong control frame.
  Pong(Bytes<A>),
  /// RFC 6455 Close control frame.
  Close,
}

impl<A: Allocator> fmt::Debug for WsFrame<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::Text(text) => f.debug_struct("Text").field("len", &text.len()).finish(),
      Self::Binary(bytes) => f.debug_struct("Binary").field("len", &bytes.len()).finish(),
      Self::Ping(bytes) => f.debug_struct("Ping").field("len", &bytes.len()).finish(),
      Self::Pong(bytes) => f.debug_struct("Pong").field("len", &bytes.len()).finish(),
      Self::Close => f.write_str("Close"),
    }
  }
}

impl<A: Allocator> Clone for WsFrame<A> {
  fn clone(&self) -> Self {
    match self {
      Self::Text(text) => Self::Text(text.clone()),
      Self::Binary(bytes) => Self::Binary(bytes.clone()),
      Self::Ping(bytes) => Self::Ping(bytes.clone()),
      Self::Pong(bytes) => Self::Pong(bytes.clone()),
      Self::Close => Self::Close,
    }
  }
}

impl<A: Allocator> PartialEq for WsFrame<A> {
  fn eq(&self, other: &Self) -> bool {
    match (self, other) {
      (Self::Text(a), Self::Text(b)) => a == b,
      (Self::Binary(a), Self::Binary(b))
      | (Self::Ping(a), Self::Ping(b))
      | (Self::Pong(a), Self::Pong(b)) => a.as_slice() == b.as_slice(),
      (Self::Close, Self::Close) => true,
      _ => false,
    }
  }
}

impl<A: Allocator> Eq for WsFrame<A> {}

impl<A: Allocator> Hash for WsFrame<A> {
  fn hash<H: Hasher>(&self, state: &mut H) {
    core::mem::discriminant(self).hash(state);
    match self {
      Self::Text(text) => text.hash(state),
      Self::Binary(bytes) | Self::Ping(bytes) | Self::Pong(bytes) => bytes.as_slice().hash(state),
      Self::Close => {}
    }
  }
}

impl<A: Allocator> WsFrame<A> {
  /// Constructs a [`Self::Text`] frame by copying `text` into `alloc`.
  #[inline]
  pub fn text_in(text: &str, alloc: A) -> Self {
    Self::Text(Utf8Bytes::copy_from_str_in(text, alloc))
  }

  /// Fallibly constructs a [`Self::Text`] frame by copying `text` into `alloc`.
  ///
  /// # Errors
  ///
  /// Returns [`AllocError`] if `alloc` refuses the reservation.
  #[inline]
  pub fn try_text_in(text: &str, alloc: A) -> Result<Self, AllocError> {
    Utf8Bytes::try_copy_from_str_in(text, alloc)
      .map(Self::Text)
      .map_err(|_| AllocError)
  }

  /// Constructs a [`Self::Binary`] frame by copying `bytes` into `alloc`.
  #[inline]
  pub fn binary_in(bytes: &[u8], alloc: A) -> Self {
    Self::Binary(Bytes::copy_from_slice_in(bytes, alloc))
  }

  /// Fallibly constructs a [`Self::Binary`] frame by copying `bytes` into `alloc`.
  ///
  /// # Errors
  ///
  /// Returns [`AllocError`] if `alloc` refuses the reservation.
  #[inline]
  pub fn try_binary_in(bytes: &[u8], alloc: A) -> Result<Self, AllocError> {
    Bytes::try_copy_from_slice_in(bytes, alloc)
      .map(Self::Binary)
      .map_err(|_| AllocError)
  }

  /// Constructs a [`Self::Ping`] frame by copying `bytes` into `alloc`.
  #[inline]
  pub fn ping_in(bytes: &[u8], alloc: A) -> Self {
    Self::Ping(Bytes::copy_from_slice_in(bytes, alloc))
  }

  /// Fallibly constructs a [`Self::Ping`] frame by copying `bytes` into `alloc`.
  ///
  /// # Errors
  ///
  /// Returns [`AllocError`] if `alloc` refuses the reservation.
  #[inline]
  pub fn try_ping_in(bytes: &[u8], alloc: A) -> Result<Self, AllocError> {
    Bytes::try_copy_from_slice_in(bytes, alloc)
      .map(Self::Ping)
      .map_err(|_| AllocError)
  }

  /// Constructs a [`Self::Pong`] frame by copying `bytes` into `alloc`.
  #[inline]
  pub fn pong_in(bytes: &[u8], alloc: A) -> Self {
    Self::Pong(Bytes::copy_from_slice_in(bytes, alloc))
  }

  /// Fallibly constructs a [`Self::Pong`] frame by copying `bytes` into `alloc`.
  ///
  /// # Errors
  ///
  /// Returns [`AllocError`] if `alloc` refuses the reservation.
  #[inline]
  pub fn try_pong_in(bytes: &[u8], alloc: A) -> Result<Self, AllocError> {
    Bytes::try_copy_from_slice_in(bytes, alloc)
      .map(Self::Pong)
      .map_err(|_| AllocError)
  }

  /// Returns a shared reference to the heap allocator backing the frame payload, or `None` when
  /// the payload is stored inline, static, empty, or [`Self::Close`].
  #[inline]
  pub fn allocator(&self) -> Option<&A> {
    match self {
      Self::Text(text) => text.allocator(),
      Self::Binary(bytes) | Self::Ping(bytes) | Self::Pong(bytes) => bytes.allocator(),
      Self::Close => None,
    }
  }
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
