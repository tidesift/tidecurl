#![forbid(unsafe_code)]
#![cfg(not(miri))]

use std::alloc::{Global, System};

use tidecurl_transport::{
  HttpClientOptions, RawHttpRequest, RawHttpResponse, WsConnectOptions, WsFrame,
  http_types::{HeaderMap, StatusCode, Version},
};
use tidecurl_utils::EncodedBody;

const LONG_URL: &str =
  "https://api.custom-allocator-transport-isolation.example.com/v1/orders/batch?venue=test";
const LONG_WS_URL: &str =
  "wss://stream.custom-allocator-transport-isolation.example.com/v1/feed?channel=l2book";
const LONG_UA: &str =
  "tidecurl-transport-custom-allocator-user-agent-exceeding-inline-capacity/1.0";
const LONG_BODY: &[u8] =
  br#"{"symbol":"BTC-USD","side":"buy","price":"100000.50","size":"2.5","note":"allocator-isolation-test"}"#;

#[test]
fn raw_http_request_and_response_allocate_exclusively_in_caller_allocator() {
  let global = allocation_counter::measure(|| {
    let req = RawHttpRequest::post_in(LONG_URL, EncodedBody::json_in(LONG_BODY, Global), Global);
    let _ = req.clone().into_parts_utf8();

    let resp = RawHttpResponse::from_bytes_in(
      StatusCode::TOO_MANY_REQUESTS,
      Version::HTTP_11,
      HeaderMap::new(),
      LONG_BODY,
      Global,
    );
    let failed = resp
      .decode_with(|r| Err::<(), _>(r.status_code()))
      .unwrap_err();
    let _ = failed.into_parts();
  });
  assert!(global.count_total > 0, "control must allocate on Global");

  let isolated = allocation_counter::measure(|| {
    let req = RawHttpRequest::post_in(LONG_URL, EncodedBody::json_in(LONG_BODY, &System), &System);
    let (_method, url, _headers, body) = req.clone().into_parts_utf8();
    assert_eq!(url.as_str(), LONG_URL);
    assert_eq!(body.as_bytes(), LONG_BODY);

    let resp = RawHttpResponse::from_bytes_in(
      StatusCode::TOO_MANY_REQUESTS,
      Version::HTTP_11,
      HeaderMap::new(),
      LONG_BODY,
      &System,
    );
    let failed = resp
      .decode_with(|r| Err::<(), _>(r.status_code()))
      .unwrap_err();
    let (status, recovered) = failed.into_parts();
    assert_eq!(status, 429);
    assert_eq!(recovered.body(), LONG_BODY);
  });
  assert_eq!(
    isolated.count_total, 0,
    "RawHttpRequest, RawHttpResponse, and FailedResponse over &System must not allocate on Global"
  );
}

#[test]
fn options_and_ws_frames_allocate_exclusively_in_caller_allocator() {
  let global = allocation_counter::measure(|| {
    let http_opts = HttpClientOptions::new_in(Global).with_user_agent(LONG_UA);
    let _ = http_opts.clone();

    let ws_opts = WsConnectOptions::new_in(LONG_WS_URL, Global).without_user_agent();
    let _ = ws_opts.resolve().unwrap();

    let text = WsFrame::text_in(LONG_UA, Global);
    let bin = WsFrame::binary_in(LONG_BODY, Global);
    let ping = WsFrame::ping_in(LONG_BODY, Global);
    let pong = WsFrame::pong_in(LONG_BODY, Global);
    let _ = (text.clone(), bin.clone(), ping.clone(), pong.clone());
  });
  assert!(global.count_total > 0, "control must allocate on Global");

  let isolated = allocation_counter::measure(|| {
    // Empty HeaderMap allocates zero bytes; `user_agent` lives in `&System`.
    let http_opts = HttpClientOptions::new_in(&System).with_user_agent(LONG_UA);
    assert_eq!(http_opts.clone().user_agent(), Some(LONG_UA));

    // Resolving a WebSocket endpoint without headers or User-Agent allocates solely in `&System`.
    let ws_opts = WsConnectOptions::new_in(LONG_WS_URL, &System).without_user_agent();
    let resolved = ws_opts.resolve().unwrap();
    assert_eq!(resolved.ws_url(), LONG_WS_URL);

    let text = WsFrame::text_in(LONG_UA, &System);
    let bin = WsFrame::binary_in(LONG_BODY, &System);
    let ping = WsFrame::ping_in(LONG_BODY, &System);
    let pong = WsFrame::pong_in(LONG_BODY, &System);
    assert_eq!(text.clone().unwrap_text().as_str(), LONG_UA);
    assert_eq!(bin.clone().unwrap_binary().as_slice(), LONG_BODY);
    assert_eq!(ping.clone().unwrap_ping().as_slice(), LONG_BODY);
    assert_eq!(pong.clone().unwrap_pong().as_slice(), LONG_BODY);
  });
  assert_eq!(
    isolated.count_total, 0,
    "HttpClientOptions, WsConnectOptions::resolve, and all WsFrame payload variants over &System must not allocate on Global"
  );
}
