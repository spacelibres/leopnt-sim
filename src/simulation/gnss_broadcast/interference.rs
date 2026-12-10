//! Fit code delays and complex amplitudes jointly within a shared ADC band.
use super::{carrier, code, receiver::ADC_RATE, rinex::System};
use crate::complex::Complex64;

const DELAY_RADIUS_S: f64 = 0.8 / ADC_RATE as f64;
const SEARCH_STEPS: usize = 13;
const SWEEPS: usize = 3;

pub(super) struct Acquired<T> {
    pub metadata: T,
    pub delay_s: f64,
    doppler_hz: f64,
    replica: Replica,
    initial_delay_s: f64,
    gain: Complex64,
}

impl<T> Acquired<T> {
    pub(super) fn new(
        metadata: T,
        system: System,
        prn: u8,
        reference_s: f64,
        delay_s: f64,
        doppler_hz: f64,
        sample_count: usize,
    ) -> Option<Self> {
        let rotation = Complex64::from_polar(
            1.0,
            std::f64::consts::TAU * doppler_hz / f64::from(ADC_RATE),
        );
        let mut phase = Complex64::ONE;
        let phasors = (0..sample_count)
            .map(|_| {
                let current = phase;
                phase = phase * rotation;
                current
            })
            .collect();
        let replica = Replica {
            chips: code::chips(system, prn)?,
            d1: system == System::Bds && !code::bds_geo(prn),
            reference_s,
            clock_step_s: (1.0 + doppler_hz / carrier(system) as f64) / f64::from(ADC_RATE),
            phasors,
        };
        Some(Self {
            metadata,
            delay_s,
            doppler_hz,
            replica,
            initial_delay_s: delay_s,
            gain: Complex64::ZERO,
        })
    }

    /// 拟合出的复增益 `gain` 的辐角，即剥多普勒后的残余载波相位（弧度，±π）。
    pub(super) fn carrier_phase_rad(&self) -> f64 {
        self.gain.arg()
    }

    /// 该通道是否有可用的载波相位（refine 在频段内星数不足两条时会跳过拟合）。
    pub(super) fn has_carrier_phase(&self) -> bool {
        self.gain.norm_sqr() > 0.0
    }

    /// 捕获时用于剥载波的多普勒（Hz），用于还原跨历元载波相位的整周模糊度。
    pub(super) fn doppler_hz(&self) -> f64 {
        self.doppler_hz
    }
}

struct Replica {
    chips: Vec<i8>,
    d1: bool,
    reference_s: f64,
    clock_step_s: f64,
    phasors: Vec<Complex64>,
}

impl Replica {
    fn samples(&self, delay_s: f64) -> impl Iterator<Item = Complex64> + '_ {
        let tx_clock = self.reference_s - delay_s;
        let chip_rate = self.chips.len() as f64 * 1000.0;
        let half_aperture = self.clock_step_s * chip_rate / 2.0;
        self.phasors.iter().enumerate().map(move |(i, &phase)| {
            let clock = tx_clock + i as f64 * self.clock_step_s;
            let symbol = code::secondary(clock, self.d1)
                * code::sample_chip(&self.chips, clock * chip_rate, half_aperture);
            phase * symbol
        })
    }

    fn projection(&self, iq: &[Complex64], delay_s: f64) -> Projection {
        let (mut dot, mut norm) = (Complex64::ZERO, 0.0);
        for (&sample, replica) in iq.iter().zip(self.samples(delay_s)) {
            dot += sample * replica.conj();
            norm += replica.norm_sqr();
        }
        Projection {
            delay_s,
            gain: dot * (1.0 / norm),
            power: dot.norm_sqr() / norm,
        }
    }
}

#[derive(Clone, Copy)]
struct Projection {
    delay_s: f64,
    gain: Complex64,
    power: f64,
}

impl<T> Acquired<T> {
    fn best_projection(&self, iq: &[Complex64]) -> Projection {
        // This search stays inside the acquired code peak. Retain the existing
        // lag if it explains more of the residual than the new trial points.
        const RATIO: f64 = 0.618_033_988_749_894_9;
        let mut lo = self.initial_delay_s - DELAY_RADIUS_S;
        let mut hi = self.initial_delay_s + DELAY_RADIUS_S;
        let mut a = self.replica.projection(iq, hi - RATIO * (hi - lo));
        let mut b = self.replica.projection(iq, lo + RATIO * (hi - lo));
        for _ in 0..SEARCH_STEPS {
            if a.power > b.power {
                hi = b.delay_s;
                b = a;
                a = self.replica.projection(iq, hi - RATIO * (hi - lo));
            } else {
                lo = a.delay_s;
                a = b;
                b = self.replica.projection(iq, lo + RATIO * (hi - lo));
            }
        }
        [a, b, self.replica.projection(iq, self.delay_s)]
            .into_iter()
            .max_by(|a, b| a.power.total_cmp(&b.power))
            .unwrap()
    }
}

pub(super) fn refine<T>(iq: &[i16], channels: &mut [Acquired<T>]) {
    if channels.len() < 2 {
        return;
    }
    let mut residual: Vec<_> = iq
        .chunks_exact(2)
        .map(|pair| Complex64::new(f64::from(pair[0]), f64::from(pair[1])))
        .collect();
    let strengths: Vec<_> = channels
        .iter()
        .map(|channel| channel.replica.projection(&residual, channel.delay_s).power)
        .collect();
    let mut order: Vec<_> = (0..channels.len()).collect();
    order.sort_by(|&a, &b| strengths[b].total_cmp(&strengths[a]));

    for _ in 0..SWEEPS {
        for &index in &order {
            let channel = &mut channels[index];
            // Restore this satellite's previous contribution. The other
            // replicas remain subtracted while its delay and gain are fitted.
            for (sample, replica) in residual
                .iter_mut()
                .zip(channel.replica.samples(channel.delay_s))
            {
                *sample += replica * channel.gain;
            }
            let best = channel.best_projection(&residual);
            channel.delay_s = best.delay_s;
            channel.gain = best.gain;
            for (sample, replica) in residual
                .iter_mut()
                .zip(channel.replica.samples(channel.delay_s))
            {
                *sample = *sample - replica * channel.gain;
            }
        }
    }
}
