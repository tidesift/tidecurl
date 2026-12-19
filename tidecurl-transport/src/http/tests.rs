use core::time::Duration;

use ::http::{
  HeaderMap, HeaderName, HeaderValue, StatusCode, Version,
  header::{AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER},
};
use tidecurl_utils::{CONTENT_TYPE_JSON, EncodedBody, HttpMethod};

use super::*;

#[test]
fn http_options_validates_timeouts_headers_and_user_agent() {
  let err = HttpClientOptions::new()
    .with_timeout(Duration::ZERO)
    .resolve()
    .unwrap_err();
  assert!(matches!(
    err,
    HttpOptionsError::ZeroTimeout(TimeoutField::Request)
  ));

  let err = HttpClientOptions::new()
    .with_connect_timeout(Duration::ZERO)
    .resolve()
    .unwrap_err();
  assert!(matches!(
    err,
    HttpOptionsError::ZeroTimeout(TimeoutField::Connect)
  ));

  let err = HttpClientOptions::new()
    .with_user_agent("   ")
    .resolve()
    .unwrap_err();
  assert!(err.is_empty_user_agent());

  let err = HttpClientOptions::new()
    .with_user_agent("bad\r\nheader")
    .resolve()
    .unwrap_err();
  assert!(err.is_invalid_header_value());

  let resolved = HttpClientOptions::new()
    .with_timeout(Duration::from_secs(5))
    .with_connect_timeout(Duration::from_secs(2))
    .with_user_agent("  tidecurl-test/1.0  ")
    .try_with_header("x-custom", "one")
    .unwrap()
    .try_with_bearer_token("secret-token")
    .unwrap()
    .resolve()
    .unwrap();

  assert_eq!(resolved.timeout(), Some(Duration::from_secs(5)));
  assert_eq!(resolved.connect_timeout(), Some(Duration::from_secs(2)));
  assert_eq!(resolved.user_agent(), Some("tidecurl-test/1.0"));
  assert!(
    resolved
      .default_headers()
      .get(AUTHORIZATION)
      .unwrap()
      .is_sensitive()
  );
  assert_eq!(resolved.default_headers().get("x-custom").unwrap(), "one");
}

#[test]
fn default_headers_do_not_override_per_request_headers() {
  let mut defaults = HeaderMap::new();
  defaults.insert(
    HeaderName::from_static("x-a"),
    HeaderValue::from_static("default-a"),
  );
  defaults.insert(
    HeaderName::from_static("x-b"),
    HeaderValue::from_static("default-b"),
  );

  let mut target = HeaderMap::new();
  target.insert(
    HeaderName::from_static("x-a"),
    HeaderValue::from_static("override-a"),
  );

  apply_default_headers(&defaults, &mut target);

  assert_eq!(target.get("x-a").unwrap(), "override-a");
  assert_eq!(target.get("x-b").unwrap(), "default-b");
}

#[test]
fn raw_http_request_and_response_helpers_work() {
  let req = RawHttpRequest::post(
    "https://example.invalid/v1/order",
    EncodedBody::Json(b"{\"ok\":true}".to_vec()),
  )
  .try_with_sensitive_header("x-api-key", "super-secret")
  .unwrap();

  assert_eq!(req.method(), HttpMethod::Post);
  assert_eq!(req.content_type(), Some(CONTENT_TYPE_JSON));
  assert_eq!(req.body_bytes(), b"{\"ok\":true}");
  assert!(req.headers().get("x-api-key").unwrap().is_sensitive());
  let debug_str = format!("{req:?}");
  assert!(!debug_str.contains("super-secret"));

  let mut headers = HeaderMap::new();
  headers.insert(RETRY_AFTER, HeaderValue::from_static("42"));
  headers.insert(CONTENT_TYPE, HeaderValue::from_static(CONTENT_TYPE_JSON));
  let resp = RawHttpResponse::new(
    StatusCode::TOO_MANY_REQUESTS,
    Version::HTTP_11,
    headers,
    b"{\"error\":\"rate_limited\"}".to_vec(),
  );
  assert_eq!(resp.status_code(), 429);
  assert_eq!(resp.retry_after(), Some(Duration::from_secs(42)));
  assert_eq!(resp.retry_after_secs(), Some(42));
  assert_eq!(resp.header_str(&CONTENT_TYPE), Some(CONTENT_TYPE_JSON));
  assert_eq!(resp.into_body(), b"{\"error\":\"rate_limited\"}");
}

#[cfg(any(feature = "ureq", feature = "reqwest"))]
fn spawn_single_response_http_server(
  status_line: &'static str,
  extra_headers: &'static str,
  body: &'static str,
) -> (std::net::SocketAddr, std::thread::JoinHandle<String>) {
  use std::{
    io::{Read as _, Write as _},
    net::TcpListener,
    thread,
  };

  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let addr = listener.local_addr().unwrap();
  let handle = thread::spawn(move || {
    let (mut stream, _) = listener.accept().unwrap();
    stream
      .set_read_timeout(Some(Duration::from_secs(5)))
      .unwrap();

    let mut raw = Vec::new();
    let mut chunk = [0_u8; 1024];
    let mut header_end = None;
    let mut content_len = 0_usize;
    loop {
      let n = stream.read(&mut chunk).unwrap();
      if n == 0 {
        break;
      }
      raw.extend_from_slice(&chunk[..n]);
      if header_end.is_none()
        && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
      {
        let end = pos + 4;
        header_end = Some(end);
        let head = String::from_utf8_lossy(&raw[..end]);
        for line in head.lines() {
          if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("content-length")
          {
            content_len = v.trim().parse().unwrap_or(0);
          }
        }
      }
      if let Some(end) = header_end
        && raw.len() >= end + content_len
      {
        break;
      }
    }

    let response = format!(
      "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nConnection: close\r\n{extra_headers}\r\n{body}",
      body.len()
    );
    stream.write_all(response.as_bytes()).unwrap();
    stream.flush().unwrap();
    String::from_utf8_lossy(&raw).into_owned()
  });

  (addr, handle)
}

#[cfg(feature = "ureq")]
#[test]
fn ureq_transport_handles_get_post_headers_and_non_2xx_statuses() {
  let (addr, server) = spawn_single_response_http_server(
    "429 Too Many Requests",
    "Retry-After: 7\r\nContent-Type: application/json\r\n",
    r#"{"code":429}"#,
  );
  let options = HttpClientOptions::new()
    .with_timeout(Duration::from_secs(5))
    .with_user_agent("tidecurl-ureq-test")
    .try_with_header("x-default", "from-default")
    .unwrap();
  let transport = UreqTransport::from_options(&options).unwrap();

  let req = RawHttpRequest::post(
    format!("http://{addr}/v1/test?a=1"),
    EncodedBody::Json(br#"{"hello":"world"}"#.to_vec()),
  )
  .try_with_header("x-req", "from-req")
  .unwrap();

  let resp = transport.send(req).unwrap();
  let received = server.join().unwrap();

  assert_eq!(resp.status_code(), 429);
  assert_eq!(resp.retry_after_secs(), Some(7));
  assert_eq!(resp.body(), br#"{"code":429}"#);

  let lower = received.to_ascii_lowercase();
  assert!(received.starts_with("POST /v1/test?a=1 HTTP/1.1\r\n"));
  assert!(lower.contains("x-default: from-default"));
  assert!(lower.contains("x-req: from-req"));
  assert!(lower.contains("user-agent: tidecurl-ureq-test"));
  assert!(lower.contains("content-type: application/json"));
  assert!(received.ends_with(r#"{"hello":"world"}"#));

  // Verify GET sends no body.
  let (get_addr, get_server) = spawn_single_response_http_server("200 OK", "", r#"{"ok":true}"#);
  let get_resp = transport
    .send(RawHttpRequest::get(format!("http://{get_addr}/v1/ping")))
    .unwrap();
  let get_raw = get_server.join().unwrap();
  assert_eq!(get_resp.status_code(), 200);
  assert_eq!(get_resp.body(), br#"{"ok":true}"#);
  assert!(get_raw.starts_with("GET /v1/ping HTTP/1.1\r\n"));
}

#[cfg(feature = "reqwest")]
#[tokio::test]
async fn reqwest_transport_handles_get_post_headers_and_non_2xx_statuses() {
  let (addr, server) = spawn_single_response_http_server(
    "429 Too Many Requests",
    "Retry-After: 9\r\nContent-Type: application/json\r\n",
    r#"{"code":429}"#,
  );
  let options = HttpClientOptions::new()
    .with_timeout(Duration::from_secs(5))
    .with_user_agent("tidecurl-reqwest-test")
    .try_with_header("x-default", "from-default")
    .unwrap();
  let transport = ReqwestTransport::from_options(&options).unwrap();

  let req = RawHttpRequest::post(
    format!("http://{addr}/v1/async?k=v"),
    EncodedBody::Json(br#"{"async":true}"#.to_vec()),
  )
  .try_with_header("x-req", "from-req")
  .unwrap();

  let resp = transport.send(req).await.unwrap();
  let received = server.join().unwrap();

  assert_eq!(resp.status_code(), 429);
  assert_eq!(resp.retry_after_secs(), Some(9));
  assert_eq!(resp.body(), br#"{"code":429}"#);
  assert!(resp.remote_addr().is_some());

  let lower = received.to_ascii_lowercase();
  assert!(received.starts_with("POST /v1/async?k=v HTTP/1.1\r\n"));
  assert!(lower.contains("x-default: from-default"));
  assert!(lower.contains("x-req: from-req"));
  assert!(lower.contains("user-agent: tidecurl-reqwest-test"));
  assert!(lower.contains("content-type: application/json"));
  assert!(received.ends_with(r#"{"async":true}"#));

  // Verify GET works cleanly without attaching a body.
  let (get_addr, get_server) = spawn_single_response_http_server("200 OK", "", r#"{"pong":1}"#);
  let get_resp = transport
    .send(RawHttpRequest::get(format!("http://{get_addr}/v1/ping")))
    .await
    .unwrap();
  let get_raw = get_server.join().unwrap();
  assert_eq!(get_resp.status_code(), 200);
  assert_eq!(get_resp.body(), br#"{"pong":1}"#);
  assert!(get_raw.starts_with("GET /v1/ping HTTP/1.1\r\n"));
}
