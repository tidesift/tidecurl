use core::{fmt, time::Duration};
use std::{
  net::{TcpStream, ToSocketAddrs},
  sync::Arc,
};

use rustls::ClientConfig;

use super::{ResolvedWsConnectOptions, SyncWsConnector, SyncWsTransport, WsEnd, WsFrame};

/// Synchronous [`SyncWsTransport`] backed by `tungstenite` + `rustls` (`webpki-roots`).
///
/// `Debug` output omits handshake headers (printing only the status and header count) so sensitive
/// headers such as `set-cookie` are never leaked into logs.
pub struct TungsteniteTransport {
  socket: tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>,
  handshake: ::http::Response<()>,
  end: Option<WsEnd>,
}

impl fmt::Debug for TungsteniteTransport {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("TungsteniteTransport")
      .field("socket", &self.socket)
      .field("handshake_status", &self.handshake.status())
      .field("handshake_headers_len", &self.handshake.headers().len())
      .field("end", &self.end)
      .finish()
  }
}

impl TungsteniteTransport {
  fn set_read_timeout(&mut self, timeout: Option<Duration>) -> Result<(), tungstenite::Error> {
    let tcp = match self.socket.get_ref() {
      tungstenite::stream::MaybeTlsStream::Plain(tcp) => tcp,
      tungstenite::stream::MaybeTlsStream::Rustls(tls) => tls.get_ref(),
      _ => return Ok(()),
    };
    tcp
      .set_read_timeout(timeout)
      .map_err(tungstenite::Error::Io)
  }
}

impl SyncWsTransport for TungsteniteTransport {
  type Error = tungstenite::Error;

  fn send_frame(&mut self, frame: WsFrame) -> Result<(), Self::Error> {
    self.socket.send(super::tls::frame_to_tungstenite(frame))
  }

  fn read_frame(&mut self, timeout: Option<Duration>) -> Result<Option<WsFrame>, Self::Error> {
    self.set_read_timeout(timeout)?;
    loop {
      match self.socket.read() {
        Ok(msg) => {
          let (frame, end) = super::tls::tungstenite_to_frame(msg);
          if let Some(end) = end {
            self.end = Some(end);
          }
          if let Some(frame) = frame {
            return Ok(Some(frame));
          }
        }
        Err(tungstenite::Error::Io(ref err))
          if matches!(
            err.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
          ) =>
        {
          return Ok(None);
        }
        Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
          if self.end.is_none() {
            self.end = Some(WsEnd::Eof);
          }
          return Ok(Some(WsFrame::Close));
        }
        Err(err) => {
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
  }

  fn close(&mut self) -> Result<(), Self::Error> {
    match self.socket.close(None) {
      Ok(()) | Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
        Ok(())
      }
      Err(err) => Err(err),
    }
  }

  fn handshake(&self) -> Option<&::http::Response<()>> {
    Some(&self.handshake)
  }

  fn end(&self) -> Option<&WsEnd> {
    self.end.as_ref()
  }
}

/// Synchronous [`SyncWsConnector`] establishing `ws://` and `wss://` connections with `tungstenite`
/// and an explicit `rustls` (`aws-lc-rs` + `webpki-roots`) client configuration.
#[derive(Debug, Clone, Default)]
pub struct TungsteniteConnector {
  tls_config: Option<Arc<ClientConfig>>,
}

impl TungsteniteConnector {
  /// Creates a [`TungsteniteConnector`] using the shared default `rustls` configuration
  /// ([`shared_rustls_config`](super::shared_rustls_config)).
  #[inline]
  pub const fn new() -> Self {
    Self { tls_config: None }
  }

  /// Creates a [`TungsteniteConnector`] using a custom `rustls::ClientConfig` (for example with
  /// private root certificates or mTLS client credentials).
  #[inline]
  pub const fn with_tls_config(tls_config: Arc<ClientConfig>) -> Self {
    Self {
      tls_config: Some(tls_config),
    }
  }
}

impl SyncWsConnector for TungsteniteConnector {
  type Transport = TungsteniteTransport;

  fn connect(
    &self,
    options: &ResolvedWsConnectOptions,
  ) -> Result<Self::Transport, <Self::Transport as SyncWsTransport>::Error> {
    let ep = options.endpoint().as_endpoint_ref();
    let host = ep.host_for_dial();
    let port = ep.port();

    let addrs: Vec<_> = (host, port)
      .to_socket_addrs()
      .map_err(tungstenite::Error::Io)?
      .collect();
    if addrs.is_empty() {
      return Err(tungstenite::Error::Io(std::io::Error::new(
        std::io::ErrorKind::AddrNotAvailable,
        "DNS resolution returned no socket addresses",
      )));
    }

    let mut last_err = None;
    let mut stream = None;
    for addr in addrs {
      let res = match options.connect_timeout() {
        Some(timeout) => TcpStream::connect_timeout(&addr, timeout),
        None => TcpStream::connect(addr),
      };
      match res {
        Ok(tcp) => {
          stream = Some(tcp);
          break;
        }
        Err(err) => last_err = Some(err),
      }
    }
    let tcp = match stream {
      Some(tcp) => tcp,
      None => {
        return Err(tungstenite::Error::Io(last_err.unwrap_or_else(|| {
          std::io::Error::new(
            std::io::ErrorKind::NotConnected,
            "failed to connect TCP stream",
          )
        })));
      }
    };

    let _ = tcp.set_nodelay(true);
    if let Some(timeout) = options.connect_timeout() {
      let _ = tcp.set_read_timeout(Some(timeout));
      let _ = tcp.set_write_timeout(Some(timeout));
    }

    let req = super::tls::build_handshake_request(options)?;
    let connector = if ep.is_tls() {
      let cfg = self
        .tls_config
        .as_ref()
        .map(Arc::clone)
        .unwrap_or_else(super::tls::shared_rustls_config);
      tungstenite::Connector::Rustls(cfg)
    } else {
      tungstenite::Connector::Plain
    };

    let (socket, response) = tungstenite::client_tls_with_config(req, tcp, None, Some(connector))
      .map_err(|err| match err {
      tungstenite::HandshakeError::Failure(inner) => inner,
      tungstenite::HandshakeError::Interrupted(_) => tungstenite::Error::Io(std::io::Error::new(
        std::io::ErrorKind::WouldBlock,
        "WebSocket handshake interrupted",
      )),
    })?;

    // Clear write timeout after handshake so subsequent large writes do not trip the handshake deadline.
    match socket.get_ref() {
      tungstenite::stream::MaybeTlsStream::Plain(tcp) => {
        let _ = tcp.set_write_timeout(None);
      }
      tungstenite::stream::MaybeTlsStream::Rustls(tls) => {
        let _ = tls.get_ref().set_write_timeout(None);
      }
      _ => {}
    }

    Ok(TungsteniteTransport {
      socket,
      handshake: response.map(|_| ()),
      end: None,
    })
  }
}
