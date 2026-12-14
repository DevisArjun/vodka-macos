//! Native Apple GameController input for Switch Pro pads missing from Wine.
//! One file per launch, produced by tools/macos/switch-pad.m.
use super::{KeyState, PadState, Rumbler, Source};
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::time::{Duration, Instant};

const SIZE: usize = 40;
const TIMEOUT: Duration = Duration::from_millis(500);

fn decode(b: &[u8; SIZE]) -> Option<(u32, Option<PadState>)> {
    let word = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    let seq = word(0);
    if seq != word(36) || word(4) > 1 || word(8) & !0x3fff != 0 {
        return None;
    }
    if word(4) == 0 {
        return Some((seq, None));
    }
    let axis = |i, low| {
        let v = f32::from_bits(word(i));
        (low..=1.0).contains(&v).then_some(v)
    };
    Some((
        seq,
        Some(PadState {
            buttons: word(8),
            left_trigger: axis(12, 0.0)?,
            right_trigger: axis(16, 0.0)?,
            left_x: axis(20, -1.0)?,
            left_y: axis(24, -1.0)?,
            right_x: axis(28, -1.0)?,
            right_y: axis(32, -1.0)?,
        }),
    ))
}

#[derive(Default)]
struct Reading {
    last: Option<(u32, Instant)>,
    pad: Option<PadState>,
}

impl Reading {
    fn update(&mut self, bytes: Option<&[u8; SIZE]>, now: Instant) -> Option<PadState> {
        if let Some((seq, pad)) = bytes.and_then(decode)
            && self.last.is_none_or(|(previous, _)| previous != seq)
        {
            self.last = Some((seq, now));
            self.pad = pad;
        }
        if self
            .last
            .is_some_and(|(_, at)| now.duration_since(at) >= TIMEOUT)
        {
            self.pad = None;
        }
        self.pad
    }
}

struct Bridge {
    file: File,
    host: Box<dyn Source>,
    state: Reading,
    used: bool,
}

impl Source for Bridge {
    fn pad(&mut self, slot: usize) -> Option<(PadState, u32)> {
        if slot == 0 {
            let mut b = [0; SIZE];
            let read = self.file.seek_read(&mut b, 0).ok() == Some(SIZE);
            let connected = self.state.pad.is_some();
            let native = self.state.update(read.then_some(&b), Instant::now());
            if connected != native.is_some() {
                tracing::info!(
                    connected = native.is_some(),
                    "GameController: Switch Pro on slot 0"
                );
            }
            if let Some(pad) = native {
                if pad.pressed() {
                    super::menumouse::on_pad_activity();
                    super::HOST_PAD_USED.store(true, std::sync::atomic::Ordering::Relaxed);
                    if !self.used {
                        tracing::info!("GameController: first Switch Pro input received");
                        self.used = true;
                    }
                }
                return Some((pad, u32::MAX));
            }
        }
        self.host.pad(slot)
    }
    fn pad_is_playstation(&self, slot: usize) -> bool {
        (slot != 0 || self.state.pad.is_none()) && self.host.pad_is_playstation(slot)
    }
    fn keys(&mut self) -> Vec<KeyState> {
        self.host.keys()
    }
    fn rumbler(&self) -> Rumbler {
        self.host.rumbler()
    }
}

pub(super) fn wrap(host: Box<dyn Source>) -> Box<dyn Source> {
    let Some(path) = std::env::var_os("VODKA_SWITCH_PAD_FILE") else {
        return host;
    };
    match File::open(path) {
        Ok(file) => Box::new(Bridge {
            file,
            host,
            state: Reading::default(),
            used: false,
        }),
        Err(e) => {
            tracing::warn!(error = %e, "GameController: could not open the Switch Pro state file");
            host
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_sticks_and_disconnect() {
        let now = Instant::now();
        let mut state = Reading::default();
        let mut b = [0; SIZE];
        b[0] = 1;
        b[4] = 1;
        b[8] = (super::super::MENU | super::super::A) as u8;
        b[9] = 0x20;
        b[12..16].copy_from_slice(&1.0f32.to_le_bytes());
        b[20..24].copy_from_slice(&(-0.5f32).to_le_bytes());
        assert_eq!(state.update(Some(&b), now), None);
        b[36] = 1;
        let p = state.update(Some(&b), now).unwrap();
        assert_eq!(
            p.buttons,
            super::super::MENU | super::super::A | super::super::RIGHT_STICK
        );
        assert_eq!((p.left_trigger, p.left_x), (1.0, -0.5));
        assert_eq!(state.update(None, now + Duration::from_millis(10)), Some(p));
        assert_eq!(state.update(Some(&b), now + TIMEOUT), None);
        b[0] = 2;
        b[36] = 2;
        assert_eq!(state.update(Some(&b), now + TIMEOUT), Some(p));
        b[4] = 0;
        b[0] = 3;
        b[36] = 3;
        assert_eq!(state.update(Some(&b), now + TIMEOUT), None);
        b[4] = 1;
        b[20..24].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode(&b).is_none());
    }
}
