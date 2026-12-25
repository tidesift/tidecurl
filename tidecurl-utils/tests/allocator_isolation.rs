#![forbid(unsafe_code)]
#![cfg(all(feature = "std", not(miri)))]

use std::alloc::{Global, System};

use tidecurl_utils::{
  EncodedBody, HttpStatusError, L2Book, QueryBuilder, SlidingWindowBudget, SlidingWindowConfig,
  SubscriptionSet,
  http::{encode_path_segment_in, percent_encode_unreserved_in},
};

const LONG_STR: &str =
  "custom-allocator-payload-longer-than-thirty-two-bytes-to-force-heap-allocation-0123456789";
const LONG_BYTES: &[u8] = LONG_STR.as_bytes();

#[test]
fn sliding_window_budget_allocates_exclusively_in_caller_allocator() {
  let cfg = SlidingWindowConfig::new(1_000, 60_000);

  let global = allocation_counter::measure(|| {
    let mut budget = SlidingWindowBudget::with_capacity_in(cfg, 4, Global);
    for i in 0..32_u64 {
      budget.try_acquire(1_000 + i * 10, 5).unwrap();
    }
    let _ = budget.clone();
  });
  assert!(global.count_total > 0, "control must allocate on Global");

  let isolated = allocation_counter::measure(|| {
    let mut budget = SlidingWindowBudget::with_capacity_in(cfg, 4, &System);
    for i in 0..32_u64 {
      budget.try_acquire(1_000 + i * 10, 5).unwrap();
    }
    budget.prune(61_050);
    budget.reconcile_server_remaining(61_050, 500, Some(120_000));
    let _ = budget.clone();
  });
  assert_eq!(
    isolated.count_total, 0,
    "SlidingWindowBudget<&System> must not allocate on Global"
  );
}

#[test]
fn subscription_set_allocates_exclusively_in_caller_allocator() {
  let global = allocation_counter::measure(|| {
    let mut subs = SubscriptionSet::with_capacity_in(2, Global);
    for i in 0..16_u32 {
      subs.add_desired(i);
      subs.mark_confirmed(i);
    }
    let _ = subs.clone();
  });
  assert!(global.count_total > 0, "control must allocate on Global");

  let isolated = allocation_counter::measure(|| {
    let mut subs = SubscriptionSet::with_capacity_in(2, &System);
    for i in 0..16_u32 {
      subs.add_desired(i);
      subs.mark_confirmed(i);
    }
    subs.remove_desired(&3);
    subs.on_disconnected();
    let _ = subs.clone();
  });
  assert_eq!(
    isolated.count_total, 0,
    "SubscriptionSet<&System> must not allocate on Global"
  );
}

#[test]
fn query_builder_encoded_body_and_http_status_error_never_touch_global() {
  let global = allocation_counter::measure(|| {
    let mut qb = QueryBuilder::with_capacity_in(8, Global);
    qb.push_str("payload", LONG_STR)
      .push_display("display", LONG_STR);
    let _ = qb.finish_utf8("/v1/orders");
    let _ = EncodedBody::json_in(LONG_BYTES, Global);
    let _ = HttpStatusError::from_bytes_in(502, LONG_BYTES, Global);
  });
  assert!(global.count_total > 0, "control must allocate on Global");

  let mut invalid_utf8 = [b'x'; 96];
  invalid_utf8[17] = 0xff;
  invalid_utf8[45] = 0xfe;

  let isolated = allocation_counter::measure(|| {
    let mut qb = QueryBuilder::with_capacity_in(8, &System);
    qb.push_str("payload", LONG_STR)
      .push_display("display", LONG_STR)
      .push_i64("i", -42)
      .push_u64("u", 42)
      .push_u16("lim", 100)
      .push_bool("flag", true);
    let finished = qb.finish_utf8("/v1/orders");
    assert!(!finished.is_empty());

    let enc = percent_encode_unreserved_in(LONG_STR, System);
    let seg = encode_path_segment_in("/v1/orders/", LONG_STR, System);
    assert!(!enc.is_empty() && !seg.is_empty());

    let jb = EncodedBody::json_in(LONG_BYTES, &System);
    let tb = EncodedBody::text_in(LONG_BYTES, &System);
    let fb = EncodedBody::form_url_encoded_in(LONG_BYTES, &System);
    let _ = (jb.clone(), tb.clone(), fb.clone());

    let valid_err = HttpStatusError::from_bytes_in(503, LONG_BYTES, System);
    let lossy_err = HttpStatusError::from_bytes_in(502, &invalid_utf8, System);
    let _ = (valid_err.clone(), lossy_err.clone());
  });
  assert_eq!(
    isolated.count_total, 0,
    "QueryBuilder, EncodedBody, and HttpStatusError over System must not allocate on Global"
  );
}

#[test]
fn l2_book_depth_queries_allocate_exclusively_in_caller_allocator() {
  let mut book: L2Book<u64, u64> = L2Book::new();
  for i in 1..=64_u64 {
    book.upsert_bid(10_000 - i, i);
    book.upsert_ask(10_000 + i, i);
  }

  let global = allocation_counter::measure(|| {
    let _ = book.top_bids_in(64, Global);
    let _ = book.top_asks_in(64, Global);
  });
  assert!(global.count_total > 0, "control must allocate on Global");

  let isolated = allocation_counter::measure(|| {
    let mut sys = System;
    let bids = book.top_bids_in(64, &mut sys);
    assert_eq!(bids.len(), 64);
    drop(bids);
    let asks = book.top_asks_in(64, &mut sys);
    assert_eq!(asks.len(), 64);
  });
  assert_eq!(
    isolated.count_total, 0,
    "L2Book::top_*_in must not allocate on Global"
  );
}

#[cfg(feature = "uri")]
#[test]
fn validated_endpoint_allocates_exclusively_in_caller_allocator() {
  use tidecurl_utils::ValidatedEndpoint;

  let base_url =
    "https://api.custom-allocator-isolation-test.example.com/v1/trading/perpetuals/markets";
  let path_and_query = "/orders/open?symbol=BTC-USD&client_order_id=bot%3Aallocator-isolation-0001";

  let global = allocation_counter::measure(|| {
    let ep = ValidatedEndpoint::parse_http_base_in(base_url, Global).unwrap();
    let _ = ep.join_path_and_query_in(path_and_query, Global);
    let _ = ep.origin_form_in(Global);
  });
  assert!(global.count_total > 0, "control must allocate on Global");

  let isolated = allocation_counter::measure(|| {
    let ep = ValidatedEndpoint::parse_http_base_in(base_url, System).unwrap();
    let joined = ep.join_path_and_query_in(path_and_query, System);
    let origin = ep.origin_form_in(System);
    assert!(!joined.is_empty() && !origin.is_empty());
  });
  assert_eq!(
    isolated.count_total, 0,
    "ValidatedEndpoint<System> must not allocate on Global"
  );
}

#[cfg(feature = "serde")]
#[test]
fn json_error_and_serde_json_encode_never_touch_global() {
  use tidecurl_utils::{JsonError, SerdeJson};

  #[derive(serde::Serialize)]
  struct Order<'a> {
    symbol: &'a str,
    note: &'a str,
    qty: u64,
  }

  let order = Order {
    symbol: "BTC-USD",
    note: LONG_STR,
    qty: 99,
  };
  let serde_err = serde_json::from_slice::<u64>(b"invalid-json").unwrap_err();

  let global = allocation_counter::measure(|| {
    let _ = JsonError::new_in(LONG_STR, Global);
    let _ = JsonError::from_serde_json_in(&serde_err, Global);
    let _ = SerdeJson.encode_vec_in(&order, Global).unwrap();
  });
  assert!(global.count_total > 0, "control must allocate on Global");

  let isolated = allocation_counter::measure(|| {
    let err = JsonError::new_in(LONG_STR, System);
    let from_serde = JsonError::from_serde_json_in(&serde_err, System);
    let encoded = SerdeJson.encode_vec_in(&order, &System).unwrap();
    assert!(!err.message().is_empty() && !from_serde.message().is_empty() && !encoded.is_empty());
  });
  assert_eq!(
    isolated.count_total, 0,
    "JsonError<System> and SerdeJson::encode_vec_in must not allocate on Global"
  );
}

#[cfg(feature = "hex")]
#[test]
fn hex_in_helpers_allocate_exclusively_in_caller_allocator() {
  use tidecurl_utils::hex;

  let hex_in = "deadbeef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

  let global = allocation_counter::measure(|| {
    let _ = hex::encode_in(LONG_BYTES, Global);
    let _ = hex::decode_in(hex_in, Global).unwrap();
  });
  assert!(global.count_total > 0, "control must allocate on Global");

  let isolated = allocation_counter::measure(|| {
    let a = hex::encode_in(LONG_BYTES, System);
    let b = hex::encode_upper_in(LONG_BYTES, System);
    let c = hex::encode_prefixed_in(LONG_BYTES, System);
    let d = hex::encode_upper_prefixed_in(LONG_BYTES, System);
    let decoded = hex::decode_in(hex_in, System).unwrap();
    assert!(
      !a.is_empty() && !b.is_empty() && !c.is_empty() && !d.is_empty() && !decoded.is_empty()
    );
  });
  assert_eq!(
    isolated.count_total, 0,
    "hex::*_in helpers must not allocate on Global"
  );
}

#[cfg(feature = "base64")]
#[test]
fn base64_in_helpers_allocate_exclusively_in_caller_allocator() {
  use tidecurl_utils::base64::{self, Base64Alphabet};

  let encoded_ref = base64::encode(Base64Alphabet::Standard, LONG_BYTES);

  let global = allocation_counter::measure(|| {
    let _ = base64::encode_in(Base64Alphabet::Standard, LONG_BYTES, Global);
    let _ = base64::decode_in(Base64Alphabet::Standard, &encoded_ref, Global).unwrap();
  });
  assert!(global.count_total > 0, "control must allocate on Global");

  let isolated = allocation_counter::measure(|| {
    let encoded = base64::encode_in(Base64Alphabet::Standard, LONG_BYTES, System);
    let decoded = base64::decode_in(Base64Alphabet::Standard, encoded.as_str(), System).unwrap();
    assert_eq!(decoded.as_slice(), LONG_BYTES);
  });
  assert_eq!(
    isolated.count_total, 0,
    "base64::*_in helpers must not allocate on Global"
  );
}
