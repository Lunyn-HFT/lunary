/// One-based rank for a nonempty sample. Widen before multiplying so even
/// a 32-bit target can handle a full session of push timings.
pub fn nearest_rank(samples: usize, basis_points: u16) -> usize {
    assert!(samples > 0 && (1..=10_000).contains(&basis_points));
    (samples as u128 * u128::from(basis_points)).div_ceil(10_000) as usize
}

#[cfg(test)]
mod tests {
    use super::nearest_rank;

    #[test]
    fn large_samples_keep_tail_ranks_and_round_up() {
        assert_eq!(nearest_rank(500_000, 9_900), 495_000);
        assert_eq!(nearest_rank(500_001, 9_999), 499_951);
        assert_eq!(nearest_rank(usize::MAX, 5_000), usize::MAX / 2 + 1);
        assert_eq!(nearest_rank(usize::MAX, 10_000), usize::MAX);
    }
}
