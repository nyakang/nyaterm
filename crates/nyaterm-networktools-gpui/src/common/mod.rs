pub mod form;
pub mod validation;

pub type RowAction<T> = std::rc::Rc<dyn Fn(T, &mut gpui::App)>;

/// Worst case for `count` probes shared by `concurrency` workers: every probe
/// would burn a full timeout.
pub fn worst_case_ms(count: usize, concurrency: u32, timeout_ms: u64) -> u64 {
    let workers = u64::from(concurrency.max(1));
    (count as u64).div_ceil(workers) * timeout_ms
}

#[cfg(test)]
mod tests {
    use crate::common::worst_case_ms;

    #[test]
    fn the_worst_case_estimate_assumes_every_probe_burns_its_timeout() {
        assert_eq!(worst_case_ms(65_535, 256, 300), 256 * 300);
        assert_eq!(worst_case_ms(10, 4, 500), 3 * 500);
        assert_eq!(worst_case_ms(0, 4, 500), 0);
        assert_eq!(
            worst_case_ms(1, 0, 500),
            500,
            "zero concurrency cannot divide"
        );
    }
}
