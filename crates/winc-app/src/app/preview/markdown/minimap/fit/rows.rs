//! 有界脏行集合；常驻512字节，不保留上一帧的五通道光栅工作缓冲。

use super::HEIGHT_MAX;

pub(super) struct DirtyRows {
    bits: [u64; HEIGHT_MAX / 64],
}

impl Default for DirtyRows {
    fn default() -> Self {
        Self {
            bits: [0; HEIGHT_MAX / 64],
        }
    }
}

impl DirtyRows {
    pub(super) fn clear(&mut self) {
        self.bits.fill(0);
    }

    pub(super) fn add(&mut self, first: usize, end: usize) {
        if first >= end {
            return;
        }
        let first_word = first / 64;
        let last_word = (end - 1) / 64;
        for (word, bits) in self
            .bits
            .iter_mut()
            .enumerate()
            .take(last_word + 1)
            .skip(first_word)
        {
            let lo = if word == first_word { first % 64 } else { 0 };
            let hi = if word == last_word {
                (end - 1) % 64 + 1
            } else {
                64
            };
            *bits |= (u64::MAX << lo) & (u64::MAX >> (64 - hi));
        }
    }

    pub(super) fn count(&self) -> usize {
        self.bits
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    pub(super) fn indices(&self, height: usize) -> Vec<usize> {
        let mut rows = Vec::with_capacity(self.count());
        for (index, &word) in self.bits.iter().enumerate() {
            let mut word = word;
            while word != 0 {
                let row = index * 64 + word.trailing_zeros() as usize;
                if row < height {
                    rows.push(row);
                }
                word &= word - 1;
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn union_preserves_half_open_ranges_and_the_last_image_row() {
        let mut rows = DirtyRows::default();
        for (first, end) in [(0, 1), (63, 65), (64, 66), (128, 192), (4095, 4096)] {
            rows.add(first, end);
        }
        let expected: Vec<_> = [0, 63, 64, 65]
            .into_iter()
            .chain(128..192)
            .chain([4095])
            .collect();
        assert_eq!(rows.indices(HEIGHT_MAX), expected);
        assert_eq!(rows.count(), expected.len());
        assert_eq!(std::mem::size_of::<DirtyRows>(), 512);
        rows.clear();
        assert_eq!(rows.count(), 0);
    }
}
