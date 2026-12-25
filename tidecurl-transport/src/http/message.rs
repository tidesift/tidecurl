use core::{
  alloc::{AllocError, Allocator},
  error::Error,
  fmt,
  net::SocketAddr,
  time::Duration,
};
use std::alloc::Global;

use ::http::{
  HeaderMap, HeaderName, HeaderValue, Method, Response, StatusCode, Version,
  header::{RETRY_AFTER, SET_COOKIE},
};
use packvec::Utf8Bytes;
use tidecurl_utils::{EncodedBody, HttpMethod, parse_retry_after_secs, utf8_from_string};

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

struct RedactedUrl<'a>(&'a str);

impl fmt::Debug for RedactedUrl<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self.0.split_once('?') {
      Some((base, query)) => write!(f, "{base:?} (+{} query bytes)", query.len()),
      None => fmt::Debug::fmt(self.0, f),
    }
  }
}

/// Wire-ready, venue-agnostic HTTP request dispatched through a [`SyncHttpTransport`](super::SyncHttpTransport)
/// or [`AsyncHttpTransport`](super::AsyncHttpTransport).
///
/// `Debug` output prints the URL only up to `?` (with the query string's byte length if present)
/// and prints only the variant kind and byte length of `body`, so API keys, signatures, or tokens
/// in query strings or request bodies are not leaked to logs. Header values marked sensitive
/// (`HeaderValue::set_sensitive(true)`) are automatically redacted in `Debug` output by
/// [`http::HeaderMap`](::http::HeaderMap).
///
/// The URL and request body allocate through `A`. `headers` uses `http::HeaderMap`, which
/// allocates on `Global` once headers are inserted (an empty `HeaderMap` does not allocate).
/// [`SyncHttpTransport`](super::SyncHttpTransport) and
/// [`AsyncHttpTransport`](super::AsyncHttpTransport) currently take `RawHttpRequest<Global>`;
/// those traits can gain a defaulted allocator parameter in a future release without breaking
/// callers.
pub struct RawHttpRequest<A: Allocator = Global> {
  method: HttpMethod,
  url: Utf8Bytes<A>,
  headers: HeaderMap,
  body: EncodedBody<A>,
}

impl<A: Allocator> fmt::Debug for RawHttpRequest<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("RawHttpRequest")
      .field("method", &self.method)
      .field("url", &RedactedUrl(self.url.as_str()))
      .field("headers", &self.headers)
      .field("body", &self.body)
      .finish()
  }
}

impl<A: Allocator + Clone> Clone for RawHttpRequest<A> {
  fn clone(&self) -> Self {
    Self {
      method: self.method,
      url: self.url.clone(),
      headers: self.headers.clone(),
      body: self.body.clone(),
    }
  }
}

impl<A: Allocator> PartialEq for RawHttpRequest<A> {
  fn eq(&self, other: &Self) -> bool {
    self.method == other.method
      && self.url == other.url
      && self.headers == other.headers
      && self.body == other.body
  }
}

impl<A: Allocator> Eq for RawHttpRequest<A> {}

impl RawHttpRequest {
  /// Constructs a new HTTP request with an empty body and no headers.
  #[inline]
  pub fn new(method: HttpMethod, url: impl Into<String>) -> Self {
    Self {
      method,
      url: utf8_from_string(url.into()),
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

  /// Consumes `self` and returns `(method, url, headers, body)`.
  #[inline]
  pub fn into_parts(self) -> (HttpMethod, String, HeaderMap, EncodedBody) {
    (self.method, self.url.into_string(), self.headers, self.body)
  }
}

impl<A: Allocator> RawHttpRequest<A> {
  /// Constructs a new HTTP request with an empty body and no headers, copying `url` into `alloc`.
  #[inline]
  pub fn new_in(method: HttpMethod, url: impl AsRef<str>, alloc: A) -> Self {
    Self {
      method,
      url: Utf8Bytes::copy_from_str_in(url.as_ref(), alloc),
      headers: HeaderMap::new(),
      body: EncodedBody::Empty,
    }
  }

  /// Constructs a new HTTP request from an already-allocated [`Utf8Bytes`] URL without copying.
  #[inline]
  pub fn from_utf8_url(method: HttpMethod, url: Utf8Bytes<A>) -> Self {
    Self {
      method,
      url,
      headers: HeaderMap::new(),
      body: EncodedBody::Empty,
    }
  }

  /// Constructs a `GET` request targeting `url` in `alloc`.
  #[inline]
  pub fn get_in(url: impl AsRef<str>, alloc: A) -> Self {
    Self::new_in(HttpMethod::Get, url, alloc)
  }

  /// Constructs a `POST` request targeting `url` (copied into `alloc`) with `body`.
  #[inline]
  pub fn post_in(url: impl AsRef<str>, body: EncodedBody<A>, alloc: A) -> Self {
    Self::new_in(HttpMethod::Post, url, alloc).with_body(body)
  }

  /// Constructs a `PUT` request targeting `url` (copied into `alloc`) with `body`.
  #[inline]
  pub fn put_in(url: impl AsRef<str>, body: EncodedBody<A>, alloc: A) -> Self {
    Self::new_in(HttpMethod::Put, url, alloc).with_body(body)
  }

  /// Constructs a `DELETE` request targeting `url` in `alloc`.
  #[inline]
  pub fn delete_in(url: impl AsRef<str>, alloc: A) -> Self {
    Self::new_in(HttpMethod::Delete, url, alloc)
  }

  /// Constructs a `PATCH` request targeting `url` (copied into `alloc`) with `body`.
  #[inline]
  pub fn patch_in(url: impl AsRef<str>, body: EncodedBody<A>, alloc: A) -> Self {
    Self::new_in(HttpMethod::Patch, url, alloc).with_body(body)
  }

  /// Sets the encoded request body.
  #[must_use]
  #[inline]
  pub fn with_body(mut self, body: EncodedBody<A>) -> Self {
    self.body = body;
    self
  }

  /// Inserts a typed HTTP header, replacing any existing entries for `name`.
  ///
  /// [`http::HeaderMap`](::http::HeaderMap) hides only values marked sensitive in `Debug` output,
  /// so any header carrying a key or secret should be marked with [`HeaderValue::set_sensitive`]
  /// (or inserted via [`Self::try_with_sensitive_header`]).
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
  pub const fn body(&self) -> &EncodedBody<A> {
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

  /// Consumes `self` and returns `(method, url, headers, body)` preserving `url`'s [`Utf8Bytes`]
  /// storage without converting to `String`.
  #[inline]
  pub fn into_parts_utf8(self) -> (HttpMethod, Utf8Bytes<A>, HeaderMap, EncodedBody<A>) {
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
///
/// The raw body buffer allocates through `A`. `headers` uses `http::HeaderMap`, which allocates on
/// `Global` once headers are inserted. [`SyncHttpTransport`](super::SyncHttpTransport) and
/// [`AsyncHttpTransport`](super::AsyncHttpTransport) currently return `RawHttpResponse<Global>`;
/// those traits can gain a defaulted allocator parameter in a future release without breaking
/// callers.
pub struct RawHttpResponse<A: Allocator = Global> {
  status: StatusCode,
  version: Version,
  headers: HeaderMap,
  body: Vec<u8, A>,
  remote_addr: Option<SocketAddr>,
}

impl<A: Allocator + Clone> Clone for RawHttpResponse<A> {
  fn clone(&self) -> Self {
    Self {
      status: self.status,
      version: self.version,
      headers: self.headers.clone(),
      body: self.body.clone(),
      remote_addr: self.remote_addr,
    }
  }
}

impl<A: Allocator> PartialEq for RawHttpResponse<A> {
  fn eq(&self, other: &Self) -> bool {
    self.status == other.status
      && self.version == other.version
      && self.headers == other.headers
      && self.body.as_slice() == other.body.as_slice()
      && self.remote_addr == other.remote_addr
  }
}

impl<A: Allocator> Eq for RawHttpResponse<A> {}

impl<A: Allocator> fmt::Debug for RawHttpResponse<A> {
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
    Self::from_parts(status, version, headers, body)
  }
}

impl<A: Allocator> RawHttpResponse<A> {
  /// Constructs a [`RawHttpResponse`] from its status, version, headers, and caller-allocated body
  /// buffer.
  #[inline]
  pub const fn from_parts(
    status: StatusCode,
    version: Version,
    headers: HeaderMap,
    body: Vec<u8, A>,
  ) -> Self {
    Self {
      status,
      version,
      headers,
      body,
      remote_addr: None,
    }
  }

  /// Constructs a [`RawHttpResponse`] by copying `body` into `alloc`.
  pub fn from_bytes_in(
    status: StatusCode,
    version: Version,
    headers: HeaderMap,
    body: &[u8],
    alloc: A,
  ) -> Self {
    let mut buf = Vec::with_capacity_in(body.len(), alloc);
    buf.extend_from_slice(body);
    Self::from_parts(status, version, headers, buf)
  }

  /// Fallibly constructs a [`RawHttpResponse`] by copying `body` into `alloc`.
  ///
  /// # Errors
  ///
  /// Returns [`AllocError`] if `alloc` refuses the reservation.
  pub fn try_from_bytes_in(
    status: StatusCode,
    version: Version,
    headers: HeaderMap,
    body: &[u8],
    alloc: A,
  ) -> Result<Self, AllocError> {
    let mut buf = Vec::new_in(alloc);
    buf.try_reserve_exact(body.len()).map_err(|_| AllocError)?;
    buf.extend_from_slice(body);
    Ok(Self::from_parts(status, version, headers, buf))
  }

  /// Returns a shared reference to the allocator backing the response body buffer.
  #[inline]
  pub fn body_allocator(&self) -> &A {
    self.body.allocator()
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
  pub fn into_body(self) -> Vec<u8, A> {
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

  /// Decodes this response without losing it, boxing any failed response in a clone of this
  /// response's body allocator.
  ///
  /// On success, returns an [`http::Response`](::http::Response) carrying the decoded value along
  /// with this response's status, version, and headers.
  ///
  /// # Errors
  ///
  /// Returns [`FailedResponse`] containing both the error produced by `decode` and the full
  /// [`RawHttpResponse`].
  #[inline]
  pub fn decode_with<T, E>(
    self,
    decode: impl FnOnce(&Self) -> Result<T, E>,
  ) -> Result<Response<T>, FailedResponse<E, A>>
  where
    A: Clone,
  {
    let alloc = self.body.allocator().clone();
    self.decode_with_in(alloc, decode)
  }

  /// Decodes this response without losing it, boxing any failed response into `alloc`.
  ///
  /// # Errors
  ///
  /// Returns [`FailedResponse`] containing both the error produced by `decode` and the full
  /// [`RawHttpResponse`] allocated in `alloc`.
  pub fn decode_with_in<T, E>(
    self,
    alloc: A,
    decode: impl FnOnce(&Self) -> Result<T, E>,
  ) -> Result<Response<T>, FailedResponse<E, A>> {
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
        response: Box::new_in(self, alloc),
      }),
    }
  }
}

/// A response that did not hold the expected value.
///
/// Wraps the decode error alongside the boxed [`RawHttpResponse`] so the caller keeps the HTTP
/// status, version, headers, and raw body while growing the error type by only one pointer (for
/// zero-sized allocators such as `Global`).
///
/// `Display` formats as `{error} (HTTP {status})` using the numeric HTTP status code, and `Debug`
/// redacts response body bytes and `set-cookie` header values via [`RawHttpResponse`].
pub struct FailedResponse<E, A: Allocator = Global> {
  error: E,
  response: Box<RawHttpResponse<A>, A>,
}

impl<E: Clone, A: Allocator + Clone> Clone for FailedResponse<E, A> {
  fn clone(&self) -> Self {
    Self {
      error: self.error.clone(),
      response: self.response.clone(),
    }
  }
}

impl<E: PartialEq, A: Allocator> PartialEq for FailedResponse<E, A> {
  fn eq(&self, other: &Self) -> bool {
    self.error == other.error && self.response == other.response
  }
}

impl<E: Eq, A: Allocator> Eq for FailedResponse<E, A> {}

impl<E, A: Allocator> FailedResponse<E, A> {
  /// Returns the decode error.
  #[inline]
  pub const fn error(&self) -> &E {
    &self.error
  }

  /// Returns the raw HTTP response that failed to decode.
  #[inline]
  pub fn response(&self) -> &RawHttpResponse<A> {
    &self.response
  }

  /// Returns a shared reference to the allocator backing the boxed [`RawHttpResponse`].
  #[inline]
  pub fn allocator(&self) -> &A {
    Box::allocator(&self.response)
  }

  /// Consumes this failure and returns `(error, response)`.
  #[inline]
  pub fn into_parts(self) -> (E, RawHttpResponse<A>) {
    (self.error, *self.response)
  }
}

impl<E: fmt::Debug, A: Allocator> fmt::Debug for FailedResponse<E, A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("FailedResponse")
      .field("error", &self.error)
      .field("response", self.response())
      .finish()
  }
}

impl<E: fmt::Display, A: Allocator> fmt::Display for FailedResponse<E, A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "{} (HTTP {})", self.error, self.response.status_code())
  }
}

impl<E: Error + 'static, A: Allocator> Error for FailedResponse<E, A> {
  #[inline]
  fn source(&self) -> Option<&(dyn Error + 'static)> {
    Some(&self.error)
  }
}
