//! Transport-blind HTTP request/response primitives, RFC 3986 query formatting, and pluggable JSON
//! codec seam.

#[cfg(any(feature = "std", feature = "alloc"))]
use core::fmt::Write as _;
use core::{fmt, str::FromStr};
#[cfg(any(feature = "std", feature = "alloc"))]
use std::{string::String, vec::Vec};

#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
use serde::{Serialize, de::DeserializeOwned};
use thiserror::Error;
use vitrina::View;

#[cfg(any(feature = "std", feature = "alloc"))]
use crate::{Utf8Bytes, utf8_from_string};

/// Canonical `Content-Type` header value for JSON request bodies (`"application/json"`).
pub const CONTENT_TYPE_JSON: &str = "application/json";

/// Canonical `Content-Type` header value for UTF-8 plain text bodies.
pub const CONTENT_TYPE_TEXT_PLAIN: &str = "text/plain; charset=utf-8";

/// Canonical `Content-Type` header value for form URL-encoded request bodies.
pub const CONTENT_TYPE_FORM_URLENCODED: &str = "application/x-www-form-urlencoded";

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

/// Error returned when parsing an unsupported HTTP method string.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Error)]
#[error("unsupported HTTP method")]
pub struct ParseHttpMethodError;

/// Standard HTTP request method used across REST operations.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, View)]
#[view(view = copy, is(attrs(inline)))]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "UPPERCASE"))]
#[non_exhaustive]
pub enum HttpMethod {
  /// HTTP `GET`.
  Get,
  /// HTTP `POST`.
  Post,
  /// HTTP `PUT`.
  Put,
  /// HTTP `DELETE`.
  Delete,
  /// HTTP `PATCH`.
  Patch,
  /// HTTP `HEAD`.
  Head,
  /// HTTP `OPTIONS`.
  Options,
}

impl HttpMethod {
  /// Returns the canonical uppercase RFC 9110 method token.
  #[inline]
  pub const fn as_str(self) -> &'static str {
    match self {
      Self::Get => "GET",
      Self::Post => "POST",
      Self::Put => "PUT",
      Self::Delete => "DELETE",
      Self::Patch => "PATCH",
      Self::Head => "HEAD",
      Self::Options => "OPTIONS",
    }
  }

  /// Returns `true` if the method is safe under RFC 9110 §9.2.1 (`GET`, `HEAD`, `OPTIONS`).
  #[inline]
  pub const fn is_safe(self) -> bool {
    matches!(self, Self::Get | Self::Head | Self::Options)
  }

  /// Returns `true` if the method is idempotent under RFC 9110 §9.2.2 (`GET`, `HEAD`, `OPTIONS`,
  /// `PUT`, `DELETE`).
  #[inline]
  pub const fn is_idempotent(self) -> bool {
    matches!(
      self,
      Self::Get | Self::Head | Self::Options | Self::Put | Self::Delete
    )
  }
}

impl fmt::Display for HttpMethod {
  #[inline]
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(self.as_str())
  }
}

impl FromStr for HttpMethod {
  type Err = ParseHttpMethodError;

  #[inline]
  fn from_str(s: &str) -> Result<Self, Self::Err> {
    match s {
      "GET" => Ok(Self::Get),
      "POST" => Ok(Self::Post),
      "PUT" => Ok(Self::Put),
      "DELETE" => Ok(Self::Delete),
      "PATCH" => Ok(Self::Patch),
      "HEAD" => Ok(Self::Head),
      "OPTIONS" => Ok(Self::Options),
      _ => Err(ParseHttpMethodError),
    }
  }
}

/// Returns `true` for HTTP 2xx success status codes (`200..300`).
#[inline]
pub const fn is_success_status(status: u16) -> bool {
  status >= 200 && status < 300
}

/// Trims leading and trailing ASCII whitespace bytes from `bytes`.
#[inline]
pub fn trim_ascii_whitespace(mut bytes: &[u8]) -> &[u8] {
  while let Some((&first, rest)) = bytes.split_first() {
    if first.is_ascii_whitespace() {
      bytes = rest;
    } else {
      break;
    }
  }
  while let Some((&last, rest)) = bytes.split_last() {
    if last.is_ascii_whitespace() {
      bytes = rest;
    } else {
      break;
    }
  }
  bytes
}

/// Truncates `text` to at most `max_bytes` bytes without splitting a UTF-8 code point.
#[inline]
pub fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
  if text.len() <= max_bytes {
    return text;
  }
  let mut end = max_bytes;
  while end > 0 && !text.is_char_boundary(end) {
    end -= 1;
  }
  &text[..end]
}

/// Returns `true` if `byte` is an RFC 3986 §2.3 `unreserved` character (`ALPHA / DIGIT / "-" /
/// "." / "_" / "~"`).
#[inline]
pub const fn is_unreserved_byte(byte: u8) -> bool {
  byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

/// Output buffer did not have enough capacity to hold the encoded bytes.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Error, View)]
#[error("output buffer too small: needed {needed} bytes, available {available} bytes")]
#[view(view = copy, new(const, attrs(inline)), get(const, attrs(inline)))]
pub struct BufferTooSmallError {
  /// Required output capacity in bytes.
  needed: usize,
  /// Caller-supplied output buffer capacity in bytes.
  available: usize,
}

/// Computes the exact byte length produced by RFC 3986 §2.3 unreserved percent-encoding of
/// `input`, returning `None` on `usize` overflow.
#[inline]
pub fn percent_encoded_unreserved_len(input: &[u8]) -> Option<usize> {
  let mut total = 0_usize;
  for &byte in input {
    let add = if is_unreserved_byte(byte) { 1 } else { 3 };
    total = total.checked_add(add)?;
  }
  Some(total)
}

/// Percent-encodes `input` using RFC 3986 §2.3 `unreserved` rules (uppercase `%XX`) into `out`,
/// returning the number of bytes written.
pub fn percent_encode_unreserved_into(
  input: &[u8],
  out: &mut [u8],
) -> Result<usize, BufferTooSmallError> {
  let Some(needed) = percent_encoded_unreserved_len(input) else {
    return Err(BufferTooSmallError::new(usize::MAX, out.len()));
  };
  if out.len() < needed {
    return Err(BufferTooSmallError::new(needed, out.len()));
  }
  let mut pos = 0_usize;
  for &byte in input {
    if is_unreserved_byte(byte) {
      out[pos] = byte;
      pos += 1;
    } else {
      out[pos] = b'%';
      out[pos + 1] = HEX_UPPER[(byte >> 4) as usize];
      out[pos + 2] = HEX_UPPER[(byte & 0x0F) as usize];
      pos += 3;
    }
  }
  Ok(pos)
}

/// Zero-allocation [`fmt::Display`] wrapper that percent-encodes bytes under RFC 3986 §2.3
/// `unreserved` rules using uppercase `%XX` escapes.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct PercentEncodeUnreserved<'a> {
  bytes: &'a [u8],
}

impl<'a> PercentEncodeUnreserved<'a> {
  /// Wraps a UTF-8 string slice for RFC 3986 §2.3 uppercase percent-encoding on display.
  #[inline]
  pub const fn new(input: &'a str) -> Self {
    Self {
      bytes: input.as_bytes(),
    }
  }

  /// Wraps raw bytes for RFC 3986 §2.3 uppercase percent-encoding on display.
  #[inline]
  pub const fn from_bytes(bytes: &'a [u8]) -> Self {
    Self { bytes }
  }
}

impl fmt::Display for PercentEncodeUnreserved<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for &byte in self.bytes {
      if is_unreserved_byte(byte) {
        f.write_str(core::str::from_utf8(&[byte]).unwrap_or(""))?;
      } else {
        let escaped = [
          b'%',
          HEX_UPPER[(byte >> 4) as usize],
          HEX_UPPER[(byte & 0x0F) as usize],
        ];
        f.write_str(core::str::from_utf8(&escaped).unwrap_or(""))?;
      }
    }
    Ok(())
  }
}

/// Appends `input` percent-encoded under RFC 3986 §2.3 `unreserved` rules (uppercase `%XX`, spaces
/// encoded as `%20`) onto `out`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
pub fn push_percent_encoded(out: &mut String, input: &str) {
  for &byte in input.as_bytes() {
    if is_unreserved_byte(byte) {
      out.push(byte as char);
    } else {
      out.push('%');
      out.push(HEX_UPPER[(byte >> 4) as usize] as char);
      out.push(HEX_UPPER[(byte & 0x0F) as usize] as char);
    }
  }
}

/// Percent-encodes `input` under RFC 3986 §2.3 `unreserved` rules (uppercase `%XX`).
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[inline]
pub fn percent_encode_unreserved(input: &str) -> String {
  let mut out = String::with_capacity(input.len());
  push_percent_encoded(&mut out, input);
  out
}

/// Appends a single RFC 3986 percent-encoded path segment onto `prefix`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[inline]
pub fn encode_path_segment(prefix: &str, segment: &str) -> String {
  let mut out = String::with_capacity(prefix.len().saturating_add(segment.len()));
  out.push_str(prefix);
  push_percent_encoded(&mut out, segment);
  out
}

/// Wire-order-preserving RFC 3986 query-string builder.
///
/// Preserves exact caller insertion order (required by canonical HMAC/Ed25519 request signers),
/// emits uppercase `%XX` percent-escapes (`%20` for spaces, never `+`), and omits `?` when empty.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct QueryBuilder {
  buf: String,
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl QueryBuilder {
  /// Creates an empty [`QueryBuilder`].
  #[inline]
  pub const fn new() -> Self {
    Self { buf: String::new() }
  }

  /// Creates an empty [`QueryBuilder`] pre-allocated for `capacity` bytes.
  #[inline]
  pub fn with_capacity(capacity: usize) -> Self {
    Self {
      buf: String::with_capacity(capacity),
    }
  }

  /// Returns `true` if no query parameters have been pushed.
  #[inline]
  pub fn is_empty(&self) -> bool {
    self.buf.is_empty()
  }

  /// Returns the encoded query string built so far (without any leading `?`).
  #[inline]
  pub fn as_str(&self) -> &str {
    self.buf.as_str()
  }

  #[inline]
  fn push_sep(&mut self) {
    if !self.buf.is_empty() {
      self.buf.push('&');
    }
  }

  /// Appends a `key=value` parameter, percent-encoding both key and value under RFC 3986 §2.3
  /// `unreserved` rules.
  pub fn push_str(&mut self, key: &str, value: &str) -> &mut Self {
    self.push_sep();
    push_percent_encoded(&mut self.buf, key);
    self.buf.push('=');
    push_percent_encoded(&mut self.buf, value);
    self
  }

  /// Appends a `key=value` parameter whose `value` is already RFC 3986 percent-encoded (only `key`
  /// is validated/encoded).
  pub fn push_raw_value(&mut self, key: &str, encoded_value: &str) -> &mut Self {
    self.push_sep();
    push_percent_encoded(&mut self.buf, key);
    self.buf.push('=');
    self.buf.push_str(encoded_value);
    self
  }

  /// Appends a `key=value` parameter by formatting `value` via [`fmt::Display`] and
  /// percent-encoding the formatted representation.
  pub fn push_display(&mut self, key: &str, value: impl fmt::Display) -> &mut Self {
    let mut tmp = String::new();
    let _ = write!(tmp, "{value}");
    self.push_str(key, &tmp)
  }

  /// Appends a signed 64-bit integer parameter without intermediate allocation.
  pub fn push_i64(&mut self, key: &str, value: i64) -> &mut Self {
    self.push_sep();
    push_percent_encoded(&mut self.buf, key);
    self.buf.push('=');
    let _ = write!(self.buf, "{value}");
    self
  }

  /// Appends an unsigned 64-bit integer parameter without intermediate allocation.
  pub fn push_u64(&mut self, key: &str, value: u64) -> &mut Self {
    self.push_sep();
    push_percent_encoded(&mut self.buf, key);
    self.buf.push('=');
    let _ = write!(self.buf, "{value}");
    self
  }

  /// Appends an unsigned 16-bit integer parameter without intermediate allocation.
  pub fn push_u16(&mut self, key: &str, value: u16) -> &mut Self {
    self.push_sep();
    push_percent_encoded(&mut self.buf, key);
    self.buf.push('=');
    let _ = write!(self.buf, "{value}");
    self
  }

  /// Appends a lowercase boolean (`true` / `false`) parameter.
  pub fn push_bool(&mut self, key: &str, value: bool) -> &mut Self {
    self.push_sep();
    push_percent_encoded(&mut self.buf, key);
    self.buf.push('=');
    self.buf.push_str(if value { "true" } else { "false" });
    self
  }

  /// Consumes the builder and returns the raw query string without a leading `?`.
  #[inline]
  pub fn into_query(self) -> String {
    self.buf
  }

  /// Consumes the builder and appends `?{query}` onto `path` when non-empty, or returns `path`
  /// unchanged when no parameters were pushed.
  pub fn finish(self, path: &str) -> String {
    if self.buf.is_empty() {
      return String::from(path);
    }
    let sep = if path.contains('?') { '&' } else { '?' };
    let mut out =
      String::with_capacity(path.len().saturating_add(1).saturating_add(self.buf.len()));
    out.push_str(path);
    out.push(sep);
    out.push_str(&self.buf);
    out
  }
}

/// Serialized HTTP request body produced by a transport-blind REST operation.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, View)]
#[view(is(attrs(inline)))]
#[non_exhaustive]
pub enum EncodedBody {
  /// No request body.
  #[default]
  #[view(skip)]
  Empty,
  /// Compact UTF-8 JSON body (`Content-Type: application/json`).
  Json(Vec<u8>),
  /// UTF-8 plain text body (`Content-Type: text/plain; charset=utf-8`).
  Text(Vec<u8>),
  /// Form URL-encoded body (`Content-Type: application/x-www-form-urlencoded`).
  FormUrlEncoded(Vec<u8>),
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl EncodedBody {
  /// Returns `true` if there is no payload bytes (either [`EncodedBody::Empty`] or an empty
  /// buffer).
  #[inline]
  pub fn is_empty(&self) -> bool {
    self.as_bytes().is_empty()
  }

  /// Returns `true` if this body is [`EncodedBody::Empty`].
  #[inline]
  pub const fn is_none(&self) -> bool {
    matches!(self, Self::Empty)
  }

  /// Returns the raw payload bytes (empty slice for [`EncodedBody::Empty`]).
  #[inline]
  pub fn as_bytes(&self) -> &[u8] {
    match self {
      Self::Empty => &[],
      Self::Json(bytes) | Self::Text(bytes) | Self::FormUrlEncoded(bytes) => bytes.as_slice(),
    }
  }

  /// Returns the byte length of the serialized body (`0` for [`EncodedBody::Empty`]).
  #[inline]
  pub fn len(&self) -> usize {
    self.as_bytes().len()
  }

  /// Returns the canonical `Content-Type` header value for this body, or `None` when empty.
  #[inline]
  pub const fn content_type(&self) -> Option<&'static str> {
    match self {
      Self::Empty => None,
      Self::Json(_) => Some(CONTENT_TYPE_JSON),
      Self::Text(_) => Some(CONTENT_TYPE_TEXT_PLAIN),
      Self::FormUrlEncoded(_) => Some(CONTENT_TYPE_FORM_URLENCODED),
    }
  }
}

/// Non-2xx HTTP response whose body could not be decoded into a venue-specific structured error.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Error, View)]
#[error("HTTP {status}: {body}")]
#[view(get(attrs(inline)))]
pub struct HttpStatusError {
  /// Raw HTTP status code.
  #[view(get(const))]
  status: u16,
  /// Truncated UTF-8 preview of the raw response body.
  body: Utf8Bytes,
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl HttpStatusError {
  /// Maximum preview byte length preserved from raw error response bodies (`1024` bytes).
  pub const MAX_BODY_PREVIEW_BYTES: usize = 1024;

  /// Creates an [`HttpStatusError`] directly from a status code and body preview.
  #[inline]
  pub fn new(status: u16, body: impl Into<Utf8Bytes>) -> Self {
    Self {
      status,
      body: body.into(),
    }
  }

  /// Creates an [`HttpStatusError`] from a status code and raw response body bytes, truncating the
  /// preview to [`Self::MAX_BODY_PREVIEW_BYTES`] on a valid UTF-8 boundary.
  pub fn from_bytes(status: u16, bytes: &[u8]) -> Self {
    let preview = match core::str::from_utf8(bytes) {
      Ok(s) => truncate_utf8(s, Self::MAX_BODY_PREVIEW_BYTES),
      Err(_) => {
        let len = bytes.len().min(Self::MAX_BODY_PREVIEW_BYTES);
        let lossy = String::from_utf8_lossy(&bytes[..len]);
        return Self {
          status,
          body: utf8_from_string(lossy.into_owned()),
        };
      }
    };
    Self {
      status,
      body: Utf8Bytes::copy_from_str(preview),
    }
  }

  /// Returns `true` if `status` is in the 4xx client error range (`400..500`).
  #[inline]
  pub const fn is_client_error(&self) -> bool {
    self.status >= 400 && self.status < 500
  }

  /// Returns `true` if `status` is in the 5xx server error range (`500..600`).
  #[inline]
  pub const fn is_server_error(&self) -> bool {
    self.status >= 500 && self.status < 600
  }

  /// Returns `true` if `status` is `429 Too Many Requests`.
  #[inline]
  pub const fn is_rate_limited(&self) -> bool {
    self.status == 429
  }

  /// Returns `true` if `status` is commonly transient (`408`, `429`, `500`, `502`, `503`, `504`).
  #[inline]
  pub const fn is_retryable(&self) -> bool {
    matches!(self.status, 408 | 429 | 500 | 502 | 503 | 504)
  }
}

/// Opaque JSON serialization or deserialization error wrapper.
#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "serde", any(feature = "std", feature = "alloc"))))
)]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Error)]
#[error("{message}")]
pub struct JsonError {
  message: Utf8Bytes,
}

#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
impl JsonError {
  /// Creates a [`JsonError`] from a diagnostic message.
  #[inline]
  pub fn new(message: impl Into<Utf8Bytes>) -> Self {
    Self {
      message: message.into(),
    }
  }

  /// Returns the underlying diagnostic message.
  #[inline]
  pub fn message(&self) -> &str {
    self.message.as_str()
  }
}

#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
impl From<serde_json::Error> for JsonError {
  #[inline]
  fn from(err: serde_json::Error) -> Self {
    use std::string::ToString as _;
    Self {
      message: utf8_from_string(err.to_string()),
    }
  }
}

/// Pluggable JSON serialization / deserialization seam shared across `*curl` protocol crates.
///
/// The default implementation is [`SerdeJson`] (`no_std + alloc` and `std` compatible). High-rate
/// `std` deployments can plug in a SIMD JSON engine (such as `sonic-rs`) by implementing this
/// trait.
#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "serde", any(feature = "std", feature = "alloc"))))
)]
pub trait JsonCodec {
  /// Encodes `value` into compact UTF-8 JSON bytes.
  fn encode_vec<T: Serialize + ?Sized>(&self, value: &T) -> Result<Vec<u8>, JsonError>;

  /// Decodes a value of type `T` from UTF-8 JSON bytes.
  fn decode_slice<T: DeserializeOwned>(&self, bytes: &[u8]) -> Result<T, JsonError>;
}

/// Default [`JsonCodec`] backed by `serde_json` (`no_std + alloc` and `std` compatible).
#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "serde", any(feature = "std", feature = "alloc"))))
)]
#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Hash)]
pub struct SerdeJson;

#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
impl JsonCodec for SerdeJson {
  #[inline]
  fn encode_vec<T: Serialize + ?Sized>(&self, value: &T) -> Result<Vec<u8>, JsonError> {
    serde_json::to_vec(value).map_err(JsonError::from)
  }

  #[inline]
  fn decode_slice<T: DeserializeOwned>(&self, bytes: &[u8]) -> Result<T, JsonError> {
    serde_json::from_slice(bytes).map_err(JsonError::from)
  }
}

/// Default [`JsonCodec`] alias used across the TideSift `*curl` family.
#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
#[cfg_attr(
  docsrs,
  doc(cfg(all(feature = "serde", any(feature = "std", feature = "alloc"))))
)]
pub type DefaultJsonCodec = SerdeJson;
