//! mirror-of: net.minecraft.Util

use crate::features::random::{mutant, BitRandom};

/// In-place descending Fisher–Yates shuffle used by the utility helpers.
pub fn shuffle<T>(values: &mut [T], random: &mut impl BitRandom) {
    if mutant("shuffle-direction-reversed") {
        for end in 1..values.len() {
            let index = random.next_int_bound((end + 1) as i32) as usize;
            values.swap(end, index);
        }
    } else {
        for end in (1..values.len()).rev() {
            let index = random.next_int_bound((end + 1) as i32) as usize;
            values.swap(end, index);
        }
    }
}

pub fn shuffled_copy<T: Clone>(values: &[T], random: &mut impl BitRandom) -> Vec<T> {
    let mut copy = values.to_vec();
    shuffle(&mut copy, random);
    copy
}

pub fn get_random<'a, T>(values: &'a [T], random: &mut impl BitRandom) -> Option<&'a T> {
    if values.is_empty() {
        None
    } else {
        Some(&values[random.next_int_bound(values.len() as i32) as usize])
    }
}

/// Stable sort by Y, matching an object-list stable sort with an integer key comparator.
pub fn stable_sort_by_y<T>(values: &mut [T], y: impl Fn(&T) -> i32) {
    values.sort_by_key(y);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::random::{BitRandom, LegacyRandomSource};

    #[test]
    fn shuffle_consumes_one_bounded_draw_per_suffix() {
        let mut actual = LegacyRandomSource::new(7);
        let mut expected = LegacyRandomSource::new(7);
        let mut want = [0, 1, 2, 3, 4, 5];
        for end in (1..want.len()).rev() {
            let index = expected.next_int_bound((end + 1) as i32) as usize;
            want.swap(end, index);
        }
        let mut values = [0, 1, 2, 3, 4, 5];
        shuffle(&mut values, &mut actual);
        assert_eq!(values, want);
        assert_eq!(actual.next_int(), expected.next_int());
    }

    #[test]
    fn random_pick_and_stable_y_sort() {
        let mut random = LegacyRandomSource::new(42);
        assert_eq!(get_random(&["a", "b", "c"], &mut random), Some(&"c"));
        assert_eq!(get_random::<i32>(&[], &mut random), None);
        let mut items = [(1, 2), (2, 1), (3, 2)];
        stable_sort_by_y(&mut items, |item| item.1);
        assert_eq!(items, [(2, 1), (1, 2), (3, 2)]);
    }

    #[test]
    fn shuffle_handles_empty_and_singleton() {
        let mut random = LegacyRandomSource::new(2);
        let mut empty: [u8; 0] = [];
        shuffle(&mut empty, &mut random);
        let mut one = [1];
        shuffle(&mut one, &mut random);
        assert_eq!(one, [1]);
        let _ = BitRandom::next_int(&mut random);
    }
}
