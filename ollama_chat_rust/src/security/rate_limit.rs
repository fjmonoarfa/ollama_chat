use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const MAX_TRACKED_KEYS: usize = 2048;

#[derive(Debug)]
struct Inner {
    hits: HashMap<(String, String), (VecDeque<Instant>, Instant)>,
    active_streams: HashMap<String, usize>,
}

#[derive(Debug, Clone)]
pub struct SlidingWindowLimiter {
    inner: Arc<Mutex<Inner>>,
}

impl Default for SlidingWindowLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl SlidingWindowLimiter {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                hits: HashMap::new(),
                active_streams: HashMap::new(),
            })),
        }
    }

    pub fn check(
        &self,
        client_key: &str,
        bucket: &str,
        max_requests: usize,
        window_seconds: u64,
    ) -> Result<(), u64> {
        if max_requests == 0 {
            return Err(window_seconds.max(1));
        }
        let now = Instant::now();
        let window = Duration::from_secs(window_seconds);
        let key = (client_key.to_string(), bucket.to_string());

        let mut guard = self.inner.lock().expect("rate limiter mutex poisoned");
        Self::prune_if_needed(&mut guard.hits, now, window);

        let entry = guard
            .hits
            .entry(key)
            .or_insert_with(|| (VecDeque::new(), now));
        entry.1 = now;

        while let Some(&front) = entry.0.front() {
            if now.duration_since(front) >= window {
                entry.0.pop_front();
            } else {
                break;
            }
        }

        if entry.0.len() >= max_requests {
            let oldest = entry.0.front().copied().unwrap_or(now);
            let remaining = window.saturating_sub(now.duration_since(oldest));
            return Err(remaining.as_secs().max(1));
        }

        entry.0.push_back(now);
        Ok(())
    }

    pub fn try_acquire_stream(
        &self,
        client_key: &str,
        max_concurrent: usize,
    ) -> Option<StreamSlotGuard> {
        if max_concurrent == 0 {
            return None;
        }
        let mut guard = self.inner.lock().expect("rate limiter mutex poisoned");
        let current = guard.active_streams.get(client_key).copied().unwrap_or(0);
        if current >= max_concurrent {
            return None;
        }
        guard.active_streams.insert(client_key.to_string(), current + 1);
        Some(StreamSlotGuard {
            limiter: self.clone(),
            client_key: client_key.to_string(),
        })
    }

    fn release_stream(&self, client_key: &str) {
        let mut guard = self.inner.lock().expect("rate limiter mutex poisoned");
        if let Some(count) = guard.active_streams.get_mut(client_key) {
            if *count <= 1 {
                guard.active_streams.remove(client_key);
            } else {
                *count -= 1;
            }
        }
    }

    fn prune_if_needed(
        hits: &mut HashMap<(String, String), (VecDeque<Instant>, Instant)>,
        now: Instant,
        window: Duration,
    ) {
        if hits.len() < MAX_TRACKED_KEYS {
            return;
        }
        hits.retain(|_, (q, _)| q.back().is_some_and(|&t| now.duration_since(t) < window));
        while hits.len() >= MAX_TRACKED_KEYS {
            if let Some(oldest_key) = hits
                .iter()
                .min_by_key(|(_, (_, last_used))| *last_used)
                .map(|(k, _)| k.clone())
            {
                hits.remove(&oldest_key);
            } else {
                break;
            }
        }
    }
}

/// RAII guard guaranteeing concurrent stream slot release even on early return, panic, or disconnect.
#[derive(Debug)]
pub struct StreamSlotGuard {
    limiter: SlidingWindowLimiter,
    client_key: String,
}

impl Drop for StreamSlotGuard {
    fn drop(&mut self) {
        self.limiter.release_stream(&self.client_key);
    }
}
