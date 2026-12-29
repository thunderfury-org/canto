use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use tokio::sync::broadcast;

use crate::time::now_rfc3339;

pub const DEFAULT_LOG_CAPACITY: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogSource {
    Canto,
    SingBox,
}

impl LogSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Canto => "canto",
            Self::SingBox => "sing_box",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "canto" => Some(Self::Canto),
            "sing_box" => Some(Self::SingBox),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub seq: u64,
    pub timestamp: String,
    pub source: LogSource,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogFilter {
    pub source: Option<LogSource>,
    pub level: Option<String>,
    pub limit: Option<usize>,
}

impl LogFilter {
    pub fn matches(&self, entry: &LogEntry) -> bool {
        if let Some(source) = self.source
            && entry.source != source
        {
            return false;
        }
        if let Some(ref level) = self.level {
            let trimmed = level.trim();
            if !trimmed.is_empty() && !entry.level.eq_ignore_ascii_case(trimmed) {
                return false;
            }
        }
        true
    }
}

struct LogBufferInner {
    capacity: usize,
    next_seq: u64,
    entries: VecDeque<LogEntry>,
}

pub struct LogRingBuffer {
    inner: Mutex<LogBufferInner>,
    tx: broadcast::Sender<LogEntry>,
}

impl Default for LogRingBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_LOG_CAPACITY)
    }
}

impl LogRingBuffer {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        let (tx, _) = broadcast::channel(cap.max(64));
        Self {
            inner: Mutex::new(LogBufferInner {
                capacity: cap,
                next_seq: 1,
                entries: VecDeque::with_capacity(cap),
            }),
            tx,
        }
    }

    pub fn capacity(&self) -> usize {
        lock_unpoisoned(&self.inner).capacity
    }

    pub fn push(
        &self,
        source: LogSource,
        level: impl Into<String>,
        message: impl Into<String>,
    ) -> LogEntry {
        let mut inner = lock_unpoisoned(&self.inner);
        let seq = inner.next_seq;
        inner.next_seq = inner.next_seq.saturating_add(1);
        let entry = LogEntry {
            seq,
            timestamp: now_rfc3339(),
            source,
            level: level.into().to_ascii_lowercase(),
            message: message.into(),
        };
        if inner.entries.len() == inner.capacity {
            inner.entries.pop_front();
        }
        inner.entries.push_back(entry.clone());
        // Send while holding the lock so `subscribe_filtered` never observes a gap
        // or duplicate across the replay-to-live handoff.
        let _ = self.tx.send(entry.clone());
        entry
    }

    pub fn snapshot(&self, filter: &LogFilter) -> Vec<LogEntry> {
        let inner = lock_unpoisoned(&self.inner);
        collect_filtered(&inner.entries, filter)
    }

    pub fn subscribe(&self) -> (Vec<LogEntry>, u64, broadcast::Receiver<LogEntry>) {
        self.subscribe_filtered(&LogFilter::default())
    }

    pub fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }

    pub fn subscribe_filtered(
        &self,
        filter: &LogFilter,
    ) -> (Vec<LogEntry>, u64, broadcast::Receiver<LogEntry>) {
        let inner = lock_unpoisoned(&self.inner);
        let rx = self.tx.subscribe();
        let last_seq = inner.entries.back().map(|e| e.seq).unwrap_or(0);
        let replay = collect_filtered(&inner.entries, filter);
        (replay, last_seq, rx)
    }
}

fn collect_filtered(entries: &VecDeque<LogEntry>, filter: &LogFilter) -> Vec<LogEntry> {
    let mut matched: Vec<LogEntry> = entries
        .iter()
        .filter(|entry| filter.matches(entry))
        .cloned()
        .collect();
    if let Some(limit) = filter.limit
        && matched.len() > limit
    {
        let start = matched.len() - limit;
        matched.drain(..start);
    }
    matched
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_log_ring_buffer_capacity_monotonic_seq_and_filters() {
        let buf = LogRingBuffer::new(3);
        let e1 = buf.push(LogSource::Canto, "info", "boot 1");
        let e2 = buf.push(LogSource::SingBox, "warn", "stderr 2");
        let e3 = buf.push(LogSource::SingBox, "info", "stdout 3");
        let e4 = buf.push(LogSource::Canto, "error", "boom 4");

        assert_eq!((e1.seq, e2.seq, e3.seq, e4.seq), (1, 2, 3, 4));
        assert!(e4.timestamp.ends_with('Z') && e4.timestamp.contains('T'));

        let all = buf.snapshot(&LogFilter::default());
        assert_eq!(all.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![2, 3, 4]);

        let by_source = buf.snapshot(&LogFilter {
            source: Some(LogSource::SingBox),
            ..Default::default()
        });
        assert_eq!(
            by_source.iter().map(|e| e.seq).collect::<Vec<_>>(),
            vec![2, 3]
        );

        let by_level = buf.snapshot(&LogFilter {
            level: Some("WARN".to_string()),
            ..Default::default()
        });
        assert_eq!(by_level.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![2]);

        let limited = buf.snapshot(&LogFilter {
            limit: Some(2),
            ..Default::default()
        });
        assert_eq!(
            limited.iter().map(|e| e.seq).collect::<Vec<_>>(),
            vec![3, 4]
        );

        let json = serde_json::to_value(&e2).unwrap();
        assert_eq!(json["source"], "sing_box");
        assert_eq!(json["seq"], 2);
        assert_eq!(json["level"], "warn");
        assert_eq!(json["message"], "stderr 2");
        assert!(json["timestamp"].is_string());
    }

    #[test]
    fn test_log_ring_buffer_default_capacity_is_500() {
        let buf = LogRingBuffer::default();
        assert_eq!(buf.capacity(), 500);
        for i in 0..550 {
            buf.push(LogSource::Canto, "info", format!("line {i}"));
        }
        let all = buf.snapshot(&LogFilter::default());
        assert_eq!(all.len(), 500);
        assert_eq!(all.first().unwrap().seq, 51);
        assert_eq!(all.last().unwrap().seq, 550);
    }

    #[test]
    fn test_log_ring_buffer_subscribe_replay_to_live_no_gap_or_dup() {
        let buf = LogRingBuffer::new(10);
        buf.push(LogSource::Canto, "info", "before 1");
        buf.push(LogSource::SingBox, "warn", "before 2");

        let filter = LogFilter {
            source: Some(LogSource::Canto),
            ..Default::default()
        };
        let (replay, last_seq, mut rx) = buf.subscribe_filtered(&filter);
        assert_eq!(replay.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1]);
        assert_eq!(last_seq, 2);

        let e3 = buf.push(LogSource::SingBox, "info", "after 3");
        let e4 = buf.push(LogSource::Canto, "info", "after 4");

        let mut live = Vec::new();
        while let Ok(entry) = rx.try_recv() {
            if entry.seq > last_seq && filter.matches(&entry) {
                live.push(entry.seq);
            }
        }
        assert_eq!(e3.seq, 3);
        assert_eq!(e4.seq, 4);
        assert_eq!(live, vec![4]);
    }
}
