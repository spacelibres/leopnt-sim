//! Minimal complex arithmetic used by the receiver-side layers.

/// A single-precision complex sample.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Complex32 {
    pub re: f32,
    pub im: f32,
}

impl Complex32 {
    pub const ZERO: Self = Self { re: 0.0, im: 0.0 };
    pub const ONE: Self = Self { re: 1.0, im: 0.0 };

    pub const fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }

    pub fn conj(self) -> Self {
        Self::new(self.re, -self.im)
    }

    pub fn norm_sqr(self) -> f32 {
        self.re * self.re + self.im * self.im
    }

    /// Unit phasor `exp(j * pi * quarter / 2)`, i.e. one of ±1, ±j.
    ///
    /// The PN reference is always a four-phase value, so this lookup avoids
    /// transcendental functions in hot loops.
    pub fn from_quarter_turns(quarter: u8) -> Self {
        match quarter & 3 {
            0 => Self::ONE,
            1 => Self::new(0.0, 1.0),
            2 => Self::new(-1.0, 0.0),
            _ => Self::new(0.0, -1.0),
        }
    }
}

impl core::ops::Add for Complex32 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self::new(self.re + rhs.re, self.im + rhs.im)
    }
}

impl core::ops::Sub for Complex32 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self::new(self.re - rhs.re, self.im - rhs.im)
    }
}

impl core::ops::Mul for Complex32 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        Self::new(
            self.re * rhs.re - self.im * rhs.im,
            self.re * rhs.im + self.im * rhs.re,
        )
    }
}

impl core::ops::Mul<f32> for Complex32 {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self {
        Self::new(self.re * rhs, self.im * rhs)
    }
}

/// A double-precision complex sample.
///
/// The resampling, OFDM and equalization stages accumulate long sums, so they
/// use this type even though the stored capture is single precision.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Complex64 {
    pub re: f64,
    pub im: f64,
}

impl Complex64 {
    pub const ZERO: Self = Self { re: 0.0, im: 0.0 };
    pub const ONE: Self = Self { re: 1.0, im: 0.0 };

    pub const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    pub fn from_polar(magnitude: f64, phase: f64) -> Self {
        Self::new(magnitude * phase.cos(), magnitude * phase.sin())
    }

    pub fn conj(self) -> Self {
        Self::new(self.re, -self.im)
    }

    pub fn norm_sqr(self) -> f64 {
        self.re * self.re + self.im * self.im
    }

    pub fn abs(self) -> f64 {
        self.norm_sqr().sqrt()
    }

    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }

    /// Unit phasor `exp(j * pi * quarter / 2)`, one of ±1, ±j.
    pub fn from_quarter_turns(quarter: u8) -> Self {
        match quarter & 3 {
            0 => Self::ONE,
            1 => Self::new(0.0, 1.0),
            2 => Self::new(-1.0, 0.0),
            _ => Self::new(0.0, -1.0),
        }
    }
}

impl From<Complex32> for Complex64 {
    fn from(value: Complex32) -> Self {
        Self::new(f64::from(value.re), f64::from(value.im))
    }
}

impl core::ops::Add for Complex64 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self::new(self.re + rhs.re, self.im + rhs.im)
    }
}

impl core::ops::AddAssign for Complex64 {
    fn add_assign(&mut self, rhs: Self) {
        self.re += rhs.re;
        self.im += rhs.im;
    }
}

impl core::ops::Sub for Complex64 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self::new(self.re - rhs.re, self.im - rhs.im)
    }
}

impl core::ops::Mul for Complex64 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        Self::new(
            self.re * rhs.re - self.im * rhs.im,
            self.re * rhs.im + self.im * rhs.re,
        )
    }
}

impl core::ops::Mul<f64> for Complex64 {
    type Output = Self;

    fn mul(self, rhs: f64) -> Self {
        Self::new(self.re * rhs, self.im * rhs)
    }
}

impl core::ops::Div for Complex64 {
    type Output = Self;

    fn div(self, rhs: Self) -> Self {
        let denominator = rhs.norm_sqr();
        Self::new(
            (self.re * rhs.re + self.im * rhs.im) / denominator,
            (self.im * rhs.re - self.re * rhs.im) / denominator,
        )
    }
}

impl core::ops::Div<f64> for Complex64 {
    type Output = Self;

    fn div(self, rhs: f64) -> Self {
        Self::new(self.re / rhs, self.im / rhs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turn_phasors_are_four_phase() {
        assert_eq!(Complex32::from_quarter_turns(0), Complex32::new(1.0, 0.0));
        assert_eq!(Complex32::from_quarter_turns(1), Complex32::new(0.0, 1.0));
        assert_eq!(Complex32::from_quarter_turns(2), Complex32::new(-1.0, 0.0));
        assert_eq!(Complex32::from_quarter_turns(3), Complex32::new(0.0, -1.0));
        assert_eq!(Complex32::from_quarter_turns(4), Complex32::new(1.0, 0.0));
    }

    #[test]
    fn multiply_and_conjugate() {
        let a = Complex32::new(1.0, 2.0);
        let b = Complex32::new(3.0, -4.0);
        assert_eq!(a * b, Complex32::new(11.0, 2.0));
        assert_eq!(a * a.conj(), Complex32::new(5.0, 0.0));
    }
}
