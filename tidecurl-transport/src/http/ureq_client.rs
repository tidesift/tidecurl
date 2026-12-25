use core::alloc::Allocator;
use std::alloc::Global;

use ::http::{
  HeaderMap, HeaderValue,
  header::{CONTENT_TYPE, USER_AGENT},
};
use ureq::{Agent, config::AutoHeaderValue};

use crate::DEFAULT_USER_AGENT;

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
  suppress_agent_user_agent: bool,
}

impl Default for UreqTransport {
  #[inline]
  fn default() -> Self {
    Self::new()
  }
}

impl UreqTransport {
  /// Creates a [`UreqTransport`] using [`DEFAULT_USER_AGENT`](crate::DEFAULT_USER_AGENT) and no
  /// additional default headers.
  #[inline]
  pub fn new() -> Self {
    let agent = Agent::new_with_config(
      Agent::config_builder()
        .user_agent(DEFAULT_USER_AGENT)
        .build(),
    );
    Self {
      agent,
      default_headers: None,
      suppress_agent_user_agent: false,
    }
  }

  /// Creates a [`UreqTransport`] wrapping a caller-supplied [`ureq::Agent`] (for example with
  /// custom TLS roots or proxy configuration).
  #[inline]
  pub const fn with_agent(agent: Agent) -> Self {
    Self {
      agent,
      default_headers: None,
      suppress_agent_user_agent: false,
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
    cfg = match resolved.default_headers().get(USER_AGENT) {
      Some(value) => match value.to_str() {
        Ok(ua) if !ua.is_empty() => cfg.user_agent(ua),
        _ => cfg.user_agent(AutoHeaderValue::None),
      },
      None => match resolved.user_agent() {
        Some(ua) => cfg.user_agent(ua),
        None => cfg.user_agent(AutoHeaderValue::None),
      },
    };
    let agent = Agent::new_with_config(cfg.build());
    Self::from_resolved_with_agent(agent, resolved)
  }

  /// Validates `options` and constructs a [`UreqTransport`] reusing a caller-supplied
  /// [`ureq::Agent`].
  ///
  /// Outgoing requests send the `User-Agent` from `options` (`tidecurl/<version>` unless changed)
  /// in place of any `User-Agent` configured on `agent`. Callers that want to keep their own
  /// value should pass it with [`HttpClientOptions::with_user_agent`]; [`Self::with_agent`]
  /// leaves `agent`'s configuration unchanged.
  pub fn from_options_with_agent<A: Allocator>(
    agent: Agent,
    options: &HttpClientOptions<A>,
  ) -> Result<Self, HttpOptionsError> {
    let resolved = options.resolve_in(Global)?;
    Ok(Self::from_resolved_with_agent(agent, &resolved))
  }

  /// Constructs a [`UreqTransport`] from a caller-supplied [`ureq::Agent`] and already validated
  /// [`ResolvedHttpClientOptions`].
  ///
  /// Outgoing requests send the `User-Agent` from `resolved` (`tidecurl/<version>` unless changed)
  /// in place of any `User-Agent` configured on `agent`. Callers that want to keep their own
  /// value should pass it with [`HttpClientOptions::with_user_agent`]; [`Self::with_agent`]
  /// leaves `agent`'s configuration unchanged.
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
    let suppress_agent_user_agent =
      resolved.user_agent().is_none() && !headers.contains_key(USER_AGENT);
    let default_headers = (!headers.is_empty()).then_some(headers);
    Self {
      agent,
      default_headers,
      suppress_agent_user_agent,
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

  fn run_request<B: ureq::AsSendBody>(
    &self,
    request: ::http::Request<B>,
  ) -> Result<::http::Response<ureq::Body>, ureq::Error> {
    let mut req_cfg = self
      .agent
      .configure_request(request)
      .http_status_as_error(false);
    if self.suppress_agent_user_agent {
      req_cfg = req_cfg.user_agent(AutoHeaderValue::None);
    }
    self.agent.run(req_cfg.build())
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
      self.run_request(http_req)?
    } else {
      let http_req = builder.body(body.as_bytes()).map_err(ureq::Error::Http)?;
      self.run_request(http_req)?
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
