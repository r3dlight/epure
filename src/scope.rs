//! What the audio thread tells the interface: one column every 5 ms, kept for the last seconds.
//!
//! The audio thread writes, the interface reads, and neither waits for the other. A column read
//! while it is being written may be half new: it is drawn once and replaced at the next frame.

use crate::clean::Column;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Columns kept: 20 s at every usual rate, where the step is between 2.7 and 5.8 ms.
pub const LENGTH: usize = 8192;

pub struct Scope {
    columns: Vec<[AtomicU32; 4]>,
    written: AtomicU64,
    /// Seconds between two columns, as the bits of an `f32`.
    step: AtomicU32,
    /// The channel being played on both sides, counted from one; zero for none.
    lone: AtomicU32,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            columns: (0..LENGTH).map(|_| Default::default()).collect(),
            written: AtomicU64::new(0),
            step: AtomicU32::new((256.0f32 / 48_000.0).to_bits()),
            lone: AtomicU32::new(0),
        }
    }
}

/// A gain between 0 and −63 dB in a byte.
fn pack(db: f32) -> u32 {
    (-db * 4.0).round().clamp(0.0, 255.0) as u32
}

fn unpack(byte: u32) -> f32 {
    -((byte & 255) as f32) / 4.0
}

impl Scope {
    pub fn set_step(&self, seconds: f64) {
        self.step.store((seconds as f32).to_bits(), Ordering::Relaxed);
    }

    pub fn set_lone(&self, channel: Option<usize>) {
        self.lone.store(channel.map_or(0, |c| c as u32 + 1), Ordering::Relaxed);
    }

    /// The channel being played on both sides, if one carries the take alone.
    pub fn lone(&self) -> Option<usize> {
        (self.lone.load(Ordering::Relaxed) as usize).checked_sub(1)
    }

    pub fn step_seconds(&self) -> f32 {
        f32::from_bits(self.step.load(Ordering::Relaxed))
    }

    pub fn push(&self, column: &Column) {
        let written = self.written.load(Ordering::Relaxed);
        let slot = &self.columns[(written % LENGTH as u64) as usize];
        slot[0].store(column.input.to_bits(), Ordering::Relaxed);
        slot[1].store(column.output.to_bits(), Ordering::Relaxed);
        slot[2].store(
            pack(column.gain_db)
                | pack(column.sibilance_db) << 8
                | pack(column.pop_db) << 16
                | pack(column.noise_db) << 24,
            Ordering::Relaxed,
        );
        slot[3].store(column.kinds as u32, Ordering::Relaxed);
        self.written.store(written + 1, Ordering::Release);
    }

    /// The last `count` columns, oldest first; fewer if fewer were written. Returns how many were
    /// written in all.
    pub fn read(&self, count: usize, into: &mut Vec<Column>) -> u64 {
        let written = self.written.load(Ordering::Acquire);
        let count = count.min(LENGTH - 1).min(written as usize);
        into.clear();
        for index in written - count as u64..written {
            let slot = &self.columns[(index % LENGTH as u64) as usize];
            let gains = slot[2].load(Ordering::Relaxed);
            into.push(Column {
                input: f32::from_bits(slot[0].load(Ordering::Relaxed)),
                output: f32::from_bits(slot[1].load(Ordering::Relaxed)),
                kinds: slot[3].load(Ordering::Relaxed) as u8,
                gain_db: unpack(gains),
                sibilance_db: unpack(gains >> 8),
                pop_db: unpack(gains >> 16),
                noise_db: unpack(gains >> 24),
                ..Column::default()
            });
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_back_oldest_first() {
        let scope = Scope::default();
        let mut columns = Vec::new();
        assert_eq!(scope.read(10, &mut columns), 0);
        assert!(columns.is_empty());
        for n in 0..LENGTH + 100 {
            scope.push(&Column {
                input: n as f32,
                output: 0.5,
                kinds: (n % 7) as u8,
                gain_db: -12.25,
                sibilance_db: -6.0,
                pop_db: -80.0,
                noise_db: 0.0,
                ..Column::default()
            });
        }
        assert_eq!(scope.read(3, &mut columns), (LENGTH + 100) as u64);
        assert_eq!(columns.len(), 3);
        assert_eq!(columns[2].input, (LENGTH + 99) as f32);
        assert_eq!(columns[0].input, (LENGTH + 97) as f32);
        assert_eq!(columns[2].kinds, ((LENGTH + 99) % 7) as u8);
        assert_eq!(
            (
                columns[0].gain_db,
                columns[0].sibilance_db,
                columns[0].pop_db,
                columns[0].noise_db
            ),
            (-12.25, -6.0, -63.75, 0.0)
        );
        // Never more than was kept.
        scope.read(LENGTH * 2, &mut columns);
        assert_eq!(columns.len(), LENGTH - 1);
    }
}
