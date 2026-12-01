//! Shared SI vector operations for the modeled airframe and receive path.

pub type Vector = [f64; 3];
pub type Axes = [Vector; 3];

pub fn dot(a: Vector, b: Vector) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

pub fn norm(v: Vector) -> f64 {
    let max = v.into_iter().map(f64::abs).fold(0.0, f64::max);
    if !v.into_iter().all(f64::is_finite) {
        return v[0].hypot(v[1]).hypot(v[2]);
    }
    if max == 0.0 {
        return 0.0;
    }
    let (mut sum, mut correction) = (0.0, 0.0);
    for x in v.map(|x| x / max) {
        let next = x * x - correction;
        let total = sum + next;
        correction = (total - sum) - next;
        sum = total;
    }
    sum.sqrt() * max
}

pub fn add(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn sub(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| a[i] - b[i])
}

pub fn scale(v: Vector, factor: f64) -> Vector {
    v.map(|x| x * factor)
}

pub fn cross([x, y, z]: Vector, [u, v, w]: Vector) -> Vector {
    [y * w - z * v, z * u - x * w, x * v - y * u]
}

pub fn unit(v: Vector) -> Option<Vector> {
    let n = norm(v);
    (n.is_finite() && n > 0.0).then(|| v.map(|x| x / n))
}
