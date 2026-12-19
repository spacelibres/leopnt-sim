//! Timing transfer from the ADC to the declared RF reference plane. Calibration
//! pulses are instrument observations supplied alongside the independent PPS log.

use super::Transfer;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Input {
    pub(super) channel_index: u64,
    center_frequency_hz: f64,
    source: String,
    reference_plane: String,
    marker_reference: String,
    fixture_delay_ns: f64,
    fixture_bound_ns: f64,
    holdout_limit_ns: f64,
    training_count: usize,
    observations: Vec<Observation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    launch_gps_ns: String,
    adc_tick: String,
    adc_subsample: f64,
}

#[derive(Serialize)]
pub(super) struct Path {
    center_frequency_hz: f64,
    source: String,
    reference_plane: String,
    fixture_delay_ns: f64,
    fixture_bound_ns: f64,
    holdout_limit_ns: f64,
    training_count: usize,
    holdout_count: usize,
    first_tick: String,
    last_tick: String,
    first_subsample: f64,
    last_subsample: f64,
    training_delay_range_ns: [f64; 2],
    max_holdout_residual_ns: f64,
    #[serde(skip)]
    covered_ticks: [(u64, f64); 2],
    #[serde(skip)]
    estimate_ns: f64,
}

#[derive(Serialize)]
pub(super) struct AntennaTime {
    gps_ns: String,
    fraction_ns: f64,
}

#[derive(Clone, Copy)]
pub(in crate::iq) struct Time {
    gps_ns: u64,
    fraction_ns: f64,
}

impl Time {
    pub(in crate::iq) fn from_json(value: &serde_json::Value) -> Option<Self> {
        let gps_ns = super::counter(&value["gps_ns"])?;
        let fraction_ns = value["fraction_ns"]
            .as_f64()
            .filter(|f| (0.0..1.0).contains(f))?;
        Some(Self {
            gps_ns,
            fraction_ns,
        })
    }

    pub(in crate::iq) fn whole_gps_ns(&self) -> u64 {
        self.gps_ns
    }

    pub(in crate::iq) fn difference_ns(&self, prior: &Self) -> f64 {
        (i128::from(self.gps_ns) - i128::from(prior.gps_ns)) as f64 + self.fraction_ns
            - prior.fraction_ns
    }

    pub(in crate::iq) fn since_epoch_ns(&self, gps_ns: u64) -> f64 {
        (i128::from(self.gps_ns) - i128::from(gps_ns)) as f64 + self.fraction_ns
    }

    pub(in crate::iq) fn as_json(&self) -> serde_json::Value {
        serde_json::json!({"gps_ns":self.gps_ns.to_string(), "fraction_ns":self.fraction_ns})
    }

    pub(in crate::iq) fn apply(&self, delta_ns: f64) -> Option<Self> {
        let ns = self.fraction_ns + delta_ns;
        let whole = ns.floor();
        if !whole.is_finite() || whole.abs() >= i64::MAX as f64 {
            return None;
        }
        Some(Self {
            gps_ns: self.gps_ns.checked_add_signed(whole as i64)?,
            fraction_ns: ns - whole,
        })
    }
}

impl Transfer {
    fn at_fraction(&self, tick: u64, fraction: f64) -> Option<Time> {
        if !(0.0..1.0).contains(&fraction) || (tick == self.last_tick && fraction > 0.0) {
            return None;
        }
        let (whole, remainder) = self.offset(tick)?;
        let start = Time {
            gps_ns: self.gps_start.checked_add(whole)?,
            fraction_ns: remainder as f64 / (self.last_tick - self.first_tick) as f64,
        };
        start.apply(fraction * 1e9 / self.clock_rate_hz)
    }
}

impl Path {
    pub(super) fn fit(input: Input, transfer: &Transfer) -> Result<Self, &'static str> {
        if input.source.trim().is_empty()
            || input.reference_plane.trim().is_empty()
            || input.marker_reference != "matched_pss_timing_marker"
            || !input.center_frequency_hz.is_finite()
            || !(crate::simulation::DOWNLINK_BAND_HZ[0] as f64
                ..=crate::simulation::DOWNLINK_BAND_HZ[1] as f64)
                .contains(&input.center_frequency_hz)
            || input.fixture_delay_ns < 0.0
            || !input.fixture_delay_ns.is_finite()
            || ![input.fixture_bound_ns, input.holdout_limit_ns]
                .iter()
                .all(|x| x.is_finite() && *x > 0.0)
        {
            return Err("invalid_rf_path_configuration");
        }
        let n = input.observations.len();
        if input.training_count < 2 || n.saturating_sub(input.training_count) < 2 {
            return Err("requires_two_rf_fit_and_two_holdout_pulses");
        }

        let mut delays = Vec::with_capacity(n);
        let mut picks = Vec::with_capacity(n);
        let mut previous = None;
        for row in &input.observations {
            let tick: u64 = row.adc_tick.parse().map_err(|_| "invalid_rf_pulse")?;
            let launch: u64 = row.launch_gps_ns.parse().map_err(|_| "invalid_rf_pulse")?;
            let pick = (tick, row.adc_subsample);
            let at = transfer
                .at_fraction(tick, row.adc_subsample)
                .ok_or("rf_pulse_outside_pps_bracket")?;
            if previous
                .is_some_and(|(last_launch, last_pick)| launch <= last_launch || pick <= last_pick)
            {
                return Err("rf_pulses_not_strictly_ordered");
            }
            let elapsed = i128::from(at.gps_ns) - i128::from(launch);
            let path = elapsed as f64 + at.fraction_ns - input.fixture_delay_ns;
            if !path.is_finite() || path < 0.0 {
                return Err("negative_rf_delay_after_fixture_correction");
            }
            delays.push(path);
            picks.push(pick);
            previous = Some((launch, pick));
        }

        let (fit, held) = delays.split_at_mut(input.training_count);
        fit.sort_by(f64::total_cmp);
        let size = fit.len();
        let median = 0.5 * fit[(size - 1) / 2] + 0.5 * fit[size / 2];
        let max_holdout = held.iter().map(|x| (x - median).abs()).fold(0.0, f64::max);
        let covered_ticks = [picks[0], picks[n - 1]];
        Ok(Self {
            center_frequency_hz: input.center_frequency_hz,
            source: input.source,
            reference_plane: input.reference_plane,
            fixture_delay_ns: input.fixture_delay_ns,
            fixture_bound_ns: input.fixture_bound_ns,
            holdout_limit_ns: input.holdout_limit_ns,
            training_count: size,
            holdout_count: held.len(),
            first_tick: covered_ticks[0].0.to_string(),
            first_subsample: covered_ticks[0].1,
            last_tick: covered_ticks[1].0.to_string(),
            last_subsample: covered_ticks[1].1,
            training_delay_range_ns: [fit[0], fit[size - 1]],
            max_holdout_residual_ns: max_holdout,
            covered_ticks,
            estimate_ns: median,
        })
    }

    pub(super) fn reason(&self) -> Option<&'static str> {
        if self.max_holdout_residual_ns > self.holdout_limit_ns {
            return Some("rf_holdout_failed");
        }
        if self
            .training_delay_range_ns
            .iter()
            .any(|x| (x - self.estimate_ns).abs() > self.holdout_limit_ns)
        {
            return Some("rf_training_delay_inconsistent");
        }
        None
    }

    pub(super) fn arrival(
        &self,
        transfer: &Transfer,
        tick: u64,
        fraction: f64,
        center_hz: Option<f64>,
    ) -> Result<AntennaTime, &'static str> {
        if let Some(reason) = self.reason() {
            return Err(reason);
        }
        if center_hz != Some(self.center_frequency_hz) {
            return Err("rf_center_frequency_mismatch");
        }
        if (tick, fraction) < self.covered_ticks[0] || (tick, fraction) > self.covered_ticks[1] {
            return Err("pss_outside_rf_calibration_bracket");
        }
        transfer
            .at_fraction(tick, fraction)
            .and_then(|t| t.apply(-self.estimate_ns))
            .map(|t| AntennaTime {
                gps_ns: t.gps_ns.to_string(),
                fraction_ns: t.fraction_ns,
            })
            .ok_or("pss_outside_pps_bracket")
    }

    pub(super) fn delay_ns(&self) -> Option<f64> {
        self.reason().is_none().then_some(self.estimate_ns)
    }
}
