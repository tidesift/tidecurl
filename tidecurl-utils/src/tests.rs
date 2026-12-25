use core::time::Duration;

use crate::{
  ClockOffsetTracker, HeartbeatAction, HeartbeatConfig, HeartbeatTracker, HttpMethod,
  ParseHttpMethodError, PercentEncodeUnreserved, SequenceGap, SequenceTracker, SlidingWindowConfig,
  http::{
    is_success_status, is_unreserved_byte, percent_encode_unreserved_into,
    percent_encoded_unreserved_len, trim_ascii_whitespace, truncate_utf8,
  },
  parse_retry_after_secs,
};

#[test]
fn http_method_properties_and_parsing() {
  assert_eq!(HttpMethod::Get.as_str(), "GET");
  assert!(HttpMethod::Get.is_safe());
  assert!(HttpMethod::Get.is_idempotent());
  assert!(!HttpMethod::Post.is_safe());
  assert!(!HttpMethod::Post.is_idempotent());
  assert!(!HttpMethod::Put.is_safe());
  assert!(HttpMethod::Put.is_idempotent());
  assert!(!HttpMethod::Delete.is_safe());
  assert!(HttpMethod::Delete.is_idempotent());
  assert!(!HttpMethod::Patch.is_safe());
  assert!(!HttpMethod::Patch.is_idempotent());
  assert!(HttpMethod::Head.is_safe());
  assert!(HttpMethod::Options.is_safe());

  assert_eq!("GET".parse::<HttpMethod>(), Ok(HttpMethod::Get));
  assert_eq!("POST".parse::<HttpMethod>(), Ok(HttpMethod::Post));
  assert_eq!("PUT".parse::<HttpMethod>(), Ok(HttpMethod::Put));
  assert_eq!("DELETE".parse::<HttpMethod>(), Ok(HttpMethod::Delete));
  assert_eq!("PATCH".parse::<HttpMethod>(), Ok(HttpMethod::Patch));
  assert_eq!("HEAD".parse::<HttpMethod>(), Ok(HttpMethod::Head));
  assert_eq!("OPTIONS".parse::<HttpMethod>(), Ok(HttpMethod::Options));
  assert!("get".parse::<HttpMethod>().is_err());
  assert_eq!(std::format!("{}", HttpMethod::Delete), "DELETE");
}

#[test]
fn status_whitespace_and_truncation_helpers() {
  assert!(is_success_status(200));
  assert!(is_success_status(202));
  assert!(is_success_status(299));
  assert!(!is_success_status(199));
  assert!(!is_success_status(300));
  assert!(!is_success_status(429));

  assert_eq!(
    trim_ascii_whitespace(b"  \t\r\n{\"ok\":true}\n "),
    b"{\"ok\":true}"
  );
  assert_eq!(trim_ascii_whitespace(b"   "), b"");

  assert_eq!(truncate_utf8("hello", 10), "hello");
  assert_eq!(truncate_utf8("hello", 3), "hel");
  // Multi-byte UTF-8 boundary: "é" is 2 bytes, "中" is 3 bytes.
  assert_eq!(truncate_utf8("aé中", 2), "a");
  assert_eq!(truncate_utf8("aé中", 3), "aé");
  assert_eq!(truncate_utf8("aé中", 5), "aé");
  assert_eq!(truncate_utf8("aé中", 6), "aé中");
}

#[test]
fn bare_no_std_percent_encoding_uppercase() {
  assert!(is_unreserved_byte(b'A'));
  assert!(is_unreserved_byte(b'~'));
  assert!(!is_unreserved_byte(b' '));
  assert!(!is_unreserved_byte(b'/'));
  assert!(!is_unreserved_byte(b':'));

  let input = "bot:ord 1/BTC+ETH~_-.";
  let expected = "bot%3Aord%201%2FBTC%2BETH~_-.";
  assert_eq!(
    percent_encoded_unreserved_len(input.as_bytes()),
    Some(expected.len())
  );
  assert_eq!(
    std::format!("{}", PercentEncodeUnreserved::new(input)),
    expected
  );

  let mut small = [0u8; 4];
  let err = percent_encode_unreserved_into(input.as_bytes(), &mut small).unwrap_err();
  assert_eq!(err.needed(), expected.len());
  assert_eq!(err.available(), 4);

  let mut buf = [0u8; 64];
  let written = percent_encode_unreserved_into(input.as_bytes(), &mut buf).unwrap();
  assert_eq!(&buf[..written], expected.as_bytes());
}

#[test]
fn clock_offset_and_retry_after_helpers() {
  let mut clock = ClockOffsetTracker::new();
  assert_eq!(clock.offset_ms(), 0);
  assert_eq!(clock.adjusted_timestamp_ms(1_000), 1_000);

  let offset = clock.adjust_from_server_time_ms(1_000, 1_350);
  assert_eq!(offset, 350);
  assert_eq!(clock.adjusted_timestamp_ms(2_000), 2_350);

  assert!(ClockOffsetTracker::is_within_window(
    95_000, 100_000, 5_000, 1_000
  ));
  assert!(ClockOffsetTracker::is_within_window(
    101_000, 100_000, 5_000, 1_000
  ));
  assert!(!ClockOffsetTracker::is_within_window(
    94_999, 100_000, 5_000, 1_000
  ));
  assert!(!ClockOffsetTracker::is_within_window(
    101_001, 100_000, 5_000, 1_000
  ));

  clock.reset();
  assert_eq!(clock.offset_ms(), 0);

  assert_eq!(
    parse_retry_after_secs(" 15 "),
    Some(Duration::from_secs(15))
  );
  assert_eq!(
    parse_retry_after_secs("Wed, 21 Oct 2026 07:28:00 GMT"),
    None
  );

  let sw = SlidingWindowConfig::new(60, 60_000);
  assert_eq!(sw.max_weight(), 60);
  assert_eq!(sw.window_ms(), 60_000);
}

#[test]
fn heartbeat_and_sequence_trackers() {
  let cfg = HeartbeatConfig::new()
    .with_ping_interval_ms(20_000)
    .with_pong_timeout_ms(10_000);
  let mut hb = HeartbeatTracker::new(cfg, 1_000);
  assert_eq!(hb.tick(20_999), HeartbeatAction::None);
  assert!(!hb.is_awaiting_pong());
  assert_eq!(hb.tick(21_000), HeartbeatAction::SendPing);
  assert!(hb.is_awaiting_pong());
  assert_eq!(hb.tick(30_999), HeartbeatAction::None);
  assert_eq!(hb.tick(31_000), HeartbeatAction::Reconnect);
  assert!(!hb.is_awaiting_pong());

  hb.reset(50_000);
  assert_eq!(hb.tick(70_000), HeartbeatAction::SendPing);
  hb.on_activity(72_000);
  assert!(!hb.is_awaiting_pong());
  assert_eq!(hb.tick(91_999), HeartbeatAction::None);

  let mut seq = SequenceTracker::new();
  assert_eq!(seq.last(), None);
  seq.on_snapshot(100);
  assert_eq!(seq.last(), Some(100));
  assert_eq!(seq.on_delta(101), None);
  assert_eq!(seq.on_delta(102), None);
  assert_eq!(seq.on_delta(105), Some(SequenceGap::new(103, 105)));
  assert_eq!(seq.last(), None);
  assert_eq!(seq.on_delta(200), None);
  assert_eq!(seq.last(), Some(200));
}

#[cfg(any(feature = "std", feature = "alloc"))]
#[test]
fn query_builder_body_and_http_status_error() {
  use crate::{
    EncodedBody, HttpStatusError, QueryBuilder,
    http::{CONTENT_TYPE_JSON, encode_path_segment, percent_encode_unreserved},
  };

  assert_eq!(percent_encode_unreserved("BTC/USDC"), "BTC%2FUSDC");
  assert_eq!(
    encode_path_segment("/v1/orders/", "bot:ord-1"),
    "/v1/orders/bot%3Aord-1"
  );

  let empty = QueryBuilder::new().finish("/v1/orders");
  assert_eq!(empty, "/v1/orders");

  let mut qb = QueryBuilder::new();
  qb.push_str("client_order_id", "bot:ord-1")
    .push_str("instrument", "BTC/USDC")
    .push_u16("limit", 50)
    .push_bool("reduce_only", true)
    .push_i64("start", -10)
    .push_u64("nonce", 42);
  let target = qb.finish("/v1/orders");
  assert_eq!(
    target,
    "/v1/orders?client_order_id=bot%3Aord-1&instrument=BTC%2FUSDC&limit=50&reduce_only=true&start=-10&nonce=42"
  );

  let empty_body = EncodedBody::empty();
  assert!(empty_body.is_empty());
  assert!(empty_body.is_none());
  assert_eq!(empty_body.content_type(), None);

  let json_body = EncodedBody::Json(std::vec![b'{', b'}']);
  assert!(!json_body.is_empty());
  assert_eq!(json_body.len(), 2);
  assert_eq!(json_body.content_type(), Some(CONTENT_TYPE_JSON));

  let err = HttpStatusError::from_bytes(429, b"rate limit exceeded");
  assert_eq!(err.status(), 429);
  assert_eq!(err.body(), "rate limit exceeded");
  assert!(err.is_client_error());
  assert!(!err.is_server_error());
  assert!(err.is_rate_limited());
  assert!(err.is_retryable());
}

#[cfg(any(feature = "std", feature = "alloc"))]
#[test]
fn sliding_window_budget_and_reconciliation() {
  use crate::SlidingWindowBudget;

  let mut budget = SlidingWindowBudget::new(SlidingWindowConfig::new(10, 60_000));
  assert_eq!(budget.remaining(1_000), 10);
  assert!(budget.try_acquire(1_000, 6).is_ok());
  assert_eq!(budget.used(1_000), 6);
  assert_eq!(budget.remaining(1_000), 4);

  let wait = budget.try_acquire(2_000, 5).unwrap_err();
  assert_eq!(wait, Duration::from_millis(59_000));

  assert!(budget.try_acquire(61_000, 5).is_ok());
  assert_eq!(budget.used(61_000), 5);

  budget.reconcile_server_remaining(62_000, 2, Some(122_000));
  assert_eq!(budget.used(62_000), 8);
  assert_eq!(budget.remaining(62_000), 2);

  budget.block_for_secs(62_000, 5);
  assert_eq!(budget.remaining(63_000), 0);
  assert_eq!(
    budget.retry_after(63_000, 1),
    Some(Duration::from_millis(4_000))
  );
  assert_eq!(budget.remaining(67_000), 2);
}

#[cfg(any(feature = "std", feature = "alloc"))]
#[test]
fn subscription_set_and_l2_book() {
  use crate::{L2Book, SubscriptionSet};

  let mut subs = SubscriptionSet::new();
  assert!(subs.add_desired("l2Book:BTC"));
  assert!(!subs.add_desired("l2Book:BTC"));
  assert!(subs.add_desired("trades:ETH"));
  assert!(subs.mark_confirmed("l2Book:BTC"));
  assert!(subs.is_confirmed(&"l2Book:BTC"));
  subs.on_disconnected();
  assert!(subs.confirmed().is_empty());
  assert_eq!(subs.desired(), &["l2Book:BTC", "trades:ETH"]);
  assert_eq!(subs.remove_desired(&"l2Book:BTC"), Some("l2Book:BTC"));
  assert_eq!(subs.desired(), &["trades:ETH"]);

  let mut book: L2Book<u64, u64> = L2Book::new();
  book.replace_snapshot(
    [(100, 5), (102, 3), (99, 0)],
    [(105, 4), (103, 2), (106, 0)],
    |&sz| sz > 0,
  );
  assert_eq!(book.bid_levels(), 2);
  assert_eq!(book.ask_levels(), 2);
  assert_eq!(book.best_bid(), Some((&102, &3)));
  assert_eq!(book.best_ask(), Some((&103, &2)));
  assert_eq!(book.top_bids(1), std::vec![(102, 3)]);
  assert_eq!(book.top_asks(2), std::vec![(103, 2), (105, 4)]);

  book.apply_deltas([(102, 0), (101, 7)], [(103, 8)], |&sz| sz > 0);
  assert_eq!(book.best_bid(), Some((&101, &7)));
  assert_eq!(book.best_ask(), Some((&103, &8)));
}

#[cfg(feature = "uri")]
#[test]
fn strict_rfc3986_endpoint_parsing_and_debug_redaction() {
  use crate::{EndpointRef, EndpointScheme, EndpointUrlError};

  let ep = EndpointRef::parse("https://omni.variational.io/v1/orders?client_order_id=bot%3Aord-1")
    .unwrap();
  assert_eq!(ep.scheme(), EndpointScheme::Https);
  assert!(ep.is_tls());
  assert_eq!(ep.host(), "omni.variational.io");
  assert_eq!(ep.host_for_dial(), "omni.variational.io");
  assert_eq!(ep.port(), 443);
  assert_eq!(ep.path(), "/v1/orders");
  assert_eq!(ep.query(), Some("client_order_id=bot%3Aord-1"));

  let ipv6 = EndpointRef::parse("http://[::1]:8080/info").unwrap();
  assert_eq!(ipv6.host(), "[::1]");
  assert_eq!(ipv6.host_for_dial(), "::1");
  assert_eq!(ipv6.authority(), "[::1]:8080");
  assert_eq!(ipv6.port(), 8080);

  let helius =
    EndpointRef::parse_http("https://mainnet.helius-rpc.com?api-key=SECRET_KEY_123").unwrap();
  let mut origin = std::string::String::new();
  helius.write_origin_form(&mut origin).unwrap();
  assert_eq!(origin, "/?api-key=SECRET_KEY_123");

  // Debug must redact host, path, and query secrets.
  let dbg = std::format!("{helius:?}");
  assert!(!dbg.contains("SECRET_KEY_123"));
  assert!(!dbg.contains("helius"));

  assert_eq!(EndpointRef::parse(""), Err(EndpointUrlError::Empty));
  assert_eq!(
    EndpointRef::parse("https://:443/p"),
    Err(EndpointUrlError::MissingHost)
  );
  assert_eq!(
    EndpointRef::parse("https://user:pass@host/p"),
    Err(EndpointUrlError::UserinfoNotAllowed)
  );
  assert_eq!(
    EndpointRef::parse("https://host/p#frag"),
    Err(EndpointUrlError::FragmentNotAllowed)
  );
  assert_eq!(
    EndpointRef::parse_http_base("https://host/v1?x=1"),
    Err(EndpointUrlError::QueryNotAllowed)
  );
  assert_eq!(
    EndpointRef::parse("https://host:0/p"),
    Err(EndpointUrlError::InvalidPort)
  );
  assert_eq!(
    EndpointRef::parse("https://host:/p"),
    Err(EndpointUrlError::InvalidPort)
  );
  assert_eq!(
    EndpointRef::parse("https://host:99999/p"),
    Err(EndpointUrlError::InvalidPort)
  );
  assert_eq!(
    EndpointRef::parse("ftp://host/p"),
    Err(EndpointUrlError::UnsupportedScheme)
  );
  assert_eq!(
    EndpointRef::parse_ws("https://host/ws"),
    Err(EndpointUrlError::UnsupportedScheme)
  );
  assert_eq!(
    EndpointRef::parse("https://host/bad path"),
    Err(EndpointUrlError::InvalidCharacters)
  );
}

#[cfg(all(feature = "uri", any(feature = "std", feature = "alloc")))]
#[test]
fn validated_endpoint_join_and_percent_roundtrip() {
  use crate::{
    ValidatedEndpoint,
    uri::{PercentDecodeError, percent_decode_utf8, percent_encode},
  };

  let base = ValidatedEndpoint::parse_http_base("  https://api.venue.com/v1/  ").unwrap();
  assert_eq!(base.as_str(), "https://api.venue.com/v1");
  assert_eq!(
    base.join_path_and_query("/orders?id=bot%3A1").as_str(),
    "https://api.venue.com/v1/orders?id=bot%3A1"
  );
  assert_eq!(
    base.join_path_and_query("orders").as_str(),
    "https://api.venue.com/v1/orders"
  );

  let rpc =
    ValidatedEndpoint::parse_http("https://mainnet.helius-rpc.com?api-key=TOPSECRET").unwrap();
  assert_eq!(rpc.origin_form(), "/?api-key=TOPSECRET");
  assert!(!std::format!("{rpc:?}").contains("TOPSECRET"));

  let enc = percent_encode("bot:ord 1/BTC");
  assert_eq!(enc, "bot%3Aord%201%2FBTC");
  assert_eq!(percent_decode_utf8(&enc).unwrap(), "bot:ord 1/BTC");
  assert_eq!(
    percent_decode_utf8("bad%2"),
    Err(PercentDecodeError::InvalidEncoding)
  );
}

#[cfg(feature = "serde")]
#[test]
fn stack_str_formatting() {
  use core::fmt::Write as _;

  use crate::serde_ext::StackStr;

  let mut buf = StackStr::<8>::new();
  assert!(buf.is_empty());
  write!(buf, "12345").unwrap();
  assert_eq!(buf.len(), 5);
  assert_eq!(buf.as_str(), "12345");
  assert!(write!(buf, "6789").is_err());
  assert_eq!(buf.as_str(), "12345");
}

#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
#[test]
fn json_codec_and_serde_helpers() {
  use crate::{
    JsonCodec as _, SerdeJson,
    serde_ext::{BufferedValue, i64_as_str, u64_as_str, u128_str_or_num},
  };

  #[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
  struct Sample {
    #[serde(with = "u64_as_str")]
    id: u64,
    #[serde(with = "i64_as_str")]
    delta: i64,
    #[serde(with = "u128_str_or_num")]
    big: u128,
  }

  let sample = Sample {
    id: 42,
    delta: -7,
    big: u128::MAX,
  };
  let encoded = SerdeJson.encode_vec(&sample).unwrap();
  let decoded: Sample = SerdeJson.decode_slice(&encoded).unwrap();
  assert_eq!(decoded, sample);

  let raw_num = br#"{"id":42,"delta":-7,"big":123}"#;
  let parsed: Result<Sample, _> = SerdeJson.decode_slice(raw_num);
  #[cfg(feature = "strict-serde")]
  assert!(parsed.is_err());
  #[cfg(not(feature = "strict-serde"))]
  assert_eq!(
    parsed.unwrap(),
    Sample {
      id: 42,
      delta: -7,
      big: 123
    }
  );

  let buffered: BufferedValue = serde_json::from_slice(&encoded).unwrap();
  let replayed: Sample = buffered
    .deserialize_into::<Sample, serde_json::Error>()
    .unwrap();
  assert_eq!(replayed, sample);
}

#[cfg(all(
  feature = "serde",
  feature = "jiff",
  any(feature = "std", feature = "alloc")
))]
#[test]
fn jiff_timestamp_serde_helpers() {
  use crate::serde_ext::jiff_serde::{
    optional_timestamp_millis, optional_timestamp_seconds, optional_utc_timestamp,
    timestamp_millis, timestamp_seconds,
  };
  use jiff::Timestamp;

  #[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
  struct Times {
    #[serde(with = "timestamp_seconds")]
    s: Timestamp,
    #[serde(with = "optional_timestamp_seconds")]
    opt_s: Option<Timestamp>,
    #[serde(with = "timestamp_millis")]
    ms: Timestamp,
    #[serde(with = "optional_timestamp_millis")]
    opt_ms: Option<Timestamp>,
    #[serde(with = "optional_utc_timestamp")]
    utc: Option<Timestamp>,
  }

  let ts = Timestamp::from_second(1_700_000_000).unwrap();
  let val = Times {
    s: ts,
    opt_s: Some(ts),
    ms: Timestamp::from_millisecond(1_700_000_000_123).unwrap(),
    opt_ms: None,
    utc: Some(ts),
  };
  let json = serde_json::to_string(&val).unwrap();
  let back: Times = serde_json::from_str(&json).unwrap();
  assert_eq!(back, val);
}

#[cfg(feature = "hex")]
#[test]
fn hex_helpers_roundtrip() {
  use crate::hex;

  let raw = [0xde, 0xad, 0xbe, 0xef];
  let mut buf = [0u8; 8];
  assert_eq!(hex::encode_to_str(raw, &mut buf).unwrap(), "deadbeef");
  assert_eq!(hex::encode_to_str_upper(raw, &mut buf).unwrap(), "DEADBEEF");
  assert!(hex::check("0xdeadbeef").is_ok());
  assert!(hex::check_raw("deadbeef"));
  assert_eq!(hex::decode_to_array::<4>("0xDEADBEEF").unwrap(), raw);
  assert_eq!(hex::const_decode_to_array::<4>(b"0xdeadbeef").unwrap(), raw);
  assert!(hex::decode_to_array::<4>("0xdead").is_err());

  #[cfg(any(feature = "std", feature = "alloc"))]
  {
    assert_eq!(hex::encode(raw), "deadbeef");
    assert_eq!(hex::encode_upper(raw), "DEADBEEF");
    assert_eq!(hex::encode_prefixed(raw), "0xdeadbeef");
    assert_eq!(hex::encode_upper_prefixed(raw), "0xDEADBEEF");
    assert_eq!(hex::decode("0xdeadbeef").unwrap(), raw);
  }
}

#[cfg(feature = "base64")]
#[test]
fn base64_helpers_roundtrip() {
  use crate::base64::{self, Base64Alphabet, Base64Error};

  let input = b"hello tidecurl\xff";
  let needed = base64::encoded_len(Base64Alphabet::Standard, input.len()).unwrap();
  let mut enc_buf = [0u8; 32];
  let encoded = base64::encode_to_str(Base64Alphabet::Standard, input, &mut enc_buf).unwrap();
  assert_eq!(encoded.len(), needed);
  assert!(base64::check(Base64Alphabet::Standard, encoded.as_bytes()).is_ok());

  let mut dec_buf = [0u8; 32];
  let decoded =
    base64::decode_to_slice(Base64Alphabet::Standard, encoded.as_bytes(), &mut dec_buf).unwrap();
  assert_eq!(decoded, input);

  let mut too_small = [0u8; 2];
  assert!(matches!(
    base64::encode_to_slice(Base64Alphabet::Standard, input, &mut too_small),
    Err(Base64Error::BufferTooSmall { .. })
  ));

  #[cfg(any(feature = "std", feature = "alloc"))]
  {
    let url = base64::encode(Base64Alphabet::UrlSafeNoPad, input);
    assert!(!url.contains('='));
    assert_eq!(
      base64::decode(Base64Alphabet::UrlSafeNoPad, &url).unwrap(),
      input
    );
  }
}

#[test]
fn http_method_all_variants_and_no_std_helpers() {
  let cases = [
    (HttpMethod::Get, "GET", true, true),
    (HttpMethod::Post, "POST", false, false),
    (HttpMethod::Put, "PUT", false, true),
    (HttpMethod::Delete, "DELETE", false, true),
    (HttpMethod::Patch, "PATCH", false, false),
    (HttpMethod::Head, "HEAD", true, true),
    (HttpMethod::Options, "OPTIONS", true, true),
  ];
  for (method, expected, safe, idempotent) in cases {
    assert_eq!(method.as_str(), expected);
    assert_eq!(std::format!("{method}"), expected);
    assert_eq!(method.is_safe(), safe);
    assert_eq!(method.is_idempotent(), idempotent);
  }

  assert_eq!(
    std::format!("{ParseHttpMethodError}"),
    "unsupported HTTP method"
  );
  assert_eq!(
    std::format!("{}", PercentEncodeUnreserved::from_bytes(b"\x00a~\xff")),
    "%00a~%FF"
  );
  assert_eq!(trim_ascii_whitespace(b""), b"");
  assert_eq!(truncate_utf8("abc", 0), "");

  let mut small = [0u8; 1];
  let err = percent_encode_unreserved_into(b"a b", &mut small).unwrap_err();
  assert!(std::format!("{err}").contains("needed 5 bytes"));
}

#[test]
fn clock_offset_seeded_and_heartbeat_sequence_additional_paths() {
  let seeded = ClockOffsetTracker::with_offset_ms(-250);
  assert_eq!(seeded.offset_ms(), -250);
  assert_eq!(seeded.adjusted_timestamp_ms(1_000), 750);
  assert_eq!(ClockOffsetTracker::default(), ClockOffsetTracker::new());

  let default_cfg = HeartbeatConfig::default();
  assert_eq!(default_cfg, HeartbeatConfig::new());
  let mut hb = HeartbeatTracker::new(default_cfg, 500);
  assert_eq!(hb.config(), default_cfg);
  assert_eq!(hb.last_activity_ms(), 500);
  hb.on_activity(750);
  assert_eq!(hb.last_activity_ms(), 750);

  let mut disabled = HeartbeatTracker::new(HeartbeatConfig::new().with_ping_interval_ms(0), 0);
  assert_eq!(disabled.tick(1_000_000), HeartbeatAction::None);

  let mut seq = SequenceTracker::default();
  seq.on_snapshot(10);
  assert_eq!(seq.last(), Some(10));
  seq.reset();
  assert_eq!(seq.last(), None);
}

#[cfg(any(feature = "std", feature = "alloc"))]
#[test]
fn query_builder_body_and_http_status_error_extended() {
  use crate::{
    EncodedBody, HttpStatusError, QueryBuilder, Utf8Bytes,
    http::{CONTENT_TYPE_FORM_URLENCODED, CONTENT_TYPE_TEXT_PLAIN},
  };

  let mut qb = QueryBuilder::with_capacity(64);
  assert!(qb.is_empty());
  assert_eq!(qb.as_str(), "");
  qb.push_raw_value("sig", "a%2Fb")
    .push_display("pair", "BTC/USD")
    .push_bool("post_only", false);
  assert!(!qb.is_empty());
  assert_eq!(qb.as_str(), "sig=a%2Fb&pair=BTC%2FUSD&post_only=false");
  assert_eq!(
    qb.clone().into_query(),
    "sig=a%2Fb&pair=BTC%2FUSD&post_only=false"
  );
  assert_eq!(
    qb.finish("/v1/orders?venue=test"),
    "/v1/orders?venue=test&sig=a%2Fb&pair=BTC%2FUSD&post_only=false"
  );

  assert_eq!(EncodedBody::default(), EncodedBody::Empty);
  assert_eq!(EncodedBody::empty().len(), 0);
  assert_eq!(EncodedBody::empty().as_bytes(), b"");

  let text = EncodedBody::Text(std::vec![b'o', b'k']);
  assert_eq!(text.content_type(), Some(CONTENT_TYPE_TEXT_PLAIN));
  assert_eq!(text.as_bytes(), b"ok");
  assert_eq!(text.len(), 2);
  assert!(!text.is_none());

  let form = EncodedBody::FormUrlEncoded(std::vec![b'a', b'=', b'1']);
  assert_eq!(form.content_type(), Some(CONTENT_TYPE_FORM_URLENCODED));
  assert_eq!(form.as_bytes(), b"a=1");

  let direct = HttpStatusError::new(503, Utf8Bytes::copy_from_str("unavailable"));
  assert_eq!(direct.status(), 503);
  assert_eq!(direct.body(), "unavailable");
  assert!(!direct.is_client_error());
  assert!(direct.is_server_error());
  assert!(!direct.is_rate_limited());
  assert!(direct.is_retryable());
  assert_eq!(std::format!("{direct}"), "HTTP 503: unavailable");

  let lossy = HttpStatusError::from_bytes(502, &[b'o', b'k', 0xff, 0xfe]);
  assert_eq!(lossy.status(), 502);
  assert!(lossy.body().starts_with("ok"));
  assert!(lossy.body().contains('\u{FFFD}'));

  let long = std::vec![b'x'; HttpStatusError::MAX_BODY_PREVIEW_BYTES + 32];
  let truncated = HttpStatusError::from_bytes(500, &long);
  assert_eq!(
    truncated.body().len(),
    HttpStatusError::MAX_BODY_PREVIEW_BYTES
  );

  let mut long_bad = std::vec![b'a'; HttpStatusError::MAX_BODY_PREVIEW_BYTES + 16];
  long_bad[10] = 0xff;
  let lossy_trunc = HttpStatusError::from_bytes(500, &long_bad);
  assert!(!lossy_trunc.body().is_empty());

  let bad_req = HttpStatusError::new(400, Utf8Bytes::copy_from_str("bad"));
  assert!(bad_req.is_client_error());
  assert!(!bad_req.is_retryable());
}

#[cfg(any(feature = "std", feature = "alloc"))]
#[test]
fn sliding_window_budget_edge_cases() {
  use crate::SlidingWindowBudget;

  let cfg = SlidingWindowConfig::new(10, 60_000);
  let mut budget = SlidingWindowBudget::new(cfg);
  assert_eq!(budget.config(), cfg);
  assert_eq!(budget.blocked_until_ms(), None);
  assert!(budget.can_acquire(1_000, 5));
  assert!(budget.try_acquire(1_000, 0).is_ok());
  assert_eq!(budget.used(1_000), 0);

  assert!(budget.try_acquire(1_000, 3).is_ok());
  assert!(budget.try_acquire(5_000, 4).is_ok());
  assert!(budget.try_acquire(10_000, 2).is_ok());
  assert!(!budget.can_acquire(12_000, 6));
  assert_eq!(
    budget.retry_after(12_000, 6),
    Some(Duration::from_millis(53_000))
  );
  assert_eq!(
    budget.retry_after(12_000, 11),
    Some(Duration::from_millis(60_000))
  );

  budget.set_max_weight(20);
  assert_eq!(budget.config().max_weight(), 20);
  assert!(budget.can_acquire(12_000, 11));

  budget.clear();
  assert_eq!(budget.used(50_000), 0);
  budget.set_max_weight(10);
  assert!(budget.try_acquire(50_000, 4).is_ok());
  // Server reports more remaining than local tracker: must be a no-op.
  budget.reconcile_server_remaining(50_000, 8, None);
  assert_eq!(budget.used(50_000), 4);
  // Server reports less remaining with an earlier synthetic timestamp: pushed to front.
  budget.reconcile_server_remaining(50_000, 1, Some(100_000));
  assert_eq!(budget.used(50_000), 9);
  assert_eq!(budget.used(100_000), 4);

  budget.block_until_ms(105_000);
  assert_eq!(budget.blocked_until_ms(), Some(105_000));
  assert_eq!(
    budget.retry_after(100_000, 0),
    Some(Duration::from_millis(5_000))
  );
  assert_eq!(
    budget.retry_after(100_000, 1),
    Some(Duration::from_millis(5_000))
  );
  budget.block_until_ms(103_000);
  assert_eq!(budget.blocked_until_ms(), Some(105_000));
  budget.clear();
  assert_eq!(budget.blocked_until_ms(), None);
}

#[cfg(any(feature = "std", feature = "alloc"))]
#[test]
fn subscription_set_and_l2_book_extended() {
  use crate::{L2Book, SubscriptionSet};

  let mut subs: SubscriptionSet<&str> = SubscriptionSet::default();
  assert!(!subs.is_desired(&"a"));
  assert!(subs.add_desired("a"));
  assert!(subs.is_desired(&"a"));
  assert!(subs.mark_confirmed("a"));
  assert!(!subs.mark_confirmed("a"));
  assert_eq!(subs.confirmed(), &["a"]);
  assert!(subs.mark_unconfirmed(&"a"));
  assert!(!subs.mark_unconfirmed(&"a"));
  assert_eq!(subs.remove_desired(&"missing"), None);
  subs.clear();
  assert!(subs.desired().is_empty());
  assert!(subs.confirmed().is_empty());

  let mut book: L2Book<u64, u64> = L2Book::default();
  assert!(book.is_empty());
  assert_eq!(book.upsert_bid(100, 5), None);
  assert_eq!(book.upsert_bid(100, 7), Some(5));
  assert_eq!(book.upsert_bid(102, 2), None);
  assert!(!book.is_empty());
  assert_eq!(book.upsert_ask(105, 4), None);
  assert_eq!(book.upsert_ask(105, 6), Some(4));
  assert_eq!(book.upsert_ask(103, 1), None);
  assert_eq!(book.bids().len(), 2);
  assert_eq!(book.asks().len(), 2);

  let bids: std::vec::Vec<_> = book.bids_desc().map(|(&p, &s)| (p, s)).collect();
  assert_eq!(bids, std::vec![(102, 2), (100, 7)]);
  let asks: std::vec::Vec<_> = book.asks_asc().map(|(&p, &s)| (p, s)).collect();
  assert_eq!(asks, std::vec![(103, 1), (105, 6)]);

  assert_eq!(book.remove_bid(&102), Some(2));
  assert_eq!(book.remove_bid(&999), None);
  assert_eq!(book.remove_ask(&103), Some(1));
  assert_eq!(book.remove_ask(&999), None);
  book.apply_deltas([], [(105, 0)], |&sz| sz > 0);
  assert_eq!(book.ask_levels(), 0);
  assert!(!book.is_empty());
  book.clear();
  assert!(book.is_empty());
}

#[cfg(feature = "uri")]
#[test]
fn uri_endpoint_ref_schemes_and_display() {
  use crate::{EndpointRef, EndpointScheme, EndpointUrlError};

  let schemes = [
    (EndpointScheme::Http, "http", false, true, false, 80_u16),
    (EndpointScheme::Https, "https", true, true, false, 443_u16),
    (EndpointScheme::Ws, "ws", false, false, true, 80_u16),
    (EndpointScheme::Wss, "wss", true, false, true, 443_u16),
  ];
  for (scheme, s, tls, http_fam, ws_fam, port) in schemes {
    assert_eq!(scheme.as_str(), s);
    assert_eq!(std::format!("{scheme}"), s);
    assert_eq!(scheme.is_tls(), tls);
    assert_eq!(scheme.is_http_family(), http_fam);
    assert_eq!(scheme.is_ws_family(), ws_fam);
    assert_eq!(scheme.default_port(), port);
  }

  let ep = EndpointRef::parse_ws("wss://stream.example.com:8443/v1/ws?chan=book").unwrap();
  assert_eq!(ep.as_str(), "wss://stream.example.com:8443/v1/ws?chan=book");
  assert_eq!(std::format!("{ep}"), ep.as_str());
  assert_eq!(ep.explicit_port(), Some(8443));
  let mut origin = std::string::String::new();
  ep.write_origin_form(&mut origin).unwrap();
  assert_eq!(origin, "/v1/ws?chan=book");

  let plain_ws = EndpointRef::parse_ws("ws://stream.example.com/feed").unwrap();
  assert_eq!(plain_ws.explicit_port(), None);
  assert_eq!(plain_ws.port(), 80);
  let mut origin_no_query = std::string::String::new();
  plain_ws.write_origin_form(&mut origin_no_query).unwrap();
  assert_eq!(origin_no_query, "/feed");

  assert_eq!(
    EndpointRef::parse_http("ws://host/p"),
    Err(EndpointUrlError::UnsupportedScheme)
  );
  assert_eq!(
    EndpointRef::parse("http://[::1"),
    Err(EndpointUrlError::InvalidUri)
  );
  assert_eq!(
    EndpointRef::parse("https:noauthority"),
    Err(EndpointUrlError::MissingHost)
  );
  assert!(!std::format!("{}", EndpointUrlError::InvalidPort).is_empty());
}

#[cfg(all(feature = "uri", any(feature = "std", feature = "alloc")))]
#[test]
fn validated_endpoint_and_percent_decode_extended() {
  use crate::{
    ValidatedEndpoint,
    uri::{PercentDecodeError, percent_decode_bytes, percent_decode_utf8},
  };

  let parsed = ValidatedEndpoint::parse("  wss://ws.venue.com/v1  ").unwrap();
  assert_eq!(parsed.as_str(), "wss://ws.venue.com/v1");
  assert_eq!(std::format!("{parsed}"), "wss://ws.venue.com/v1");
  assert_eq!(
    parsed.clone().into_utf8_bytes().as_str(),
    "wss://ws.venue.com/v1"
  );

  let ws = ValidatedEndpoint::parse_ws("  ws://127.0.0.1:9000/ws  ").unwrap();
  assert_eq!(ws.as_str(), "ws://127.0.0.1:9000/ws");

  let base = ValidatedEndpoint::parse_http_base("https://api.venue.com/v1///").unwrap();
  assert_eq!(base.as_str(), "https://api.venue.com/v1");
  assert_eq!(
    base.join_path_and_query("").as_str(),
    "https://api.venue.com/v1"
  );
  assert_eq!(
    base.join_path_and_query("?limit=10").as_str(),
    "https://api.venue.com/v1?limit=10"
  );

  let raw = percent_decode_bytes("a%20b%FF").unwrap();
  assert_eq!(raw.as_ref(), b"a b\xff");
  assert_eq!(
    percent_decode_bytes("bad%2"),
    Err(PercentDecodeError::InvalidEncoding)
  );
  assert_eq!(
    percent_decode_utf8("%FF"),
    Err(PercentDecodeError::InvalidUtf8)
  );
}

#[cfg(feature = "serde")]
#[test]
fn stack_str_default_and_display_fallback() {
  use crate::serde_ext::{StackStr, serialize_display_str};

  let def = StackStr::<8>::default();
  assert!(def.is_empty());
  assert_eq!(def.len(), 0);
  assert_eq!(def.as_str(), "");

  struct TinyDisplay<'a>(&'a str);
  impl serde::Serialize for TinyDisplay<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
      serialize_display_str::<4, _, _>(&self.0, serializer)
    }
  }
  assert_eq!(
    serde_json::to_string(&TinyDisplay("123456789")).unwrap(),
    "\"123456789\""
  );

  assert_eq!(
    serde_json::to_string(&HttpMethod::Patch).unwrap(),
    "\"PATCH\""
  );
  assert_eq!(
    serde_json::from_str::<HttpMethod>("\"OPTIONS\"").unwrap(),
    HttpMethod::Options
  );
}

#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
#[test]
fn serde_ext_visitors_buffered_value_and_json_error() {
  use serde::{
    Deserialize as _,
    de::{IntoDeserializer as _, value::Error as DeValueError},
  };

  use crate::{
    JsonCodec as _, JsonError, SerdeJson,
    serde_ext::{BufferedDeserializer, BufferedValue, i64_as_str, u64_as_str, u128_str_or_num},
  };

  let custom_err = JsonError::new("custom failure");
  assert_eq!(custom_err.message(), "custom failure");
  assert_eq!(std::format!("{custom_err}"), "custom failure");
  let decode_err = SerdeJson.decode_slice::<u64>(b"bad").unwrap_err();
  assert!(!decode_err.message().is_empty());

  #[derive(Debug, PartialEq, Eq, serde::Deserialize)]
  struct WrapU64(#[serde(with = "u64_as_str")] u64);

  #[derive(Debug, PartialEq, Eq, serde::Deserialize)]
  struct WrapI64(#[serde(with = "i64_as_str")] i64);

  #[derive(Debug, PartialEq, Eq, serde::Deserialize)]
  struct WrapU128(#[serde(with = "u128_str_or_num")] u128);

  assert_eq!(serde_json::from_str::<WrapU64>("\"7\"").unwrap().0, 7);
  assert!(serde_json::from_str::<WrapU64>("\"not-a-u64\"").is_err());
  assert!(serde_json::from_str::<WrapU64>("true").is_err());
  assert_eq!(serde_json::from_str::<WrapI64>("\"-7\"").unwrap().0, -7);
  assert!(serde_json::from_str::<WrapI64>("\"not-an-i64\"").is_err());
  assert!(serde_json::from_str::<WrapI64>("true").is_err());
  #[cfg(not(feature = "strict-serde"))]
  {
    assert_eq!(serde_json::from_str::<WrapI64>("42").unwrap().0, 42);
    assert_eq!(serde_json::from_str::<WrapI64>("-7").unwrap().0, -7);
    assert!(serde_json::from_str::<WrapI64>("18446744073709551615").is_err());
  }

  assert_eq!(serde_json::from_str::<WrapU128>("123").unwrap().0, 123);
  assert!(serde_json::from_str::<WrapU128>("-5").is_err());
  assert!(serde_json::from_str::<WrapU128>("\"not-a-u128\"").is_err());
  assert!(serde_json::from_str::<WrapU128>("true").is_err());
  assert_eq!(
    BufferedValue::I64(42)
      .deserialize_into::<WrapU128, DeValueError>()
      .unwrap()
      .0,
    42
  );
  assert_eq!(
    BufferedValue::U128(u128::MAX)
      .deserialize_into::<WrapU128, DeValueError>()
      .unwrap()
      .0,
    u128::MAX
  );

  // Roundtrip every BufferedValue variant through IntoDeserializer + BufferedDeserializer.
  let all_variants = [
    BufferedValue::Null,
    BufferedValue::Bool(true),
    BufferedValue::I64(-42),
    BufferedValue::U64(42),
    BufferedValue::I128(-1_000_000_000_000_000_000_000_i128),
    BufferedValue::U128(1_000_000_000_000_000_000_000_u128),
    BufferedValue::F64(1.25),
    BufferedValue::Char('z'),
    BufferedValue::Str(std::string::String::from("owned")),
    BufferedValue::Bytes(std::vec![1, 2, 3]),
    BufferedValue::Seq(std::vec![BufferedValue::U64(1), BufferedValue::Bool(false)]),
    BufferedValue::Map(std::vec![(
      BufferedValue::Str(std::string::String::from("k")),
      BufferedValue::I64(-1),
    )]),
  ];
  for val in all_variants {
    let de: BufferedDeserializer<DeValueError> = val.clone().into_deserializer();
    let roundtripped = BufferedValue::deserialize(de).unwrap();
    assert_eq!(roundtripped, val);
  }

  // Exercise serde_json deserialization into BufferedValue (including null, floats, escaped strings,
  // arrays, and objects).
  let json_val: BufferedValue = serde_json::from_str(
    r#"{"a":null,"b":true,"c":-1,"d":2,"e":1.5,"f":"plain","g":"esc\naped","h":[1,"x"]}"#,
  )
  .unwrap();
  assert!(matches!(json_val, BufferedValue::Map(_)));

  // Drive BufferedValueVisitor methods that serde_json does not emit directly.
  enum DirectDriver {
    Invalid,
    Bytes,
    None,
    SomeU64(u64),
    NewtypeBool(bool),
  }
  impl<'de> serde::Deserializer<'de> for DirectDriver {
    type Error = DeValueError;

    fn deserialize_any<V: serde::de::Visitor<'de>>(
      self,
      visitor: V,
    ) -> Result<V::Value, Self::Error> {
      match self {
        Self::Invalid => Err(serde::de::Error::invalid_type(
          serde::de::Unexpected::Other("unsupported"),
          &visitor,
        )),
        Self::Bytes => visitor.visit_bytes(&[0xaa, 0xbb]),
        Self::None => visitor.visit_none(),
        Self::SomeU64(v) => visitor.visit_some(BufferedDeserializer::<Self::Error>::new(
          BufferedValue::U64(v),
        )),
        Self::NewtypeBool(b) => visitor.visit_newtype_struct(
          BufferedDeserializer::<Self::Error>::new(BufferedValue::Bool(b)),
        ),
      }
    }

    serde::forward_to_deserialize_any! {
      bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
      bytes byte_buf option unit unit_struct newtype_struct seq tuple
      tuple_struct map struct enum identifier ignored_any
    }
  }

  assert!(BufferedValue::deserialize(DirectDriver::Invalid).is_err());
  assert_eq!(
    BufferedValue::deserialize(DirectDriver::Bytes).unwrap(),
    BufferedValue::Bytes(std::vec![0xaa, 0xbb])
  );
  assert_eq!(
    BufferedValue::deserialize(DirectDriver::None).unwrap(),
    BufferedValue::Null
  );
  assert_eq!(
    BufferedValue::deserialize(DirectDriver::SomeU64(7)).unwrap(),
    BufferedValue::U64(7)
  );
  assert_eq!(
    BufferedValue::deserialize(DirectDriver::NewtypeBool(true)).unwrap(),
    BufferedValue::Bool(true)
  );

  // Exercise deserialize_option, deserialize_newtype_struct, deserialize_enum, and
  // deserialize_ignored_any on BufferedDeserializer.
  assert_eq!(
    BufferedValue::Null
      .deserialize_into::<Option<u64>, DeValueError>()
      .unwrap(),
    None
  );
  assert_eq!(
    BufferedValue::U64(9)
      .deserialize_into::<Option<u64>, DeValueError>()
      .unwrap(),
    Some(9)
  );

  #[derive(Debug, PartialEq, Eq, serde::Deserialize)]
  struct Newtype(u64);
  assert_eq!(
    BufferedValue::U64(11)
      .deserialize_into::<Newtype, DeValueError>()
      .unwrap(),
    Newtype(11)
  );

  #[derive(Debug, PartialEq, Eq, serde::Deserialize)]
  enum Tagged {
    Unit,
    Num(u64),
  }
  assert_eq!(
    BufferedValue::Str(std::string::String::from("Unit"))
      .deserialize_into::<Tagged, DeValueError>()
      .unwrap(),
    Tagged::Unit
  );
  assert_eq!(
    BufferedValue::Map(std::vec![(
      BufferedValue::Str(std::string::String::from("Num")),
      BufferedValue::U64(5),
    )])
    .deserialize_into::<Tagged, DeValueError>()
    .unwrap(),
    Tagged::Num(5)
  );
  assert!(
    BufferedValue::U64(5)
      .deserialize_into::<Tagged, DeValueError>()
      .is_err()
  );

  #[derive(Debug, PartialEq, Eq, serde::Deserialize)]
  struct KeepOnlyA {
    a: u64,
  }
  assert_eq!(
    BufferedValue::Map(std::vec![
      (
        BufferedValue::Str(std::string::String::from("a")),
        BufferedValue::U64(1),
      ),
      (
        BufferedValue::Str(std::string::String::from("extra")),
        BufferedValue::Seq(std::vec![BufferedValue::Null]),
      ),
    ])
    .deserialize_into::<KeepOnlyA, DeValueError>()
    .unwrap(),
    KeepOnlyA { a: 1 }
  );
}

#[cfg(all(
  feature = "serde",
  feature = "jiff",
  any(feature = "std", feature = "alloc")
))]
#[test]
fn jiff_timestamp_serde_none_and_error_paths() {
  use crate::serde_ext::jiff_serde::{
    optional_timestamp_millis, optional_timestamp_seconds, optional_utc_timestamp,
    timestamp_millis, timestamp_seconds,
  };
  use jiff::Timestamp;

  #[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
  struct Times {
    #[serde(with = "timestamp_seconds")]
    s: Timestamp,
    #[serde(with = "optional_timestamp_seconds")]
    opt_s: Option<Timestamp>,
    #[serde(with = "timestamp_millis")]
    ms: Timestamp,
    #[serde(with = "optional_timestamp_millis")]
    opt_ms: Option<Timestamp>,
    #[serde(with = "optional_utc_timestamp")]
    utc: Option<Timestamp>,
  }

  let ts = Timestamp::from_second(1_700_000_000).unwrap();
  let ms = Timestamp::from_millisecond(1_700_000_000_456).unwrap();
  let val = Times {
    s: ts,
    opt_s: None,
    ms,
    opt_ms: Some(ms),
    utc: None,
  };
  let json = serde_json::to_string(&val).unwrap();
  let back: Times = serde_json::from_str(&json).unwrap();
  assert_eq!(back, val);

  assert!(
    serde_json::from_str::<Times>(
      r#"{"s":9223372036854775807,"opt_s":null,"ms":0,"opt_ms":null,"utc":null}"#
    )
    .is_err()
  );
  assert!(
    serde_json::from_str::<Times>(
      r#"{"s":0,"opt_s":9223372036854775807,"ms":0,"opt_ms":null,"utc":null}"#
    )
    .is_err()
  );
  assert!(
    serde_json::from_str::<Times>(
      r#"{"s":0,"opt_s":null,"ms":9223372036854775807,"opt_ms":null,"utc":null}"#
    )
    .is_err()
  );
  assert!(
    serde_json::from_str::<Times>(
      r#"{"s":0,"opt_s":null,"ms":0,"opt_ms":9223372036854775807,"utc":null}"#
    )
    .is_err()
  );
  assert!(
    serde_json::from_str::<Times>(
      r#"{"s":0,"opt_s":null,"ms":0,"opt_ms":null,"utc":"not-a-date"}"#
    )
    .is_err()
  );
}

#[cfg(feature = "hex")]
#[test]
fn hex_helpers_slice_and_error_paths() {
  use crate::hex::{self, HexError};

  let raw = [0xde, 0xad, 0xbe, 0xef];
  let mut buf = [0u8; 8];
  hex::encode_to_slice(raw, &mut buf).unwrap();
  assert_eq!(&buf, b"deadbeef");
  assert_eq!(
    hex::encode_to_slice(raw, &mut [0u8; 4]),
    Err(HexError::InvalidLength)
  );

  hex::encode_to_slice_upper(raw, &mut buf).unwrap();
  assert_eq!(&buf, b"DEADBEEF");
  assert_eq!(
    hex::encode_to_slice_upper(raw, &mut [0u8; 4]),
    Err(HexError::InvalidLength)
  );

  let mut out = [0u8; 4];
  hex::decode_to_slice("0xdeadbeef", &mut out).unwrap();
  assert_eq!(out, raw);
  assert_eq!(
    hex::decode_to_slice("zz", &mut [0u8; 1]),
    Err(HexError::InvalidChar { ch: 'z', index: 0 })
  );

  assert_eq!(hex::check("abc"), Err(HexError::OddLength));
  assert_eq!(
    hex::check("zz"),
    Err(HexError::InvalidChar { ch: 'z', index: 0 })
  );
  assert!(!hex::check_raw("0xdead"));

  assert_eq!(
    hex::const_decode_to_array::<1>(b"zz"),
    Err(HexError::InvalidChar { ch: 'z', index: 0 })
  );
  assert_eq!(
    hex::const_decode_to_array::<2>(b"abc"),
    Err(HexError::OddLength)
  );
  assert_eq!(
    hex::const_decode_to_array::<4>(b"dead"),
    Err(HexError::InvalidLength)
  );
  assert!(!std::format!("{}", HexError::OddLength).is_empty());
}

#[cfg(feature = "base64")]
#[test]
fn base64_helpers_all_alphabets_and_errors() {
  use crate::base64::{self, Base64Alphabet, Base64Error};

  assert_eq!(Base64Alphabet::default(), Base64Alphabet::Standard);

  let input = b"\xfb\xff\xfehello";
  let alphabets = [
    Base64Alphabet::Standard,
    Base64Alphabet::StandardNoPad,
    Base64Alphabet::UrlSafe,
    Base64Alphabet::UrlSafeNoPad,
  ];
  for alphabet in alphabets {
    let needed = base64::encoded_len(alphabet, input.len()).unwrap();
    let mut enc_buf = [0u8; 32];
    let slice = base64::encode_to_slice(alphabet, input, &mut enc_buf).unwrap();
    assert_eq!(slice.len(), needed);
    assert!(base64::check(alphabet, slice).is_ok());
    assert_eq!(base64::decoded_len(alphabet, slice).unwrap(), input.len());

    let mut dec_buf = [0u8; 32];
    let decoded = base64::decode_to_slice(alphabet, slice, &mut dec_buf).unwrap();
    assert_eq!(decoded, input);

    let mut tiny = [0u8; 2];
    assert!(matches!(
      base64::encode_to_str(alphabet, input, &mut tiny),
      Err(Base64Error::BufferTooSmall { .. })
    ));
    assert!(matches!(
      base64::decode_to_slice(alphabet, slice, &mut tiny),
      Err(Base64Error::BufferTooSmall { .. })
    ));
  }

  assert_eq!(
    base64::encoded_len(Base64Alphabet::Standard, usize::MAX),
    None
  );
  assert_eq!(
    base64::check(Base64Alphabet::Standard, b"!!!!"),
    Err(Base64Error::InvalidEncoding)
  );
  assert_eq!(
    base64::decoded_len(Base64Alphabet::Standard, b"a"),
    Err(Base64Error::InvalidEncoding)
  );
  assert_eq!(
    base64::decode_to_slice(Base64Alphabet::Standard, b"!!!!", &mut [0u8; 8]),
    Err(Base64Error::InvalidEncoding)
  );
  assert!(!std::format!("{}", Base64Error::InvalidEncoding).is_empty());

  #[cfg(any(feature = "std", feature = "alloc"))]
  {
    assert_eq!(
      base64::decode(Base64Alphabet::Standard, "!!!!"),
      Err(Base64Error::InvalidEncoding)
    );
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
#[test]
fn custom_allocator_sliding_window_ring_wrap_grow_and_equality() {
  use std::alloc::System;

  use crate::{AllocError, SlidingWindowBudget};

  let cfg = SlidingWindowConfig::new(100, 1_000);
  assert_eq!(
    SlidingWindowBudget::try_with_capacity_in(cfg, usize::MAX, System).unwrap_err(),
    AllocError
  );

  // Zero capacity starts unallocated and grows on demand.
  let mut zero_cap = SlidingWindowBudget::try_with_capacity_in(cfg, 0, System).unwrap();
  assert_eq!(zero_cap.capacity(), 0);
  let _ = zero_cap.allocator();
  assert!(zero_cap.try_acquire(100, 1).is_ok());
  assert!(zero_cap.capacity() >= 8);

  // Capacity 1 forces wrap-around, front push, and linearization across multiple grows using a
  // non-Clone `&mut System` allocator.
  let mut sys = System;
  let mut wrapped = SlidingWindowBudget::with_capacity_in(cfg, 1, &mut sys);
  assert_eq!(wrapped.capacity(), 1);
  assert!(wrapped.try_acquire(100, 5).is_ok());
  assert!(wrapped.try_acquire(200, 5).is_ok());
  // Advance head past 0 by pruning the first entry.
  assert_eq!(wrapped.used(1_150), 5);
  // Push enough entries to wrap around and trigger grow() with head > 0.
  for step in 0..12_u64 {
    assert!(wrapped.try_acquire(1_200 + step * 10, 2).is_ok());
  }
  // Force push_front via server reconciliation with an earlier synthetic timestamp.
  wrapped.reconcile_server_remaining(1_350, 50, Some(2_100));
  assert_eq!(wrapped.used(1_350), 50);
  assert!(std::format!("{wrapped:?}").contains("SlidingWindowBudget"));

  // Two budgets with identical logical entries at different ring offsets compare equal.
  let mut a = SlidingWindowBudget::with_capacity_in(cfg, 4, &System);
  let mut b = SlidingWindowBudget::with_capacity_in(cfg, 8, &System);
  assert!(a.try_acquire(100, 3).is_ok());
  assert!(a.try_acquire(200, 4).is_ok());
  assert_eq!(a.used(1_150), 4);
  assert!(a.try_acquire(1_160, 5).is_ok());

  assert!(b.try_acquire(200, 4).is_ok());
  assert!(b.try_acquire(1_160, 5).is_ok());
  assert_eq!(a, b);
  assert_eq!(a.clone(), b);

  // Global with_capacity helper.
  let global_cap = SlidingWindowBudget::with_capacity(cfg, 16);
  assert_eq!(global_cap.capacity(), 16);
}

#[cfg(any(feature = "std", feature = "alloc"))]
#[test]
fn custom_allocator_subscription_book_query_body_and_status() {
  use std::alloc::System;

  use crate::{
    EncodedBody, HttpStatusError, L2Book, QueryBuilder, SubscriptionSet, Utf8Bytes,
    http::{encode_path_segment_in, percent_encode_unreserved_in},
  };

  // SubscriptionSet with System and &System.
  let mut subs = SubscriptionSet::with_capacity_in(4, &System);
  let _ = subs.allocator();
  assert!(subs.add_desired("book:BTC"));
  assert!(subs.add_desired("trades:ETH"));
  assert!(subs.mark_confirmed("book:BTC"));
  assert_eq!(subs.clone(), subs);
  assert!(std::format!("{subs:?}").contains("SubscriptionSet"));
  let empty_subs: SubscriptionSet<&str, System> = SubscriptionSet::new_in(System);
  assert!(empty_subs.desired().is_empty());
  let try_subs: SubscriptionSet<&str, System> =
    SubscriptionSet::try_with_capacity_in(4, System).unwrap();
  assert!(try_subs.confirmed().is_empty());
  let global_subs: SubscriptionSet<&str> = SubscriptionSet::with_capacity(4);
  assert!(global_subs.desired().is_empty());

  // L2Book top_*_in and top_*_into with System and &mut System.
  let mut book: L2Book<u64, u64> = L2Book::new();
  book.replace_snapshot([(100, 1), (102, 2), (101, 3)], [(105, 4), (103, 5)], |&s| {
    s > 0
  });
  let top_b = book.top_bids_in(2, System);
  assert_eq!(top_b.as_slice(), &[(102, 2), (101, 3)]);
  let mut sys = System;
  let mut out_asks = std::vec::Vec::with_capacity_in(4, &mut sys);
  book.top_asks_into(2, &mut out_asks);
  assert_eq!(out_asks.as_slice(), &[(103, 5), (105, 4)]);

  // QueryBuilder with System, &System, and &mut System (non-Clone).
  let mut qb = QueryBuilder::try_with_capacity_in(32, &System).unwrap();
  let _ = qb.allocator();
  qb.push_str("symbol", "BTC/USDC")
    .push_display("tag", "bot:ord 1")
    .push_raw_value("raw", "a%2Fb")
    .push_i64("offset", -5)
    .push_u64("nonce", 99)
    .push_u16("limit", 25)
    .push_bool("reduce_only", true);
  assert_eq!(qb.clone(), qb);
  assert!(std::format!("{qb:?}").contains("QueryBuilder"));
  let finished = qb.clone().finish_utf8("/v1/orders");
  assert_eq!(
    finished.as_str(),
    "/v1/orders?symbol=BTC%2FUSDC&tag=bot%3Aord%201&raw=a%2Fb&offset=-5&nonce=99&limit=25&reduce_only=true"
  );
  let frozen_query = qb.into_utf8_bytes();
  assert!(frozen_query.as_str().starts_with("symbol=BTC%2FUSDC"));

  let mut sys2 = System;
  let mut nc_qb = QueryBuilder::new_in(&mut sys2);
  nc_qb.push_str("k", "v 1");
  assert_eq!(nc_qb.into_utf8_mut().as_str(), "k=v%201");
  let empty_finished = QueryBuilder::new_in(System).finish_utf8("/v1/empty");
  assert_eq!(empty_finished.as_str(), "/v1/empty");
  let mut appended = QueryBuilder::with_capacity_in(16, System);
  appended.push_u16("p", 1);
  assert_eq!(appended.finish_utf8("/v1/x?a=0").as_str(), "/v1/x?a=0&p=1");

  let enc = percent_encode_unreserved_in("BTC/USDC 100%", System);
  assert_eq!(enc.as_str(), "BTC%2FUSDC%20100%25");
  let seg = encode_path_segment_in("/v1/orders/", "bot:ord 1", System);
  assert_eq!(seg.as_str(), "/v1/orders/bot%3Aord%201");

  // EncodedBody with System and &System.
  let jb = EncodedBody::json_in(br#"{"hello":"allocator"}"#, &System);
  assert!(jb.is_json());
  assert!(jb.allocator().is_some());
  assert_eq!(jb.clone(), jb);
  assert!(std::format!("{jb:?}").contains("Json"));
  let tb = EncodedBody::try_text_in(b"plain text", System).unwrap();
  assert!(tb.is_text());
  let fb = EncodedBody::try_form_url_encoded_in(b"a=1&b=2", System).unwrap();
  assert!(fb.is_form_url_encoded());
  let eb: EncodedBody<System> = EncodedBody::Empty;
  assert!(eb.allocator().is_none());
  assert_eq!(
    EncodedBody::try_json_in(b"{}", System).unwrap().as_bytes(),
    b"{}"
  );
  assert_eq!(EncodedBody::text_in(b"x", System).as_bytes(), b"x");
  assert_eq!(
    EncodedBody::form_url_encoded_in(b"a=1", System).as_bytes(),
    b"a=1"
  );

  // HttpStatusError with System and non-Clone &mut System.
  let long_msg = "error-payload-".repeat(8);
  let err = HttpStatusError::try_new_in(503, &long_msg, &System).unwrap();
  assert_eq!(err.status(), 503);
  assert_eq!(err.body(), long_msg.as_str());
  assert!(err.allocator().is_some());
  assert_eq!(err.clone(), err);
  assert!(std::format!("{err:?}").contains("HttpStatusError"));
  assert_eq!(err.into_body().as_str(), long_msg.as_str());

  let mut sys3 = System;
  let wrapped_err =
    HttpStatusError::from_utf8_bytes(429, Utf8Bytes::copy_from_str_in(&long_msg, &mut sys3));
  assert_eq!(wrapped_err.status(), 429);
  assert_eq!(wrapped_err.body(), long_msg.as_str());

  let mut bad = std::vec![b'a'; 64];
  bad[5] = 0xff;
  let lossy = HttpStatusError::from_bytes_in(502, &bad, System);
  assert_eq!(lossy.status(), 502);
  assert!(lossy.body().contains('\u{FFFD}'));
  assert!(lossy.allocator().is_some());
}

#[cfg(all(feature = "uri", any(feature = "std", feature = "alloc")))]
#[test]
fn custom_allocator_validated_endpoint() {
  use std::alloc::System;

  use crate::ValidatedEndpoint;

  let base = ValidatedEndpoint::parse_http_base_in(
    "  https://api.long-custom-allocator-venue.example.com/v1/  ",
    System,
  )
  .unwrap();
  assert_eq!(
    base.as_str(),
    "https://api.long-custom-allocator-venue.example.com/v1"
  );
  assert!(base.allocator().is_some());
  assert_eq!(base.clone(), base);
  assert_eq!(
    base
      .join_path_and_query_in("/orders?limit=50", System)
      .as_str(),
    "https://api.long-custom-allocator-venue.example.com/v1/orders?limit=50"
  );
  assert_eq!(
    base.join_path_and_query_in("orders", System).as_str(),
    "https://api.long-custom-allocator-venue.example.com/v1/orders"
  );
  assert_eq!(
    base.join_path_and_query_in("", System).as_str(),
    "https://api.long-custom-allocator-venue.example.com/v1"
  );

  let rpc = ValidatedEndpoint::parse_http_in(
    "https://rpc.long-custom-allocator.example.com/path?api-key=SECRET_123",
    System,
  )
  .unwrap();
  assert_eq!(
    rpc.origin_form_in(System).as_str(),
    "/path?api-key=SECRET_123"
  );
  assert!(!std::format!("{rpc:?}").contains("SECRET_123"));

  let any_ep = ValidatedEndpoint::parse_in("https://api.example.com/v1", System).unwrap();
  assert_eq!(any_ep.as_str(), "https://api.example.com/v1");
  let ws_ep = ValidatedEndpoint::parse_ws_in("wss://ws.example.com/stream", System).unwrap();
  assert_eq!(ws_ep.as_str(), "wss://ws.example.com/stream");
}

#[cfg(all(feature = "serde", any(feature = "std", feature = "alloc")))]
#[test]
fn custom_allocator_json_error_and_serde_json() {
  use std::alloc::System;

  use crate::{JsonError, Utf8Bytes};

  let long_err = "deserialization failed on unexpected token at column 128".repeat(2);
  let je = JsonError::try_new_in(&long_err, System).unwrap();
  assert_eq!(je.message(), long_err.as_str());
  assert!(je.allocator().is_some());
  assert_eq!(je.clone(), je);
  assert!(std::format!("{je:?}").contains("JsonError"));

  let je2 = JsonError::new_in(&long_err, &System);
  assert_eq!(je2.message(), long_err.as_str());
  let je3 = JsonError::from_utf8_bytes(Utf8Bytes::copy_from_str_in("short", System));
  assert_eq!(je3.message(), "short");

  let raw_err = serde_json::from_slice::<u64>(b"not-json").unwrap_err();
  let formatted = JsonError::from_serde_json_in(&raw_err, System);
  assert!(!formatted.message().is_empty());

  #[cfg(feature = "std")]
  {
    use crate::SerdeJson;

    #[derive(serde::Serialize)]
    struct Payload<'a> {
      symbol: &'a str,
      qty: u64,
    }
    let p = Payload {
      symbol: "BTC-USD",
      qty: 42,
    };
    let encoded = SerdeJson.encode_vec_in(&p, System).unwrap();
    assert_eq!(encoded.as_slice(), br#"{"symbol":"BTC-USD","qty":42}"#);

    let mut out = std::vec::Vec::new_in(System);
    SerdeJson.encode_into(&p, &mut out).unwrap();
    assert_eq!(out.as_slice(), encoded.as_slice());

    // Failed serialization must truncate `out` back to its original length.
    struct FailingAfterFirstField;
    impl serde::Serialize for FailingAfterFirstField {
      fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error as _, SerializeStruct as _};
        let mut st = serializer.serialize_struct("FailingAfterFirstField", 2)?;
        st.serialize_field("ok", &1_u8)?;
        Err(S::Error::custom("injected serialization failure"))
      }
    }

    let mut prefixed = std::vec::Vec::new_in(System);
    prefixed.extend_from_slice(b"prefix:");
    let err = SerdeJson
      .encode_into(&FailingAfterFirstField, &mut prefixed)
      .unwrap_err();
    assert!(err.message().contains("injected serialization failure"));
    assert_eq!(prefixed.as_slice(), b"prefix:");
  }
}

#[cfg(all(feature = "hex", any(feature = "std", feature = "alloc")))]
#[test]
fn custom_allocator_hex_helpers() {
  use std::alloc::System;

  use crate::hex::{self, HexError};

  let raw = [0xde_u8, 0xad, 0xbe, 0xef, 0x01, 0x23, 0x45, 0x67];
  assert_eq!(hex::encode_in(raw, System).as_str(), "deadbeef01234567");
  assert_eq!(
    hex::encode_upper_in(raw, System).as_str(),
    "DEADBEEF01234567"
  );
  assert_eq!(
    hex::encode_prefixed_in(raw, System).as_str(),
    "0xdeadbeef01234567"
  );
  assert_eq!(
    hex::encode_upper_prefixed_in(raw, System).as_str(),
    "0xDEADBEEF01234567"
  );
  assert_eq!(
    hex::decode_in("0xdeadbeef01234567", System)
      .unwrap()
      .as_slice(),
    &raw
  );
  assert!(hex::decode_in("0x", System).unwrap().is_empty());
  assert_eq!(hex::decode_in("0xabc", System), Err(HexError::OddLength));
}

#[cfg(all(feature = "base64", any(feature = "std", feature = "alloc")))]
#[cfg_attr(
  all(miri, target_arch = "aarch64"),
  ignore = "base64-simd uses an aarch64 NEON intrinsic unsupported by Miri for >=48-byte inputs"
)]
#[test]
fn custom_allocator_base64_helpers() {
  use std::alloc::System;

  use crate::base64::{self, Base64Alphabet, Base64Error};

  let raw = b"hello custom allocator base64 payload 0123456789";
  let encoded = base64::encode_in(Base64Alphabet::UrlSafeNoPad, raw, System);
  assert!(!encoded.as_str().contains('='));
  let decoded = base64::decode_in(Base64Alphabet::UrlSafeNoPad, encoded.as_str(), System).unwrap();
  assert_eq!(decoded.as_slice(), raw);
  assert_eq!(
    base64::decode_in(Base64Alphabet::Standard, "!!!!", System),
    Err(Base64Error::InvalidEncoding)
  );
}

#[cfg(any(feature = "std", feature = "alloc"))]
#[test]
fn encoded_body_debug_hides_payload_bytes() {
  use crate::EncodedBody;

  let secret = "do-not-print-me";
  let secret_bytes_dbg = std::format!("{:?}", secret.as_bytes());
  let secret_prefix_nums = "100, 111, 45";

  let bodies = [
    (
      "Json",
      EncodedBody::Json(std::format!(r#"{{"token":"{secret}"}}"#).into_bytes()),
    ),
    (
      "Text",
      EncodedBody::Text(std::format!("token={secret}").into_bytes()),
    ),
    (
      "FormUrlEncoded",
      EncodedBody::FormUrlEncoded(std::format!("auth={secret}").into_bytes()),
    ),
  ];

  for (kind, body) in bodies {
    let dbg = std::format!("{body:?}");
    assert!(dbg.contains(kind), "expected variant {kind} in {dbg}");
    assert!(
      dbg.contains(&std::format!("len: {}", body.len())),
      "expected byte length in {dbg}"
    );
    assert!(!dbg.contains(secret), "secret text leaked in {dbg}");
    assert!(
      !dbg.contains(&secret_bytes_dbg),
      "secret byte list leaked in {dbg}"
    );
    assert!(
      !dbg.contains(secret_prefix_nums),
      "secret byte numbers leaked in {dbg}"
    );
  }

  assert_eq!(std::format!("{:?}", EncodedBody::empty()), "Empty");
}
