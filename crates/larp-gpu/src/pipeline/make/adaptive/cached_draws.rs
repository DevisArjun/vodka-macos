//! Some materials arrive only when the player enters an area. Their exact
//! previous draws can exist on disk even when neither shader is live yet.
use super::*;
use crate::pipeline::created;
use std::sync::mpsc::{Receiver, sync_channel};

pub(super) fn start(workers: usize) -> Option<Receiver<Vec<Pending>>> {
    if workers == 0 || std::env::var("LARP_MACOS_CACHED_DRAWS").as_deref() != Ok("1") {
        return None;
    }
    let missing: HashSet<_> = {
        let shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        let map = shared.as_ref()?;
        prior_draws()
            .iter()
            .filter(|k| !map.contains_key(*k))
            .cloned()
            .collect()
    };
    if missing.is_empty() {
        return None;
    }
    let (tx, rx) = sync_channel(1);
    std::thread::Builder::new()
        .name("larp-draw-reader".into())
        .spawn(move || {
            use windows::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
            };
            // SAFETY: lower only this reader's priority.
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            let began = Instant::now();
            let stop = || {
                began.elapsed() >= Duration::from_secs(3)
                    || LOADING_TAIL.get().is_some()
                    || crate::rt::MAC_DXR_STARTED.load(Ordering::Relaxed)
            };
            let draws = recover(missing, workers.min(24) * 8, stop);
            if !stop() {
                let _ = tx.send(draws);
            }
        })
        .ok()?;
    Some(rx)
}

fn recover(mut missing: HashSet<String>, limit: usize, stop: impl Fn() -> bool) -> Vec<Pending> {
    let mut records = VecDeque::new();
    let mut states = created::ReplayStates::default();
    // The append-only creation log ends with the later streaming batches.
    // Keep its newest matches, independent of hash map iteration order.
    created::visit(|record| {
        if stop() {
            return false;
        }
        if !matches!(record.shaders.as_slice(), [("mesh", _), ("pixel", _)]) {
            return true;
        }
        let key = states.key(&record);
        if missing.contains(&key)
            && let Some(state) = record.graphics()
            && state.targets.NumRenderTargets == 6
            && state.is_depth_tested_geometry()
        {
            missing.remove(&key);
            records.push_front((key, state, record.shaders));
            records.truncate(limit);
        }
        !missing.is_empty()
    });
    drop(states);
    let wanted = records
        .iter()
        .flat_map(|(_, _, pair)| pair.iter().map(|(_, id)| id.clone()))
        .collect();
    let mut stored = created::selected_containers_until(&wanted, &stop);
    let mut draws = Vec::new();
    for (key, state, pair) in records {
        if stop() {
            break;
        }
        if !pair.iter().all(|(_, id)| stored.contains_key(id)) {
            continue;
        }
        let shaders: Vec<_> = pair
            .into_iter()
            .map(|(stage, id)| stored.get_mut(&id).unwrap().resolve(stage))
            .collect();
        if shaders[0].stage != "mesh" || shaders[1].stage != "pixel" {
            continue;
        }
        let p = Pending::new(shaders, Some(state));
        if p.key() == key && eligible(&p) {
            draws.push(p);
        }
    }
    draws
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs a pre-launch pipeline cache and recorded stall keys"]
    fn replay_cached_draws() {
        let dir = std::path::PathBuf::from(std::env::var_os("VODKA_REPLAY_DIR").unwrap());
        crate::pipeline::blobs::use_pipeline_cache(dir);
        let history = created::drawn();
        let stalls = std::env::var("VODKA_REPLAY_STALLS").unwrap();
        let expected = std::env::var("VODKA_REPLAY_EXPECT").unwrap();
        let mut missing = HashSet::new();
        for k in stalls.split(',') {
            if history.contains(k) {
                missing.insert(k.to_owned());
            }
        }
        assert!(!missing.is_empty());
        let start = Instant::now();
        let draws = recover(missing.clone(), 128, || false);
        let keys: HashSet<_> = draws.iter().map(Pending::key).collect();
        println!(
            "known={} recovered={keys:?} ms={}",
            missing.len(),
            start.elapsed().as_millis()
        );
        assert_eq!(keys, expected.split(',').collect());
        assert_eq!(keys.len(), draws.len());
        assert!(recover(missing, 128, || true).is_empty());
    }
}
