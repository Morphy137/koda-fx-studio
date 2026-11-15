//! The waveform overview: a handful of peak values the UI draws trim handles over.

const PEAK_DECIMALS: f32 = 1_000.0;

/// Peak amplitude (`0..=1`, over both channels) of `points` equal slices of `frames`; fewer when
/// there are fewer frames. Empty input gives an empty overview.
pub(crate) fn peaks(frames: &[[f32; 2]], points: usize) -> Vec<f32> {
    let points = points.min(frames.len());
    (0..points)
        .map(|index| {
            let start = index * frames.len() / points;
            let end = (index + 1) * frames.len() / points;
            let peak = frames[start..end].iter().fold(0.0_f32, |peak, frame| {
                peak.max(frame[0].abs()).max(frame[1].abs())
            });
            (peak.min(1.0) * PEAK_DECIMALS).round() / PEAK_DECIMALS
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_slice_reports_its_loudest_sample() {
        let mut frames = vec![[0.0, 0.0]; 1_000];
        frames[10] = [0.5, -0.25];
        frames[990] = [-0.75, 0.0];
        let overview = peaks(&frames, 10);
        assert_eq!(overview.len(), 10);
        assert_eq!(overview[0], 0.5);
        assert_eq!(overview[9], 0.75);
        assert_eq!(overview[4], 0.0);
    }

    #[test]
    fn short_and_empty_inputs_do_not_panic() {
        assert!(peaks(&[], 200).is_empty());
        assert_eq!(peaks(&[[1.0, 1.0]; 3], 200).len(), 3);
        assert_eq!(peaks(&[[2.0, 0.0]], 200), vec![1.0]);
    }
}
