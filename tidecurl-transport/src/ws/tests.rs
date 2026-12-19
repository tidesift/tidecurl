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
