//! Minimal complex arithmetic used by the receiver-side layers.

/// A single-precision complex sample.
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
