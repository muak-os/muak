#[cfg(test)]
mod tests {
    use reconcile_queue::backoff;

    #[test]
    fn backoff_grows_and_caps() {
        // ARRANGE
        let base = 100;
        let max = 350;
        let exponents = [0_u32, 1, 2, 3, 4];

        // ACT
        let delays: Vec<u64> = exponents
            .into_iter()
            .map(|exponent| backoff::delay_ms(base, max, exponent))
            .collect();

        // ASSERT
        assert_eq!(delays, vec![100, 200, 350, 350, 350]);
    }

    #[test]
    fn backoff_saturates_at_edge_values() {
        // ARRANGE
        let base = u64::MAX;
        let max = u64::MAX;

        // ACT
        let first = backoff::delay_ms(base, max, 0);
        let late = backoff::delay_ms(base, max, u32::MAX);
        let zero = backoff::delay_ms(0, max, 10);

        // ASSERT
        assert_eq!(first, u64::MAX);
        assert_eq!(late, u64::MAX);
        assert_eq!(zero, 0);
    }

    #[test]
    fn backoff_factor_saturates_from_exponent_64() {
        // ARRANGE
        let max = u64::MAX;

        // ACT
        let last_shift = backoff::delay_ms(1, max, 63);
        let overflow_shift = backoff::delay_ms(1, max, 64);

        // ASSERT
        assert_eq!(last_shift, 1_u64 << 63_u32);
        assert_eq!(overflow_shift, u64::MAX);
    }
}
