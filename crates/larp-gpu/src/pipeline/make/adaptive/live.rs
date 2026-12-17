//! A short, explicit request from the macOS play launcher. Only the
//! progress thread touches the file or owns this budget.
use std::path::PathBuf;
use std::time::{Duration, Instant};

const BATCH: usize = 16;
const WINDOW: Duration = Duration::from_secs(30);

pub(in crate::pipeline::make) struct Request {
    path: PathBuf,
    next: Instant,
    until: Instant,
    queued: usize,
}

impl Request {
    pub(in crate::pipeline::make) fn new(path: PathBuf, now: Instant) -> Self {
        Self { path, next: now, until: now, queued: 0 }
    }

    pub(super) fn poll(&mut self, now: Instant) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + Duration::from_secs(1);
        if self.path.is_file() && std::fs::remove_file(&self.path).is_ok() {
            self.until = now + WINDOW;
            self.queued = 0;
            tracing::info!("pipelines: live prewarm requested");
        }
        self.queued < BATCH && now < self.until
    }

    pub(super) fn admitted(&mut self) {
        self.queued += 1;
        tracing::info!(queued = self.queued, "pipelines: live prewarm queued");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_one_shot_spaced_bounded_and_expire() {
        let now = Instant::now();
        let path = std::env::temp_dir().join(format!("vodka-warm-{}-test", std::process::id()));
        let mut request = Request::new(path.clone(), now);
        assert!(!request.poll(now));
        std::fs::File::create_new(&path).unwrap();
        for second in 1..=BATCH as u64 {
            let tick = now + Duration::from_secs(second);
            assert!(request.poll(tick));
            assert!(!path.exists());
            request.admitted();
            assert!(!request.poll(tick + Duration::from_millis(999)));
        }
        assert!(!request.poll(now + Duration::from_secs(17)));
        std::fs::File::create_new(&path).unwrap();
        assert!(request.poll(now + Duration::from_secs(18)));
        assert!(!request.poll(now + Duration::from_secs(18) + WINDOW));
    }
}
