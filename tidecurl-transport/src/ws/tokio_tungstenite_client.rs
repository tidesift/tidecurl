use core::fmt;
use std::sync::Arc;

use futures_util::{SinkExt as _, StreamExt as _};
use rustls::ClientConfig;
use tokio_tungstenite::tungstenite;

use super::{
  AsyncWsConnector, AsyncWsTransport, BoxWsFuture, ResolvedWsConnectOptions, WsEnd, WsFrame,
};

/// Asynchronous [`AsyncWsTransport`] backed by `tokio-tungstenite` + `rustls` (`webpki-roots`).
///
/// `Debug` output omits handshake headers (printing only the status and header count) so sensitive
/// headers such as `set-cookie` are never leaked into logs.
pub struct TokioTungsteniteTransport {
  stream:
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
  handshake: ::http::Response<()>,
  end: Option<WsEnd>,
}

impl fmt::Debug for TokioTungsteniteTransport {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("TokioTungsteniteTransport")
      .field("stream", &self.stream)
      .field("handshake_status", &self.handshake.status())
      .field("handshake_headers_len", &self.handshake.headers().len())
      .field("end", &self.end)
      .finish()
  }
}

impl AsyncWsTransport for TokioTungsteniteTransport {
  type Error = tungstenite::Error;

  fn send_frame(&mut self, frame: WsFrame) -> BoxWsFuture<'_, Result<(), Self::Error>> {
    Box::pin(async move {
      self
        .stream
        .send(super::tls::frame_to_tungstenite(frame))
        .await
    })
  }

  fn read_frame(&mut self) -> BoxWsFuture<'_, Result<Option<WsFrame>, Self::Error>> {
    Box::pin(async move {
      loop {
        match self.stream.next().await {
          Some(Ok(msg)) => {
            let (frame, end) = super::tls::tungstenite_to_frame(msg);
            if let Some(end) = end {
              self.end = Some(end);
            }
            if let Some(frame) = frame {
              return Ok(Some(frame));
            }
          }
          Some(Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed))
          | None => {
            if self.end.is_none() {
              self.end = Some(WsEnd::Eof);
            }
            return Ok(Some(WsFrame::Close));
          }
          Some(Err(err)) => {
            if matches!(
              err,
              tungstenite::Error::Protocol(
                tungstenite::error::ProtocolError::ResetWithoutClosingHandshake
              )
            ) && self.end.is_none()
            {
              self.end = Some(WsEnd::Eof);
            }
            return Err(err);
          }
        }
      }
    })
  }

  fn close(&mut self) -> BoxWsFuture<'_, Result<(), Self::Error>> {
    Box::pin(async move {
      match self.stream.close(None).await {
        Ok(()) | Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
          Ok(())
        }
        Err(err) => Err(err),
      }
    })
  }

  fn handshake(&self) -> Option<&::http::Response<()>> {
    Some(&self.handshake)
  }

  fn end(&self) -> Option<&WsEnd> {
    self.end.as_ref()
  }
}

/// Asynchronous [`AsyncWsConnector`] establishing `ws://` and `wss://` connections with
/// `tokio-tungstenite` and an explicit `rustls` (`aws-lc-rs` + `webpki-roots`) client
/// configuration.
#[derive(Debug, Clone, Default)]
pub struct TokioTungsteniteConnector {
  tls_config: Option<Arc<ClientConfig>>,
}

impl TokioTungsteniteConnector {
  /// Creates a [`TokioTungsteniteConnector`] using the shared default `rustls` configuration
  /// ([`shared_rustls_config`](super::shared_rustls_config)).
  #[inline]
  pub const fn new() -> Self {
    Self { tls_config: None }
  }

  /// Creates a [`TokioTungsteniteConnector`] using a custom `rustls::ClientConfig` (for example
  /// with private root certificates or mTLS client credentials).
  #[inline]
  pub const fn with_tls_config(tls_config: Arc<ClientConfig>) -> Self {
    Self {
      tls_config: Some(tls_config),
    }
  }
}

impl AsyncWsConnector for TokioTungsteniteConnector {
  type Transport = TokioTungsteniteTransport;

  fn connect<'a>(
    &'a self,
    options: &'a ResolvedWsConnectOptions,
  ) -> BoxWsFuture<'a, Result<Self::Transport, <Self::Transport as AsyncWsTransport>::Error>> {
    let tls_override = self.tls_config.as_ref().map(Arc::clone);
    Box::pin(async move {
      let req = super::tls::build_handshake_request(options)?;
      let connector = if options.endpoint().as_endpoint_ref().is_tls() {
        let cfg = tls_override.unwrap_or_else(super::tls::shared_rustls_config);
        tokio_tungstenite::Connector::Rustls(cfg)
      } else {
        tokio_tungstenite::Connector::Plain
      };

      let connect_fut =
        tokio_tungstenite::connect_async_tls_with_config(req, None, true, Some(connector));
      let (stream, response) = match options.connect_timeout() {
        Some(timeout) => tokio::time::timeout(timeout, connect_fut)
          .await
          .map_err(|_| {
            tungstenite::Error::Io(std::io::Error::new(
              std::io::ErrorKind::TimedOut,
              "WebSocket connection timed out",
            ))
          })??,
        None => connect_fut.await?,
      };

      Ok(TokioTungsteniteTransport {
        stream,
        handshake: response.map(|_| ()),
        end: None,
      })
    })
  }
}
