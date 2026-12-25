use core::time::Duration;

use ::http::{
  HeaderMap, HeaderName, HeaderValue, StatusCode, Version,
  header::{AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER},
};
use tidecurl_utils::{CONTENT_TYPE_JSON, EncodedBody, HttpMethod};

use super::*;

#[test]
fn http_options_validates_timeouts_headers_and_user_agent() {
  let default_new = HttpClientOptions::new();
  let default_trait = HttpClientOptions::default();
  assert_eq!(default_new, default_trait);
  assert_eq!(default_new.user_agent(), Some(crate::DEFAULT_USER_AGENT));
  assert_eq!(
    default_new.resolve().unwrap().user_agent(),
    Some(crate::DEFAULT_USER_AGENT)
  );
  assert_eq!(
    crate::DEFAULT_USER_AGENT,
    concat!("tidecurl/", env!("CARGO_PKG_VERSION"))
  );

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
    .with_user_agent("")
    .resolve()
    .unwrap_err();
  assert!(err.is_empty_user_agent());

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
fn wire_user_agent_headers(raw_request: &str) -> Vec<&str> {
  let head = raw_request
    .split_once("\r\n\r\n")
    .map_or(raw_request, |(h, _)| h);
  head
    .split("\r\n")
    .skip(1)
    .filter_map(|line| {
      let (name, value) = line.split_once(':')?;
      name
        .trim()
        .eq_ignore_ascii_case("user-agent")
        .then_some(value.trim())
    })
    .collect()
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

#[test]
fn http_method_conversion_and_raw_message_accessors() {
  use core::net::{IpAddr, Ipv4Addr, SocketAddr};

  use ::http::Method;
  use tidecurl_utils::http::{CONTENT_TYPE_FORM_URLENCODED, CONTENT_TYPE_TEXT_PLAIN};

  assert_eq!(to_http_method(HttpMethod::Get), Method::GET);
  assert_eq!(to_http_method(HttpMethod::Post), Method::POST);
  assert_eq!(to_http_method(HttpMethod::Put), Method::PUT);
  assert_eq!(to_http_method(HttpMethod::Delete), Method::DELETE);
  assert_eq!(to_http_method(HttpMethod::Patch), Method::PATCH);
  assert_eq!(to_http_method(HttpMethod::Head), Method::HEAD);
  assert_eq!(to_http_method(HttpMethod::Options), Method::OPTIONS);

  let mut extra = HeaderMap::new();
  extra.append(
    HeaderName::from_static("x-multi"),
    HeaderValue::from_static("v1"),
  );
  extra.append(
    HeaderName::from_static("x-multi"),
    HeaderValue::from_static("v2"),
  );
  extra.insert(
    HeaderName::from_static("x-replace"),
    HeaderValue::from_static("new"),
  );

  let mut put_req = RawHttpRequest::put(
    "https://example.invalid/v1/put",
    EncodedBody::Text(b"hello".to_vec()),
  )
  .with_header(
    HeaderName::from_static("x-replace"),
    HeaderValue::from_static("old"),
  )
  .with_headers(extra);
  assert_eq!(put_req.method(), HttpMethod::Put);
  assert_eq!(put_req.url(), "https://example.invalid/v1/put");
  assert_eq!(put_req.body(), &EncodedBody::Text(b"hello".to_vec()));
  assert_eq!(put_req.content_type(), Some(CONTENT_TYPE_TEXT_PLAIN));
  assert_eq!(put_req.headers().get("x-replace").unwrap(), "new");
  let multi: Vec<&str> = put_req
    .headers()
    .get_all("x-multi")
    .iter()
    .map(|v| v.to_str().unwrap())
    .collect();
  assert_eq!(multi, vec!["v1", "v2"]);

  put_req.headers_mut().insert(
    HeaderName::from_static("x-mut"),
    HeaderValue::from_static("added"),
  );
  assert_eq!(put_req.headers().get("x-mut").unwrap(), "added");

  let del_req = RawHttpRequest::delete("https://example.invalid/v1/item/1");
  assert_eq!(del_req.method(), HttpMethod::Delete);
  assert_eq!(del_req.body(), &EncodedBody::Empty);

  let patch_req = RawHttpRequest::patch(
    "https://example.invalid/v1/item/1",
    EncodedBody::FormUrlEncoded(b"a=1".to_vec()),
  );
  assert_eq!(patch_req.method(), HttpMethod::Patch);
  assert_eq!(patch_req.content_type(), Some(CONTENT_TYPE_FORM_URLENCODED));

  assert!(
    RawHttpRequest::get("https://example.invalid")
      .try_with_header("bad header", "val")
      .unwrap_err()
      .is_invalid_header_name()
  );
  assert!(
    RawHttpRequest::get("https://example.invalid")
      .try_with_header("x-ok", "bad\r\nval")
      .unwrap_err()
      .is_invalid_header_value()
  );
  assert!(
    RawHttpRequest::get("https://example.invalid")
      .try_with_sensitive_header("bad header", "secret")
      .unwrap_err()
      .is_invalid_header_name()
  );
  assert!(
    RawHttpRequest::get("https://example.invalid")
      .try_with_sensitive_header("x-secret", "bad\r\nsecret")
      .unwrap_err()
      .is_invalid_header_value()
  );

  let mut resp_headers = HeaderMap::new();
  resp_headers.insert(
    HeaderName::from_static("x-bin"),
    HeaderValue::from_bytes(&[0xff]).unwrap(),
  );
  let peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8443);
  let resp = RawHttpResponse::new(
    StatusCode::CREATED,
    Version::HTTP_2,
    resp_headers,
    b"ok".to_vec(),
  )
  .with_remote_addr(Some(peer));

  assert_eq!(resp.status(), StatusCode::CREATED);
  assert_eq!(resp.status_code(), 201);
  assert_eq!(resp.version(), Version::HTTP_2);
  assert_eq!(resp.headers().len(), 1);
  assert_eq!(resp.remote_addr(), Some(peer));
  assert_eq!(resp.header_str(&HeaderName::from_static("x-bin")), None);
  assert_eq!(resp.retry_after(), None);
  assert_eq!(resp.retry_after_secs(), None);
}

#[test]
fn http_options_builders_accessors_redaction_and_defaults() {
  assert_eq!(TimeoutField::Request.as_str(), "timeout");
  assert_eq!(TimeoutField::Connect.as_str(), "connectTimeout");
  assert_eq!(format!("{}", TimeoutField::Request), "timeout");
  assert_eq!(format!("{}", TimeoutField::Connect), "connectTimeout");

  let mut opts = HttpClientOptions::new()
    .with_timeout(Duration::from_secs(10))
    .with_connect_timeout(Duration::from_secs(3))
    .with_user_agent("ua/1.0")
    .with_header(
      HeaderName::from_static("x-keep"),
      HeaderValue::from_static("initial"),
    );

  assert_eq!(opts.timeout(), Some(Duration::from_secs(10)));
  assert_eq!(opts.connect_timeout(), Some(Duration::from_secs(3)));
  assert_eq!(opts.user_agent(), Some("ua/1.0"));
  assert_eq!(opts.default_headers().get("x-keep").unwrap(), "initial");

  opts.default_headers_mut().insert(
    HeaderName::from_static("x-mut"),
    HeaderValue::from_static("val"),
  );
  assert_eq!(opts.default_headers().get("x-mut").unwrap(), "val");

  let mut merged = HeaderMap::new();
  merged.insert(
    HeaderName::from_static("x-keep"),
    HeaderValue::from_static("replaced"),
  );
  merged.append(
    HeaderName::from_static("x-multi"),
    HeaderValue::from_static("a"),
  );
  merged.append(
    HeaderName::from_static("x-multi"),
    HeaderValue::from_static("b"),
  );

  let opts = opts
    .with_headers(merged)
    .try_with_sensitive_header("x-api-key", "very-secret-http-key")
    .unwrap()
    .without_timeout()
    .without_connect_timeout()
    .without_user_agent();

  assert_eq!(opts.timeout(), None);
  assert_eq!(opts.connect_timeout(), None);
  assert_eq!(opts.user_agent(), None);
  assert_eq!(opts.default_headers().get("x-keep").unwrap(), "replaced");
  assert!(
    opts
      .default_headers()
      .get("x-api-key")
      .unwrap()
      .is_sensitive()
  );
  assert!(!format!("{opts:?}").contains("very-secret-http-key"));

  assert!(
    HttpClientOptions::new()
      .try_with_header("bad name", "v")
      .unwrap_err()
      .is_invalid_header_name()
  );
  assert!(
    HttpClientOptions::new()
      .try_with_header("x-k", "bad\r\nv")
      .unwrap_err()
      .is_invalid_header_value()
  );
  assert!(
    HttpClientOptions::new()
      .try_with_sensitive_header("bad name", "v")
      .unwrap_err()
      .is_invalid_header_name()
  );
  assert!(
    HttpClientOptions::new()
      .try_with_sensitive_header("x-k", "bad\r\nv")
      .unwrap_err()
      .is_invalid_header_value()
  );
  assert!(
    HttpClientOptions::new()
      .try_with_bearer_token("bad\r\ntoken")
      .unwrap_err()
      .is_invalid_header_value()
  );

  let resolved = opts.resolve().unwrap();
  assert_eq!(resolved.user_agent(), None);
  assert_eq!(resolved.timeout(), None);
  assert_eq!(resolved.connect_timeout(), None);

  let mut target = HeaderMap::new();
  target.insert(
    HeaderName::from_static("x-keep"),
    HeaderValue::from_static("request-wins"),
  );
  resolved.apply_default_headers(&mut target);
  assert_eq!(target.get("x-keep").unwrap(), "request-wins");
  assert_eq!(target.get("x-mut").unwrap(), "val");
  let multi: Vec<&str> = target
    .get_all("x-multi")
    .iter()
    .map(|v| v.to_str().unwrap())
    .collect();
  assert_eq!(multi, vec!["a", "b"]);
}

#[cfg(feature = "ureq")]
#[test]
fn ureq_transport_constructors_accessors_and_edge_cases() {
  use ::http::header::USER_AGENT;

  let default_transport = UreqTransport::default();
  assert!(default_transport.default_headers().is_none());
  let _ = default_transport.agent();

  let custom_agent_transport = UreqTransport::with_agent(ureq::Agent::new_with_defaults());
  assert!(custom_agent_transport.default_headers().is_none());

  let bad_opts = HttpClientOptions::new().with_timeout(Duration::ZERO);
  assert!(UreqTransport::from_options(&bad_opts).is_err());
  assert!(
    UreqTransport::from_options_with_agent(ureq::Agent::new_with_defaults(), &bad_opts).is_err()
  );

  // Explicit user-agent default header must not be overwritten by `with_user_agent`.
  let opts = HttpClientOptions::new()
    .with_connect_timeout(Duration::from_secs(3))
    .with_user_agent("fallback-ua")
    .try_with_header("user-agent", "explicit-ua")
    .unwrap();
  let with_agent =
    UreqTransport::from_options_with_agent(ureq::Agent::new_with_defaults(), &opts).unwrap();
  assert_eq!(
    with_agent
      .default_headers()
      .unwrap()
      .get(USER_AGENT)
      .unwrap(),
    "explicit-ua"
  );

  // Default options populate `DEFAULT_USER_AGENT` in default headers.
  let with_default_ua = UreqTransport::from_options(&HttpClientOptions::new()).unwrap();
  assert_eq!(
    with_default_ua
      .default_headers()
      .unwrap()
      .get(USER_AGENT)
      .unwrap(),
    crate::DEFAULT_USER_AGENT
  );

  // Explicit `without_user_agent()` with no other headers yields `default_headers() == None`.
  let bare = UreqTransport::from_options(&HttpClientOptions::new().without_user_agent()).unwrap();
  assert!(bare.default_headers().is_none());

  // Non-UTF-8 `User-Agent` default header falls back to `AutoHeaderValue::None` on agent config
  // without panicking.
  let non_utf8 = UreqTransport::from_options(
    &HttpClientOptions::new().with_header(USER_AGENT, HeaderValue::from_bytes(&[0xff]).unwrap()),
  )
  .unwrap();
  assert!(non_utf8.default_headers().is_some());

  // Invalid URI returns an HTTP error without panicking.
  assert!(
    default_transport
      .send(RawHttpRequest::get("http://bad host/"))
      .is_err()
  );

  // Explicit per-request Content-Type overrides implicit EncodedBody content type.
  let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
  let req = RawHttpRequest::put(
    format!("http://{addr}/v1/raw"),
    EncodedBody::Text(b"hello".to_vec()),
  )
  .try_with_header("content-type", "application/custom")
  .unwrap();
  let resp = default_transport.send(req).unwrap();
  let raw = server.join().unwrap();
  assert_eq!(resp.status_code(), 200);
  assert!(
    raw
      .to_ascii_lowercase()
      .contains("content-type: application/custom")
  );
  assert!(raw.ends_with("hello"));
}

#[cfg(feature = "reqwest")]
#[tokio::test]
async fn reqwest_transport_constructors_accessors_and_edge_cases() {
  use ::http::header::USER_AGENT;

  let default_transport = ReqwestTransport::default();
  assert!(default_transport.default_headers().is_none());
  let _ = default_transport.client();

  let custom_client_transport = ReqwestTransport::with_client(reqwest::Client::new());
  assert!(custom_client_transport.default_headers().is_none());

  let bad_opts = HttpClientOptions::new().with_timeout(Duration::ZERO);
  assert!(ReqwestTransport::from_options(&bad_opts).is_err());
  assert!(ReqwestTransport::from_options_with_client(reqwest::Client::new(), &bad_opts).is_err());

  let opts = HttpClientOptions::new()
    .with_connect_timeout(Duration::from_secs(3))
    .with_user_agent("fallback-ua")
    .try_with_header("user-agent", "explicit-ua")
    .unwrap();
  let with_client =
    ReqwestTransport::from_options_with_client(reqwest::Client::new(), &opts).unwrap();
  assert_eq!(
    with_client
      .default_headers()
      .unwrap()
      .get(USER_AGENT)
      .unwrap(),
    "explicit-ua"
  );

  let with_default_ua = ReqwestTransport::from_options(
    &HttpClientOptions::new().with_connect_timeout(Duration::from_secs(3)),
  )
  .unwrap();
  assert_eq!(
    with_default_ua
      .default_headers()
      .unwrap()
      .get(USER_AGENT)
      .unwrap(),
    crate::DEFAULT_USER_AGENT
  );

  let bare = ReqwestTransport::from_options(
    &HttpClientOptions::new()
      .with_connect_timeout(Duration::from_secs(3))
      .without_user_agent(),
  )
  .unwrap();
  assert!(bare.default_headers().is_none());

  // Send a headerless GET with `default_headers == None` so both `default_headers` and
  // `headers.is_empty()` false branches are exercised.
  let (get_addr, get_server) = spawn_single_response_http_server("200 OK", "", "ok");
  let get_resp = default_transport
    .send(RawHttpRequest::get(format!("http://{get_addr}/v1/bare")))
    .await
    .unwrap();
  let _ = get_server.join().unwrap();
  assert_eq!(get_resp.status_code(), 200);
  assert_eq!(get_resp.body(), b"ok");

  // Send non-JSON body with explicit Content-Type override.
  let (put_addr, put_server) = spawn_single_response_http_server("200 OK", "", "done");
  let put_req = RawHttpRequest::patch(
    format!("http://{put_addr}/v1/form"),
    EncodedBody::FormUrlEncoded(b"k=v".to_vec()),
  )
  .try_with_header("content-type", "application/custom")
  .unwrap();
  let put_resp = bare.send(put_req).await.unwrap();
  let raw = put_server.join().unwrap();
  assert_eq!(put_resp.status_code(), 200);
  assert!(
    raw
      .to_ascii_lowercase()
      .contains("content-type: application/custom")
  );
  assert!(raw.ends_with("k=v"));
}

#[cfg(feature = "ureq")]
#[test]
fn ureq_transport_user_agent_wire_behavior() {
  use ::http::header::USER_AGENT;

  let send_ok = |transport: &UreqTransport, req: RawHttpRequest| {
    let resp = transport.send(req).unwrap();
    assert_eq!(resp.status_code(), 200);
  };

  // 1. Default options (`HttpClientOptions::new()`) and `UreqTransport::new()` send
  //    `DEFAULT_USER_AGENT` once.
  for transport in [
    UreqTransport::from_options(&HttpClientOptions::new()).unwrap(),
    UreqTransport::new(),
  ] {
    let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
    send_ok(&transport, RawHttpRequest::get(format!("http://{addr}/ua")));
    let raw = server.join().unwrap();
    assert_eq!(wire_user_agent_headers(&raw), [crate::DEFAULT_USER_AGENT]);
  }

  // 2. Caller `with_user_agent(...)` arrives once.
  let caller =
    UreqTransport::from_options(&HttpClientOptions::new().with_user_agent("caller-ureq/1.0"))
      .unwrap();
  let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
  send_ok(&caller, RawHttpRequest::get(format!("http://{addr}/ua")));
  let raw = server.join().unwrap();
  assert_eq!(wire_user_agent_headers(&raw), ["caller-ureq/1.0"]);

  // 3. Default header `User-Agent` wins over `DEFAULT_USER_AGENT` and explicit `with_user_agent`,
  //    and arrives once.
  for opts in [
    HttpClientOptions::new().with_header(USER_AGENT, HeaderValue::from_static("default-hdr-ua/1")),
    HttpClientOptions::new()
      .with_user_agent("ignored-opt-ua/1")
      .with_header(USER_AGENT, HeaderValue::from_static("default-hdr-ua/1")),
  ] {
    let transport = UreqTransport::from_options(&opts).unwrap();
    let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
    send_ok(&transport, RawHttpRequest::get(format!("http://{addr}/ua")));
    let raw = server.join().unwrap();
    assert_eq!(wire_user_agent_headers(&raw), ["default-hdr-ua/1"]);
  }

  // 4. Per-request `User-Agent` wins over default header and option, and arrives once.
  let default_hdr_transport = UreqTransport::from_options(
    &HttpClientOptions::new()
      .with_user_agent("opt-ua/1")
      .with_header(USER_AGENT, HeaderValue::from_static("default-hdr-ua/1")),
  )
  .unwrap();
  let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
  send_ok(
    &default_hdr_transport,
    RawHttpRequest::get(format!("http://{addr}/ua"))
      .with_header(USER_AGENT, HeaderValue::from_static("request-ua/1")),
  );
  let raw = server.join().unwrap();
  assert_eq!(wire_user_agent_headers(&raw), ["request-ua/1"]);

  // 5. `without_user_agent()` sends no `User-Agent` header on the wire (both owned agent and
  //    caller-supplied default agent, GET and POST).
  let suppressed =
    UreqTransport::from_options(&HttpClientOptions::new().without_user_agent()).unwrap();
  let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
  send_ok(
    &suppressed,
    RawHttpRequest::get(format!("http://{addr}/ua")),
  );
  let raw = server.join().unwrap();
  assert!(wire_user_agent_headers(&raw).is_empty(), "got {raw:?}");

  let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
  send_ok(
    &suppressed,
    RawHttpRequest::post(
      format!("http://{addr}/ua"),
      EncodedBody::Text(b"hi".to_vec()),
    ),
  );
  let raw = server.join().unwrap();
  assert!(wire_user_agent_headers(&raw).is_empty(), "got {raw:?}");

  let suppressed_with_agent = UreqTransport::from_options_with_agent(
    ureq::Agent::new_with_defaults(),
    &HttpClientOptions::new().without_user_agent(),
  )
  .unwrap();
  let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
  send_ok(
    &suppressed_with_agent,
    RawHttpRequest::get(format!("http://{addr}/ua")),
  );
  let raw = server.join().unwrap();
  assert!(wire_user_agent_headers(&raw).is_empty(), "got {raw:?}");
}

#[cfg(feature = "reqwest")]
#[tokio::test]
async fn reqwest_transport_user_agent_wire_behavior() {
  use ::http::header::USER_AGENT;

  // 1. Default options (`HttpClientOptions::new()`) and `ReqwestTransport::new()` send
  //    `DEFAULT_USER_AGENT` once.
  for transport in [
    ReqwestTransport::from_options(&HttpClientOptions::new()).unwrap(),
    ReqwestTransport::new(),
  ] {
    let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
    let resp = transport
      .send(RawHttpRequest::get(format!("http://{addr}/ua")))
      .await
      .unwrap();
    assert_eq!(resp.status_code(), 200);
    let raw = server.join().unwrap();
    assert_eq!(wire_user_agent_headers(&raw), [crate::DEFAULT_USER_AGENT]);
  }

  // 2. Caller `with_user_agent(...)` arrives once.
  let caller =
    ReqwestTransport::from_options(&HttpClientOptions::new().with_user_agent("caller-reqwest/1.0"))
      .unwrap();
  let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
  let resp = caller
    .send(RawHttpRequest::get(format!("http://{addr}/ua")))
    .await
    .unwrap();
  assert_eq!(resp.status_code(), 200);
  let raw = server.join().unwrap();
  assert_eq!(wire_user_agent_headers(&raw), ["caller-reqwest/1.0"]);

  // 3. Default header `User-Agent` wins over `DEFAULT_USER_AGENT` and explicit `with_user_agent`,
  //    and arrives once.
  for opts in [
    HttpClientOptions::new().with_header(USER_AGENT, HeaderValue::from_static("default-hdr-ua/1")),
    HttpClientOptions::new()
      .with_user_agent("ignored-opt-ua/1")
      .with_header(USER_AGENT, HeaderValue::from_static("default-hdr-ua/1")),
  ] {
    let transport = ReqwestTransport::from_options(&opts).unwrap();
    let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
    let resp = transport
      .send(RawHttpRequest::get(format!("http://{addr}/ua")))
      .await
      .unwrap();
    assert_eq!(resp.status_code(), 200);
    let raw = server.join().unwrap();
    assert_eq!(wire_user_agent_headers(&raw), ["default-hdr-ua/1"]);
  }

  // 4. Per-request `User-Agent` wins over default header and option, and arrives once.
  let default_hdr_transport = ReqwestTransport::from_options(
    &HttpClientOptions::new()
      .with_user_agent("opt-ua/1")
      .with_header(USER_AGENT, HeaderValue::from_static("default-hdr-ua/1")),
  )
  .unwrap();
  let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
  let resp = default_hdr_transport
    .send(
      RawHttpRequest::get(format!("http://{addr}/ua"))
        .with_header(USER_AGENT, HeaderValue::from_static("request-ua/1")),
    )
    .await
    .unwrap();
  assert_eq!(resp.status_code(), 200);
  let raw = server.join().unwrap();
  assert_eq!(wire_user_agent_headers(&raw), ["request-ua/1"]);

  // 5. `without_user_agent()` sends no `User-Agent` header on the wire.
  let suppressed =
    ReqwestTransport::from_options(&HttpClientOptions::new().without_user_agent()).unwrap();
  let (addr, server) = spawn_single_response_http_server("200 OK", "", "ok");
  let resp = suppressed
    .send(RawHttpRequest::get(format!("http://{addr}/ua")))
    .await
    .unwrap();
  assert_eq!(resp.status_code(), 200);
  let raw = server.join().unwrap();
  assert!(wire_user_agent_headers(&raw).is_empty(), "got {raw:?}");
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SampleDecodeError(&'static str);

impl core::fmt::Display for SampleDecodeError {
  fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
    f.write_str(self.0)
  }
}

impl core::error::Error for SampleDecodeError {}

#[test]
fn failed_response_adds_one_pointer_and_is_send_sync() {
  use core::mem::size_of;

  fn assert_send_sync<T: Send + Sync>() {}
  fn assert_failed_send_sync<E: Send + Sync>() {
    assert_send_sync::<FailedResponse<E>>();
  }

  assert_send_sync::<RawHttpResponse>();
  assert_failed_send_sync::<String>();
  assert_failed_send_sync::<SampleDecodeError>();

  assert_eq!(
    size_of::<FailedResponse<usize>>(),
    size_of::<(usize, usize)>()
  );
  assert_eq!(
    size_of::<FailedResponse<usize>>(),
    size_of::<usize>() + size_of::<usize>()
  );
  assert_eq!(
    size_of::<FailedResponse<String>>(),
    size_of::<String>() + size_of::<usize>()
  );
  assert_eq!(
    size_of::<FailedResponse<[usize; 4]>>(),
    size_of::<[usize; 4]>() + size_of::<usize>()
  );
  assert!(size_of::<FailedResponse<usize>>() < size_of::<RawHttpResponse>());
}

#[test]
fn decode_with_success_preserves_status_version_headers_and_body() {
  let mut headers = HeaderMap::new();
  headers.insert(CONTENT_TYPE, HeaderValue::from_static(CONTENT_TYPE_JSON));
  headers.insert(
    HeaderName::from_static("x-rate-limit-remaining"),
    HeaderValue::from_static("42"),
  );
  headers.append(
    HeaderName::from_static("x-multi"),
    HeaderValue::from_static("first"),
  );
  headers.append(
    HeaderName::from_static("x-multi"),
    HeaderValue::from_static("second"),
  );

  let raw = RawHttpResponse::new(
    StatusCode::CREATED,
    Version::HTTP_2,
    headers,
    br#"{"ok":true}"#.to_vec(),
  );

  let response = raw
    .decode_with(|resp| {
      assert_eq!(resp.status(), StatusCode::CREATED);
      assert_eq!(resp.version(), Version::HTTP_2);
      Ok::<_, SampleDecodeError>(resp.body().len())
    })
    .unwrap();

  assert_eq!(response.status(), StatusCode::CREATED);
  assert_eq!(response.version(), Version::HTTP_2);
  assert_eq!(
    response.headers().get(CONTENT_TYPE).unwrap(),
    CONTENT_TYPE_JSON
  );
  assert_eq!(
    response.headers().get("x-rate-limit-remaining").unwrap(),
    "42"
  );
  let multi: Vec<&str> = response
    .headers()
    .get_all("x-multi")
    .iter()
    .map(|v| v.to_str().unwrap())
    .collect();
  assert_eq!(multi, vec!["first", "second"]);
  assert_eq!(*response.body(), br#"{"ok":true}"#.len());
  assert_eq!(response.into_body(), br#"{"ok":true}"#.len());
}

#[test]
fn decode_with_failure_preserves_response_display_and_source() {
  use core::{
    error::Error as _,
    net::{IpAddr, Ipv4Addr, SocketAddr},
  };

  let mut headers = HeaderMap::new();
  headers.insert(RETRY_AFTER, HeaderValue::from_static("60"));
  headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/html"));
  headers.insert(
    HeaderName::from_static("x-firewall-action"),
    HeaderValue::from_static("challenge"),
  );
  let peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 443);
  let body = b"<html>rate limited</html>".to_vec();

  let raw = RawHttpResponse::new(
    StatusCode::TOO_MANY_REQUESTS,
    Version::HTTP_11,
    headers,
    body.clone(),
  )
  .with_remote_addr(Some(peer));

  let failed = raw
    .decode_with(|_| Err::<(), _>(SampleDecodeError("invalid JSON")))
    .unwrap_err();

  assert_eq!(failed.error(), &SampleDecodeError("invalid JSON"));
  assert_eq!(failed.response().status(), StatusCode::TOO_MANY_REQUESTS);
  assert_eq!(failed.response().status_code(), 429);
  assert_eq!(failed.response().version(), Version::HTTP_11);
  assert_eq!(
    failed
      .response()
      .header_str(&HeaderName::from_static("x-firewall-action")),
    Some("challenge")
  );
  assert_eq!(
    failed.response().retry_after(),
    Some(Duration::from_secs(60))
  );
  assert_eq!(failed.response().retry_after_secs(), Some(60));
  assert_eq!(failed.response().body(), body.as_slice());
  assert_eq!(failed.response().remote_addr(), Some(peer));
  let cloned = failed.clone();
  assert_eq!(cloned, failed);

  assert_eq!(failed.to_string(), "invalid JSON (HTTP 429)");
  let source = failed
    .source()
    .expect("FailedResponse::source must return the inner decode error");
  assert_eq!(source.to_string(), "invalid JSON");
  assert_eq!(
    source.downcast_ref::<SampleDecodeError>(),
    Some(&SampleDecodeError("invalid JSON"))
  );

  let (err, recovered) = failed.into_parts();
  assert_eq!(err, SampleDecodeError("invalid JSON"));
  assert_eq!(recovered.status(), StatusCode::TOO_MANY_REQUESTS);
  assert_eq!(recovered.retry_after(), Some(Duration::from_secs(60)));
  assert_eq!(recovered.body(), body.as_slice());
  assert_eq!(recovered.remote_addr(), Some(peer));
}

#[test]
fn raw_and_failed_response_debug_redact_body_and_set_cookie() {
  let mut headers = HeaderMap::new();
  headers.append(
    HeaderName::from_bytes(b"Set-Cookie").unwrap(),
    HeaderValue::from_static("session=secret-cookie-alpha; HttpOnly; Secure"),
  );
  headers.append(
    HeaderName::from_bytes(b"SET-COOKIE").unwrap(),
    HeaderValue::from_static("refresh=secret-cookie-beta; Path=/"),
  );
  headers.append(
    HeaderName::from_static("set-cookie"),
    HeaderValue::from_static("csrf=secret-cookie-gamma"),
  );
  let mut sensitive_header = HeaderValue::from_static("secret-header-token");
  sensitive_header.set_sensitive(true);
  headers.insert(HeaderName::from_static("x-session-token"), sensitive_header);
  headers.insert(RETRY_AFTER, HeaderValue::from_static("15"));
  headers.insert(CONTENT_TYPE, HeaderValue::from_static(CONTENT_TYPE_JSON));

  let secret_body = br#"{"access_token":"top-secret-body-token-999"}"#.to_vec();
  let raw_body_debug = format!("{secret_body:?}");
  let expected_len = format!("body_len: {}", secret_body.len());

  let resp = RawHttpResponse::new(
    StatusCode::UNAUTHORIZED,
    Version::HTTP_11,
    headers,
    secret_body,
  );

  let raw_dbg = format!("{resp:?}");
  assert!(raw_dbg.contains("RawHttpResponse"));
  assert!(raw_dbg.contains(&expected_len));
  assert!(raw_dbg.contains(r#""set-cookie": <redacted>"#));
  assert!(raw_dbg.contains(r#""x-session-token": <redacted>"#));
  assert!(raw_dbg.contains(r#""retry-after": "15""#));
  assert!(raw_dbg.contains(r#""content-type": "application/json""#));
  assert!(!raw_dbg.contains("top-secret-body-token-999"));
  assert!(!raw_dbg.contains(&raw_body_debug));
  assert!(!raw_dbg.contains("secret-cookie-alpha"));
  assert!(!raw_dbg.contains("secret-cookie-beta"));
  assert!(!raw_dbg.contains("secret-cookie-gamma"));
  assert!(!raw_dbg.contains("secret-header-token"));

  let failed = resp
    .decode_with(|_| Err::<(), _>(SampleDecodeError("unauthorized")))
    .unwrap_err();

  let failed_dbg = format!("{failed:?}");
  assert!(failed_dbg.contains("FailedResponse"));
  assert!(failed_dbg.contains("unauthorized"));
  assert!(failed_dbg.contains(&expected_len));
  assert!(failed_dbg.contains(r#""set-cookie": <redacted>"#));
  assert!(failed_dbg.contains(r#""x-session-token": <redacted>"#));
  assert!(failed_dbg.contains(r#""retry-after": "15""#));
  assert!(!failed_dbg.contains("top-secret-body-token-999"));
  assert!(!failed_dbg.contains(&raw_body_debug));
  assert!(!failed_dbg.contains("secret-cookie-alpha"));
  assert!(!failed_dbg.contains("secret-cookie-beta"));
  assert!(!failed_dbg.contains("secret-cookie-gamma"));
  assert!(!failed_dbg.contains("secret-header-token"));
}

#[test]
fn custom_allocator_http_options_request_response_and_failed_response() {
  use std::alloc::System;

  use tidecurl_utils::Utf8Bytes;

  let long_ua = "tidecurl-custom-allocator-user-agent/1.0-exceeds-inline-threshold";
  let default_opts = HttpClientOptions::new_in(&System);
  assert_eq!(default_opts.user_agent(), Some(crate::DEFAULT_USER_AGENT));
  let opts = default_opts
    .with_timeout(Duration::from_secs(5))
    .with_connect_timeout(Duration::from_secs(2))
    .with_user_agent(long_ua);
  let _ = opts.allocator();
  assert_eq!(opts.clone(), opts);
  assert!(format!("{opts:?}").contains("HttpClientOptions"));
  let resolved = opts.resolve().unwrap();
  assert_eq!(resolved.user_agent(), Some(long_ua));
  assert!(resolved.user_agent_allocator().is_some());
  assert_eq!(resolved.clone(), resolved);

  // `with_user_agent_utf8` and cross-allocator `resolve_in` move the `User-Agent` between allocators.
  let cross_opts = HttpClientOptions::new_in(&System)
    .with_user_agent_utf8(Utf8Bytes::copy_from_str_in(long_ua, &System));
  let cross_resolved = cross_opts.resolve_in(System).unwrap();
  assert_eq!(cross_resolved.user_agent(), Some(long_ua));

  #[cfg(feature = "ureq")]
  {
    let transport = UreqTransport::from_options(&opts).unwrap();
    assert!(transport.default_headers().is_some());
  }

  #[cfg(feature = "reqwest")]
  {
    let transport = ReqwestTransport::from_options(&opts).unwrap();
    assert!(transport.default_headers().is_some());
  }

  let long_url = "https://api.custom-allocator-http-request.example.com/v1/orders/batch";
  let req = RawHttpRequest::post_in(
    long_url,
    EncodedBody::json_in(br#"{"symbol":"BTC-USD","side":"buy"}"#, &System),
    &System,
  );
  assert_eq!(req.url(), long_url);
  assert_eq!(req.clone(), req);
  assert!(format!("{req:?}").contains("RawHttpRequest"));
  let (method, url_utf8, _headers, body) = req.into_parts_utf8();
  assert_eq!(method, HttpMethod::Post);
  assert_eq!(url_utf8.as_str(), long_url);
  assert!(body.is_json());

  let get_req = RawHttpRequest::get_in(long_url, System);
  let put_req = RawHttpRequest::put_in(long_url, EncodedBody::text_in(b"hi", System), System);
  let del_req = RawHttpRequest::delete_in(long_url, System);
  let patch_req = RawHttpRequest::patch_in(
    long_url,
    EncodedBody::form_url_encoded_in(b"a=1", System),
    System,
  );
  let from_utf8 = RawHttpRequest::from_utf8_url(
    HttpMethod::Head,
    Utf8Bytes::copy_from_str_in(long_url, System),
  );
  assert_eq!(get_req.method(), HttpMethod::Get);
  assert_eq!(put_req.method(), HttpMethod::Put);
  assert_eq!(del_req.method(), HttpMethod::Delete);
  assert_eq!(patch_req.method(), HttpMethod::Patch);
  assert_eq!(from_utf8.method(), HttpMethod::Head);

  let resp = RawHttpResponse::try_from_bytes_in(
    StatusCode::TOO_MANY_REQUESTS,
    Version::HTTP_11,
    HeaderMap::new(),
    br#"{"error":"rate_limited","retry_after":30}"#,
    &System,
  )
  .unwrap();
  let _ = resp.body_allocator();
  assert_eq!(resp.clone(), resp);
  let failed = resp
    .decode_with(|_| Err::<(), _>(SampleDecodeError("throttled")))
    .unwrap_err();
  let _ = failed.allocator();
  assert_eq!(failed.clone(), failed);
  assert_eq!(failed.to_string(), "throttled (HTTP 429)");
  let (err, recovered) = failed.into_parts();
  assert_eq!(err, SampleDecodeError("throttled"));
  assert_eq!(recovered.status_code(), 429);

  let direct_resp = RawHttpResponse::from_bytes_in(
    StatusCode::OK,
    Version::HTTP_11,
    HeaderMap::new(),
    b"ok",
    System,
  );
  let ok = direct_resp
    .decode_with_in(System, |r| Ok::<_, SampleDecodeError>(r.body().len()))
    .unwrap();
  assert_eq!(*ok.body(), 2);
}

#[test]
fn raw_http_request_debug_redacts_query_and_body() {
  let secret = "do-not-print-me";
  let secret_bytes_dbg = format!("{:?}", secret.as_bytes());
  let secret_prefix_nums = "100, 111, 45";

  let bodies = [
    EncodedBody::Json(format!(r#"{{"token":"{secret}"}}"#).into_bytes()),
    EncodedBody::Text(format!("token={secret}").into_bytes()),
    EncodedBody::FormUrlEncoded(format!("auth={secret}").into_bytes()),
  ];

  for body in bodies {
    let req = RawHttpRequest::post(
      format!("https://api.example.invalid/v1/order?apiKey={secret}&sig={secret}"),
      body,
    );
    let dbg = format!("{req:?}");
    assert!(
      dbg.contains("https://api.example.invalid/v1/order"),
      "expected base URL in {dbg}"
    );
    assert!(
      dbg.contains("query bytes"),
      "expected query length in {dbg}"
    );
    assert!(!dbg.contains(secret), "secret leaked in {dbg}");
    assert!(
      !dbg.contains(&secret_bytes_dbg),
      "secret byte list leaked in {dbg}"
    );
    assert!(
      !dbg.contains(secret_prefix_nums),
      "secret byte numbers leaked in {dbg}"
    );
  }

  let no_query = RawHttpRequest::get("https://api.example.invalid/v1/time");
  let no_query_dbg = format!("{no_query:?}");
  assert!(no_query_dbg.contains("https://api.example.invalid/v1/time"));
  assert!(!no_query_dbg.contains("query bytes"));
}
