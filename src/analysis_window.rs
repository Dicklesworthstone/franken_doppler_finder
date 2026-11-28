//! Relate a selected media interval to the original recording clock.

use serde_json::json;

/// Signal processing uses seconds from this interval's start. Input dates and
/// explicit recording clocks continue to describe the original file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnalysisWindow {
    pub offset_s: f64,
    pub duration_s: Option<f64>,
}

impl AnalysisWindow {
    pub(crate) fn validate(self) -> Result<(), String> {
        if !self.offset_s.is_finite() || self.offset_s < 0.0 {
            return Err("--offset must be finite and nonnegative".into());
        }
        if let Some(duration) = self.duration_s
            && (!duration.is_finite() || duration <= 0.0 || !(self.offset_s + duration).is_finite())
        {
            return Err("--duration must be finite and positive, with a finite window end".into());
        }
        Ok(())
    }

    pub(crate) fn is_partial(self) -> bool {
        self.offset_s != 0.0 || self.duration_s.is_some()
    }

    pub(crate) fn shift_clock(self, clock: (f64, f64)) -> Result<(f64, f64), String> {
        let shifted = (clock.0 + self.offset_s, clock.1 + self.offset_s);
        if !shifted.0.is_finite() || !shifted.1.is_finite() {
            return Err("--offset places the analysis outside the finite recording clock".into());
        }
        Ok(shifted)
    }

    pub(crate) fn summary(self, decoded_duration_s: f64) -> serde_json::Value {
        json!({
            "offset_s": self.offset_s,
            "requested_duration_s": self.duration_s,
            "decoded_duration_s": decoded_duration_s,
            "end_s": self.offset_s + decoded_duration_s,
            "relative_time_origin": "analysis_window_start",
            "search_clock_origin": "analysis_window_start",
        })
    }

    pub(crate) fn notice(self, decoded_duration_s: f64) -> String {
        format!(
            "Only media seconds {}..{} were analyzed. Event, trace and plot times are relative to this window; add {} seconds to find them in the original recording. Raw search clocks refer to the window start; reported recording_start_utc and the answer's start refer to the original file. This is not a whole-file publication audit.",
            self.offset_s,
            self.offset_s + decoded_duration_s,
            self.offset_s
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_interval_keeps_original_clock_and_fractional_offset() {
        let window = AnalysisWindow {
            offset_s: 3600.000125,
            duration_s: Some(600.0),
        };
        window.validate().unwrap();
        let original = (1_788_895_000.0, 1_788_895_120.0);
        let selected = window.shift_clock(original).unwrap();
        assert_eq!(
            selected,
            (original.0 + window.offset_s, original.1 + window.offset_s)
        );
        assert_eq!(selected.0 - window.offset_s, original.0);
        assert_eq!(selected.1 - selected.0, original.1 - original.0);
        assert!(window.is_partial());
        let summary = window.summary(500.0);
        assert_eq!(summary["requested_duration_s"], 600.0);
        assert_eq!(summary["decoded_duration_s"], 500.0);
        assert_eq!(summary["end_s"], window.offset_s + 500.0);
        assert_eq!(summary["relative_time_origin"], "analysis_window_start");
        assert!(
            window
                .notice(500.0)
                .contains("not a whole-file publication audit")
        );
    }

    #[test]
    fn default_interval_retains_whole_recording_semantics() {
        let window = AnalysisWindow::default();
        window.validate().unwrap();
        assert!(!window.is_partial());
        assert_eq!(window.shift_clock((100.0, 200.0)).unwrap(), (100.0, 200.0));
        assert_eq!(
            window.summary(30.0)["requested_duration_s"],
            serde_json::Value::Null
        );
        assert!(
            AnalysisWindow {
                duration_s: Some(30.0),
                ..window
            }
            .is_partial()
        );
    }

    #[test]
    fn invalid_or_overflowing_intervals_are_rejected() {
        for offset_s in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(
                AnalysisWindow {
                    offset_s,
                    duration_s: None
                }
                .validate()
                .is_err()
            );
        }
        for duration_s in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(
                AnalysisWindow {
                    offset_s: 0.0,
                    duration_s: Some(duration_s)
                }
                .validate()
                .is_err()
            );
        }
        assert!(
            AnalysisWindow {
                offset_s: f64::MAX,
                duration_s: Some(f64::MAX)
            }
            .validate()
            .is_err()
        );
        assert!(
            AnalysisWindow {
                offset_s: f64::MAX,
                duration_s: None
            }
            .shift_clock((f64::MAX, f64::MAX))
            .is_err()
        );
    }
}
