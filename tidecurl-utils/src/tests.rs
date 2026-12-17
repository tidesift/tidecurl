use core::time::Duration;

use crate::{
  ClockOffsetTracker, HeartbeatAction, HeartbeatConfig, HeartbeatTracker, HttpMethod,
  PercentEncodeUnreserved, SequenceGap, SequenceTracker, SlidingWindowConfig,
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

  let empty_body = EncodedBody::Empty;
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
