use core::{error::Error, fmt, net::SocketAddr, time::Duration};

use ::http::{
  HeaderMap, HeaderName, HeaderValue, Method, Response, StatusCode, Version,
  header::{RETRY_AFTER, SET_COOKIE},
};
use tidecurl_utils::{EncodedBody, HttpMethod, parse_retry_after_secs};

use super::HttpOptionsError;

/// Converts a [`tidecurl_utils::HttpMethod`] into an [`http::Method`](::http::Method).
#[inline]
pub fn to_http_method(method: HttpMethod) -> Method {
  match method {
    HttpMethod::Get => Method::GET,
    HttpMethod::Post => Method::POST,
    HttpMethod::Put => Method::PUT,
    HttpMethod::Delete => Method::DELETE,
    HttpMethod::Patch => Method::PATCH,
    HttpMethod::Head => Method::HEAD,
    HttpMethod::Options => Method::OPTIONS,
    other => Method::from_bytes(other.as_str().as_bytes())
      .expect("HttpMethod::as_str always yields a valid RFC 9110 method token"),
  }
}

/// Wire-ready, venue-agnostic HTTP request dispatched through a [`SyncHttpTransport`](super::SyncHttpTransport)
/// or [`AsyncHttpTransport`](super::AsyncHttpTransport).
///
/// Header values marked sensitive (`HeaderValue::set_sensitive(true)`) are automatically redacted in
/// `Debug` output by [`http::HeaderMap`](::http::HeaderMap).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawHttpRequest {
  method: HttpMethod,
  url: String,
  headers: HeaderMap,
  body: EncodedBody,
}

impl RawHttpRequest {
  /// Constructs a new HTTP request with an empty body and no headers.
  #[inline]
  pub fn new(method: HttpMethod, url: impl Into<String>) -> Self {
    Self {
      method,
      url: url.into(),
      headers: HeaderMap::new(),
      body: EncodedBody::Empty,
    }
  }

  /// Constructs a `GET` request targeting `url`.
  #[inline]
  pub fn get(url: impl Into<String>) -> Self {
    Self::new(HttpMethod::Get, url)
  }

  /// Constructs a `POST` request targeting `url` with `body`.
  #[inline]
  pub fn post(url: impl Into<String>, body: EncodedBody) -> Self {
    Self::new(HttpMethod::Post, url).with_body(body)
  }

  /// Constructs a `PUT` request targeting `url` with `body`.
  #[inline]
  pub fn put(url: impl Into<String>, body: EncodedBody) -> Self {
    Self::new(HttpMethod::Put, url).with_body(body)
  }

  /// Constructs a `DELETE` request targeting `url`.
  #[inline]
  pub fn delete(url: impl Into<String>) -> Self {
    Self::new(HttpMethod::Delete, url)
  }

  /// Constructs a `PATCH` request targeting `url` with `body`.
  #[inline]
  pub fn patch(url: impl Into<String>, body: EncodedBody) -> Self {
    Self::new(HttpMethod::Patch, url).with_body(body)
  }

  /// Sets the encoded request body.
  #[must_use]
  #[inline]
  pub fn with_body(mut self, body: EncodedBody) -> Self {
    self.body = body;
    self
  }

  /// Inserts a typed HTTP header, replacing any existing entries for `name`.
  #[must_use]
  #[inline]
  pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
    self.headers.insert(name, value);
    self
  }

  /// Parses and inserts an HTTP header from string slices.
  pub fn try_with_header(mut self, name: &str, value: &str) -> Result<Self, HttpOptionsError> {
    let name = HeaderName::from_bytes(name.as_bytes())?;
    let value = HeaderValue::from_str(value)?;
    self.headers.insert(name, value);
    Ok(self)
  }

  /// Parses and inserts a sensitive HTTP header whose value is redacted in `Debug` output.
  pub fn try_with_sensitive_header(
    mut self,
    name: &str,
    value: &str,
  ) -> Result<Self, HttpOptionsError> {
    let name = HeaderName::from_bytes(name.as_bytes())?;
    let mut value = HeaderValue::from_str(value)?;
    value.set_sensitive(true);
    self.headers.insert(name, value);
    Ok(self)
  }

  /// Merges `headers` into this request's header map, replacing existing entries for matching names.
  #[must_use]
  pub fn with_headers(mut self, headers: HeaderMap) -> Self {
    for name in headers.keys() {
      self.headers.remove(name);
      for value in headers.get_all(name) {
        self.headers.append(name.clone(), value.clone());
      }
    }
    self
  }

  /// Returns the HTTP request method.
  #[inline]
  pub const fn method(&self) -> HttpMethod {
    self.method
  }

  /// Returns the target request URL string.
  #[inline]
  pub fn url(&self) -> &str {
    self.url.as_str()
  }

  /// Returns the per-request HTTP headers.
  #[inline]
  pub const fn headers(&self) -> &HeaderMap {
    &self.headers
  }

  /// Returns a mutable reference to the per-request HTTP headers.
  #[inline]
  pub const fn headers_mut(&mut self) -> &mut HeaderMap {
    &mut self.headers
  }

  /// Returns the encoded request body.
  #[inline]
  pub const fn body(&self) -> &EncodedBody {
    &self.body
  }

  /// Returns the raw payload bytes (empty slice when [`EncodedBody::Empty`]).
  #[inline]
  pub fn body_bytes(&self) -> &[u8] {
    self.body.as_bytes()
  }

  /// Returns the canonical `Content-Type` header value for the body, if any.
  #[inline]
  pub const fn content_type(&self) -> Option<&'static str> {
    self.body.content_type()
  }

  /// Consumes `self` and returns `(method, url, headers, body)`.
  #[inline]
  pub fn into_parts(self) -> (HttpMethod, String, HeaderMap, EncodedBody) {
    (self.method, self.url, self.headers, self.body)
  }
}

struct RedactedHeaderValue;

impl fmt::Debug for RedactedHeaderValue {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("<redacted>")
  }
}

struct RedactedHeaders<'a>(&'a HeaderMap);

impl fmt::Debug for RedactedHeaders<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut map = f.debug_map();
    for (name, value) in self.0 {
      if name.as_str().eq_ignore_ascii_case(SET_COOKIE.as_str()) || value.is_sensitive() {
        map.entry(name, &RedactedHeaderValue);
      } else {
        map.entry(name, value);
      }
    }
    map.finish()
  }
}

/// Raw HTTP response returned by a [`SyncHttpTransport`](super::SyncHttpTransport) or
/// [`AsyncHttpTransport`](super::AsyncHttpTransport), including non-2xx responses so venue protocol
/// decoders can parse structured exchange errors.
///
/// `Debug` output prints the response body length (`body_len`) instead of raw body bytes and
/// redacts `set-cookie` header values (as well as any header marked sensitive) so secrets are not
/// leaked to logs.
#[derive(Clone, PartialEq, Eq)]
pub struct RawHttpResponse {
  status: StatusCode,
  version: Version,
  headers: HeaderMap,
  body: Vec<u8>,
  remote_addr: Option<SocketAddr>,
}

impl fmt::Debug for RawHttpResponse {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("RawHttpResponse")
      .field("status", &self.status)
      .field("version", &self.version)
      .field("headers", &RedactedHeaders(&self.headers))
      .field("body_len", &self.body.len())
      .field("remote_addr", &self.remote_addr)
      .finish()
  }
}

impl RawHttpResponse {
  /// Constructs a [`RawHttpResponse`] from its status, version, headers, and raw body bytes.
  #[inline]
  pub const fn new(
    status: StatusCode,
    version: Version,
    headers: HeaderMap,
    body: Vec<u8>,
  ) -> Self {
    Self {
      status,
      version,
      headers,
      body,
      remote_addr: None,
    }
  }

  /// Attaches the peer remote socket address if provided by the underlying HTTP transport.
  #[must_use]
  #[inline]
  pub const fn with_remote_addr(mut self, remote_addr: Option<SocketAddr>) -> Self {
    self.remote_addr = remote_addr;
    self
  }

  /// Returns the HTTP [`StatusCode`].
  #[inline]
  pub const fn status(&self) -> StatusCode {
    self.status
  }

  /// Returns the numeric HTTP status code (for example `200` or `429`).
  #[inline]
  pub const fn status_code(&self) -> u16 {
    self.status.as_u16()
  }

  /// Returns the HTTP protocol [`Version`].
  #[inline]
  pub const fn version(&self) -> Version {
    self.version
  }

  /// Returns the HTTP response headers.
  #[inline]
  pub const fn headers(&self) -> &HeaderMap {
    &self.headers
  }

  /// Returns the raw response body bytes.
  #[inline]
  pub fn body(&self) -> &[u8] {
    self.body.as_slice()
  }

  /// Consumes the response and returns the raw body bytes.
  #[inline]
  pub fn into_body(self) -> Vec<u8> {
    self.body
  }

  /// Returns the peer remote socket address if reported by the transport.
  #[inline]
  pub const fn remote_addr(&self) -> Option<SocketAddr> {
    self.remote_addr
  }

  /// Returns the UTF-8 string value of the first response header matching `name`, if present and
  /// valid ASCII/UTF-8.
  #[inline]
  pub fn header_str(&self, name: &HeaderName) -> Option<&str> {
    self.headers.get(name)?.to_str().ok()
  }

  /// Parses an integer `Retry-After` response header into a [`Duration`], if present.
  #[inline]
  pub fn retry_after(&self) -> Option<Duration> {
    self
      .header_str(&RETRY_AFTER)
      .and_then(parse_retry_after_secs)
  }

  /// Parses an integer `Retry-After` response header (in seconds), if present.
  #[inline]
  pub fn retry_after_secs(&self) -> Option<u64> {
    self.retry_after().map(|delay| delay.as_secs())
  }

  /// Decodes this response without losing it.
  ///
  /// On success, returns an [`http::Response`](::http::Response) carrying the decoded value along
  /// with this response's status, version, and headers.
  ///
  /// # Errors
  ///
  /// Returns [`FailedResponse`] containing both the error produced by `decode` and the full
  /// [`RawHttpResponse`].
  pub fn decode_with<T, E>(
    self,
    decode: impl FnOnce(&Self) -> Result<T, E>,
  ) -> Result<Response<T>, FailedResponse<E>> {
    match decode(&self) {
      Ok(value) => {
        let mut response = Response::new(value);
        *response.status_mut() = self.status;
        *response.version_mut() = self.version;
        *response.headers_mut() = self.headers;
        Ok(response)
      }
      Err(error) => Err(FailedResponse {
        error,
        response: Box::new(self),
      }),
    }
  }
}

/// A response that did not hold the expected value.
///
/// Wraps the decode error alongside the boxed [`RawHttpResponse`] so the caller keeps the HTTP
/// status, version, headers, and raw body while growing the error type by only one pointer.
///
/// `Display` formats as `{error} (HTTP {status})` using the numeric HTTP status code, and `Debug`
/// redacts response body bytes and `set-cookie` header values via [`RawHttpResponse`].
#[derive(Clone, PartialEq, Eq)]
pub struct FailedResponse<E> {
  error: E,
  response: Box<RawHttpResponse>,
}

impl<E> FailedResponse<E> {
  /// Returns the decode error.
  #[inline]
  pub const fn error(&self) -> &E {
    &self.error
  }

  /// Returns the raw HTTP response that failed to decode.
  #[inline]
  pub fn response(&self) -> &RawHttpResponse {
    &self.response
  }

  /// Consumes this failure and returns `(error, response)`.
  #[inline]
  pub fn into_parts(self) -> (E, RawHttpResponse) {
    (self.error, *self.response)
  }
}

impl<E: fmt::Debug> fmt::Debug for FailedResponse<E> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("FailedResponse")
      .field("error", &self.error)
      .field("response", self.response())
      .finish()
  }
}

impl<E: fmt::Display> fmt::Display for FailedResponse<E> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "{} (HTTP {})", self.error, self.response.status_code())
  }
}

impl<E: Error + 'static> Error for FailedResponse<E> {
  #[inline]
  fn source(&self) -> Option<&(dyn Error + 'static)> {
    Some(&self.error)
  }
}
