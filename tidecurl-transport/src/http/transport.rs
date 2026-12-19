use core::{future::Future, pin::Pin};

use super::{RawHttpRequest, RawHttpResponse};

/// Boxed `Send` future returned by [`AsyncHttpTransport::send`].
pub type BoxHttpFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Synchronous HTTP transport abstraction executed by blocking venue clients (`ureq`, mock
/// transports, or custom blocking drivers).
///
/// Implementations must return non-2xx HTTP responses as `Ok(RawHttpResponse)` rather than failing
/// at the transport layer, allowing venue protocol decoders to inspect structured exchange error
/// bodies and `Retry-After` headers.
pub trait SyncHttpTransport {
  /// Transport-specific error type (DNS, TCP, TLS, timeout, or invalid URI).
  type Error;

  /// Dispatches `request` synchronously and returns the full raw HTTP response.
  fn send(&self, request: RawHttpRequest) -> Result<RawHttpResponse, Self::Error>;
}

/// Asynchronous HTTP transport abstraction executed by async venue clients (`reqwest`, future
/// `fulmar` HTTP drivers, WASM `fetch`, or mock transports).
///
/// Implementations must return non-2xx HTTP responses as `Ok(RawHttpResponse)` rather than failing
/// at the transport layer, allowing venue protocol decoders to inspect structured exchange error
/// bodies and `Retry-After` headers.
pub trait AsyncHttpTransport: Send + Sync {
  /// Transport-specific error type (DNS, TCP, TLS, timeout, or invalid URI).
  type Error: Send + 'static;

  /// Dispatches `request` asynchronously and returns the full raw HTTP response.
  fn send<'a>(
    &'a self,
    request: RawHttpRequest,
  ) -> BoxHttpFuture<'a, Result<RawHttpResponse, Self::Error>>;
}
