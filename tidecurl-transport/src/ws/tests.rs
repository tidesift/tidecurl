use core::time::Duration;

use ::http::header::{AUTHORIZATION, USER_AGENT};

use super::*;

#[test]
fn reconnect_policy_validation_and_backoff_math() {
  let disabled = ReconnectPolicy::disabled();
  assert!(!disabled.is_enabled());
  assert_eq!(disabled.initial_delay(), None);
  assert_eq!(disabled.max_delay(), None);
  assert_eq!(disabled.delay_for_attempt(0), None);

  let err = ReconnectPolicy::exponential(Duration::ZERO, Duration::from_secs(5), None).unwrap_err();
  assert!(err.is_zero_reconnect_delay());

  let err =
    ReconnectPolicy::exponential(Duration::from_secs(5), Duration::from_secs(2), None).unwrap_err();
  assert!(err.is_invalid_reconnect_bounds());

  let policy =
    ReconnectPolicy::exponential(Duration::from_millis(250), Duration::from_secs(1), Some(4))
      .unwrap();
  assert!(policy.is_enabled());
  assert_eq!(
    policy.delay_for_attempt(0),
    Some(Duration::from_millis(250))
  );
  assert_eq!(
    policy.delay_for_attempt(1),
    Some(Duration::from_millis(500))
  );
  assert_eq!(policy.delay_for_attempt(2), Some(Duration::from_secs(1)));
  assert_eq!(policy.delay_for_attempt(3), Some(Duration::from_secs(1)));
  assert_eq!(policy.delay_for_attempt(4), None);

  let unbounded = ReconnectPolicy::default_exponential();
  assert_eq!(
    unbounded.delay_for_attempt(64),
    Some(DEFAULT_RECONNECT_MAX_DELAY)
  );
}

#[test]
fn ws_connect_options_validates_redacts_and_merges_headers() {
  let default_opts = WsConnectOptions::new("wss://example.invalid/ws");
  assert_eq!(default_opts.user_agent(), Some(crate::DEFAULT_USER_AGENT));
  let default_resolved = default_opts.resolve().unwrap();
  assert_eq!(
    default_resolved.user_agent(),
    Some(crate::DEFAULT_USER_AGENT)
  );
  let default_headers = default_resolved.build_handshake_headers();
  assert_eq!(
    default_headers.get_all(USER_AGENT).iter().count(),
    1,
    "default handshake headers should carry exactly one User-Agent"
  );
  assert_eq!(
    default_headers.get(USER_AGENT).unwrap(),
    crate::DEFAULT_USER_AGENT
  );

  let err = WsConnectOptions::new("https://example.invalid/ws")
    .resolve()
    .unwrap_err();
  assert!(err.is_invalid_url());

  let err = WsConnectOptions::new("wss://example.invalid/ws")
    .with_connect_timeout(Duration::ZERO)
    .resolve()
    .unwrap_err();
  assert!(matches!(
    err,
    WsOptionsError::ZeroTimeout(WsTimeoutField::Connect)
  ));

  let err = WsConnectOptions::new("wss://example.invalid/ws")
    .with_read_timeout(Duration::ZERO)
    .resolve()
    .unwrap_err();
  assert!(matches!(
    err,
    WsOptionsError::ZeroTimeout(WsTimeoutField::Read)
  ));

  let err = WsConnectOptions::new("wss://example.invalid/ws")
    .with_user_agent("")
    .resolve()
    .unwrap_err();
  assert!(err.is_empty_user_agent());

  let err = WsConnectOptions::new("wss://example.invalid/ws")
    .with_user_agent("   ")
    .resolve()
    .unwrap_err();
  assert!(err.is_empty_user_agent());

  let err = WsConnectOptions::new("wss://example.invalid/ws")
    .with_event_buffer(0)
    .resolve()
    .unwrap_err();
  assert!(err.is_zero_event_buffer());

  let opts = WsConnectOptions::new("wss://rpc.example.invalid/ws?api-key=top-secret")
    .with_user_agent("  tidecurl-ws/1.0  ")
    .try_with_bearer_token("bearer-secret")
    .unwrap()
    .try_with_sensitive_header("x-api-key", "header-secret")
    .unwrap();
  let opts_dbg = format!("{opts:?}");
  assert!(!opts_dbg.contains("top-secret"));
  assert!(!opts_dbg.contains("bearer-secret"));
  assert!(!opts_dbg.contains("header-secret"));

  let resolved = opts.resolve().unwrap();
  let resolved_dbg = format!("{resolved:?}");
  assert!(!resolved_dbg.contains("top-secret"));
  assert!(!resolved_dbg.contains("bearer-secret"));
  assert!(!resolved_dbg.contains("header-secret"));

  let headers = resolved.build_handshake_headers();
  assert_eq!(headers.get(USER_AGENT).unwrap(), "tidecurl-ws/1.0");
  assert!(headers.get(AUTHORIZATION).unwrap().is_sensitive());

  // Explicit User-Agent header takes precedence over `user_agent`.
  let overridden = WsConnectOptions::new("ws://127.0.0.1:9000/ws")
    .with_user_agent("fallback-ua")
    .try_with_header("user-agent", "explicit-ua")
    .unwrap()
    .resolve()
    .unwrap();
  assert_eq!(
    overridden
      .build_handshake_headers()
      .get(USER_AGENT)
      .unwrap(),
    "explicit-ua"
  );
}

#[cfg(feature = "tungstenite")]
#[test]
fn tungstenite_connector_roundtrips_frames_headers_and_read_timeout() {
  use std::{net::TcpListener, thread};

  use tungstenite::{
    Message,
    handshake::server::{Request, Response},
  };

  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let addr = listener.local_addr().unwrap();

  let server = thread::spawn(move || {
    let (stream, _) = listener.accept().unwrap();
    let mut ws = tungstenite::accept_hdr(stream, |req: &Request, resp: Response| {
      assert_eq!(
        req.headers().get("authorization").unwrap(),
        "Bearer sync-tok"
      );
      assert_eq!(req.headers().get("x-api-key").unwrap(), "sync-key");
      assert_eq!(req.headers().get("user-agent").unwrap(), "tidecurl-sync-ws");
      Ok(resp)
    })
    .unwrap();

    let first = ws.read().unwrap();
    assert_eq!(first, Message::Text("hello".into()));
    ws.send(Message::Text("world".into())).unwrap();

    let second = ws.read().unwrap();
    assert_eq!(second, Message::Binary(vec![1_u8, 2, 3].into()));
    // Delay briefly so the client's short read timeout fires first, then send binary reply.
    thread::sleep(Duration::from_millis(80));
    ws.send(Message::Binary(vec![4_u8, 5, 6].into())).unwrap();

    let _ = ws.read();
  });

  let options = WsConnectOptions::new(format!("ws://{addr}/stream"))
    .with_connect_timeout(Duration::from_secs(5))
    .with_user_agent("tidecurl-sync-ws")
    .try_with_bearer_token("sync-tok")
    .unwrap()
    .try_with_sensitive_header("x-api-key", "sync-key")
    .unwrap()
    .resolve()
    .unwrap();

  let connector = TungsteniteConnector::new();
  let mut transport = connector.connect(&options).unwrap();

  transport
    .send_frame(WsFrame::Text(String::from("hello")))
    .unwrap();
  let reply = transport.read_frame(Some(Duration::from_secs(2))).unwrap();
  assert_eq!(reply, Some(WsFrame::Text(String::from("world"))));

  transport
    .send_frame(WsFrame::Binary(vec![1, 2, 3]))
    .unwrap();
  let timed_out = transport
    .read_frame(Some(Duration::from_millis(15)))
    .unwrap();
  assert_eq!(timed_out, None);

  let binary = transport.read_frame(Some(Duration::from_secs(2))).unwrap();
  assert_eq!(binary, Some(WsFrame::Binary(vec![4, 5, 6])));

  transport.close().unwrap();
  server.join().unwrap();
}

#[cfg(feature = "tokio-tungstenite")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tokio_tungstenite_connector_roundtrips_frames_and_headers() {
  use futures_util::{SinkExt as _, StreamExt as _};
  use tokio::net::TcpListener;
  use tokio_tungstenite::tungstenite::{
    Message,
    handshake::server::{Request, Response},
  };

  let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let addr = listener.local_addr().unwrap();

  let server = tokio::spawn(async move {
    let (stream, _) = listener.accept().await.unwrap();
    let mut ws = tokio_tungstenite::accept_hdr_async(stream, |req: &Request, resp: Response| {
      assert_eq!(
        req.headers().get("authorization").unwrap(),
        "Bearer async-tok"
      );
      assert_eq!(req.headers().get("x-api-key").unwrap(), "async-key");
      assert_eq!(
        req.headers().get("user-agent").unwrap(),
        "tidecurl-async-ws"
      );
      Ok(resp)
    })
    .await
    .unwrap();

    let first = ws.next().await.unwrap().unwrap();
    assert_eq!(first, Message::Text("ping-text".into()));
    ws.send(Message::Text("pong-text".into())).await.unwrap();

    let second = ws.next().await.unwrap().unwrap();
    assert_eq!(second, Message::Binary(vec![9_u8, 8, 7].into()));
    ws.send(Message::Binary(vec![6_u8, 5, 4].into()))
      .await
      .unwrap();

    let _ = ws.next().await;
  });

  let options = WsConnectOptions::new(format!("ws://{addr}/stream"))
    .with_connect_timeout(Duration::from_secs(5))
    .with_user_agent("tidecurl-async-ws")
    .try_with_bearer_token("async-tok")
    .unwrap()
    .try_with_sensitive_header("x-api-key", "async-key")
    .unwrap()
    .resolve()
    .unwrap();

  let connector = TokioTungsteniteConnector::new();
  let mut transport = connector.connect(&options).await.unwrap();

  transport
    .send_frame(WsFrame::Text(String::from("ping-text")))
    .await
    .unwrap();
  assert_eq!(
    transport.read_frame().await.unwrap(),
    Some(WsFrame::Text(String::from("pong-text")))
  );

  transport
    .send_frame(WsFrame::Binary(vec![9, 8, 7]))
    .await
    .unwrap();
  assert_eq!(
    transport.read_frame().await.unwrap(),
    Some(WsFrame::Binary(vec![6, 5, 4]))
  );

  transport.close().await.unwrap();
  server.await.unwrap();
}

#[test]
fn ws_options_full_builders_accessors_and_errors() {
  use ::http::{HeaderMap, HeaderName, HeaderValue};
  use tidecurl_utils::ValidatedEndpoint;

  assert_eq!(WsTimeoutField::Connect.as_str(), "connectTimeout");
  assert_eq!(WsTimeoutField::Read.as_str(), "readTimeout");
  assert_eq!(format!("{}", WsTimeoutField::Connect), "connectTimeout");
  assert_eq!(format!("{}", WsTimeoutField::Read), "readTimeout");

  let bounds = ReconnectBoundsError::new(Duration::from_secs(5), Duration::from_secs(1));
  assert_eq!(bounds.initial(), Duration::from_secs(5));
  assert_eq!(bounds.max(), Duration::from_secs(1));
  assert!(format!("{bounds}").contains("maxDelay"));

  assert_eq!(ReconnectPolicy::default(), ReconnectPolicy::disabled());
  let exp = ReconnectPolicy::default_exponential();
  assert_eq!(exp.initial_delay(), Some(DEFAULT_RECONNECT_INITIAL_DELAY));
  assert_eq!(exp.max_delay(), Some(DEFAULT_RECONNECT_MAX_DELAY));
  assert_eq!(exp.max_attempts(), None);

  let ep = ValidatedEndpoint::parse_ws("wss://initial.example.invalid/ws").unwrap();
  let from_ep = WsConnectOptions::from_endpoint(ep);
  assert_eq!(from_ep.user_agent(), Some(crate::DEFAULT_USER_AGENT));
  let mut opts = from_ep
    .with_url("ws://127.0.0.1:9001/ws")
    .with_connect_timeout(Duration::from_secs(4))
    .with_read_timeout(Duration::from_secs(2))
    .with_user_agent("ws-ua/1.0")
    .with_reconnect_policy(exp)
    .with_event_buffer(512)
    .with_header(
      HeaderName::from_static("x-keep"),
      HeaderValue::from_static("old"),
    );

  assert_eq!(opts.url(), "ws://127.0.0.1:9001/ws");
  assert_eq!(opts.connect_timeout(), Some(Duration::from_secs(4)));
  assert_eq!(opts.read_timeout(), Some(Duration::from_secs(2)));
  assert_eq!(opts.user_agent(), Some("ws-ua/1.0"));
  assert_eq!(opts.reconnect_policy(), exp);
  assert_eq!(opts.event_buffer(), 512);
  assert_eq!(opts.default_headers().get("x-keep").unwrap(), "old");

  opts.default_headers_mut().insert(
    HeaderName::from_static("x-mut"),
    HeaderValue::from_static("added"),
  );
  assert_eq!(opts.default_headers().get("x-mut").unwrap(), "added");

  let mut merged = HeaderMap::new();
  merged.insert(
    HeaderName::from_static("x-keep"),
    HeaderValue::from_static("new"),
  );
  merged.append(
    HeaderName::from_static("x-multi"),
    HeaderValue::from_static("m1"),
  );
  merged.append(
    HeaderName::from_static("x-multi"),
    HeaderValue::from_static("m2"),
  );

  let opts = opts.with_headers(merged);
  assert_eq!(opts.default_headers().get("x-keep").unwrap(), "new");

  let resolved = opts.resolve().unwrap();
  assert_eq!(resolved.ws_url(), "ws://127.0.0.1:9001/ws");
  assert_eq!(resolved.endpoint().as_str(), "ws://127.0.0.1:9001/ws");
  assert_eq!(resolved.default_headers().get("x-mut").unwrap(), "added");
  assert_eq!(resolved.connect_timeout(), Some(Duration::from_secs(4)));
  assert_eq!(resolved.read_timeout(), Some(Duration::from_secs(2)));
  assert_eq!(resolved.user_agent(), Some("ws-ua/1.0"));
  assert_eq!(resolved.reconnect_policy(), exp);
  assert_eq!(resolved.event_buffer(), 512);

  let cleared = WsConnectOptions::new("ws://127.0.0.1:9001/ws")
    .without_connect_timeout()
    .without_read_timeout()
    .with_user_agent("tmp")
    .without_user_agent();
  assert_eq!(cleared.connect_timeout(), None);
  assert_eq!(cleared.read_timeout(), None);
  assert_eq!(cleared.user_agent(), None);
  let cleared_resolved = cleared.resolve().unwrap();
  assert_eq!(cleared_resolved.user_agent(), None);
  assert!(cleared_resolved.build_handshake_headers().is_empty());

  assert!(
    WsConnectOptions::new("wss://example.invalid/ws")
      .try_with_header("bad name", "v")
      .unwrap_err()
      .is_invalid_header_name()
  );
  assert!(
    WsConnectOptions::new("wss://example.invalid/ws")
      .try_with_header("x-k", "bad\r\nv")
      .unwrap_err()
      .is_invalid_header_value()
  );
  assert!(
    WsConnectOptions::new("wss://example.invalid/ws")
      .try_with_sensitive_header("bad name", "v")
      .unwrap_err()
      .is_invalid_header_name()
  );
  assert!(
    WsConnectOptions::new("wss://example.invalid/ws")
      .try_with_sensitive_header("x-k", "bad\r\nv")
      .unwrap_err()
      .is_invalid_header_value()
  );
  assert!(
    WsConnectOptions::new("wss://example.invalid/ws")
      .try_with_bearer_token("bad\r\ntok")
      .unwrap_err()
      .is_invalid_header_value()
  );
  assert!(
    WsConnectOptions::new("wss://example.invalid/ws")
      .with_user_agent("bad\r\nua")
      .resolve()
      .unwrap_err()
      .is_invalid_header_value()
  );
}

#[cfg(any(feature = "tungstenite", feature = "tokio-tungstenite"))]
#[test]
fn ws_tls_config_and_frame_conversions() {
  use std::sync::Arc;

  use ::http::{HeaderMap, HeaderName, HeaderValue};
  #[cfg(all(not(feature = "tungstenite"), feature = "tokio-tungstenite"))]
  use tokio_tungstenite::tungstenite as ws_crate;
  #[cfg(feature = "tungstenite")]
  use tungstenite as ws_crate;
  use ws_crate::{
    Bytes, Message, Utf8Bytes,
    protocol::{
      CloseFrame,
      frame::{Frame, coding::CloseCode},
    },
  };

  let cfg1 = shared_rustls_config();
  let cfg2 = shared_rustls_config();
  assert!(Arc::ptr_eq(&cfg1, &cfg2));

  assert_eq!(
    super::tls::tungstenite_to_frame(super::tls::frame_to_tungstenite(WsFrame::Text(
      String::from("hi")
    ))),
    (Some(WsFrame::Text(String::from("hi"))), None)
  );
  assert_eq!(
    super::tls::tungstenite_to_frame(super::tls::frame_to_tungstenite(WsFrame::Binary(vec![
      1, 2
    ]))),
    (Some(WsFrame::Binary(vec![1, 2])), None)
  );
  assert_eq!(
    super::tls::tungstenite_to_frame(super::tls::frame_to_tungstenite(WsFrame::Ping(vec![3, 4]))),
    (Some(WsFrame::Ping(vec![3, 4])), None)
  );
  assert_eq!(
    super::tls::tungstenite_to_frame(super::tls::frame_to_tungstenite(WsFrame::Pong(vec![5, 6]))),
    (Some(WsFrame::Pong(vec![5, 6])), None)
  );
  assert_eq!(
    super::tls::tungstenite_to_frame(super::tls::frame_to_tungstenite(WsFrame::Close)),
    (
      Some(WsFrame::Close),
      Some(WsEnd::Frame(WsCloseFrame::new(1005, String::new())))
    )
  );
  assert_eq!(
    super::tls::tungstenite_to_frame(Message::Close(Some(CloseFrame {
      code: CloseCode::Restart,
      reason: Utf8Bytes::from_static("bye"),
    }))),
    (
      Some(WsFrame::Close),
      Some(WsEnd::Frame(WsCloseFrame::new(1012, String::from("bye"))))
    )
  );
  assert_eq!(
    super::tls::tungstenite_to_frame(Message::Frame(Frame::ping(Bytes::from_static(b"raw")))),
    (None, None)
  );

  let mut extra = HeaderMap::new();
  extra.append(
    HeaderName::from_static("x-multi"),
    HeaderValue::from_static("v1"),
  );
  extra.append(
    HeaderName::from_static("x-multi"),
    HeaderValue::from_static("v2"),
  );
  let resolved = WsConnectOptions::new("wss://example.invalid/stream")
    .with_headers(extra)
    .with_user_agent("tidecurl-tls-test")
    .resolve()
    .unwrap();
  let req = super::tls::build_handshake_request(&resolved).unwrap();
  assert_eq!(req.headers().get(USER_AGENT).unwrap(), "tidecurl-tls-test");
  assert_eq!(req.headers().get_all("x-multi").iter().count(), 2);
}

#[cfg(feature = "tungstenite")]
#[test]
fn tungstenite_connector_control_frames_tls_and_error_paths() {
  use std::{
    io::{Read as _, Write as _},
    net::TcpListener,
    thread,
  };

  use tungstenite::Message;

  // 1. Connect without connect_timeout, exchange Ping/Pong/Close, and read after peer close.
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let addr = listener.local_addr().unwrap();
  let server = thread::spawn(move || {
    let (stream, _) = listener.accept().unwrap();
    let mut ws = tungstenite::accept(stream).unwrap();

    ws.send(Message::Pong(vec![9_u8].into())).unwrap();
    assert_eq!(ws.read().unwrap(), Message::Pong(vec![5_u8, 6].into()));
    ws.send(Message::Ping(vec![7_u8, 8].into())).unwrap();
    loop {
      match ws.read().unwrap() {
        Message::Ping(payload) => {
          assert_eq!(payload.as_ref(), &[1_u8, 2]);
          break;
        }
        Message::Pong(_) => {}
        other => panic!("unexpected server frame: {other:?}"),
      }
    }
    ws.flush().unwrap();
    ws.close(None).unwrap();
    while ws.read().is_ok() {}
  });

  let opts = WsConnectOptions::new(format!("ws://{addr}/ctrl"))
    .without_connect_timeout()
    .resolve()
    .unwrap();
  let connector = TungsteniteConnector::default();
  let mut transport = connector.connect(&opts).unwrap();

  assert_eq!(
    transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
    Some(WsFrame::Pong(vec![9]))
  );
  transport.send_frame(WsFrame::Pong(vec![5, 6])).unwrap();
  assert_eq!(
    transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
    Some(WsFrame::Ping(vec![7, 8]))
  );
  transport.send_frame(WsFrame::Ping(vec![1, 2])).unwrap();

  let mut saw_close = false;
  for _ in 0..4 {
    match transport.read_frame(Some(Duration::from_secs(2))).unwrap() {
      Some(WsFrame::Close) => {
        saw_close = true;
        break;
      }
      Some(WsFrame::Pong(_)) => {}
      other => panic!("unexpected client frame before close: {other:?}"),
    }
  }
  assert!(saw_close);
  transport.close().unwrap();
  // Subsequent read after close yields `Ok(Some(WsFrame::Close))`.
  assert_eq!(
    transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
    Some(WsFrame::Close)
  );
  // Closing an already-closed connection succeeds cleanly.
  transport.close().unwrap();
  server.join().unwrap();

  // 2. Protocol error from malformed RFC 6455 reserved control frame.
  let proto_listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let proto_addr = proto_listener.local_addr().unwrap();
  let proto_server = thread::spawn(move || {
    let (stream, _) = proto_listener.accept().unwrap();
    let ws = tungstenite::accept(stream).unwrap();
    let mut raw = ws.into_inner();
    raw.write_all(&[0x8B, 0x00]).unwrap();
    raw.flush().unwrap();
  });
  let proto_opts = WsConnectOptions::new(format!("ws://{proto_addr}/proto"))
    .resolve()
    .unwrap();
  let mut proto_transport = connector.connect(&proto_opts).unwrap();
  assert!(
    proto_transport
      .read_frame(Some(Duration::from_secs(2)))
      .is_err()
  );
  proto_server.join().unwrap();

  // 3. TCP connection refused error path.
  let closed_listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let closed_addr = closed_listener.local_addr().unwrap();
  drop(closed_listener);
  let refused_opts = WsConnectOptions::new(format!("ws://{closed_addr}/closed"))
    .with_connect_timeout(Duration::from_secs(2))
    .resolve()
    .unwrap();
  assert!(connector.connect(&refused_opts).is_err());

  // 4. Plain HTTP rejection + `wss://` TLS connector branches (default & custom config).
  let reject_listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let reject_addr = reject_listener.local_addr().unwrap();
  let reject_server = thread::spawn(move || {
    for _ in 0..3 {
      let (mut stream, _) = reject_listener.accept().unwrap();
      let mut buf = [0_u8; 512];
      let _ = stream.read(&mut buf);
      let _ = stream
        .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
      let _ = stream.flush();
    }
  });

  let plain_reject_opts = WsConnectOptions::new(format!("ws://{reject_addr}/reject"))
    .resolve()
    .unwrap();
  assert!(connector.connect(&plain_reject_opts).is_err());

  let tls_opts = WsConnectOptions::new(format!("wss://{reject_addr}/tls"))
    .resolve()
    .unwrap();
  assert!(connector.connect(&tls_opts).is_err());

  let custom_tls_connector = TungsteniteConnector::with_tls_config(shared_rustls_config());
  assert!(custom_tls_connector.connect(&tls_opts).is_err());
  reject_server.join().unwrap();
}

#[cfg(feature = "tokio-tungstenite")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tokio_tungstenite_connector_control_frames_timeout_tls_and_error_paths() {
  use futures_util::{SinkExt as _, StreamExt as _};
  use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpListener,
    sync::oneshot,
  };
  use tokio_tungstenite::tungstenite::Message;

  // 1. Connect without connect_timeout, exchange Ping/Pong/Close, and read after EOF.
  let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let addr = listener.local_addr().unwrap();
  let server = tokio::spawn(async move {
    let (stream, _) = listener.accept().await.unwrap();
    let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();

    ws.send(Message::Pong(vec![9_u8].into())).await.unwrap();
    assert_eq!(
      ws.next().await.unwrap().unwrap(),
      Message::Pong(vec![5_u8, 6].into())
    );
    ws.send(Message::Ping(vec![7_u8, 8].into())).await.unwrap();
    loop {
      match ws.next().await.unwrap().unwrap() {
        Message::Ping(payload) => {
          assert_eq!(payload.as_ref(), &[1_u8, 2]);
          break;
        }
        Message::Pong(_) => {}
        other => panic!("unexpected server frame: {other:?}"),
      }
    }
    ws.flush().await.unwrap();
    ws.close(None).await.unwrap();
    while let Some(Ok(_)) = ws.next().await {}
  });

  let opts = WsConnectOptions::new(format!("ws://{addr}/ctrl"))
    .without_connect_timeout()
    .resolve()
    .unwrap();
  let connector = TokioTungsteniteConnector::default();
  let mut transport = connector.connect(&opts).await.unwrap();

  assert_eq!(
    transport.read_frame().await.unwrap(),
    Some(WsFrame::Pong(vec![9]))
  );
  transport
    .send_frame(WsFrame::Pong(vec![5, 6]))
    .await
    .unwrap();
  assert_eq!(
    transport.read_frame().await.unwrap(),
    Some(WsFrame::Ping(vec![7, 8]))
  );
  transport
    .send_frame(WsFrame::Ping(vec![1, 2]))
    .await
    .unwrap();

  let mut saw_close = false;
  for _ in 0..4 {
    match transport.read_frame().await.unwrap() {
      Some(WsFrame::Close) => {
        saw_close = true;
        break;
      }
      Some(WsFrame::Pong(_)) => {}
      other => panic!("unexpected client frame before close: {other:?}"),
    }
  }
  assert!(saw_close);
  // Closing while in `ClosedByPeer` surfaces `Protocol(SendAfterClosing)`.
  assert!(transport.close().await.is_err());
  // Reading drives the auto-queued Close reply and observes stream termination.
  assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
  // Closing an already-terminated stream succeeds cleanly.
  transport.close().await.unwrap();
  server.await.unwrap();

  // 2. Protocol error from malformed RFC 6455 reserved control frame.
  let proto_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let proto_addr = proto_listener.local_addr().unwrap();
  let proto_server = tokio::spawn(async move {
    let (stream, _) = proto_listener.accept().await.unwrap();
    let ws = tokio_tungstenite::accept_async(stream).await.unwrap();
    let mut raw = ws.into_inner();
    raw.write_all(&[0x8B, 0x00]).await.unwrap();
    raw.flush().await.unwrap();
  });
  let proto_opts = WsConnectOptions::new(format!("ws://{proto_addr}/proto"))
    .resolve()
    .unwrap();
  let mut proto_transport = connector.connect(&proto_opts).await.unwrap();
  assert!(proto_transport.read_frame().await.is_err());
  proto_server.await.unwrap();

  // 3. Handshake timeout path (`connect_timeout` expires before server responds).
  let slow_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let slow_addr = slow_listener.local_addr().unwrap();
  let (release_tx, release_rx) = oneshot::channel::<()>();
  let slow_server = tokio::spawn(async move {
    let (_stream, _) = slow_listener.accept().await.unwrap();
    let _ = release_rx.await;
  });
  let timeout_opts = WsConnectOptions::new(format!("ws://{slow_addr}/slow"))
    .with_connect_timeout(Duration::from_millis(50))
    .resolve()
    .unwrap();
  let timeout_err = connector.connect(&timeout_opts).await.unwrap_err();
  assert!(matches!(
    timeout_err,
    tokio_tungstenite::tungstenite::Error::Io(ref io_err)
      if io_err.kind() == std::io::ErrorKind::TimedOut
  ));
  let _ = release_tx.send(());
  slow_server.await.unwrap();

  // 4. `wss://` TLS connector branches (default & custom config).
  let tls_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let tls_addr = tls_listener.local_addr().unwrap();
  let tls_server = tokio::spawn(async move {
    for _ in 0..2 {
      let (mut stream, _) = tls_listener.accept().await.unwrap();
      let mut buf = [0_u8; 512];
      let _ = stream.read(&mut buf).await;
      let _ = stream
        .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .await;
      let _ = stream.flush().await;
    }
  });
  let tls_opts = WsConnectOptions::new(format!("wss://{tls_addr}/tls"))
    .resolve()
    .unwrap();
  assert!(connector.connect(&tls_opts).await.is_err());

  let custom_tls = TokioTungsteniteConnector::with_tls_config(shared_rustls_config());
  assert!(custom_tls.connect(&tls_opts).await.is_err());
  tls_server.await.unwrap();
}

#[cfg(feature = "tungstenite")]
#[test]
fn tungstenite_connector_user_agent_wire_behavior() {
  use std::{net::TcpListener, sync::mpsc, thread};

  use ::http::HeaderValue;
  use tungstenite::handshake::server::{Request, Response};

  let capture_user_agents = |build_opts: fn(String) -> WsConnectOptions| -> Vec<String> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let (tx, rx) = mpsc::channel();
      let mut ws = tungstenite::accept_hdr(stream, move |req: &Request, resp: Response| {
        let uas: Vec<String> = req
          .headers()
          .get_all(USER_AGENT)
          .iter()
          .map(|v| v.to_str().unwrap().to_owned())
          .collect();
        tx.send(uas).unwrap();
        Ok(resp)
      })
      .unwrap();
      let _ = ws.read();
      rx.recv().unwrap()
    });

    let opts = build_opts(format!("ws://{addr}/ua"))
      .with_connect_timeout(Duration::from_secs(5))
      .resolve()
      .unwrap();
    let connector = TungsteniteConnector::new();
    let mut transport = connector.connect(&opts).unwrap();
    let _ = transport.close();
    drop(transport);
    server.join().unwrap()
  };

  // 1. Default (`WsConnectOptions::new`) sends `DEFAULT_USER_AGENT` once.
  assert_eq!(
    capture_user_agents(WsConnectOptions::new),
    [crate::DEFAULT_USER_AGENT]
  );

  // 2. Caller `with_user_agent(...)` arrives once.
  assert_eq!(
    capture_user_agents(|url| WsConnectOptions::new(url).with_user_agent("caller-ws-sync/1.0")),
    ["caller-ws-sync/1.0"]
  );

  // 3. Default header `User-Agent` wins over `DEFAULT_USER_AGENT` and explicit `with_user_agent`,
  //    and arrives once.
  assert_eq!(
    capture_user_agents(|url| {
      WsConnectOptions::new(url).with_header(USER_AGENT, HeaderValue::from_static("hdr-ws-sync/1"))
    }),
    ["hdr-ws-sync/1"]
  );
  assert_eq!(
    capture_user_agents(|url| {
      WsConnectOptions::new(url)
        .with_user_agent("ignored-ws-ua/1")
        .with_header(USER_AGENT, HeaderValue::from_static("hdr-ws-sync/1"))
    }),
    ["hdr-ws-sync/1"]
  );

  // 4. `without_user_agent()` sends no `User-Agent` header on the wire.
  let without = capture_user_agents(|url| WsConnectOptions::new(url).without_user_agent());
  assert!(without.is_empty(), "got {without:?}");
}

#[cfg(feature = "tokio-tungstenite")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tokio_tungstenite_connector_user_agent_wire_behavior() {
  use ::http::HeaderValue;
  use futures_util::StreamExt as _;
  use tokio::{net::TcpListener, sync::oneshot};
  use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

  async fn capture_user_agents(build_opts: fn(String) -> WsConnectOptions) -> Vec<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let (tx, rx) = oneshot::channel();
      let mut ws =
        tokio_tungstenite::accept_hdr_async(stream, move |req: &Request, resp: Response| {
          let uas: Vec<String> = req
            .headers()
            .get_all(USER_AGENT)
            .iter()
            .map(|v| v.to_str().unwrap().to_owned())
            .collect();
          tx.send(uas).unwrap();
          Ok(resp)
        })
        .await
        .unwrap();
      let _ = ws.next().await;
      rx.await.unwrap()
    });

    let opts = build_opts(format!("ws://{addr}/ua"))
      .with_connect_timeout(Duration::from_secs(5))
      .resolve()
      .unwrap();
    let connector = TokioTungsteniteConnector::new();
    let mut transport = connector.connect(&opts).await.unwrap();
    let _ = transport.close().await;
    drop(transport);
    server.await.unwrap()
  }

  // 1. Default (`WsConnectOptions::new`) sends `DEFAULT_USER_AGENT` once.
  assert_eq!(
    capture_user_agents(WsConnectOptions::new).await,
    [crate::DEFAULT_USER_AGENT]
  );

  // 2. Caller `with_user_agent(...)` arrives once.
  assert_eq!(
    capture_user_agents(|url| WsConnectOptions::new(url).with_user_agent("caller-ws-async/1.0"))
      .await,
    ["caller-ws-async/1.0"]
  );

  // 3. Default header `User-Agent` wins over `DEFAULT_USER_AGENT` and explicit `with_user_agent`,
  //    and arrives once.
  assert_eq!(
    capture_user_agents(|url| {
      WsConnectOptions::new(url).with_header(USER_AGENT, HeaderValue::from_static("hdr-ws-async/1"))
    })
    .await,
    ["hdr-ws-async/1"]
  );
  assert_eq!(
    capture_user_agents(|url| {
      WsConnectOptions::new(url)
        .with_user_agent("ignored-ws-ua/1")
        .with_header(USER_AGENT, HeaderValue::from_static("hdr-ws-async/1"))
    })
    .await,
    ["hdr-ws-async/1"]
  );

  // 4. `without_user_agent()` sends no `User-Agent` header on the wire.
  let without = capture_user_agents(|url| WsConnectOptions::new(url).without_user_agent()).await;
  assert!(without.is_empty(), "got {without:?}");
}

#[test]
fn ws_close_frame_end_and_trait_defaults() {
  struct MinimalSync;
  impl SyncWsTransport for MinimalSync {
    type Error = ();

    fn send_frame(&mut self, _frame: WsFrame) -> Result<(), Self::Error> {
      Ok(())
    }

    fn read_frame(&mut self, _timeout: Option<Duration>) -> Result<Option<WsFrame>, Self::Error> {
      Ok(None)
    }

    fn close(&mut self) -> Result<(), Self::Error> {
      Ok(())
    }
  }

  struct MinimalAsync;
  impl AsyncWsTransport for MinimalAsync {
    type Error = ();

    fn send_frame(&mut self, _frame: WsFrame) -> BoxWsFuture<'_, Result<(), Self::Error>> {
      Box::pin(async { Ok(()) })
    }

    fn read_frame(&mut self) -> BoxWsFuture<'_, Result<Option<WsFrame>, Self::Error>> {
      Box::pin(async { Ok(None) })
    }

    fn close(&mut self) -> BoxWsFuture<'_, Result<(), Self::Error>> {
      Box::pin(async { Ok(()) })
    }
  }

  let sync_transport = MinimalSync;
  assert!(sync_transport.handshake().is_none());
  assert!(sync_transport.end().is_none());

  let async_transport = MinimalAsync;
  assert!(async_transport.handshake().is_none());
  assert!(async_transport.end().is_none());

  let frame = WsCloseFrame::new(1012, String::from("server shutting down"));
  assert_eq!(frame.code(), 1012);
  assert_eq!(frame.reason(), "server shutting down");

  let end = WsEnd::Frame(frame.clone());
  assert!(end.is_frame());
  assert!(!end.is_eof());
  assert_eq!(end.unwrap_frame_ref(), &frame);
  assert_eq!(end.clone().try_unwrap_frame(), Ok(frame.clone()));
  assert_eq!(end.unwrap_frame(), frame);

  let eof = WsEnd::Eof;
  assert!(eof.is_eof());
  assert!(!eof.is_frame());
  assert_eq!(eof.clone().try_unwrap_frame(), Err(WsEnd::Eof));
}

#[cfg(feature = "tungstenite")]
mod tungstenite_ws {
  use std::{
    io::Write as _,
    net::{SocketAddr, TcpListener},
    thread,
  };

  use ::http::{HeaderName, HeaderValue, StatusCode, Version, header::SET_COOKIE};
  use tungstenite::{
    Message, Utf8Bytes,
    error::ProtocolError,
    handshake::server::{Request, Response},
    protocol::{CloseFrame, frame::coding::CloseCode},
  };

  use super::*;

  fn connect_to(addr: SocketAddr) -> TungsteniteTransport {
    let opts = WsConnectOptions::new(format!("ws://{addr}/ws"))
      .with_connect_timeout(Duration::from_secs(5))
      .resolve()
      .unwrap();
    TungsteniteConnector::new().connect(&opts).unwrap()
  }

  #[test]
  fn a_close_frame_has_its_code_and_reason() {
    // 1012 with reason
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let mut ws = tungstenite::accept(stream).unwrap();
      ws.close(Some(CloseFrame {
        code: CloseCode::Restart,
        reason: Utf8Bytes::from_static("server shutting down"),
      }))
      .unwrap();
      while ws.read().is_ok() {}
    });

    let mut transport = connect_to(addr);
    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    let end = transport.end().expect("peer close frame must record end");
    assert!(end.is_frame());
    let frame = end.unwrap_frame_ref();
    assert_eq!(frame.code(), 1012);
    assert_eq!(frame.reason(), "server shutting down");
    assert_eq!(
      end,
      &WsEnd::Frame(WsCloseFrame::new(
        1012,
        String::from("server shutting down")
      ))
    );
    drop(transport);
    server.join().unwrap();

    // 1000 without a reason
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let mut ws = tungstenite::accept(stream).unwrap();
      ws.close(Some(CloseFrame {
        code: CloseCode::Normal,
        reason: Utf8Bytes::from_static(""),
      }))
      .unwrap();
      while ws.read().is_ok() {}
    });

    let mut transport = connect_to(addr);
    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    let end = transport.end().expect("peer close frame must record end");
    let frame = end.unwrap_frame_ref();
    assert_eq!(frame.code(), 1000);
    assert_eq!(frame.reason(), "");
    assert_eq!(end, &WsEnd::Frame(WsCloseFrame::new(1000, String::new())));
    drop(transport);
    server.join().unwrap();
  }

  #[test]
  fn a_close_frame_without_a_code_is_1005() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let mut ws = tungstenite::accept(stream).unwrap();
      ws.close(None).unwrap();
      while ws.read().is_ok() {}
    });

    let mut transport = connect_to(addr);
    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    let end = transport.end().expect("empty close frame must record end");
    let frame = end.unwrap_frame_ref();
    assert_eq!(frame.code(), 1005);
    assert_eq!(frame.reason(), "");
    assert_eq!(end, &WsEnd::Frame(WsCloseFrame::new(1005, String::new())));
    drop(transport);
    server.join().unwrap();
  }

  #[test]
  fn a_cut_stream_is_eof() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let mut ws = tungstenite::accept(stream).unwrap();
      ws.send(Message::Text("before-cut".into())).unwrap();
      drop(ws);
    });

    let mut transport = connect_to(addr);
    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Text(String::from("before-cut")))
    );
    assert_eq!(transport.end(), None);

    let err = transport
      .read_frame(Some(Duration::from_secs(2)))
      .unwrap_err();
    assert!(
      matches!(
        err,
        tungstenite::Error::Protocol(ProtocolError::ResetWithoutClosingHandshake)
      ),
      "expected ResetWithoutClosingHandshake, got {err:?}"
    );
    assert_eq!(transport.end(), Some(&WsEnd::Eof));
    assert!(transport.end().unwrap().is_eof());
    drop(transport);
    server.join().unwrap();

    // Non-EOF protocol errors must leave `end` unset.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let ws = tungstenite::accept(stream).unwrap();
      let mut raw = ws.into_inner();
      raw.write_all(&[0x8B, 0x00]).unwrap();
      raw.flush().unwrap();
    });

    let mut transport = connect_to(addr);
    let err = transport
      .read_frame(Some(Duration::from_secs(2)))
      .unwrap_err();
    assert!(
      !matches!(
        err,
        tungstenite::Error::Protocol(ProtocolError::ResetWithoutClosingHandshake)
      ),
      "expected non-EOF protocol error, got {err:?}"
    );
    assert_eq!(transport.end(), None);
    drop(transport);
    server.join().unwrap();
  }

  #[test]
  fn the_frame_wins_over_the_end_of_the_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let mut ws = tungstenite::accept(stream).unwrap();
      ws.close(Some(CloseFrame {
        code: CloseCode::Restart,
        reason: Utf8Bytes::from_static("deploying"),
      }))
      .unwrap();
      while ws.read().is_ok() {}
    });

    let expected = WsEnd::Frame(WsCloseFrame::new(1012, String::from("deploying")));
    let mut transport = connect_to(addr);

    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    assert_eq!(transport.end(), Some(&expected));

    // Subsequent reads observe `ConnectionClosed` and `AlreadyClosed`, which must not overwrite
    // the peer close frame with `Eof`.
    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    assert_eq!(transport.end(), Some(&expected));

    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    assert_eq!(transport.end(), Some(&expected));

    drop(transport);
    server.join().unwrap();
  }

  #[test]
  fn while_it_lives_there_is_no_end() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let mut ws = tungstenite::accept(stream).unwrap();
      let first = ws.read().unwrap();
      assert_eq!(first, Message::Text("hello".into()));
      ws.send(Message::Text("world".into())).unwrap();

      let close = ws.read().unwrap();
      assert!(matches!(close, Message::Close(_)));
      let _ = ws.read();
    });

    let mut transport = connect_to(addr);
    assert_eq!(transport.end(), None);

    transport
      .send_frame(WsFrame::Text(String::from("hello")))
      .unwrap();
    assert_eq!(transport.end(), None);

    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Text(String::from("world")))
    );
    assert_eq!(transport.end(), None);

    assert_eq!(
      transport
        .read_frame(Some(Duration::from_millis(15)))
        .unwrap(),
      None
    );
    assert_eq!(transport.end(), None);

    // Our own `close()` must not set `end`; only reading the peer's close reply does.
    transport.close().unwrap();
    assert_eq!(transport.end(), None);

    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    assert_eq!(
      transport.end(),
      Some(&WsEnd::Frame(WsCloseFrame::new(1005, String::new())))
    );

    drop(transport);
    server.join().unwrap();
  }

  #[test]
  fn the_handshake_keeps_status_and_headers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let mut ws = tungstenite::accept_hdr(stream, |_: &Request, mut resp: Response| {
        resp.headers_mut().insert(
          HeaderName::from_static("x-test"),
          HeaderValue::from_static("1"),
        );
        Ok(resp)
      })
      .unwrap();
      let _ = ws.read();
    });

    let transport = connect_to(addr);
    let handshake = transport.handshake().expect("handshake must be stored");
    assert_eq!(handshake.status(), StatusCode::SWITCHING_PROTOCOLS);
    assert_eq!(handshake.status().as_u16(), 101);
    assert_eq!(handshake.version(), Version::HTTP_11);
    assert_eq!(handshake.headers().get("x-test").unwrap(), "1");
    assert!(handshake.headers().contains_key("sec-websocket-accept"));
    drop(transport);
    server.join().unwrap();
  }

  #[test]
  fn debug_shows_no_header() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let mut ws = tungstenite::accept_hdr(stream, |_: &Request, mut resp: Response| {
        resp
          .headers_mut()
          .insert(SET_COOKIE, HeaderValue::from_static("secret=1"));
        resp.headers_mut().insert(
          HeaderName::from_static("x-custom-hdr"),
          HeaderValue::from_static("hidden-val"),
        );
        Ok(resp)
      })
      .unwrap();
      let _ = ws.read();
    });

    let transport = connect_to(addr);
    let handshake = transport.handshake().expect("handshake must be stored");
    assert_eq!(handshake.headers().get(SET_COOKIE).unwrap(), "secret=1");
    let header_count = handshake.headers().len();

    let dbg = format!("{transport:?}");
    assert!(!dbg.contains("secret"), "Debug leaked cookie value: {dbg}");
    assert!(
      !dbg.to_ascii_lowercase().contains("set-cookie"),
      "Debug leaked set-cookie header name: {dbg}"
    );
    assert!(
      !dbg.contains("hidden-val"),
      "Debug leaked non-cookie header value: {dbg}"
    );
    assert!(
      !dbg.to_ascii_lowercase().contains("x-custom-hdr"),
      "Debug leaked non-cookie header name: {dbg}"
    );
    assert!(
      dbg.contains("101"),
      "Debug should print handshake status: {dbg}"
    );
    assert!(
      dbg.contains(&format!("handshake_headers_len: {header_count}")),
      "Debug should print handshake header count: {dbg}"
    );

    drop(transport);
    server.join().unwrap();
  }

  #[test]
  fn read_frame_is_as_before() {
    // 1. Peer close frame: returns `Ok(Some(WsFrame::Close))` on close and after stream end.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let mut ws = tungstenite::accept(stream).unwrap();
      ws.close(Some(CloseFrame {
        code: CloseCode::Restart,
        reason: Utf8Bytes::from_static("going away"),
      }))
      .unwrap();
      while ws.read().is_ok() {}
    });

    let mut transport = connect_to(addr);
    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    drop(transport);
    server.join().unwrap();

    // 2. Cut stream: returns `ResetWithoutClosingHandshake`, then `Ok(Some(WsFrame::Close))`.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let ws = tungstenite::accept(stream).unwrap();
      drop(ws);
    });

    let mut transport = connect_to(addr);
    assert!(matches!(
      transport.read_frame(Some(Duration::from_secs(2))),
      Err(tungstenite::Error::Protocol(
        ProtocolError::ResetWithoutClosingHandshake
      ))
    ));
    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    drop(transport);
    server.join().unwrap();

    // 3. Our own close: `close()` returns `Ok(())`, subsequent reads return `Ok(Some(WsFrame::Close))`,
    //    and a second `close()` returns `Ok(())`.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
      let (stream, _) = listener.accept().unwrap();
      let mut ws = tungstenite::accept(stream).unwrap();
      let _ = ws.read();
      let _ = ws.read();
    });

    let mut transport = connect_to(addr);
    assert!(transport.close().is_ok());
    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    assert_eq!(
      transport.read_frame(Some(Duration::from_secs(2))).unwrap(),
      Some(WsFrame::Close)
    );
    assert!(transport.close().is_ok());
    drop(transport);
    server.join().unwrap();
  }
}

#[cfg(feature = "tokio-tungstenite")]
mod tokio_tungstenite_ws {
  use std::net::SocketAddr;

  use ::http::{HeaderName, HeaderValue, StatusCode, Version, header::SET_COOKIE};
  use futures_util::{SinkExt as _, StreamExt as _};
  use tokio::{io::AsyncWriteExt as _, net::TcpListener};
  use tokio_tungstenite::tungstenite::{
    self, Message, Utf8Bytes,
    error::ProtocolError,
    handshake::server::{Request, Response},
    protocol::{CloseFrame, frame::coding::CloseCode},
  };

  use super::*;

  async fn connect_to(addr: SocketAddr) -> TokioTungsteniteTransport {
    let opts = WsConnectOptions::new(format!("ws://{addr}/ws"))
      .with_connect_timeout(Duration::from_secs(5))
      .resolve()
      .unwrap();
    TokioTungsteniteConnector::new()
      .connect(&opts)
      .await
      .unwrap()
  }

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn a_close_frame_has_its_code_and_reason() {
    // 1012 with reason
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
      ws.close(Some(CloseFrame {
        code: CloseCode::Restart,
        reason: Utf8Bytes::from_static("server shutting down"),
      }))
      .await
      .unwrap();
      while let Some(Ok(_)) = ws.next().await {}
    });

    let mut transport = connect_to(addr).await;
    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    let end = transport.end().expect("peer close frame must record end");
    assert!(end.is_frame());
    let frame = end.unwrap_frame_ref();
    assert_eq!(frame.code(), 1012);
    assert_eq!(frame.reason(), "server shutting down");
    assert_eq!(
      end,
      &WsEnd::Frame(WsCloseFrame::new(
        1012,
        String::from("server shutting down")
      ))
    );
    drop(transport);
    server.await.unwrap();

    // 1000 without a reason
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
      ws.close(Some(CloseFrame {
        code: CloseCode::Normal,
        reason: Utf8Bytes::from_static(""),
      }))
      .await
      .unwrap();
      while let Some(Ok(_)) = ws.next().await {}
    });

    let mut transport = connect_to(addr).await;
    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    let end = transport.end().expect("peer close frame must record end");
    let frame = end.unwrap_frame_ref();
    assert_eq!(frame.code(), 1000);
    assert_eq!(frame.reason(), "");
    assert_eq!(end, &WsEnd::Frame(WsCloseFrame::new(1000, String::new())));
    drop(transport);
    server.await.unwrap();
  }

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn a_close_frame_without_a_code_is_1005() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
      ws.close(None).await.unwrap();
      while let Some(Ok(_)) = ws.next().await {}
    });

    let mut transport = connect_to(addr).await;
    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    let end = transport.end().expect("empty close frame must record end");
    let frame = end.unwrap_frame_ref();
    assert_eq!(frame.code(), 1005);
    assert_eq!(frame.reason(), "");
    assert_eq!(end, &WsEnd::Frame(WsCloseFrame::new(1005, String::new())));
    drop(transport);
    server.await.unwrap();
  }

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn a_cut_stream_is_eof() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
      ws.send(Message::Text("before-cut".into())).await.unwrap();
      drop(ws);
    });

    let mut transport = connect_to(addr).await;
    assert_eq!(
      transport.read_frame().await.unwrap(),
      Some(WsFrame::Text(String::from("before-cut")))
    );
    assert_eq!(transport.end(), None);

    let err = transport.read_frame().await.unwrap_err();
    assert!(
      matches!(
        err,
        tungstenite::Error::Protocol(ProtocolError::ResetWithoutClosingHandshake)
      ),
      "expected ResetWithoutClosingHandshake, got {err:?}"
    );
    assert_eq!(transport.end(), Some(&WsEnd::Eof));
    assert!(transport.end().unwrap().is_eof());
    drop(transport);
    server.await.unwrap();

    // Non-EOF protocol errors must leave `end` unset.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let ws = tokio_tungstenite::accept_async(stream).await.unwrap();
      let mut raw = ws.into_inner();
      raw.write_all(&[0x8B, 0x00]).await.unwrap();
      raw.flush().await.unwrap();
    });

    let mut transport = connect_to(addr).await;
    let err = transport.read_frame().await.unwrap_err();
    assert!(
      !matches!(
        err,
        tungstenite::Error::Protocol(ProtocolError::ResetWithoutClosingHandshake)
      ),
      "expected non-EOF protocol error, got {err:?}"
    );
    assert_eq!(transport.end(), None);
    drop(transport);
    server.await.unwrap();
  }

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn the_frame_wins_over_the_end_of_the_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
      ws.close(Some(CloseFrame {
        code: CloseCode::Restart,
        reason: Utf8Bytes::from_static("deploying"),
      }))
      .await
      .unwrap();
      while let Some(Ok(_)) = ws.next().await {}
    });

    let expected = WsEnd::Frame(WsCloseFrame::new(1012, String::from("deploying")));
    let mut transport = connect_to(addr).await;

    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    assert_eq!(transport.end(), Some(&expected));

    // Subsequent reads observe stream termination (`None`), which must not overwrite the peer
    // close frame with `Eof`.
    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    assert_eq!(transport.end(), Some(&expected));

    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    assert_eq!(transport.end(), Some(&expected));

    drop(transport);
    server.await.unwrap();
  }

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn while_it_lives_there_is_no_end() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
      let first = ws.next().await.unwrap().unwrap();
      assert_eq!(first, Message::Text("hello".into()));
      ws.send(Message::Text("world".into())).await.unwrap();

      let close = ws.next().await.unwrap().unwrap();
      assert!(matches!(close, Message::Close(_)));
      let _ = ws.next().await;
    });

    let mut transport = connect_to(addr).await;
    assert_eq!(transport.end(), None);

    transport
      .send_frame(WsFrame::Text(String::from("hello")))
      .await
      .unwrap();
    assert_eq!(transport.end(), None);

    assert_eq!(
      transport.read_frame().await.unwrap(),
      Some(WsFrame::Text(String::from("world")))
    );
    assert_eq!(transport.end(), None);

    // Our own `close()` must not set `end`; only reading the peer's close reply does.
    transport.close().await.unwrap();
    assert_eq!(transport.end(), None);

    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    assert_eq!(
      transport.end(),
      Some(&WsEnd::Frame(WsCloseFrame::new(1005, String::new())))
    );

    drop(transport);
    server.await.unwrap();
  }

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn the_handshake_keeps_status_and_headers() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let mut ws =
        tokio_tungstenite::accept_hdr_async(stream, |_: &Request, mut resp: Response| {
          resp.headers_mut().insert(
            HeaderName::from_static("x-test"),
            HeaderValue::from_static("1"),
          );
          Ok(resp)
        })
        .await
        .unwrap();
      let _ = ws.next().await;
    });

    let transport = connect_to(addr).await;
    let handshake = transport.handshake().expect("handshake must be stored");
    assert_eq!(handshake.status(), StatusCode::SWITCHING_PROTOCOLS);
    assert_eq!(handshake.status().as_u16(), 101);
    assert_eq!(handshake.version(), Version::HTTP_11);
    assert_eq!(handshake.headers().get("x-test").unwrap(), "1");
    assert!(handshake.headers().contains_key("sec-websocket-accept"));
    drop(transport);
    server.await.unwrap();
  }

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn debug_shows_no_header() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let mut ws =
        tokio_tungstenite::accept_hdr_async(stream, |_: &Request, mut resp: Response| {
          resp
            .headers_mut()
            .insert(SET_COOKIE, HeaderValue::from_static("secret=1"));
          resp.headers_mut().insert(
            HeaderName::from_static("x-custom-hdr"),
            HeaderValue::from_static("hidden-val"),
          );
          Ok(resp)
        })
        .await
        .unwrap();
      let _ = ws.next().await;
    });

    let transport = connect_to(addr).await;
    let handshake = transport.handshake().expect("handshake must be stored");
    assert_eq!(handshake.headers().get(SET_COOKIE).unwrap(), "secret=1");
    let header_count = handshake.headers().len();

    let dbg = format!("{transport:?}");
    assert!(!dbg.contains("secret"), "Debug leaked cookie value: {dbg}");
    assert!(
      !dbg.to_ascii_lowercase().contains("set-cookie"),
      "Debug leaked set-cookie header name: {dbg}"
    );
    assert!(
      !dbg.contains("hidden-val"),
      "Debug leaked non-cookie header value: {dbg}"
    );
    assert!(
      !dbg.to_ascii_lowercase().contains("x-custom-hdr"),
      "Debug leaked non-cookie header name: {dbg}"
    );
    assert!(
      dbg.contains("101"),
      "Debug should print handshake status: {dbg}"
    );
    assert!(
      dbg.contains(&format!("handshake_headers_len: {header_count}")),
      "Debug should print handshake header count: {dbg}"
    );

    drop(transport);
    server.await.unwrap();
  }

  #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
  async fn read_frame_is_as_before() {
    // 1. Peer close frame: returns `Ok(Some(WsFrame::Close))` on close and after stream end.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
      ws.close(Some(CloseFrame {
        code: CloseCode::Restart,
        reason: Utf8Bytes::from_static("going away"),
      }))
      .await
      .unwrap();
      while let Some(Ok(_)) = ws.next().await {}
    });

    let mut transport = connect_to(addr).await;
    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    drop(transport);
    server.await.unwrap();

    // 2. Cut stream: returns `ResetWithoutClosingHandshake`, then `Ok(Some(WsFrame::Close))`.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let ws = tokio_tungstenite::accept_async(stream).await.unwrap();
      drop(ws);
    });

    let mut transport = connect_to(addr).await;
    assert!(matches!(
      transport.read_frame().await,
      Err(tungstenite::Error::Protocol(
        ProtocolError::ResetWithoutClosingHandshake
      ))
    ));
    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    drop(transport);
    server.await.unwrap();

    // 3. Our own close: `close()` returns `Ok(())`, subsequent reads return `Ok(Some(WsFrame::Close))`,
    //    and a second `close()` returns `Ok(())`.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
      let (stream, _) = listener.accept().await.unwrap();
      let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
      let _ = ws.next().await;
      let _ = ws.next().await;
    });

    let mut transport = connect_to(addr).await;
    assert!(transport.close().await.is_ok());
    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    assert_eq!(transport.read_frame().await.unwrap(), Some(WsFrame::Close));
    assert!(transport.close().await.is_ok());
    drop(transport);
    server.await.unwrap();
  }
}
