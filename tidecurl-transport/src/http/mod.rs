//! Transport-agnostic HTTP options, wire envelopes, and concrete `ureq` / `reqwest` adapters.

mod message;
mod options;
mod transport;

#[cfg(feature = "reqwest")]
mod reqwest_client;
#[cfg(feature = "ureq")]
mod ureq_client;

#[cfg(test)]
mod tests;

pub use message::{FailedResponse, RawHttpRequest, RawHttpResponse, to_http_method};
pub use options::{
  HttpClientOptions, HttpOptionsError, ResolvedHttpClientOptions, TimeoutField,
  apply_default_headers,
};
#[cfg(feature = "reqwest")]
#[cfg_attr(docsrs, doc(cfg(feature = "reqwest")))]
pub use reqwest_client::ReqwestTransport;
pub use transport::{AsyncHttpTransport, BoxHttpFuture, SyncHttpTransport};
#[cfg(feature = "ureq")]
#[cfg_attr(docsrs, doc(cfg(feature = "ureq")))]
pub use ureq_client::UreqTransport;
