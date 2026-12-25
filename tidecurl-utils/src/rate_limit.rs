//! Deterministic, clock-free sliding-window weight rate-limit budget.

use core::time::Duration;
#[cfg(any(feature = "std", feature = "alloc"))]
use core::{
  alloc::{AllocError, Allocator},
  fmt,
};
#[cfg(any(feature = "std", feature = "alloc"))]
use std::{alloc::Global, vec::Vec};

use vitrina::View;

/// Configuration for `SlidingWindowBudget`.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, View)]
#[view(view = copy, new(const, attrs(inline)), get(const, attrs(inline)))]
pub struct SlidingWindowConfig {
  /// Maximum weight permitted inside a single sliding window.
  max_weight: u32,
  /// Sliding window duration in milliseconds.
  window_ms: u64,
}

/// Parses an integer `Retry-After` delay-seconds header value into a [`Duration`].
#[inline]
pub fn parse_retry_after_secs(value: &str) -> Option<Duration> {
  value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

#[cfg(any(feature = "std", feature = "alloc"))]
type Entry = (u64, u32);

/// Growable power-of-two circular ring buffer backed by `Vec<Entry, A>`.
///
/// Replaces `VecDeque` so [`SlidingWindowBudget`] supports arbitrary `core::alloc::Allocator`
/// implementations on stable Rust 1.100 without requiring unstable `allocator_ext` collections.
#[cfg(any(feature = "std", feature = "alloc"))]
struct EntryRing<A: Allocator> {
  buf: Vec<Entry, A>,
  head: usize,
  len: usize,
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl EntryRing<Global> {
  #[inline]
  const fn new() -> Self {
    Self {
      buf: Vec::new(),
      head: 0,
      len: 0,
    }
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> EntryRing<A> {
  #[inline]
  fn new_in(alloc: A) -> Self {
    Self {
      buf: Vec::new_in(alloc),
      head: 0,
      len: 0,
    }
  }

  fn with_capacity_in(capacity: usize, alloc: A) -> Self {
    if capacity == 0 {
      return Self::new_in(alloc);
    }
    let cap = capacity
      .checked_next_power_of_two()
      .expect("sliding window capacity overflow");
    let mut buf = Vec::with_capacity_in(cap, alloc);
    buf.resize(cap, (0, 0));
    Self {
      buf,
      head: 0,
      len: 0,
    }
  }

  fn try_with_capacity_in(capacity: usize, alloc: A) -> Result<Self, AllocError> {
    if capacity == 0 {
      return Ok(Self::new_in(alloc));
    }
    let cap = capacity.checked_next_power_of_two().ok_or(AllocError)?;
    let mut buf = Vec::new_in(alloc);
    buf.try_reserve_exact(cap).map_err(|_| AllocError)?;
    buf.resize(cap, (0, 0));
    Ok(Self {
      buf,
      head: 0,
      len: 0,
    })
  }

  #[inline]
  fn allocator(&self) -> &A {
    self.buf.allocator()
  }

  #[inline]
  fn capacity(&self) -> usize {
    self.buf.len()
  }

  #[inline]
  fn front(&self) -> Option<&Entry> {
    (self.len > 0).then(|| &self.buf[self.head])
  }

  #[inline]
  fn pop_front(&mut self) -> Option<Entry> {
    if self.len == 0 {
      return None;
    }
    let item = self.buf[self.head];
    self.head = (self.head + 1) & (self.buf.len() - 1);
    self.len -= 1;
    Some(item)
  }

  fn grow(&mut self) {
    let old_cap = self.buf.len();
    let new_cap = if old_cap == 0 {
      8
    } else {
      old_cap
        .checked_mul(2)
        .expect("sliding window capacity overflow")
    };
    debug_assert!(new_cap.is_power_of_two());
    self.buf.resize(new_cap, (0, 0));
    if old_cap > 0 && self.head > 0 {
      // Before resize the ring was full, so `buf[0..head]` is the wrapped tail following
      // `buf[head..old_cap]`. Moving that prefix to `old_cap..old_cap + head` linearizes all
      // active entries at `buf[head..head + len]`.
      self.buf.copy_within(0..self.head, old_cap);
    }
  }

  fn push_back(&mut self, value: Entry) {
    if self.len == self.buf.len() {
      self.grow();
    }
    let idx = (self.head + self.len) & (self.buf.len() - 1);
    self.buf[idx] = value;
    self.len += 1;
  }

  fn push_front(&mut self, value: Entry) {
    if self.len == self.buf.len() {
      self.grow();
    }
    self.head = self.head.wrapping_sub(1) & (self.buf.len() - 1);
    self.buf[self.head] = value;
    self.len += 1;
  }

  #[inline]
  fn clear(&mut self) {
    self.head = 0;
    self.len = 0;
  }

  #[inline]
  fn slices(&self) -> (&[Entry], &[Entry]) {
    if self.len == 0 {
      return (&[], &[]);
    }
    let cap = self.buf.len();
    let first_len = (cap - self.head).min(self.len);
    let first = &self.buf[self.head..self.head + first_len];
    let second = &self.buf[..self.len - first_len];
    (first, second)
  }

  #[inline]
  fn iter(&self) -> impl Iterator<Item = &Entry> {
    let (first, second) = self.slices();
    first.iter().chain(second.iter())
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> fmt::Debug for EntryRing<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_list().entries(self.iter()).finish()
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator + Clone> Clone for EntryRing<A> {
  fn clone(&self) -> Self {
    Self {
      buf: self.buf.clone(),
      head: self.head,
      len: self.len,
    }
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> PartialEq for EntryRing<A> {
  fn eq(&self, other: &Self) -> bool {
    self.len == other.len && self.iter().eq(other.iter())
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> Eq for EntryRing<A> {}

/// Deterministic sliding-window weight rate-limit tracker.
///
/// Never reads a system clock; callers supply monotonic or Unix millisecond timestamps (`now_ms`)
/// so unit tests and Sans-I/O protocol drivers remain deterministic across `no_std + alloc`,
/// `std`, and `wasm32`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
pub struct SlidingWindowBudget<A: Allocator = Global> {
  config: SlidingWindowConfig,
  entries: EntryRing<A>,
  used_weight: u32,
  blocked_until_ms: Option<u64>,
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> fmt::Debug for SlidingWindowBudget<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("SlidingWindowBudget")
      .field("config", &self.config)
      .field("entries", &self.entries)
      .field("used_weight", &self.used_weight)
      .field("blocked_until_ms", &self.blocked_until_ms)
      .finish()
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator + Clone> Clone for SlidingWindowBudget<A> {
  fn clone(&self) -> Self {
    Self {
      config: self.config,
      entries: self.entries.clone(),
      used_weight: self.used_weight,
      blocked_until_ms: self.blocked_until_ms,
    }
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> PartialEq for SlidingWindowBudget<A> {
  fn eq(&self, other: &Self) -> bool {
    self.config == other.config
      && self.used_weight == other.used_weight
      && self.blocked_until_ms == other.blocked_until_ms
      && self.entries == other.entries
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> Eq for SlidingWindowBudget<A> {}

#[cfg(any(feature = "std", feature = "alloc"))]
impl SlidingWindowBudget {
  /// Creates a new [`SlidingWindowBudget`] with `config`.
  #[inline]
  pub const fn new(config: SlidingWindowConfig) -> Self {
    Self {
      config,
      entries: EntryRing::new(),
      used_weight: 0,
      blocked_until_ms: None,
    }
  }

  /// Creates a new [`SlidingWindowBudget`] with `config` and pre-allocated ring capacity for at
  /// least `capacity` entries.
  ///
  /// Because every recorded entry weighs at least `1`, pre-allocating
  /// `config.max_weight() as usize` slots is enough forever (unless
  /// [`set_max_weight`](Self::set_max_weight) raises the limit), so callers that must not allocate
  /// later will never trigger ring growth.
  #[inline]
  pub fn with_capacity(config: SlidingWindowConfig, capacity: usize) -> Self {
    Self::with_capacity_in(config, capacity, Global)
  }
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl<A: Allocator> SlidingWindowBudget<A> {
  /// Creates an empty [`SlidingWindowBudget`] using `alloc` without allocating until entries are
  /// recorded.
  #[inline]
  pub fn new_in(config: SlidingWindowConfig, alloc: A) -> Self {
    Self {
      config,
      entries: EntryRing::new_in(alloc),
      used_weight: 0,
      blocked_until_ms: None,
    }
  }

  /// Creates a [`SlidingWindowBudget`] in `alloc` pre-allocated for at least `capacity` entries
  /// (rounded up to a power of two).
  ///
  /// Because every recorded entry weighs at least `1`, pre-allocating
  /// `config.max_weight() as usize` slots is enough forever (unless
  /// [`set_max_weight`](Self::set_max_weight) raises the limit), so callers that must not allocate
  /// later will never trigger ring growth.
  #[inline]
  pub fn with_capacity_in(config: SlidingWindowConfig, capacity: usize, alloc: A) -> Self {
    Self {
      config,
      entries: EntryRing::with_capacity_in(capacity, alloc),
      used_weight: 0,
      blocked_until_ms: None,
    }
  }

  /// Fallibly creates a [`SlidingWindowBudget`] in `alloc` pre-allocated for at least `capacity`
  /// entries.
  ///
  /// Because every recorded entry weighs at least `1`, pre-allocating
  /// `config.max_weight() as usize` slots is enough forever (unless
  /// [`set_max_weight`](Self::set_max_weight) raises the limit), so callers that must not allocate
  /// later will never trigger ring growth.
  ///
  /// # Errors
  ///
  /// Returns [`AllocError`] if `capacity` overflows power-of-two sizing or `alloc` refuses the
  /// reservation.
  #[inline]
  pub fn try_with_capacity_in(
    config: SlidingWindowConfig,
    capacity: usize,
    alloc: A,
  ) -> Result<Self, AllocError> {
    Ok(Self {
      config,
      entries: EntryRing::try_with_capacity_in(capacity, alloc)?,
      used_weight: 0,
      blocked_until_ms: None,
    })
  }

  /// Returns a shared reference to the underlying allocator.
  #[inline]
  pub fn allocator(&self) -> &A {
    self.entries.allocator()
  }

  /// Returns the current ring-buffer slot capacity allocated for tracked entries.
  #[inline]
  pub fn capacity(&self) -> usize {
    self.entries.capacity()
  }

  /// Returns the active [`SlidingWindowConfig`].
  #[inline]
  pub const fn config(&self) -> SlidingWindowConfig {
    self.config
  }

  /// Updates the configured maximum window weight (for example, when a venue reports a higher
  /// dynamic `x-ratelimit-limit` tier).
  #[inline]
  pub const fn set_max_weight(&mut self, max_weight: u32) {
    self.config = SlidingWindowConfig::new(max_weight, self.config.window_ms());
  }

  /// Returns the active cooldown deadline in milliseconds, if any.
  #[inline]
  pub const fn blocked_until_ms(&self) -> Option<u64> {
    self.blocked_until_ms
  }

  /// Evicts expired entries and clears any expired cooldown relative to `now_ms`.
  pub fn prune(&mut self, now_ms: u64) {
    let window = self.config.window_ms();
    while let Some(&(ts, weight)) = self.entries.front() {
      if now_ms.saturating_sub(ts) >= window {
        self.entries.pop_front();
        self.used_weight = self.used_weight.saturating_sub(weight);
      } else {
        break;
      }
    }
    if let Some(until) = self.blocked_until_ms
      && now_ms >= until
    {
      self.blocked_until_ms = None;
    }
  }

  /// Returns the currently consumed weight within the active window at `now_ms`.
  #[inline]
  pub fn used(&mut self, now_ms: u64) -> u32 {
    self.prune(now_ms);
    self.used_weight
  }

  /// Returns the remaining available weight at `now_ms` (`0` while under an explicit cooldown).
  #[inline]
  pub fn remaining(&mut self, now_ms: u64) -> u32 {
    self.prune(now_ms);
    if self.blocked_until_ms.is_some() {
      return 0;
    }
    self.config.max_weight().saturating_sub(self.used_weight)
  }

  /// Returns `true` if a request with `weight` can proceed immediately at `now_ms`.
  #[inline]
  pub fn can_acquire(&mut self, now_ms: u64, weight: u32) -> bool {
    self.retry_after(now_ms, weight).is_none()
  }

  /// Returns `None` if `weight` is immediately available at `now_ms`, or `Some(wait)` indicating
  /// how long to wait before enough weight becomes available.
  pub fn retry_after(&mut self, now_ms: u64, weight: u32) -> Option<Duration> {
    self.prune(now_ms);
    let mut required_wait_ms = 0_u64;
    if let Some(until) = self.blocked_until_ms
      && until > now_ms
    {
      required_wait_ms = until - now_ms;
    }

    let max = self.config.max_weight();
    if weight == 0 {
      return (required_wait_ms > 0).then(|| Duration::from_millis(required_wait_ms));
    }
    if weight > max {
      let wait = required_wait_ms.max(self.config.window_ms());
      return Some(Duration::from_millis(wait));
    }
    if self.used_weight.saturating_add(weight) <= max {
      return (required_wait_ms > 0).then(|| Duration::from_millis(required_wait_ms));
    }

    let deficit = self.used_weight.saturating_add(weight).saturating_sub(max);
    let mut freed = 0_u32;
    let window = self.config.window_ms();
    for &(ts, entry_weight) in self.entries.iter() {
      freed = freed.saturating_add(entry_weight);
      if freed >= deficit {
        let expires_at = ts.saturating_add(window);
        let wait = expires_at.saturating_sub(now_ms);
        required_wait_ms = required_wait_ms.max(wait);
        break;
      }
    }
    Some(Duration::from_millis(required_wait_ms.max(1)))
  }

  /// Attempts to acquire `weight` units at `now_ms`, recording usage on success or returning the
  /// required wait [`Duration`] on exhaustion.
  pub fn try_acquire(&mut self, now_ms: u64, weight: u32) -> Result<(), Duration> {
    if let Some(wait) = self.retry_after(now_ms, weight) {
      return Err(wait);
    }
    if weight > 0 {
      self.entries.push_back((now_ms, weight));
      self.used_weight = self.used_weight.saturating_add(weight);
    }
    Ok(())
  }

  /// Installs or extends an explicit cooldown deadline (for example from a `429 Retry-After`
  /// response).
  #[inline]
  pub fn block_until_ms(&mut self, deadline_ms: u64) {
    self.blocked_until_ms = Some(
      self
        .blocked_until_ms
        .map_or(deadline_ms, |existing| existing.max(deadline_ms)),
    );
  }

  /// Installs or extends a cooldown for `retry_after_secs` seconds starting at `now_ms`.
  #[inline]
  pub fn block_for_secs(&mut self, now_ms: u64, retry_after_secs: u64) {
    let until = now_ms.saturating_add(retry_after_secs.saturating_mul(1_000));
    self.block_until_ms(until);
  }

  /// Reconciles local usage upward when authoritative server headers report fewer remaining
  /// weight units than the local tracker expects.
  pub fn reconcile_server_remaining(
    &mut self,
    now_ms: u64,
    server_remaining: u32,
    reset_epoch_ms: Option<u64>,
  ) {
    self.prune(now_ms);
    let max = self.config.max_weight();
    let server_used = max.saturating_sub(server_remaining);
    if server_used > self.used_weight {
      let delta = server_used - self.used_weight;
      let synthetic_ts = reset_epoch_ms
        .and_then(|reset_ms| reset_ms.checked_sub(self.config.window_ms()))
        .unwrap_or(now_ms)
        .min(now_ms);
      if let Some(&(front_ts, _)) = self.entries.front()
        && synthetic_ts < front_ts
      {
        self.entries.push_front((synthetic_ts, delta));
      } else {
        self.entries.push_back((synthetic_ts, delta));
      }
      self.used_weight = self.used_weight.saturating_add(delta);
    }
  }

  /// Clears all recorded usage entries and any active cooldown.
  pub fn clear(&mut self) {
    self.entries.clear();
    self.used_weight = 0;
    self.blocked_until_ms = None;
  }
}

#[cfg(all(test, any(feature = "std", feature = "alloc")))]
mod ring_tests {
  use std::{alloc::Global, collections::VecDeque};

  use super::EntryRing;

  #[test]
  fn entry_ring_matches_vec_deque_under_random_operations() {
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next_u64 = || {
      seed ^= seed << 13;
      seed ^= seed >> 7;
      seed ^= seed << 17;
      seed
    };

    for init_cap in [0_usize, 1, 8] {
      let mut ring = EntryRing::with_capacity_in(init_cap, Global);
      let mut deque = VecDeque::with_capacity(init_cap);

      for step in 0..4_000_u64 {
        let op = next_u64() % 100;
        let entry = (
          step.wrapping_mul(17) ^ (next_u64() & 0xffff),
          (step as u32) + 1,
        );
        match op {
          0..=39 => {
            ring.push_back(entry);
            deque.push_back(entry);
          }
          40..=64 => {
            ring.push_front(entry);
            deque.push_front(entry);
          }
          65..=97 => {
            assert_eq!(ring.pop_front(), deque.pop_front());
          }
          _ => {
            ring.clear();
            deque.clear();
          }
        }

        assert_eq!(ring.len, deque.len());
        assert_eq!(ring.len == 0, deque.is_empty());
        assert_eq!(ring.front(), deque.front());
        let (first, second) = ring.slices();
        assert_eq!(first.len() + second.len(), deque.len());
        assert!(first.iter().chain(second.iter()).eq(deque.iter()));
        assert!(ring.iter().eq(deque.iter()));
      }
    }
  }
}
