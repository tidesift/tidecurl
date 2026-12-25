//! Strict IETF RFC 3986 HTTP(S)/WS(S) endpoint parsing and percent-encoding seam.
//!
//! Backed by `fluent-uri` (`#![forbid(unsafe_code)]`, `no_std`) as an interim strict RFC 3986
//! implementation until `slatetrade/fulmar` provides a native RFC 3986 URI module.
//!
//! [`EndpointRef`] and `ValidatedEndpoint` intentionally redact host, path, and query bytes in
//! their [`core::fmt::Debug`] output so API keys embedded in RPC URLs (for example `?api-key=...` or
//! `/v2/<key>`) are never leaked into diagnostic logs.

use core::fmt;
#[cfg(any(feature = "std", feature = "alloc"))]
use core::{
  alloc::Allocator,
  hash::{Hash, Hasher},
};
#[cfg(any(feature = "std", feature = "alloc"))]
use std::{alloc::Global, borrow::Cow, string::String};

use fluent_uri::Uri;
#[cfg(any(feature = "std", feature = "alloc"))]
use fluent_uri::pct_enc::{
  EStr, EString,
  encoder::{Data, Query},
};
use thiserror::Error;
use vitrina::View;

#[cfg(any(feature = "std", feature = "alloc"))]
use crate::{Utf8Bytes, Utf8BytesMut};

/// Supported HTTP and WebSocket URI schemes.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, View)]
#[view(view = copy, is(attrs(inline)))]
pub enum EndpointScheme {
  /// Plaintext HTTP (`http://`, default port `80`).
  Http,
  /// TLS-encrypted HTTP (`https://`, default port `443`).
  Https,
  /// Plaintext WebSocket (`ws://`, default port `80`).
  Ws,
  /// TLS-encrypted WebSocket (`wss://`, default port `443`).
  Wss,
}

impl EndpointScheme {
  /// Returns the canonical lowercase scheme name.
  #[inline]
  pub const fn as_str(self) -> &'static str {
    match self {
      Self::Http => "http",
      Self::Https => "https",
      Self::Ws => "ws",
      Self::Wss => "wss",
    }
  }

  /// Returns `true` for TLS-protected schemes (`https`, `wss`).
  #[inline]
  pub const fn is_tls(self) -> bool {
    matches!(self, Self::Https | Self::Wss)
  }

  /// Returns `true` for HTTP schemes (`http`, `https`).
  #[inline]
  pub const fn is_http_family(self) -> bool {
    matches!(self, Self::Http | Self::Https)
  }

  /// Returns `true` for WebSocket schemes (`ws`, `wss`).
  #[inline]
  pub const fn is_ws_family(self) -> bool {
    matches!(self, Self::Ws | Self::Wss)
  }

  /// Returns the scheme's default TCP port (`80` or `443`).
  #[inline]
  pub const fn default_port(self) -> u16 {
    if self.is_tls() { 443 } else { 80 }
  }

  fn from_scheme_str(scheme: &str) -> Option<Self> {
    if scheme.eq_ignore_ascii_case("https") {
      Some(Self::Https)
    } else if scheme.eq_ignore_ascii_case("http") {
      Some(Self::Http)
    } else if scheme.eq_ignore_ascii_case("wss") {
      Some(Self::Wss)
    } else if scheme.eq_ignore_ascii_case("ws") {
      Some(Self::Ws)
    } else {
      None
    }
  }
}

impl fmt::Display for EndpointScheme {
  #[inline]
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(self.as_str())
  }
}

/// Validation failure returned when parsing an HTTP(S) or WS(S) endpoint URL.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Error, View)]
#[view(view = copy, is(attrs(inline)))]
#[non_exhaustive]
pub enum EndpointUrlError {
  /// Input URL was empty (or contained only surrounding whitespace).
  #[error("endpoint URL must not be empty")]
  Empty,
  /// Input URL contained embedded whitespace or ASCII control characters.
  #[error("endpoint URL contains invalid whitespace or control characters")]
  InvalidCharacters,
  /// Input did not conform to IETF RFC 3986 URI syntax.
  #[error("invalid RFC 3986 URI syntax")]
  InvalidUri,
  /// Scheme was not permitted for the requested endpoint kind.
  #[error("unsupported endpoint URL scheme")]
  UnsupportedScheme,
  /// URI lacked a non-empty authority host.
  #[error("endpoint URL is missing a host")]
  MissingHost,
  /// Authority contained userinfo (`user@host`), disallowed by RFC 9110 §4.2.4.
  #[error("endpoint URL must not contain userinfo")]
  UserinfoNotAllowed,
  /// URI contained a `#fragment`, disallowed in HTTP/WS endpoints.
  #[error("endpoint URL must not contain a fragment")]
  FragmentNotAllowed,
  /// Base endpoint URL contained a `?query` component where none is permitted.
  #[error("base endpoint URL must not contain a query string")]
  QueryNotAllowed,
  /// Explicit port was empty, zero, or exceeded `65535`.
  #[error("endpoint URL contains an invalid port")]
  InvalidPort,
}

/// Borrowed, validated strict RFC 3986 HTTP(S)/WS(S) endpoint view.
///
/// Preserves raw percent-encoded path and query slices verbatim without normalizing or decoding,
/// as required by canonical request signers.
#[derive(Copy, Clone, PartialEq, Eq, Hash)]
pub struct EndpointRef<'a> {
  raw: &'a str,
  scheme: EndpointScheme,
  authority: &'a str,
  host: &'a str,
  explicit_port: Option<u16>,
  path: &'a str,
  query: Option<&'a str>,
}

impl fmt::Debug for EndpointRef<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("EndpointRef")
      .field("scheme", &self.scheme)
      .field("port", &self.port())
      .field("host_len", &self.host.len())
      .field("path_len", &self.path.len())
      .field("query_len", &self.query.map(str::len))
      .finish_non_exhaustive()
  }
}

impl fmt::Display for EndpointRef<'_> {
  #[inline]
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(self.raw)
  }
}

impl<'a> EndpointRef<'a> {
  /// Parses any strict RFC 3986 `http://`, `https://`, `ws://`, or `wss://` endpoint URL.
  pub fn parse(raw: &'a str) -> Result<Self, EndpointUrlError> {
    if raw.is_empty() {
      return Err(EndpointUrlError::Empty);
    }
    if raw
      .bytes()
      .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
      return Err(EndpointUrlError::InvalidCharacters);
    }
    let parsed = Uri::parse(raw).map_err(|_| EndpointUrlError::InvalidUri)?;
    let scheme = EndpointScheme::from_scheme_str(parsed.scheme().as_str())
      .ok_or(EndpointUrlError::UnsupportedScheme)?;
    if parsed.fragment().is_some() {
      return Err(EndpointUrlError::FragmentNotAllowed);
    }
    let auth = parsed.authority().ok_or(EndpointUrlError::MissingHost)?;
    if auth.userinfo().is_some() {
      return Err(EndpointUrlError::UserinfoNotAllowed);
    }
    let host = auth.host();
    if host.is_empty() {
      return Err(EndpointUrlError::MissingHost);
    }
    let explicit_port = match auth.port() {
      None => None,
      Some(port_str) => {
        if port_str.is_empty() {
          return Err(EndpointUrlError::InvalidPort);
        }
        let port = port_str
          .as_str()
          .parse::<u16>()
          .map_err(|_| EndpointUrlError::InvalidPort)?;
        if port == 0 {
          return Err(EndpointUrlError::InvalidPort);
        }
        Some(port)
      }
    };
    Ok(Self {
      raw,
      scheme,
      authority: auth.as_str(),
      host,
      explicit_port,
      path: parsed.path().as_str(),
      query: parsed.query().map(|q| q.as_str()),
    })
  }

  /// Parses an `http://` or `https://` endpoint URL (allowing an optional query string, e.g. for
  /// authenticated RPC endpoints).
  #[inline]
  pub fn parse_http(raw: &'a str) -> Result<Self, EndpointUrlError> {
    let ep = Self::parse(raw)?;
    if !ep.scheme.is_http_family() {
      return Err(EndpointUrlError::UnsupportedScheme);
    }
    Ok(ep)
  }

  /// Parses an `http://` or `https://` base URL, rejecting any `?query` component.
  #[inline]
  pub fn parse_http_base(raw: &'a str) -> Result<Self, EndpointUrlError> {
    let ep = Self::parse_http(raw)?;
    if ep.query.is_some() {
      return Err(EndpointUrlError::QueryNotAllowed);
    }
    Ok(ep)
  }

  /// Parses a `ws://` or `wss://` endpoint URL.
  #[inline]
  pub fn parse_ws(raw: &'a str) -> Result<Self, EndpointUrlError> {
    let ep = Self::parse(raw)?;
    if !ep.scheme.is_ws_family() {
      return Err(EndpointUrlError::UnsupportedScheme);
    }
    Ok(ep)
  }

  /// Returns the verbatim input URL string.
  #[inline]
  pub const fn as_str(&self) -> &'a str {
    self.raw
  }

  /// Returns the parsed scheme.
  #[inline]
  pub const fn scheme(&self) -> EndpointScheme {
    self.scheme
  }

  /// Returns `true` if the scheme uses TLS (`https` or `wss`).
  #[inline]
  pub const fn is_tls(&self) -> bool {
    self.scheme.is_tls()
  }

  /// Returns the raw `host[:port]` authority (suitable as an HTTP `Host` header value).
  #[inline]
  pub const fn authority(&self) -> &'a str {
    self.authority
  }

  /// Returns the host subcomponent, preserving `[` `]` brackets on IPv6 / IPvFuture literals.
  #[inline]
  pub const fn host(&self) -> &'a str {
    self.host
  }

  /// Returns the dialable host name with IPv6 enclosing brackets stripped (suitable for DNS
  /// resolution and TLS SNI).
  #[inline]
  pub fn host_for_dial(&self) -> &'a str {
    self
      .host
      .strip_prefix('[')
      .and_then(|h| h.strip_suffix(']'))
      .unwrap_or(self.host)
  }

  /// Returns the explicitly specified port, or `None` if omitted.
  #[inline]
  pub const fn explicit_port(&self) -> Option<u16> {
    self.explicit_port
  }

  /// Returns the effective TCP port (explicit port or scheme default `80` / `443`).
  #[inline]
  pub const fn port(&self) -> u16 {
    match self.explicit_port {
      Some(p) => p,
      None => self.scheme.default_port(),
    }
  }

  /// Returns the verbatim path slice (which may be empty).
  #[inline]
  pub const fn path(&self) -> &'a str {
    self.path
  }

  /// Returns the verbatim query slice without its leading `?`, if present.
  #[inline]
  pub const fn query(&self) -> Option<&'a str> {
    self.query
  }

  /// Writes the RFC 9112 §3.2.1 origin-form `request-target` (`path [ "?" query ]`, substituting
  /// `"/"` when the path is empty) without decoding or normalizing percent escapes.
  pub fn write_origin_form(&self, f: &mut impl fmt::Write) -> fmt::Result {
    if self.path.is_empty() {
      f.write_str("/")?;
    } else {
      f.write_str(self.path)?;
    }
    if let Some(query) = self.query {
      f.write_str("?")?;
      f.write_str(query)?;
    }
    Ok(())
  }
}

/// Owned, validated strict RFC 3986 HTTP(S)/WS(S) endpoint URL backed by [`Utf8Bytes`].
///
/// Redacts host, path, and query contents in [`core::fmt::Debug`] to prevent accidental secret leaks.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
pub struct ValidatedEndpoint<A: Allocator = Global> {
  url: Utf8Bytes<A>,
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> Clone for ValidatedEndpoint<A> {
  #[inline]
  fn clone(&self) -> Self {
    Self {
      url: self.url.clone(),
    }
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> PartialEq for ValidatedEndpoint<A> {
  #[inline]
  fn eq(&self, other: &Self) -> bool {
    self.url == other.url
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> Eq for ValidatedEndpoint<A> {}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> Hash for ValidatedEndpoint<A> {
  #[inline]
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.url.hash(state);
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> fmt::Debug for ValidatedEndpoint<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match EndpointRef::parse(self.url.as_str()) {
      Ok(ep) => f
        .debug_struct("ValidatedEndpoint")
        .field("scheme", &ep.scheme())
        .field("port", &ep.port())
        .field("url_len", &self.url.len())
        .finish_non_exhaustive(),
      Err(_) => f
        .debug_struct("ValidatedEndpoint")
        .field("url_len", &self.url.len())
        .finish_non_exhaustive(),
    }
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> fmt::Display for ValidatedEndpoint<A> {
  #[inline]
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(self.url.as_str())
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl ValidatedEndpoint {
  /// Trims surrounding ASCII whitespace and validates any `http`/`https`/`ws`/`wss` endpoint URL.
  #[inline]
  pub fn parse(raw: &str) -> Result<Self, EndpointUrlError> {
    Self::parse_in(raw, Global)
  }

  /// Trims surrounding ASCII whitespace and validates an `http://` or `https://` endpoint URL.
  #[inline]
  pub fn parse_http(raw: &str) -> Result<Self, EndpointUrlError> {
    Self::parse_http_in(raw, Global)
  }

  /// Trims surrounding ASCII whitespace, validates an `http://` or `https://` base URL (rejecting
  /// query strings and fragments), and strips any trailing `/` slashes so path joining is
  /// deterministic.
  #[inline]
  pub fn parse_http_base(raw: &str) -> Result<Self, EndpointUrlError> {
    Self::parse_http_base_in(raw, Global)
  }

  /// Trims surrounding ASCII whitespace and validates a `ws://` or `wss://` endpoint URL.
  #[inline]
  pub fn parse_ws(raw: &str) -> Result<Self, EndpointUrlError> {
    Self::parse_ws_in(raw, Global)
  }

  /// Joins this base endpoint URL with a relative `path_and_query`, avoiding accidental double
  /// slashes when the base URL ends with `/`.
  #[inline]
  pub fn join_path_and_query(&self, path_and_query: &str) -> Utf8Bytes {
    self.join_path_and_query_in(path_and_query, Global)
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> ValidatedEndpoint<A> {
  /// Trims surrounding ASCII whitespace, validates any `http`/`https`/`ws`/`wss` endpoint URL,
  /// and stores it in `alloc`.
  pub fn parse_in(raw: &str, alloc: A) -> Result<Self, EndpointUrlError> {
    let trimmed = raw.trim();
    EndpointRef::parse(trimmed)?;
    Ok(Self {
      url: Utf8Bytes::copy_from_str_in(trimmed, alloc),
    })
  }

  /// Trims surrounding ASCII whitespace, validates an `http://` or `https://` endpoint URL, and
  /// stores it in `alloc`.
  pub fn parse_http_in(raw: &str, alloc: A) -> Result<Self, EndpointUrlError> {
    let trimmed = raw.trim();
    EndpointRef::parse_http(trimmed)?;
    Ok(Self {
      url: Utf8Bytes::copy_from_str_in(trimmed, alloc),
    })
  }

  /// Trims surrounding ASCII whitespace, validates an `http://` or `https://` base URL (rejecting
  /// query strings and fragments), strips trailing `/` slashes, and stores the normalized URL in
  /// `alloc`.
  pub fn parse_http_base_in(raw: &str, alloc: A) -> Result<Self, EndpointUrlError> {
    let trimmed = raw.trim();
    EndpointRef::parse_http_base(trimmed)?;
    let normalized = trimmed.trim_end_matches('/');
    // Re-check after trimming trailing slashes (for example `https://` would have failed already,
    // while `https://host///` normalizes cleanly to `https://host`).
    EndpointRef::parse_http_base(normalized)?;
    Ok(Self {
      url: Utf8Bytes::copy_from_str_in(normalized, alloc),
    })
  }

  /// Trims surrounding ASCII whitespace, validates a `ws://` or `wss://` endpoint URL, and stores
  /// it in `alloc`.
  pub fn parse_ws_in(raw: &str, alloc: A) -> Result<Self, EndpointUrlError> {
    let trimmed = raw.trim();
    EndpointRef::parse_ws(trimmed)?;
    Ok(Self {
      url: Utf8Bytes::copy_from_str_in(trimmed, alloc),
    })
  }

  /// Returns the underlying URL string slice.
  #[inline]
  pub fn as_str(&self) -> &str {
    self.url.as_str()
  }

  /// Returns a borrowed [`EndpointRef`] view over this validated endpoint.
  #[inline]
  pub fn as_endpoint_ref(&self) -> EndpointRef<'_> {
    EndpointRef::parse(self.url.as_str()).expect("ValidatedEndpoint is always a valid EndpointRef")
  }

  /// Consumes `self` and returns the underlying [`Utf8Bytes`].
  #[inline]
  pub fn into_utf8_bytes(self) -> Utf8Bytes<A> {
    self.url
  }

  /// Returns a shared reference to the heap allocator backing the URL, or `None` when stored
  /// inline, static, or empty.
  #[inline]
  pub fn allocator(&self) -> Option<&A> {
    self.url.allocator()
  }

  /// Formats the RFC 9112 §3.2.1 origin-form `request-target` (`path [ "?" query ]`, defaulting an
  /// empty path to `"/"`) while preserving verbatim percent-encoding.
  pub fn origin_form(&self) -> String {
    let ep = self.as_endpoint_ref();
    let mut out = String::with_capacity(
      ep.path()
        .len()
        .max(1)
        .saturating_add(ep.query().map_or(0, |q| q.len().saturating_add(1))),
    );
    let _ = ep.write_origin_form(&mut out);
    out
  }

  /// Formats the RFC 9112 §3.2.1 origin-form `request-target` into [`Utf8Bytes`] backed by
  /// `alloc`.
  pub fn origin_form_in<B: Allocator>(&self, alloc: B) -> Utf8Bytes<B> {
    let ep = self.as_endpoint_ref();
    let mut out = Utf8BytesMut::with_capacity_in(
      ep.path()
        .len()
        .max(1)
        .saturating_add(ep.query().map_or(0, |q| q.len().saturating_add(1))),
      alloc,
    );
    let _ = ep.write_origin_form(&mut out);
    out.freeze()
  }

  /// Joins this base endpoint URL with a relative `path_and_query`, storing the joined URL in
  /// `alloc` without touching `Global`.
  pub fn join_path_and_query_in<B: Allocator>(
    &self,
    path_and_query: &str,
    alloc: B,
  ) -> Utf8Bytes<B> {
    let base = self.url.as_str().trim_end_matches('/');
    if path_and_query.is_empty() {
      return Utf8Bytes::copy_from_str_in(base, alloc);
    }
    let mut out = Utf8BytesMut::with_capacity_in(
      base
        .len()
        .saturating_add(path_and_query.len())
        .saturating_add(1),
      alloc,
    );
    out.push_str(base);
    if !path_and_query.starts_with('/') && !path_and_query.starts_with('?') {
      out.push('/');
    }
    out.push_str(path_and_query);
    out.freeze()
  }
}

/// Error returned when strictly percent-decoding an RFC 3986 string.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Error, View)]
#[view(view = copy, is(attrs(inline)))]
pub enum PercentDecodeError {
  /// Input contained an invalid RFC 3986 character or malformed `%XX` escape.
  #[error("invalid percent-encoded sequence")]
  InvalidEncoding,
  /// Decoded byte sequence was not valid UTF-8.
  #[error("percent-decoded bytes are not valid UTF-8")]
  InvalidUtf8,
}

/// Percent-encodes `input` under strict RFC 3986 §2.3 `unreserved` rules using uppercase `%XX`
/// escapes (backed by `fluent-uri`).
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[inline]
pub fn percent_encode(input: &str) -> String {
  let mut out = EString::<Data>::with_capacity(input.len());
  out.encode_str::<Data>(input);
  out.into_string()
}

/// Strictly percent-decodes an RFC 3986 query/path/data slice into raw bytes, rejecting malformed
/// `%` escapes and disallowed URI bytes.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[inline]
pub fn percent_decode_bytes(input: &str) -> Result<Cow<'_, [u8]>, PercentDecodeError> {
  let estr = EStr::<Query>::new(input).ok_or(PercentDecodeError::InvalidEncoding)?;
  Ok(estr.decode().to_bytes())
}

/// Strictly percent-decodes an RFC 3986 query/path/data slice into UTF-8 text.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[inline]
pub fn percent_decode_utf8(input: &str) -> Result<Cow<'_, str>, PercentDecodeError> {
  let estr = EStr::<Query>::new(input).ok_or(PercentDecodeError::InvalidEncoding)?;
  estr
    .decode()
    .to_string()
    .map_err(|_| PercentDecodeError::InvalidUtf8)
}
