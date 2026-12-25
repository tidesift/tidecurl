use core::{alloc::Allocator, mem::take};
use std::alloc::Global;

use ::http::{
  HeaderMap, HeaderValue,
  header::{CONTENT_TYPE, USER_AGENT},
};
use reqwest::Client;
use tidecurl_utils::EncodedBody;

use crate::DEFAULT_USER_AGENT;

use super::{
  AsyncHttpTransport, BoxHttpFuture, HttpClientOptions, HttpOptionsError, RawHttpRequest,
  RawHttpResponse, ResolvedHttpClientOptions, apply_default_headers, to_http_method,
};

/// Asynchronous [`AsyncHttpTransport`] backed by [`reqwest::Client`].
///
/// Non-2xx HTTP responses are returned as `Ok(RawHttpResponse)` rather than failing at the
/// transport layer so venue protocol decoders can inspect structured exchange error payloads and
/// `Retry-After` headers.
#[derive(Debug, Clone)]
pub struct ReqwestTransport {
  client: Client,
  default_headers: Option<HeaderMap>,
}

impl Default for ReqwestTransport {
  #[inline]
  fn default() -> Self {
    Self::new()
  }
}

impl ReqwestTransport {
  /// Creates a [`ReqwestTransport`] using [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT) and
  /// no additional default headers.
  #[inline]
  pub fn new() -> Self {
    let client = Client::builder()
      .user_agent(HeaderValue::from_static(DEFAULT_USER_AGENT))
      .build()
      .expect("ReqwestTransport::new()");
    Self {
      client,
      default_headers: None,
    }
  }

  /// Creates a [`ReqwestTransport`] wrapping a caller-supplied [`reqwest::Client`] (for example
  /// with custom TLS roots, connection pools, or proxies).
  #[inline]
  pub const fn with_client(client: Client) -> Self {
    Self {
      client,
      default_headers: None,
    }
  }

  /// Validates `options` and constructs a configured [`ReqwestTransport`].
  pub fn from_options<A: Allocator>(
    options: &HttpClientOptions<A>,
  ) -> Result<Self, HttpOptionsError> {
    let resolved = options.resolve_in(Global)?;
    Self::from_resolved(&resolved)
  }

  /// Constructs a [`ReqwestTransport`] from already validated [`ResolvedHttpClientOptions`].
  pub fn from_resolved<A: Allocator>(
    resolved: &ResolvedHttpClientOptions<A>,
  ) -> Result<Self, HttpOptionsError> {
    let mut builder = Client::builder();
    if let Some(timeout) = resolved.timeout() {
      builder = builder.timeout(timeout);
    }
    if let Some(connect_timeout) = resolved.connect_timeout() {
      builder = builder.connect_timeout(connect_timeout);
    }
    if let Some(user_agent) = resolved.default_headers().get(USER_AGENT) {
      builder = builder.user_agent(user_agent.clone());
    } else if let Some(user_agent) = resolved.user_agent() {
      builder = builder.user_agent(user_agent);
    }
    let client = builder.build()?;
    Ok(Self::from_resolved_with_client(client, resolved))
  }

  /// Validates `options` and constructs a [`ReqwestTransport`] reusing a caller-supplied
  /// [`reqwest::Client`].
  ///
  /// Outgoing requests send the `User-Agent` from `options` (`tidecurl/<version>` unless changed)
  /// in place of any `User-Agent` configured on `client`. Callers that want to keep their own
  /// value should pass it with [`HttpClientOptions::with_user_agent`]; [`Self::with_client`]
  /// leaves `client`'s configuration unchanged.
  pub fn from_options_with_client<A: Allocator>(
    client: Client,
    options: &HttpClientOptions<A>,
  ) -> Result<Self, HttpOptionsError> {
    let resolved = options.resolve_in(Global)?;
    Ok(Self::from_resolved_with_client(client, &resolved))
  }

  /// Constructs a [`ReqwestTransport`] from a caller-supplied [`reqwest::Client`] and already
  /// validated [`ResolvedHttpClientOptions`].
  ///
  /// Outgoing requests send the `User-Agent` from `resolved` (`tidecurl/<version>` unless changed)
  /// in place of any `User-Agent` configured on `client`. Callers that want to keep their own
  /// value should pass it with [`HttpClientOptions::with_user_agent`]; [`Self::with_client`]
  /// leaves `client`'s configuration unchanged.
  pub fn from_resolved_with_client<A: Allocator>(
    client: Client,
    resolved: &ResolvedHttpClientOptions<A>,
  ) -> Self {
    let mut headers = resolved.default_headers().clone();
    if let Some(ua) = resolved.user_agent()
      && !headers.contains_key(USER_AGENT)
      && let Ok(val) = HeaderValue::from_str(ua)
    {
      headers.insert(USER_AGENT, val);
    }
    let default_headers = (!headers.is_empty()).then_some(headers);
    Self {
      client,
      default_headers,
    }
  }

  /// Returns a reference to the underlying [`reqwest::Client`].
  #[inline]
  pub const fn client(&self) -> &Client {
    &self.client
  }

  /// Returns the default HTTP headers attached to outgoing requests, if any.
  #[inline]
  pub const fn default_headers(&self) -> Option<&HeaderMap> {
    self.default_headers.as_ref()
  }
}

impl AsyncHttpTransport for ReqwestTransport {
  type Error = reqwest::Error;

  fn send<'a>(
    &'a self,
    request: RawHttpRequest,
  ) -> BoxHttpFuture<'a, Result<RawHttpResponse, Self::Error>> {
    Box::pin(async move {
      let (method, url, mut headers, body) = request.into_parts();
      if let Some(defaults) = self.default_headers.as_ref() {
        apply_default_headers(defaults, &mut headers);
      }
      if let Some(content_type) = body.content_type()
        && !headers.contains_key(CONTENT_TYPE)
      {
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
      }

      let mut builder = self.client.request(to_http_method(method), url);
      if !headers.is_empty() {
        builder = builder.headers(headers);
      }
      if !body.is_none() {
        let raw_bytes = match body {
          EncodedBody::Json(bytes)
          | EncodedBody::Text(bytes)
          | EncodedBody::FormUrlEncoded(bytes) => bytes,
          other => other.as_bytes().to_vec(),
        };
        builder = builder.body(raw_bytes);
      }

      let mut resp = builder.send().await?;
      let status = resp.status();
      let version = resp.version();
      let remote_addr = resp.remote_addr();
      let resp_headers = take(resp.headers_mut());
      let bytes = resp.bytes().await?;

      Ok(
        RawHttpResponse::new(status, version, resp_headers, bytes.to_vec())
          .with_remote_addr(remote_addr),
      )
    })
  }
}
