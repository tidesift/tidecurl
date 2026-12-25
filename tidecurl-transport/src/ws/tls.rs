use std::sync::{Arc, LazyLock};

use rustls::{ClientConfig, RootCertStore};
#[cfg(all(not(feature = "tungstenite"), feature = "tokio-tungstenite"))]
use tokio_tungstenite::tungstenite as ws_crate;
#[cfg(feature = "tungstenite")]
use tungstenite as ws_crate;
use ws_crate::{Message, client::IntoClientRequest};

use super::{ResolvedWsConnectOptions, WsCloseFrame, WsEnd, WsFrame};

/// Returns a cached `rustls::ClientConfig` backed by `aws-lc-rs` and Mozilla's `webpki-roots`.
///
/// Using an explicit crypto provider avoids mutating process-global state and ensures `wss://`
/// works reliably even when only `tungstenite` or `tokio-tungstenite` is enabled.
pub fn shared_rustls_config() -> Arc<ClientConfig> {
  static CONFIG: LazyLock<Arc<ClientConfig>> = LazyLock::new(|| {
    let mut root_store = RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
      .with_safe_default_protocol_versions()
      .expect("aws-lc-rs supports default TLS protocol versions")
      .with_root_certificates(root_store)
      .with_no_client_auth();
    Arc::new(config)
  });
  Arc::clone(&CONFIG)
}

/// Builds an RFC 6455 HTTP upgrade request from [`ResolvedWsConnectOptions`], injecting configured
/// handshake headers and `User-Agent`.
pub(crate) fn build_handshake_request(
  options: &ResolvedWsConnectOptions,
) -> Result<::http::Request<()>, ws_crate::Error> {
  let mut req = options.ws_url().into_client_request()?;
  let extra = options.build_handshake_headers();
  for name in extra.keys() {
    req.headers_mut().remove(name);
    for value in extra.get_all(name) {
      req.headers_mut().append(name.clone(), value.clone());
    }
  }
  Ok(req)
}

/// Converts a transport-agnostic [`WsFrame`] into a `tungstenite::Message`.
#[inline]
pub(crate) fn frame_to_tungstenite(frame: WsFrame) -> Message {
  match frame {
    WsFrame::Text(text) => Message::Text(text.into()),
    WsFrame::Binary(bytes) => Message::Binary(bytes.into()),
    WsFrame::Ping(bytes) => Message::Ping(bytes.into()),
    WsFrame::Pong(bytes) => Message::Pong(bytes.into()),
    WsFrame::Close => Message::Close(None),
  }
}

/// Converts a `tungstenite::Message` into a transport-agnostic [`WsFrame`] and, for a peer close
/// frame, the corresponding [`WsEnd`].
#[inline]
pub(crate) fn tungstenite_to_frame(msg: Message) -> (Option<WsFrame>, Option<WsEnd>) {
  match msg {
    Message::Text(text) => (Some(WsFrame::Text(text.to_string())), None),
    Message::Binary(bytes) => (Some(WsFrame::Binary(bytes.to_vec())), None),
    Message::Ping(bytes) => (Some(WsFrame::Ping(bytes.to_vec())), None),
    Message::Pong(bytes) => (Some(WsFrame::Pong(bytes.to_vec())), None),
    Message::Close(frame) => {
      let close = match frame {
        Some(frame) => {
          WsCloseFrame::new(u16::from(frame.code), String::from(frame.reason.as_str()))
        }
        None => WsCloseFrame::new(1005, String::new()),
      };
      (Some(WsFrame::Close), Some(WsEnd::Frame(close)))
    }
    Message::Frame(_) => (None, None),
  }
}
