use core::{alloc::Allocator, fmt, time::Duration};
use std::alloc::Global;

use ::http::{
  HeaderMap, HeaderName, HeaderValue,
  header::{AUTHORIZATION, InvalidHeaderName, InvalidHeaderValue},
};
use packvec::Utf8Bytes;
use vitrina::View;

use crate::DEFAULT_USER_AGENT;

/// Identifies which timeout field in [`HttpClientOptions`] was invalid.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, View)]
#[view(view = copy, as_str(attrs(inline)), display, is(attrs(inline)))]
#[non_exhaustive]
pub enum TimeoutField {
  /// Overall per-request timeout (`timeout`).
  #[view(str = "timeout")]
  Request,
  /// TCP/TLS connection establishment timeout (`connect_timeout`).
  #[view(str = "connectTimeout")]
  Connect,
}

/// Error returned when validating [`HttpClientOptions`], constructing headers, or building an HTTP
/// transport.
#[derive(Debug, thiserror::Error, View)]
#[view(is(attrs(inline)), unwrap(attrs(inline)), try_unwrap(attrs(inline)))]
#[non_exhaustive]
pub enum HttpOptionsError {
  /// A custom header name was not a valid HTTP header name.
  #[error("invalid HTTP header name: {0}")]
  InvalidHeaderName(#[from] InvalidHeaderName),

  /// A custom header value or bearer token was not a valid HTTP header value.
  #[error("invalid HTTP header value: {0}")]
  InvalidHeaderValue(#[from] InvalidHeaderValue),

  /// A configured timeout duration was zero.
  #[error("`{0}` must be greater than zero")]
  ZeroTimeout(TimeoutField),

  /// A configured `User-Agent` string was empty or whitespace-only.
  #[error("`userAgent` must not be empty")]
  EmptyUserAgent,

  /// Building the underlying `reqwest::Client` failed.
  #[cfg(feature = "reqwest")]
  #[cfg_attr(docsrs, doc(cfg(feature = "reqwest")))]
  #[view(
    is(attrs(cfg_attr(docsrs, doc(cfg(feature = "reqwest"))))),
    unwrap(attrs(cfg_attr(docsrs, doc(cfg(feature = "reqwest"))))),
    try_unwrap(attrs(cfg_attr(docsrs, doc(cfg(feature = "reqwest")))))
  )]
  #[error("failed to build reqwest client: {0}")]
  Reqwest(#[from] reqwest::Error),
}

/// Venue-agnostic HTTP transport configuration shared by synchronous (`ureq`), asynchronous
/// (`reqwest`), and custom transport adapters.
///
/// Header precedence on outgoing requests (highest to lowest):
/// 1. Per-request headers on [`RawHttpRequest`](super::RawHttpRequest)
/// 2. Default headers configured here (for example `Authorization`, `x-api-key`, or an explicit
///    `User-Agent`)
/// 3. The `user_agent` option (defaults to [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT))
/// 4. Implicit `Content-Type` derived from non-empty [`tidecurl_utils::EncodedBody`]
///
/// The `User-Agent` string allocates through `A`. `default_headers` uses `http::HeaderMap`,
/// which allocates on `Global` once headers are inserted (an empty `HeaderMap` does not allocate).
pub struct HttpClientOptions<A: Allocator = Global> {
  default_headers: HeaderMap,
  timeout: Option<Duration>,
  connect_timeout: Option<Duration>,
  user_agent: Option<Utf8Bytes<A>>,
  alloc: A,
}

impl<A: Allocator> fmt::Debug for HttpClientOptions<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("HttpClientOptions")
      .field("default_headers", &self.default_headers)
      .field("timeout", &self.timeout)
      .field("connect_timeout", &self.connect_timeout)
      .field("user_agent", &self.user_agent)
      .finish()
  }
}

impl<A: Allocator + Clone> Clone for HttpClientOptions<A> {
  fn clone(&self) -> Self {
    Self {
      default_headers: self.default_headers.clone(),
      timeout: self.timeout,
      connect_timeout: self.connect_timeout,
      user_agent: self.user_agent.clone(),
      alloc: self.alloc.clone(),
    }
  }
}

impl<A: Allocator> PartialEq for HttpClientOptions<A> {
  fn eq(&self, other: &Self) -> bool {
    self.default_headers == other.default_headers
      && self.timeout == other.timeout
      && self.connect_timeout == other.connect_timeout
      && self.user_agent == other.user_agent
  }
}

impl<A: Allocator> Eq for HttpClientOptions<A> {}

impl Default for HttpClientOptions {
  #[inline]
  fn default() -> Self {
    Self::new()
  }
}

impl HttpClientOptions {
  /// Creates default HTTP client options with no timeouts or extra headers and
  /// [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT) as the `User-Agent`.
  #[inline]
  pub fn new() -> Self {
    Self::new_in(Global)
  }
}

impl<A: Allocator> HttpClientOptions<A> {
  /// Creates deterministic default HTTP client options backed by `alloc`, with
  /// [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT) as the `User-Agent`.
  #[inline]
  pub fn new_in(alloc: A) -> Self
  where
    A: Clone,
  {
    Self {
      default_headers: HeaderMap::new(),
      timeout: None,
      connect_timeout: None,
      user_agent: Some(Utf8Bytes::from_static_in(DEFAULT_USER_AGENT, alloc.clone())),
      alloc,
    }
  }

  /// Returns a shared reference to the allocator used for owned string storage.
  #[inline]
  pub const fn allocator(&self) -> &A {
    &self.alloc
  }

  /// Returns the configured default HTTP headers.
  #[inline]
  pub const fn default_headers(&self) -> &HeaderMap {
    &self.default_headers
  }

  /// Returns a mutable reference to the configured default HTTP headers.
  #[inline]
  pub const fn default_headers_mut(&mut self) -> &mut HeaderMap {
    &mut self.default_headers
  }

  /// Returns the configured overall per-request timeout, if any.
  #[inline]
  pub const fn timeout(&self) -> Option<Duration> {
    self.timeout
  }

  /// Sets the overall per-request timeout.
  #[must_use]
  #[inline]
  pub const fn with_timeout(mut self, timeout: Duration) -> Self {
    self.timeout = Some(timeout);
    self
  }

  /// Clears any configured per-request timeout.
  #[must_use]
  #[inline]
  pub const fn without_timeout(mut self) -> Self {
    self.timeout = None;
    self
  }

  /// Returns the configured connection establishment timeout, if any.
  #[inline]
  pub const fn connect_timeout(&self) -> Option<Duration> {
    self.connect_timeout
  }

  /// Sets the TCP/TLS connection establishment timeout.
  #[must_use]
  #[inline]
  pub const fn with_connect_timeout(mut self, timeout: Duration) -> Self {
    self.connect_timeout = Some(timeout);
    self
  }

  /// Clears any configured connection timeout.
  #[must_use]
  #[inline]
  pub const fn without_connect_timeout(mut self) -> Self {
    self.connect_timeout = None;
    self
  }

  /// Returns the configured `User-Agent` string, if any (defaults to
  /// [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT)).
  #[inline]
  pub fn user_agent(&self) -> Option<&str> {
    self.user_agent.as_deref()
  }

  /// Sets the `User-Agent` string attached to outgoing requests, allocated in `self`'s
  /// allocator.
  #[must_use]
  #[inline]
  pub fn with_user_agent(mut self, user_agent: impl AsRef<str>) -> Self
  where
    A: Clone,
  {
    self.user_agent = Some(Utf8Bytes::copy_from_str_in(
      user_agent.as_ref(),
      self.alloc.clone(),
    ));
    self
  }

  /// Sets a custom `User-Agent` string from an already-allocated [`Utf8Bytes`] handle without
  /// copying.
  #[must_use]
  #[inline]
  pub fn with_user_agent_utf8(mut self, user_agent: Utf8Bytes<A>) -> Self {
    self.user_agent = Some(user_agent);
    self
  }

  /// Suppresses the `User-Agent` option so no `User-Agent` header is sent unless supplied via
  /// default or per-request headers.
  #[must_use]
  #[inline]
  pub fn without_user_agent(mut self) -> Self {
    self.user_agent = None;
    self
  }

  /// Inserts a default HTTP header applied to every request unless overridden per request.
  ///
  /// [`http::HeaderMap`](::http::HeaderMap) hides only values marked sensitive in `Debug` output,
  /// so any header carrying a key or secret should be marked with [`HeaderValue::set_sensitive`]
  /// (or inserted via [`Self::try_with_sensitive_header`]).
  #[must_use]
  #[inline]
  pub fn with_header(mut self, name: HeaderName, value: HeaderValue) -> Self {
    self.default_headers.insert(name, value);
    self
  }

  /// Merges `headers` into the default HTTP headers, preserving multi-value entries for any newly
  /// inserted header names and replacing existing entries for matching names.
  #[must_use]
  pub fn with_headers(mut self, headers: HeaderMap) -> Self {
    for name in headers.keys() {
      self.default_headers.remove(name);
      for value in headers.get_all(name) {
        self.default_headers.append(name.clone(), value.clone());
      }
    }
    self
  }

  /// Parses and inserts a default HTTP header from string slices.
  pub fn try_with_header(mut self, name: &str, value: &str) -> Result<Self, HttpOptionsError> {
    let name = HeaderName::from_bytes(name.as_bytes())?;
    let value = HeaderValue::from_str(value)?;
    self.default_headers.insert(name, value);
    Ok(self)
  }

  /// Parses and inserts a sensitive default HTTP header whose value is redacted in `Debug` output.
  pub fn try_with_sensitive_header(
    mut self,
    name: &str,
    value: &str,
  ) -> Result<Self, HttpOptionsError> {
    let name = HeaderName::from_bytes(name.as_bytes())?;
    let mut value = HeaderValue::from_str(value)?;
    value.set_sensitive(true);
    self.default_headers.insert(name, value);
    Ok(self)
  }

  /// Inserts a sensitive `Authorization: Bearer <token>` default header.
  pub fn try_with_bearer_token(mut self, token: &str) -> Result<Self, HttpOptionsError> {
    let raw = format!("Bearer {token}");
    let mut value = HeaderValue::from_str(&raw)?;
    value.set_sensitive(true);
    self.default_headers.insert(AUTHORIZATION, value);
    Ok(self)
  }

  /// Validates all fields and produces an immutable [`ResolvedHttpClientOptions`] in `self`'s
  /// allocator.
  #[inline]
  pub fn resolve(&self) -> Result<ResolvedHttpClientOptions<A>, HttpOptionsError>
  where
    A: Clone,
  {
    self.resolve_in(self.alloc.clone())
  }

  /// Validates all fields and produces an immutable [`ResolvedHttpClientOptions`] storing any
  /// custom `User-Agent` in `alloc`.
  ///
  /// Note: validating a non-`None` `User-Agent` invokes `http::HeaderValue::from_str`, which
  /// temporarily allocates on `Global` inside the `http` crate.
  pub fn resolve_in<B: Allocator>(
    &self,
    alloc: B,
  ) -> Result<ResolvedHttpClientOptions<B>, HttpOptionsError> {
    if matches!(self.timeout, Some(d) if d.is_zero()) {
      return Err(HttpOptionsError::ZeroTimeout(TimeoutField::Request));
    }
    if matches!(self.connect_timeout, Some(d) if d.is_zero()) {
      return Err(HttpOptionsError::ZeroTimeout(TimeoutField::Connect));
    }
    let user_agent = match self.user_agent.as_deref() {
      Some(ua) => {
        let trimmed = ua.trim();
        if trimmed.is_empty() {
          return Err(HttpOptionsError::EmptyUserAgent);
        }
        HeaderValue::from_str(trimmed)?;
        Some(Utf8Bytes::copy_from_str_in(trimmed, alloc))
      }
      None => None,
    };

    Ok(ResolvedHttpClientOptions {
      default_headers: self.default_headers.clone(),
      timeout: self.timeout,
      connect_timeout: self.connect_timeout,
      user_agent,
    })
  }
}

/// Validated, immutable HTTP client configuration produced by [`HttpClientOptions::resolve`].
pub struct ResolvedHttpClientOptions<A: Allocator = Global> {
  default_headers: HeaderMap,
  timeout: Option<Duration>,
  connect_timeout: Option<Duration>,
  user_agent: Option<Utf8Bytes<A>>,
}

impl<A: Allocator> fmt::Debug for ResolvedHttpClientOptions<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("ResolvedHttpClientOptions")
      .field("default_headers", &self.default_headers)
      .field("timeout", &self.timeout)
      .field("connect_timeout", &self.connect_timeout)
      .field("user_agent", &self.user_agent)
      .finish()
  }
}

impl<A: Allocator> Clone for ResolvedHttpClientOptions<A> {
  fn clone(&self) -> Self {
    Self {
      default_headers: self.default_headers.clone(),
      timeout: self.timeout,
      connect_timeout: self.connect_timeout,
      user_agent: self.user_agent.clone(),
    }
  }
}

impl<A: Allocator> PartialEq for ResolvedHttpClientOptions<A> {
  fn eq(&self, other: &Self) -> bool {
    self.default_headers == other.default_headers
      && self.timeout == other.timeout
      && self.connect_timeout == other.connect_timeout
      && self.user_agent == other.user_agent
  }
}

impl<A: Allocator> Eq for ResolvedHttpClientOptions<A> {}

impl<A: Allocator> ResolvedHttpClientOptions<A> {
  /// Returns the validated default HTTP headers.
  #[inline]
  pub const fn default_headers(&self) -> &HeaderMap {
    &self.default_headers
  }

  /// Returns the validated per-request timeout, if configured.
  #[inline]
  pub const fn timeout(&self) -> Option<Duration> {
    self.timeout
  }

  /// Returns the validated connection establishment timeout, if configured.
  #[inline]
  pub const fn connect_timeout(&self) -> Option<Duration> {
    self.connect_timeout
  }

  /// Returns the validated, trimmed `User-Agent` string, if configured.
  #[inline]
  pub fn user_agent(&self) -> Option<&str> {
    self.user_agent.as_deref()
  }

  /// Returns a shared reference to the heap allocator backing the custom `User-Agent`, or `None`
  /// when unset or stored inline.
  #[inline]
  pub fn user_agent_allocator(&self) -> Option<&A> {
    self.user_agent.as_ref().and_then(Utf8Bytes::allocator)
  }

  /// Applies default headers onto `target` without overwriting any header already present in
  /// `target`.
  #[inline]
  pub fn apply_default_headers(&self, target: &mut HeaderMap) {
    apply_default_headers(&self.default_headers, target);
  }
}

/// Copies headers from `defaults` into `target` for every header name not already present in
/// `target`, preserving multi-value entries.
pub fn apply_default_headers(defaults: &HeaderMap, target: &mut HeaderMap) {
  for name in defaults.keys() {
    if !target.contains_key(name) {
      for value in defaults.get_all(name) {
        target.append(name.clone(), value.clone());
      }
    }
  }
}
