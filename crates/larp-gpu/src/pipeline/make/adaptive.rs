//! Predict related PSOs from this installation's draw history. The title
//! supplies the combinations, so no shader list or game build is assumed.
use super::*;

#[derive(Clone, Copy, Default)]
struct Stages {
    geometry: Option<u64>,
    pixel: Option<u64>,
}

impl Stages {
    fn from<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>) -> Self {
        let mut stages = Self::default();
        for (stage, hash) in shaders {
            let id = u64::from_str_radix(hash, 16).ok();
            match stage {
                "mesh" | "vertex" => stages.geometry = id,
                "pixel" => stages.pixel = id,
                _ => {}
            }
        }
        stages
    }

    fn of(p: &Pending) -> Self {
        Self::from(p.shaders.iter().map(|s| (s.stage, s.hash.as_str())))
    }

    fn ids(self) -> impl Iterator<Item = u64> {
        self.pixel.into_iter().chain(self.geometry)
    }
}

// Fraction of each stage's variants actually seen. Discount tiny samples
// and ubiquitous shaders with thousands of undrawn permutations.
#[derive(Default)]
struct History(HashMap<u64, (u32, u32)>);

impl History {
    fn add(&mut self, stages: Stages, drawn: bool) {
        for id in stages.ids() {
            let (hits, total) = self.0.entry(id).or_default();
            *total += 1;
            *hits += u32::from(drawn);
        }
    }

    fn score(&self, stages: Stages) -> u32 {
        stages
            .ids()
            .map(|id| {
                let (hits, total) = self.0[&id];
                (65536 * u64::from(hits) / (4 + u64::from(total))) as u32
            })
            .sum()
    }
}

struct Plan {
    // Variants of newly encountered materials take precedence in play.
    siblings: HashMap<u64, Vec<Arc<Pending>>>,
    recent: VecDeque<Arc<Pending>>,
    ranked: VecDeque<Arc<Pending>>,
    remaining: usize,
}

static PLAN: OnceLock<Mutex<Plan>> = OnceLock::new();
static FIRST_DRAWS: Mutex<Vec<Arc<Pending>>> = Mutex::new(Vec::new());
static SMOOTH: AtomicUsize = AtomicUsize::new(0);
static PERMIT: AtomicBool = AtomicBool::new(false);

fn headroom() -> bool {
    avail_memory_headroom()
        .is_some_and(|(commit, phys)| commit.min(phys) >= PRELOAD_UNSEEN_FLOOR_BYTES)
}

pub(super) fn eligible(p: &Pending) -> bool {
    p.asked.load(Ordering::Relaxed) == u64::MAX
        && p.queue_state.load(Ordering::Relaxed) == NOT_QUEUED
        && !p.warmed.load(Ordering::Relaxed)
        && p.made.get().is_none()
        && super::super::skipped_shader(&p.shaders).is_none()
}

// Run once while the game is already waiting on the loading barrier.
// Never scan the shared map on a draw thread or during play.
pub(super) fn prepare() -> usize {
    if !larp_core::host::on_macos()
        || !lazy_pipelines()
        || PLAN.get().is_some()
        || preload_no_depth_mode() == PreloadNoDepthMode::Off
        || std::env::var("LARP_MACOS_PREWARM")
            .is_ok_and(|s| matches!(s.trim(), "0" | "off" | "false"))
    {
        return 0;
    }
    let all: Vec<_> = {
        let shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        let Some(map) = shared.as_ref() else { return 0 };
        map.values()
            .filter(|p| p.base.is_none() && !p.computes())
            .cloned()
            .collect()
    };
    let mut history = History::default();
    let mut unseen = Vec::new();
    for p in all {
        let stages = Stages::of(&p);
        let drawn = prior_draws().contains(p.key()) || p.asked.load(Ordering::Relaxed) != u64::MAX;
        history.add(stages, drawn);
        if !drawn && p.preload_tier() != TIER_DRAWN && eligible(&p) {
            unseen.push((stages, p));
        }
    }
    let slots = WORKERS.load(Ordering::Relaxed).min(24) as usize;
    let mut plan = Plan {
        siblings: HashMap::new(),
        recent: VecDeque::new(),
        ranked: VecDeque::new(),
        remaining: slots * 64,
    };
    let mut ranked = Vec::new();
    for (stages, p) in unseen {
        for id in stages.ids() {
            if history.0[&id].1 <= 64 {
                plan.siblings.entry(id).or_default().push(p.clone());
            }
        }
        let score = history.score(stages);
        if score > 0 {
            ranked.push((score, p));
        }
    }
    ranked.sort_unstable_by(|(sa, a), (sb, b)| sb.cmp(sa).then_with(|| a.key().cmp(b.key())));
    let mut count = 0;
    let mut loading = true;
    for (_, p) in ranked.into_iter().take(slots * (24 + 64)) {
        if loading && count % 16 == 0 {
            loading = headroom();
        }
        if loading && count < slots * 24 {
            p.mark_preload_drawn();
            queue(&p);
            count += 1;
        } else {
            plan.ranked.push_back(p);
        }
    }
    let _ = PLAN.set(Mutex::new(plan));
    count
}

pub(super) fn first_draw(p: &Arc<Pending>) {
    // Only called on the first bind, never block a draw for a prediction.
    if PLAN.get().is_some()
        && p.base.is_none()
        && let Ok(mut draws) = FIRST_DRAWS.try_lock()
        && draws.len() < 512
    {
        draws.push(p.clone());
    }
}

// Target is 30 real frames/s. Allow small pacing jitter, revoke immediately
// on a slow frame, and require a fresh stretch of smooth frames to restart.
fn smooth_frames(previous: usize, us: u32, stalled: bool) -> usize {
    if stalled || us > 36_000 {
        0
    } else {
        previous.saturating_add(1)
    }
}

pub(crate) fn observe_frame(us: u32, stalled: bool) {
    if PLAN.get().is_none() {
        return;
    }
    let n = smooth_frames(SMOOTH.load(Ordering::Relaxed), us, stalled);
    SMOOTH.store(n, Ordering::Relaxed);
    if n == 0 || (n >= 60 && n.is_multiple_of(15)) {
        PERMIT.store(n != 0, Ordering::Release);
    }
}

// Called by the existing progress thread every 250 ms. No backlog of
// permits, no second compiler pool, and never a synchronous draw-thread job.
pub(super) fn idle_tick() {
    if !PERMIT.swap(false, Ordering::AcqRel)
        || bulk_building()
        || waiting() != 0
        || IN_WAIT.load(Ordering::Relaxed) != 0
        || WORKERS.load(Ordering::Relaxed) == 0
        || !headroom()
    {
        return;
    }
    let Some(plan) = PLAN.get() else { return };
    let mut plan = plan.lock().unwrap_or_else(|e| e.into_inner());
    if plan.remaining == 0 {
        return;
    }
    let draws = std::mem::take(&mut *FIRST_DRAWS.lock().unwrap_or_else(|e| e.into_inner()));
    for p in draws {
        for id in Stages::of(&p).ids() {
            if let Some(group) = plan.siblings.remove(&id) {
                plan.recent.extend(group.into_iter().take(8));
            }
        }
    }
    while let Some(p) = plan.recent.pop_front().or_else(|| plan.ranked.pop_front()) {
        if eligible(&p) {
            if waiting() != 0 || SMOOTH.load(Ordering::Relaxed) < 60 {
                plan.recent.push_front(p);
                break;
            }
            p.mark_preload_drawn();
            queue(&p);
            plan.remaining -= 1;
            tracing::debug!(key = %p.key(), remaining = plan.remaining, "pipelines: idle preload");
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_history_favors_specific_materials() {
        let a = Stages {
            geometry: Some(1),
            pixel: Some(2),
        };
        let b = Stages {
            geometry: Some(1),
            pixel: Some(3),
        };
        let c = Stages {
            geometry: Some(4),
            pixel: Some(5),
        };
        let mut history = History::default();
        history.add(a, true);
        history.add(a, false);
        for _ in 0..50 {
            history.add(b, false);
        }
        history.add(c, false);
        assert!(history.score(a) > history.score(b));
        assert!(history.score(b) > 0);
        assert_eq!(history.score(c), 0);
        history.add(c, true);
        assert!(history.score(c) > history.score(b));
    }

    #[test]
    fn late_frame_or_pipeline_wait_revokes_spare_time() {
        let n = (0..60).fold(0, |n, _| smooth_frames(n, 33333, false));
        assert_eq!(n, 60);
        assert_eq!(smooth_frames(n, 40000, false), 0);
        assert_eq!(smooth_frames(n, 29000, true), 0);
        assert_eq!(smooth_frames(0, 33333, false), 1);
    }

    #[test]
    #[ignore = "requires a local pipeline cache and a prefix length for the draw history"]
    fn replay() {
        use super::super::super::{blobs, created};
        let dir = std::path::PathBuf::from(std::env::var_os("VODKA_REPLAY_DIR").unwrap());
        let prefix: usize = std::env::var("VODKA_REPLAY_PREFIX")
            .unwrap()
            .parse()
            .unwrap();
        let text = std::fs::read_to_string(dir.join("drawn-pipelines.txt")).unwrap();
        let known: HashSet<_> = text.lines().take(prefix).collect();
        let next: HashSet<_> = text.lines().skip(prefix).collect();
        blobs::use_pipeline_cache(dir);
        let mut history = History::default();
        let mut unseen = Vec::new();
        for rec in created::list() {
            let key = rec.key();
            let stages = Stages::from(
                rec.shaders
                    .iter()
                    .map(|(stage, hash)| (*stage, hash.as_str())),
            );
            let drawn = known.contains(key.as_str());
            history.add(stages, drawn);
            if !drawn {
                unseen.push((stages, key));
            }
        }
        let mut scores: Vec<_> = unseen
            .into_iter()
            .map(|(s, k)| (history.score(s), k))
            .filter(|(score, _)| *score > 0)
            .collect();
        scores.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let limit = worker_count().1 * 24;
        let hits = scores
            .iter()
            .take(limit)
            .filter(|(_, k)| next.contains(k.as_str()))
            .count();
        println!(
            "known={} later={} ranked={} budget={limit} hits={hits}",
            known.len(),
            next.len(),
            scores.len()
        );
        assert!(hits > 0);
    }
}
