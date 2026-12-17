//! Deterministic, clock-free sliding-window weight rate-limit budget.

use core::time::Duration;
#[cfg(any(feature = "std", feature = "alloc"))]
use std::collections::VecDeque;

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

/// Deterministic sliding-window weight rate-limit tracker.
///
/// Never reads a system clock; callers supply monotonic or Unix millisecond timestamps (`now_ms`)
/// so unit tests and Sans-I/O protocol drivers remain deterministic across `no_std + alloc`,
/// `std`, and `wasm32`.
#[cfg(any(feature = "std", feature = "alloc"))]
#[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "alloc"))))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlidingWindowBudget {
  config: SlidingWindowConfig,
  entries: VecDeque<(u64, u32)>,
  used_weight: u32,
  blocked_until_ms: Option<u64>,
}

#[cfg(any(feature = "std", feature = "alloc"))]
impl SlidingWindowBudget {
  /// Creates a new [`SlidingWindowBudget`] with `config`.
  #[inline]
  pub const fn new(config: SlidingWindowConfig) -> Self {
    Self {
      config,
      entries: VecDeque::new(),
      used_weight: 0,
      blocked_until_ms: None,
    }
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
    for &(ts, entry_weight) in &self.entries {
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
