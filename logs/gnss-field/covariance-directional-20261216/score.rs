//! Fit covariance inflation on a separate station/day corpus and score the held-out epochs.
use std::{env, fs, path::Path};

type Vector = [f64; 3];
type Matrix = [[f64; 3]; 3];
const ELLIPSOID_95: f64 = 7.815;
const SITES: [&str; 3] = ["brux", "delft", "jfng"];
const DAYS: [&str; 2] = ["075", "132"];
const HEADER: &str = "gps_s,latitude_deg,longitude_deg,position_x_m,position_y_m,position_z_m,reference_x_m,reference_y_m,reference_z_m,p_xx_m2,p_xy_m2,p_xz_m2,p_yx_m2,p_yy_m2,p_yz_m2,p_zx_m2,p_zy_m2,p_zz_m2";

struct Observation {
    local_error_m: Vector,
    local_variance_m2: Vector,
    lower: Matrix,
}

fn dot(left: Vector, right: Vector) -> f64 {
    left.into_iter().zip(right).map(|(a, b)| a * b).sum()
}

fn cholesky(covariance: Matrix) -> Option<Matrix> {
    let mut lower = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..=i {
            let value = covariance[i][j] - dot(lower[i], lower[j]);
            if i == j {
                if value <= 0.0 || !value.is_finite() {
                    return None;
                }
                lower[i][j] = value.sqrt();
            } else {
                lower[i][j] = value / lower[j][j];
            }
        }
    }
    Some(lower)
}

impl Observation {
    fn new(
        latitude_deg: f64,
        longitude_deg: f64,
        error: Vector,
        covariance: Matrix,
    ) -> Option<Self> {
        let (sin_lat, cos_lat) = latitude_deg.to_radians().sin_cos();
        let (sin_lon, cos_lon) = longitude_deg.to_radians().sin_cos();
        let basis = [
            [-sin_lon, cos_lon, 0.0],
            [-sin_lat * cos_lon, -sin_lat * sin_lon, cos_lat],
            [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat],
        ];
        let local = basis.map(|direction| {
            let projected = covariance.map(|row| dot(row, direction));
            basis.map(|axis| dot(axis, projected))
        });
        Some(Self {
            local_error_m: basis.map(|axis| dot(axis, error)),
            local_variance_m2: [local[0][0], local[1][1], local[2][2]],
            lower: cholesky(local)?,
        })
    }

    fn squared_error(&self, sigma: Vector) -> f64 {
        let mut whitened = [0.0; 3];
        for i in 0..3 {
            let adjusted_error = self.local_error_m[i] / sigma[i];
            whitened[i] = (adjusted_error - dot(self.lower[i], whitened)) / self.lower[i][i];
        }
        dot(whitened, whitened)
    }
}

fn read(path: &Path) -> Result<Vec<Observation>, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) {
        return Err(format!(
            "invalid covariance extract header: {}",
            path.display()
        ));
    }
    let mut previous_epoch = None;
    let rows: Vec<_> = lines.enumerate().map(|(index, line)| {
        let invalid = || format!("invalid covariance extract record {} in {}", index + 2, path.display());
        let values: [f64; 18] = line.split(',').map(str::parse::<f64>).collect::<Result<Vec<_>, _>>()
            .map_err(|_| invalid())?.try_into().map_err(|_| invalid())?;
        let [epoch, latitude, longitude, x, y, z, reference_x, reference_y, reference_z,
            xx, xy, xz, yx, yy, yz, zx, zy, zz] = values;
        if !values.into_iter().all(f64::is_finite) || epoch.fract() != 0.0
            || previous_epoch.is_some_and(|previous| epoch <= previous)
            || !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude)
            || (xy - yx).abs() > 1e-10 || (xz - zx).abs() > 1e-10 || (yz - zy).abs() > 1e-10
        {
            return Err(invalid());
        }
        previous_epoch = Some(epoch);
        Observation::new(latitude, longitude, [x - reference_x, y - reference_y, z - reference_z],
            [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]]).ok_or_else(invalid)
    }).collect::<Result<_, _>>()?;
    if rows.is_empty() {
        return Err(format!("no scored epochs: {}", path.display()));
    }
    Ok(rows)
}

fn percentile_95(mut values: Vec<f64>) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    values[(95 * values.len()).div_ceil(100) - 1]
}

#[derive(Clone, Copy)]
struct Model {
    relative_sigma: Vector,
    variance_inflation: f64,
}

impl Model {
    const FORMAL: Self = Self {
        relative_sigma: [1.0; 3],
        variance_inflation: 1.0,
    };

    fn fit(training: &[&Observation], directional: bool) -> Self {
        let mut relative_sigma = [1.0; 3];
        if directional {
            relative_sigma = std::array::from_fn(|axis| {
                percentile_95(
                    training
                        .iter()
                        .map(|row| {
                            row.local_error_m[axis].abs() / row.local_variance_m2[axis].sqrt()
                        })
                        .collect(),
                )
                .max(1.0)
            });
            let minimum = relative_sigma.into_iter().fold(f64::INFINITY, f64::min);
            relative_sigma = relative_sigma.map(|factor| factor / minimum);
        }
        let variance_inflation = (percentile_95(
            training
                .iter()
                .map(|row| row.squared_error(relative_sigma))
                .collect(),
        ) / ELLIPSOID_95)
            .max(1.0);
        Self {
            relative_sigma,
            variance_inflation,
        }
    }

    fn score<'a>(self, rows: impl Iterator<Item = &'a Observation>) -> Score {
        let values: Vec<_> = rows
            .map(|row| row.squared_error(self.relative_sigma) / self.variance_inflation)
            .collect();
        Score {
            rows: values.len(),
            covered: values
                .iter()
                .filter(|&&value| value <= ELLIPSOID_95)
                .count(),
            normalized_squared_error_p95: percentile_95(values),
        }
    }

    fn volume_multiplier(self) -> f64 {
        self.relative_sigma.into_iter().product::<f64>() * self.variance_inflation.powf(1.5)
    }
}

struct Score {
    rows: usize,
    covered: usize,
    normalized_squared_error_p95: f64,
}

fn main() -> Result<(), String> {
    let directory = env::args()
        .nth(1)
        .ok_or("provide the covariance extract directory")?;
    let records: Vec<_> = SITES
        .into_iter()
        .flat_map(|site| DAYS.map(|day| (site, day)))
        .map(|(site, day)| read(&Path::new(&directory).join(format!("{site}-{day}.csv"))))
        .collect::<Result<_, _>>()?;
    println!("site,holdout_doy,training_scope,training_doy,model,relative_east_sigma,relative_north_sigma,relative_up_sigma,common_variance_multiplier,volume_multiplier,training_rows,training_covered,holdout_rows,holdout_covered,holdout_normalized_squared_error_p95");
    for (site_index, site) in SITES.into_iter().enumerate() {
        for (day_index, day) in DAYS.into_iter().enumerate() {
            let held_out = &records[site_index * 2 + day_index];
            let training_day = 1 - day_index;
            for (same_site, scope) in [(true, "same_station"), (false, "other_two_stations")] {
                let training: Vec<_> = (0..SITES.len())
                    .filter(|&index| (index == site_index) == same_site)
                    .flat_map(|index| &records[index * 2 + training_day])
                    .collect();
                let scalar = Model::fit(&training, false);
                let directional = Model::fit(&training, true);
                let volume_ratio = scalar.volume_multiplier() / directional.volume_multiplier();
                // Control for ellipsoid size using only the fitted training parameters.
                let same_volume = Model {
                    variance_inflation: directional.variance_inflation
                        * volume_ratio.powf(2.0 / 3.0),
                    ..directional
                };
                let models = [
                    ("formal", Model::FORMAL),
                    ("scalar", scalar),
                    ("directional_enu", directional),
                    ("directional_equal_volume", same_volume),
                ];
                for (model_name, model) in models {
                    let fit = model.score(training.iter().copied());
                    let held = model.score(held_out.iter());
                    let [east, north, up] = model.relative_sigma;
                    println!("{site},{day},{scope},{},{model_name},{east},{north},{up},{},{},{},{},{},{},{}",
                        DAYS[training_day], model.variance_inflation, model.volume_multiplier(), fit.rows, fit.covered,
                        held.rows, held.covered, held.normalized_squared_error_p95);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_covariance_and_directional_score_agree_with_direct_scaling() {
        let covariance = [[25.0, 0.0, 0.0], [0.0, 4.0, 2.0], [0.0, 2.0, 2.0]];
        let row = Observation::new(0.0, 0.0, [5.0, 2.0, 2.0], covariance).unwrap();
        assert_eq!(row.local_variance_m2, [4.0, 2.0, 25.0]);
        assert_eq!(row.squared_error([1.0; 3]), 3.0);
        let scaled = [[25.0, 0.0, 0.0], [0.0, 16.0, 12.0], [0.0, 12.0, 18.0]];
        let direct = Observation::new(0.0, 0.0, [5.0, 2.0, 2.0], scaled).unwrap();
        assert!(
            (row.squared_error([2.0, 3.0, 1.0]) - direct.squared_error([1.0; 3])).abs() < 1e-12
        );
        assert!(Observation::new(0.0, 0.0, [0.0; 3], [[0.0; 3]; 3]).is_none());
    }
}
