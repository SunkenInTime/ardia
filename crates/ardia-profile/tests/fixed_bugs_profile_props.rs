use ardia_profile::{FrameCounts, Histogram, Mode, bucket_of, bucket_range};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn histogram_buckets_and_percentiles_are_monotonic_and_preserve_counts(
        samples in proptest::collection::vec(0u64..10_000_000, 1..64),
    ) {
        let hist = Histogram::new();
        for &us in &samples {
            let b = bucket_of(us);
            let (lo, hi) = bucket_range(b);
            prop_assert!(us >= lo, "us={us} below bucket_range lo={lo}");
            prop_assert!(us <= hi, "us={us} above bucket_range hi={hi}");
            hist.record_us(us);
        }
        let snap = hist.snapshot();
        prop_assert_eq!(snap.count, samples.len() as u64);
        let p50 = snap.percentile_us(0.50);
        let p95 = snap.percentile_us(0.95);
        let p99 = snap.percentile_us(0.99);
        prop_assert!(p50 <= p95 && p95 <= p99, "percentiles not monotonic: {p50}, {p95}, {p99}");
        let diff = snap.since(&snap);
        prop_assert_eq!(diff.count, 0);
    }

    #[test]
    fn histogram_since_delta_equals_newly_recorded_samples(
        first in proptest::collection::vec(0u64..500_000, 1..20),
        second in proptest::collection::vec(0u64..500_000, 1..20),
    ) {
        let hist = Histogram::new();
        for &us in &first {
            hist.record_us(us);
        }
        let baseline = hist.snapshot();
        for &us in &second {
            hist.record_us(us);
        }
        let after = hist.snapshot();
        let delta = after.since(&baseline);
        prop_assert_eq!(delta.count, second.len() as u64);
    }

    #[test]
    fn frame_counts_since_never_underflows(
        f1 in any::<u64>(),
        l1 in any::<u64>(),
        d1 in any::<u64>(),
        f2 in any::<u64>(),
        l2 in any::<u64>(),
        d2 in any::<u64>(),
    ) {
        let a = FrameCounts { frames: f1, late: l1, dropped: d1 };
        let b = FrameCounts { frames: f2, late: l2, dropped: d2 };
        let diff = a.since(b);
        prop_assert_eq!(diff.frames, f1.saturating_sub(f2));
        prop_assert_eq!(diff.late, l1.saturating_sub(l2));
        prop_assert_eq!(diff.dropped, d1.saturating_sub(d2));
    }

    #[test]
    fn mode_from_env_never_panics_on_arbitrary_strings(val in proptest::option::of(".*")) {
        let mode = Mode::from_env(val.as_deref());
        prop_assert!(matches!(mode.name(), "on" | "summary" | "trace"));
    }
}
