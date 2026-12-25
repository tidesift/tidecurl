use core::{alloc::Allocator, fmt, time::Duration};
use std::alloc::Global;

use ::http::{
  HeaderMap, HeaderName, HeaderValue,
  header::{AUTHORIZATION, InvalidHeaderName, InvalidHeaderValue, USER_AGENT},
};
use packvec::Utf8Bytes;
use tidecurl_utils::{EndpointUrlError, ValidatedEndpoint};
use vitrina::View;

use crate::DEFAULT_USER_AGENT;

/// Default TCP/TLS + WebSocket handshake timeout (`10` seconds).
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Default bounded event channel capacity for asynchronous WebSocket clients (`1024`).
pub const DEFAULT_EVENT_BUFFER: usize = 1_024;

/// Default initial reconnect delay for [`ReconnectPolicy::default_exponential`] (`500` ms).
pub const DEFAULT_RECONNECT_INITIAL_DELAY: Duration = Duration::from_millis(500);

/// Default maximum reconnect backoff delay for [`ReconnectPolicy::default_exponential`] (`30` s).
pub const DEFAULT_RECONNECT_MAX_DELAY: Duration = Duration::from_secs(30);

/// Identifies which timeout option in [`WsConnectOptions`] was invalid.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, View)]
#[view(view = copy, as_str(attrs(inline)), display, is(attrs(inline)))]
#[non_exhaustive]
pub enum WsTimeoutField {
  /// TCP/TLS + handshake connection timeout (`connect_timeout`).
  #[view(str = "connectTimeout")]
  Connect,
  /// Maximum single read-poll duration (`read_timeout`).
  #[view(str = "readTimeout")]
  Read,
}

/// Error payload returned when [`ReconnectPolicy::exponential`] receives a `max_delay` smaller
/// than `initial_delay`.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, thiserror::Error, View)]
#[view(view = copy, new(const, attrs(inline)), get(const, attrs(inline)))]
#[error("reconnect `maxDelay` ({max:?}) must be >= `initialDelay` ({initial:?})")]
pub struct ReconnectBoundsError {
  /// The configured initial reconnect delay.
  initial: Duration,
  /// The configured maximum reconnect delay.
  max: Duration,
}

/// Error returned while configuring or validating [`WsConnectOptions`] or [`ReconnectPolicy`].
#[derive(Debug, thiserror::Error, View)]
#[view(is(attrs(inline)), unwrap(attrs(inline)), try_unwrap(attrs(inline)))]
#[non_exhaustive]
pub enum WsOptionsError {
  /// The configured WebSocket endpoint URL failed strict RFC 3986 validation.
  #[error("invalid WebSocket URL: {0}")]
  InvalidUrl(#[from] EndpointUrlError),

  /// A custom handshake header name was not a valid HTTP header name.
  #[error("invalid WebSocket handshake header name: {0}")]
  InvalidHeaderName(#[from] InvalidHeaderName),

  /// A custom handshake header value or bearer token was not a valid HTTP header value.
  #[error("invalid WebSocket handshake header value: {0}")]
  InvalidHeaderValue(#[from] InvalidHeaderValue),

  /// A configured timeout duration was zero.
  #[error("`{0}` must be greater than zero")]
  ZeroTimeout(WsTimeoutField),

  /// A configured `User-Agent` string was empty or whitespace-only.
  #[error("`userAgent` must not be empty")]
  EmptyUserAgent,

  /// The configured event channel buffer capacity was zero.
  #[error("`eventBuffer` must be greater than zero")]
  ZeroEventBuffer,

  /// Initial reconnect delay must be greater than zero.
  #[error("reconnect `initialDelay` must be greater than zero")]
  ZeroReconnectDelay,

  /// Maximum reconnect delay was smaller than initial reconnect delay.
  #[error(transparent)]
  InvalidReconnectBounds(#[from] ReconnectBoundsError),
}

/// Deterministic reconnect backoff policy for WebSocket clients.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, View)]
#[view(view = copy, get(const, attrs(inline)))]
pub struct ReconnectPolicy {
  /// Whether automatic reconnection is enabled.
  #[view(get(rename = is_enabled))]
  enabled: bool,
  #[view(skip)]
  initial_delay: Duration,
  #[view(skip)]
  max_delay: Duration,
  /// The configured maximum consecutive reconnect attempts (`None` = unlimited).
  max_attempts: Option<u32>,
}

impl Default for ReconnectPolicy {
  #[inline]
  fn default() -> Self {
    Self::disabled()
  }
}

impl ReconnectPolicy {
  /// Disables automatic reconnection.
  #[inline]
  pub const fn disabled() -> Self {
    Self {
      enabled: false,
      initial_delay: DEFAULT_RECONNECT_INITIAL_DELAY,
      max_delay: DEFAULT_RECONNECT_MAX_DELAY,
      max_attempts: Some(0),
    }
  }

  /// Creates an exponential backoff policy (`500ms` initial, `30s` cap, unlimited attempts).
  #[inline]
  pub const fn default_exponential() -> Self {
    Self {
      enabled: true,
      initial_delay: DEFAULT_RECONNECT_INITIAL_DELAY,
      max_delay: DEFAULT_RECONNECT_MAX_DELAY,
      max_attempts: None,
    }
  }

  /// Creates a validated exponential backoff reconnect policy.
  ///
  /// - `initial_delay`: delay before reconnect attempt `0` (must be non-zero).
  /// - `max_delay`: upper cap on doubled backoff delays (must be `>= initial_delay`).
  /// - `max_attempts`: optional limit on consecutive reconnect attempts before giving up
  ///   (`None` = retry indefinitely).
  pub fn exponential(
    initial_delay: Duration,
    max_delay: Duration,
    max_attempts: Option<u32>,
  ) -> Result<Self, WsOptionsError> {
    if initial_delay.is_zero() {
      return Err(WsOptionsError::ZeroReconnectDelay);
    }
    if max_delay < initial_delay {
      return Err(ReconnectBoundsError::new(initial_delay, max_delay).into());
    }
    Ok(Self {
      enabled: true,
      initial_delay,
      max_delay,
      max_attempts,
    })
  }

  /// Returns the initial reconnect delay when enabled.
  #[inline]
  pub const fn initial_delay(&self) -> Option<Duration> {
    if self.enabled {
      Some(self.initial_delay)
    } else {
      None
    }
  }

  /// Returns the maximum reconnect delay cap when enabled.
  #[inline]
  pub const fn max_delay(&self) -> Option<Duration> {
    if self.enabled {
      Some(self.max_delay)
    } else {
      None
    }
  }

  /// Returns the delay to sleep before zero-indexed consecutive reconnect `attempt`, or `None`
  /// if reconnection is disabled or `max_attempts` has been reached.
  #[inline]
  pub fn delay_for_attempt(&self, attempt: u32) -> Option<Duration> {
    if !self.enabled {
      return None;
    }
    if let Some(max) = self.max_attempts
      && attempt >= max
    {
      return None;
    }
    let mult = 1_u32.checked_shl(attempt);
    let scaled = mult
      .and_then(|m| self.initial_delay.checked_mul(m))
      .unwrap_or(self.max_delay);
    Some(scaled.min(self.max_delay))
  }
}

/// Venue-agnostic WebSocket connection configuration validated into [`ResolvedWsConnectOptions`].
///
/// Redacts the raw WebSocket URL in `Debug` output so API keys embedded in query strings or paths
/// are never leaked into diagnostic logs.
///
/// The URL and optional `User-Agent` allocate through `A`. `default_headers` uses `http::HeaderMap`,
/// which allocates on `Global` once headers are inserted (an empty `HeaderMap` does not allocate).
pub struct WsConnectOptions<A: Allocator = Global> {
  url: Utf8Bytes<A>,
  default_headers: HeaderMap,
  connect_timeout: Option<Duration>,
  read_timeout: Option<Duration>,
  user_agent: Option<Utf8Bytes<A>>,
  reconnect: ReconnectPolicy,
  event_buffer: usize,
  alloc: A,
}

impl<A: Allocator + Clone> Clone for WsConnectOptions<A> {
  fn clone(&self) -> Self {
    Self {
      url: self.url.clone(),
      default_headers: self.default_headers.clone(),
      connect_timeout: self.connect_timeout,
      read_timeout: self.read_timeout,
      user_agent: self.user_agent.clone(),
      reconnect: self.reconnect,
      event_buffer: self.event_buffer,
      alloc: self.alloc.clone(),
    }
  }
}

impl<A: Allocator> PartialEq for WsConnectOptions<A> {
  fn eq(&self, other: &Self) -> bool {
    self.url == other.url
      && self.default_headers == other.default_headers
      && self.connect_timeout == other.connect_timeout
      && self.read_timeout == other.read_timeout
      && self.user_agent == other.user_agent
      && self.reconnect == other.reconnect
      && self.event_buffer == other.event_buffer
  }
}

impl<A: Allocator> Eq for WsConnectOptions<A> {}

impl<A: Allocator> fmt::Debug for WsConnectOptions<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("WsConnectOptions")
      .field("url_len", &self.url.len())
      .field("default_headers", &self.default_headers)
      .field("connect_timeout", &self.connect_timeout)
      .field("read_timeout", &self.read_timeout)
      .field("user_agent", &self.user_agent)
      .field("reconnect", &self.reconnect)
      .field("event_buffer", &self.event_buffer)
      .finish()
  }
}

impl WsConnectOptions {
  /// Creates WebSocket connection options targeting a raw `ws://` or `wss://` URL string,
  /// starting with [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT) and validated when
  /// [`resolve`](Self::resolve) is called.
  #[inline]
  pub fn new(url: impl AsRef<str>) -> Self {
    Self::new_in(url, Global)
  }

  /// Creates WebSocket connection options from an already validated [`ValidatedEndpoint`],
  /// starting with [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT).
  #[inline]
  pub fn from_endpoint(endpoint: ValidatedEndpoint) -> Self {
    Self::from_endpoint_in(endpoint, Global)
  }
}

impl<A: Allocator> WsConnectOptions<A> {
  /// Creates WebSocket connection options targeting `url`, starting with
  /// [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT) and allocating string storage in `alloc`.
  #[inline]
  pub fn new_in(url: impl AsRef<str>, alloc: A) -> Self
  where
    A: Clone,
  {
    let url = Utf8Bytes::copy_from_str_in(url.as_ref(), alloc.clone());
    Self::from_utf8_in(url, alloc)
  }

  /// Creates WebSocket connection options from an already validated [`ValidatedEndpoint`] without
  /// copying its URL buffer, starting with [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT) and
  /// using `alloc` for subsequent string updates.
  #[inline]
  pub fn from_endpoint_in(endpoint: ValidatedEndpoint<A>, alloc: A) -> Self
  where
    A: Clone,
  {
    Self::from_utf8_in(endpoint.into_utf8_bytes(), alloc)
  }

  #[inline]
  fn from_utf8_in(url: Utf8Bytes<A>, alloc: A) -> Self
  where
    A: Clone,
  {
    Self {
      url,
      default_headers: HeaderMap::new(),
      connect_timeout: Some(DEFAULT_CONNECT_TIMEOUT),
      read_timeout: None,
      user_agent: Some(Utf8Bytes::from_static_in(DEFAULT_USER_AGENT, alloc.clone())),
      reconnect: ReconnectPolicy::disabled(),
      event_buffer: DEFAULT_EVENT_BUFFER,
      alloc,
    }
  }

  /// Returns a shared reference to the allocator used for owned string storage.
  #[inline]
  pub const fn allocator(&self) -> &A {
    &self.alloc
  }

  /// Returns the configured raw WebSocket URL string.
  #[inline]
  pub fn url(&self) -> &str {
    self.url.as_str()
  }

  /// Replaces the target WebSocket URL string, allocating in `self`'s allocator.
  #[must_use]
  #[inline]
  pub fn with_url(mut self, url: impl AsRef<str>) -> Self
  where
    A: Clone,
  {
    self.url = Utf8Bytes::copy_from_str_in(url.as_ref(), self.alloc.clone());
    self
  }

  /// Replaces the target WebSocket URL from an already-allocated [`Utf8Bytes`] handle without
  /// copying.
  #[must_use]
  #[inline]
  pub fn with_url_utf8(mut self, url: Utf8Bytes<A>) -> Self {
    self.url = url;
    self
  }

  /// Returns the configured handshake headers.
  #[inline]
  pub const fn default_headers(&self) -> &HeaderMap {
    &self.default_headers
  }

  /// Returns a mutable reference to the configured handshake headers.
  #[inline]
  pub const fn default_headers_mut(&mut self) -> &mut HeaderMap {
    &mut self.default_headers
  }

  /// Inserts a typed HTTP header on the WebSocket upgrade handshake request.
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

  /// Merges `headers` into the handshake header map, replacing existing entries for matching names.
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

  /// Parses and inserts a handshake header from string slices.
  pub fn try_with_header(mut self, name: &str, value: &str) -> Result<Self, WsOptionsError> {
    let name = HeaderName::from_bytes(name.as_bytes())?;
    let value = HeaderValue::from_str(value)?;
    self.default_headers.insert(name, value);
    Ok(self)
  }

  /// Parses and inserts a sensitive handshake header redacted in `Debug` output.
  pub fn try_with_sensitive_header(
    mut self,
    name: &str,
    value: &str,
  ) -> Result<Self, WsOptionsError> {
    let name = HeaderName::from_bytes(name.as_bytes())?;
    let mut value = HeaderValue::from_str(value)?;
    value.set_sensitive(true);
    self.default_headers.insert(name, value);
    Ok(self)
  }

  /// Inserts a sensitive `Authorization: Bearer <token>` handshake header.
  pub fn try_with_bearer_token(mut self, token: &str) -> Result<Self, WsOptionsError> {
    let raw = format!("Bearer {token}");
    let mut value = HeaderValue::from_str(&raw)?;
    value.set_sensitive(true);
    self.default_headers.insert(AUTHORIZATION, value);
    Ok(self)
  }

  /// Returns the configured connection/handshake timeout, if any.
  #[inline]
  pub const fn connect_timeout(&self) -> Option<Duration> {
    self.connect_timeout
  }

  /// Sets the TCP/TLS + WebSocket handshake timeout.
  #[must_use]
  #[inline]
  pub const fn with_connect_timeout(mut self, timeout: Duration) -> Self {
    self.connect_timeout = Some(timeout);
    self
  }

  /// Disables the connection/handshake timeout.
  #[must_use]
  #[inline]
  pub const fn without_connect_timeout(mut self) -> Self {
    self.connect_timeout = None;
    self
  }

  /// Returns the configured synchronous read-poll timeout cap, if any.
  #[inline]
  pub const fn read_timeout(&self) -> Option<Duration> {
    self.read_timeout
  }

  /// Sets the synchronous read-poll timeout cap.
  #[must_use]
  #[inline]
  pub const fn with_read_timeout(mut self, timeout: Duration) -> Self {
    self.read_timeout = Some(timeout);
    self
  }

  /// Clears any configured synchronous read-poll timeout cap.
  #[must_use]
  #[inline]
  pub const fn without_read_timeout(mut self) -> Self {
    self.read_timeout = None;
    self
  }

  /// Returns the configured `User-Agent` string, if any (defaults to
  /// [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT)).
  #[inline]
  pub fn user_agent(&self) -> Option<&str> {
    self.user_agent.as_deref()
  }

  /// Sets the `User-Agent` header on the WebSocket upgrade handshake, allocated in `self`'s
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

  /// Suppresses the `User-Agent` option so no `User-Agent` header is sent on the upgrade handshake
  /// unless supplied via default headers.
  #[must_use]
  #[inline]
  pub fn without_user_agent(mut self) -> Self {
    self.user_agent = None;
    self
  }

  /// Returns the configured [`ReconnectPolicy`].
  #[inline]
  pub const fn reconnect_policy(&self) -> ReconnectPolicy {
    self.reconnect
  }

  /// Sets the [`ReconnectPolicy`].
  #[must_use]
  #[inline]
  pub const fn with_reconnect_policy(mut self, reconnect: ReconnectPolicy) -> Self {
    self.reconnect = reconnect;
    self
  }

  /// Returns the configured event channel buffer capacity.
  #[inline]
  pub const fn event_buffer(&self) -> usize {
    self.event_buffer
  }

  /// Sets the bounded event channel capacity for asynchronous WebSocket clients.
  #[must_use]
  #[inline]
  pub const fn with_event_buffer(mut self, event_buffer: usize) -> Self {
    self.event_buffer = event_buffer;
    self
  }

  /// Validates all fields and produces an immutable [`ResolvedWsConnectOptions`] in `self`'s
  /// allocator.
  #[inline]
  pub fn resolve(&self) -> Result<ResolvedWsConnectOptions<A>, WsOptionsError>
  where
    A: Clone,
  {
    self.resolve_in(self.alloc.clone())
  }

  /// Validates all fields and produces an immutable [`ResolvedWsConnectOptions`] allocating the
  /// validated endpoint and optional `User-Agent` in `alloc`.
  ///
  /// Note: validating a non-`None` `User-Agent` invokes `http::HeaderValue::from_str`, which
  /// temporarily allocates on `Global` inside the `http` crate.
  pub fn resolve_in<B: Allocator + Clone>(
    &self,
    alloc: B,
  ) -> Result<ResolvedWsConnectOptions<B>, WsOptionsError> {
    if matches!(self.connect_timeout, Some(d) if d.is_zero()) {
      return Err(WsOptionsError::ZeroTimeout(WsTimeoutField::Connect));
    }
    if matches!(self.read_timeout, Some(d) if d.is_zero()) {
      return Err(WsOptionsError::ZeroTimeout(WsTimeoutField::Read));
    }
    let user_agent = match self.user_agent.as_deref() {
      Some(ua) => {
        let trimmed = ua.trim();
        if trimmed.is_empty() {
          return Err(WsOptionsError::EmptyUserAgent);
        }
        HeaderValue::from_str(trimmed)?;
        Some(Utf8Bytes::copy_from_str_in(trimmed, alloc.clone()))
      }
      None => None,
    };
    if self.event_buffer == 0 {
      return Err(WsOptionsError::ZeroEventBuffer);
    }

    let endpoint = ValidatedEndpoint::parse_ws_in(self.url.as_str(), alloc)?;

    Ok(ResolvedWsConnectOptions {
      endpoint,
      default_headers: self.default_headers.clone(),
      connect_timeout: self.connect_timeout,
      read_timeout: self.read_timeout,
      user_agent,
      reconnect: self.reconnect,
      event_buffer: self.event_buffer,
    })
  }
}

/// Validated, immutable WebSocket connection options produced by [`WsConnectOptions::resolve`].
pub struct ResolvedWsConnectOptions<A: Allocator = Global> {
  endpoint: ValidatedEndpoint<A>,
  default_headers: HeaderMap,
  connect_timeout: Option<Duration>,
  read_timeout: Option<Duration>,
  user_agent: Option<Utf8Bytes<A>>,
  reconnect: ReconnectPolicy,
  event_buffer: usize,
}

impl<A: Allocator> fmt::Debug for ResolvedWsConnectOptions<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("ResolvedWsConnectOptions")
      .field("endpoint", &self.endpoint)
      .field("default_headers", &self.default_headers)
      .field("connect_timeout", &self.connect_timeout)
      .field("read_timeout", &self.read_timeout)
      .field("user_agent", &self.user_agent)
      .field("reconnect", &self.reconnect)
      .field("event_buffer", &self.event_buffer)
      .finish()
  }
}

impl<A: Allocator> Clone for ResolvedWsConnectOptions<A> {
  fn clone(&self) -> Self {
    Self {
      endpoint: self.endpoint.clone(),
      default_headers: self.default_headers.clone(),
      connect_timeout: self.connect_timeout,
      read_timeout: self.read_timeout,
      user_agent: self.user_agent.clone(),
      reconnect: self.reconnect,
      event_buffer: self.event_buffer,
    }
  }
}

impl<A: Allocator> PartialEq for ResolvedWsConnectOptions<A> {
  fn eq(&self, other: &Self) -> bool {
    self.endpoint == other.endpoint
      && self.default_headers == other.default_headers
      && self.connect_timeout == other.connect_timeout
      && self.read_timeout == other.read_timeout
      && self.user_agent == other.user_agent
      && self.reconnect == other.reconnect
      && self.event_buffer == other.event_buffer
  }
}

impl<A: Allocator> Eq for ResolvedWsConnectOptions<A> {}

impl<A: Allocator> ResolvedWsConnectOptions<A> {
  /// Returns the validated WebSocket [`ValidatedEndpoint`] (`ws://` or `wss://`).
  #[inline]
  pub const fn endpoint(&self) -> &ValidatedEndpoint<A> {
    &self.endpoint
  }

  /// Returns the resolved WebSocket URL string slice.
  #[inline]
  pub fn ws_url(&self) -> &str {
    self.endpoint.as_str()
  }

  /// Returns the configured handshake headers.
  #[inline]
  pub const fn default_headers(&self) -> &HeaderMap {
    &self.default_headers
  }

  /// Returns the connection/handshake timeout, if configured.
  #[inline]
  pub const fn connect_timeout(&self) -> Option<Duration> {
    self.connect_timeout
  }

  /// Returns the synchronous read-poll timeout cap, if configured.
  #[inline]
  pub const fn read_timeout(&self) -> Option<Duration> {
    self.read_timeout
  }

  /// Returns the validated, trimmed `User-Agent` string, if configured.
  #[inline]
  pub fn user_agent(&self) -> Option<&str> {
    self.user_agent.as_deref()
  }

  /// Returns the automatic [`ReconnectPolicy`].
  #[inline]
  pub const fn reconnect_policy(&self) -> ReconnectPolicy {
    self.reconnect
  }

  /// Returns the bounded event buffer capacity for async clients.
  #[inline]
  pub const fn event_buffer(&self) -> usize {
    self.event_buffer
  }

  /// Builds the merged HTTP handshake header map, injecting `User-Agent` if configured and not
  /// explicitly overridden in [`default_headers`](Self::default_headers).
  pub fn build_handshake_headers(&self) -> HeaderMap {
    let mut headers = self.default_headers.clone();
    if let Some(ua) = self.user_agent.as_deref()
      && !headers.contains_key(USER_AGENT)
      && let Ok(val) = HeaderValue::from_str(ua)
    {
      headers.insert(USER_AGENT, val);
    }
    headers
  }
}
