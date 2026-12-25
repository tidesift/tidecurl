use core::alloc::Allocator;
use std::alloc::Global;

use ::http::{
  HeaderMap, HeaderValue,
  header::{CONTENT_TYPE, USER_AGENT},
};
use ureq::Agent;

use super::{
  HttpClientOptions, HttpOptionsError, RawHttpRequest, RawHttpResponse, ResolvedHttpClientOptions,
  SyncHttpTransport, apply_default_headers, to_http_method,
};

/// Synchronous [`SyncHttpTransport`] backed by [`ureq::Agent`].
///
/// Non-2xx HTTP responses are returned as `Ok(RawHttpResponse)` rather than failing at the
/// transport layer so venue protocol decoders can inspect structured exchange error payloads and
/// `Retry-After` headers.
#[derive(Debug, Clone)]
pub struct UreqTransport {
  agent: Agent,
  default_headers: Option<HeaderMap>,
}

impl Default for UreqTransport {
  #[inline]
  fn default() -> Self {
    Self::new()
  }
}

impl UreqTransport {
  /// Creates a [`UreqTransport`] using `ureq`'s default agent configuration and no default headers.
  #[inline]
  pub fn new() -> Self {
    Self {
      agent: Agent::new_with_defaults(),
      default_headers: None,
    }
  }

  /// Creates a [`UreqTransport`] wrapping a caller-supplied [`ureq::Agent`] (for example with
  /// custom TLS roots or proxy configuration).
  #[inline]
  pub const fn with_agent(agent: Agent) -> Self {
    Self {
      agent,
      default_headers: None,
    }
  }

  /// Validates `options` and constructs a configured [`UreqTransport`].
  pub fn from_options<A: Allocator>(
    options: &HttpClientOptions<A>,
  ) -> Result<Self, HttpOptionsError> {
    let resolved = options.resolve_in(Global)?;
    Ok(Self::from_resolved(&resolved))
  }

  /// Constructs a [`UreqTransport`] from already validated [`ResolvedHttpClientOptions`].
  pub fn from_resolved<A: Allocator>(resolved: &ResolvedHttpClientOptions<A>) -> Self {
    let mut cfg = Agent::config_builder()
      .timeout_global(resolved.timeout())
      .timeout_connect(resolved.connect_timeout());
    if let Some(user_agent) = resolved.user_agent() {
      cfg = cfg.user_agent(user_agent.to_owned());
    }
    let agent = Agent::new_with_config(cfg.build());
    Self::from_resolved_with_agent(agent, resolved)
  }

  /// Validates `options` and constructs a [`UreqTransport`] reusing a caller-supplied
  /// [`ureq::Agent`].
  pub fn from_options_with_agent<A: Allocator>(
    agent: Agent,
    options: &HttpClientOptions<A>,
  ) -> Result<Self, HttpOptionsError> {
    let resolved = options.resolve_in(Global)?;
    Ok(Self::from_resolved_with_agent(agent, &resolved))
  }

  /// Constructs a [`UreqTransport`] from a caller-supplied [`ureq::Agent`] and already validated
  /// [`ResolvedHttpClientOptions`].
  pub fn from_resolved_with_agent<A: Allocator>(
    agent: Agent,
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
      agent,
      default_headers,
    }
  }

  /// Returns a reference to the underlying [`ureq::Agent`].
  #[inline]
  pub const fn agent(&self) -> &Agent {
    &self.agent
  }

  /// Returns the default HTTP headers attached to outgoing requests, if any.
  #[inline]
  pub const fn default_headers(&self) -> Option<&HeaderMap> {
    self.default_headers.as_ref()
  }
}

impl SyncHttpTransport for UreqTransport {
  type Error = ureq::Error;

  fn send(&self, request: RawHttpRequest) -> Result<RawHttpResponse, Self::Error> {
    let (method, url, mut headers, body) = request.into_parts();
    let uri = url
      .parse::<::http::Uri>()
      .map_err(|err| ureq::Error::Http(err.into()))?;

    if let Some(defaults) = self.default_headers.as_ref() {
      apply_default_headers(defaults, &mut headers);
    }
    if let Some(content_type) = body.content_type()
      && !headers.contains_key(CONTENT_TYPE)
    {
      headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    }

    let mut builder = ::http::Request::builder()
      .method(to_http_method(method))
      .uri(uri);
    if let Some(req_headers) = builder.headers_mut() {
      *req_headers = headers;
    }

    let resp = if body.is_none() {
      let http_req = builder.body(()).map_err(ureq::Error::Http)?;
      let http_req = self
        .agent
        .configure_request(http_req)
        .http_status_as_error(false)
        .build();
      self.agent.run(http_req)?
    } else {
      let http_req = builder.body(body.as_bytes()).map_err(ureq::Error::Http)?;
      let http_req = self
        .agent
        .configure_request(http_req)
        .http_status_as_error(false)
        .build();
      self.agent.run(http_req)?
    };

    let (resp_parts, mut resp_body) = resp.into_parts();
    let bytes = resp_body.read_to_vec()?;
    Ok(RawHttpResponse::new(
      resp_parts.status,
      resp_parts.version,
      resp_parts.headers,
      bytes,
    ))
  }
}
