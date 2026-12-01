//! Payloads for the browser's in-process simulation ABI.

use serde::Deserialize;
use serde_json::{json, Value};

use super::{airframe, antenna, port_mixer, propagation};
use crate::geodesy::{ecef_to_geodetic, local_enu, Geodetic};

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
enum Request {
    AssembleAirframe {
        params: airframe::Controls,
    },
    AirframeSteps {
        body: airframe::Body,
        gravity: f64,
        state: airframe::State,
        steps: Vec<airframe::Step>,
    },
    AirframeLoads {
        body: airframe::Body,
        gravity: f64,
        time: f64,
        state: airframe::State,
        command: airframe::Command,
    },
    MountModel {
        span: f64,
        rigidity: f64,
        mass: f64,
        width: f64,
        height: f64,
        frequency: f64,
        angles: [f64; 3],
        beam_elements: usize,
        port_elements: usize,
    },
    AntennaPower {
        port: antenna::Port,
        direction: [f64; 3],
        frequency: f64,
    },
    AntennaBounds {
        port: antenna::Port,
        direction: [f64; 2],
        chord: f64,
        frequency: f64,
    },
    MountPose {
        input: antenna::PoseInput,
    },
    ApertureLink {
        input: antenna::LinkInput,
    },
    Harmonics {
        port: antenna::Port,
        direction: [f64; 3],
        range_rate: f64,
        frequency: f64,
        grid: antenna::HarmonicGrid,
    },
    StationaryRange {
        satellite: [f64; 3],
        receiver: [f64; 3],
    },
    FlightPosition {
        truth_ecef_m: Option<[f64; 3]>,
        estimate_ecef_m: Option<[f64; 3]>,
    },
    VirtualDelay {
        range: f64,
        bias: f64,
        sigma: f64,
        key: String,
    },
}

pub fn execute(bytes: &[u8]) -> Result<Value, String> {
    use Request::*;
    let request: Request = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    Ok(match request {
        AssembleAirframe { params } => json!(airframe::assemble(params)),
        AirframeSteps {
            body,
            gravity,
            state,
            steps,
        } => {
            json!(airframe::integrate(&body, gravity, state, &steps)?)
        }
        AirframeLoads {
            body,
            gravity,
            time,
            state,
            command,
        } => json!(airframe::loads(&body, gravity, time, state, command)?),
        MountModel {
            span,
            rigidity,
            mass,
            width,
            height,
            frequency,
            angles,
            beam_elements,
            port_elements,
        } => json!({
            "beam": antenna::beam(span, rigidity, mass, beam_elements)?,
            "port": antenna::port(width, height, frequency, port_elements)?,
            "mountAxes": antenna::installation_axes(angles)
        }),
        AntennaPower {
            port,
            direction,
            frequency,
        } => json!(port.voltage(direction, frequency).powi(2)),
        AntennaBounds {
            port,
            direction,
            chord,
            frequency,
        } => json!(port.front_bounds(direction, chord, frequency)),
        MountPose { input } => json!(antenna::mount_pose(input)?),
        ApertureLink { input } => json!(antenna::aperture_link(input)?),
        Harmonics {
            port,
            direction,
            range_rate,
            frequency,
            grid,
        } => json!(antenna::harmonics(
            port, direction, range_rate, frequency, grid
        )?),
        StationaryRange {
            satellite,
            receiver,
        } => json!(propagation::stationary_range(satellite, receiver, true)
            .map(|(range, gradient)| json!({"range":range, "gradient":gradient}))),
        FlightPosition {
            truth_ecef_m,
            estimate_ecef_m,
        } => flight_position(truth_ecef_m, estimate_ecef_m),
        VirtualDelay {
            range,
            bias,
            sigma,
            key,
        } => json!(port_mixer::virtual_delay_ticks(range, bias, sigma, &key)),
    })
}

fn flight_position(truth: Option<[f64; 3]>, estimate: Option<[f64; 3]>) -> Value {
    let position = |ecef: [f64; 3]| {
        if ecef == [0.0; 3] || ecef.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let point = ecef_to_geodetic(ecef);
        [point.latitude_deg, point.longitude_deg, point.height_m]
            .iter()
            .all(|v| v.is_finite())
            .then_some((ecef, point))
    };
    let truth = truth.and_then(position);
    let estimate = estimate.and_then(position);
    let coords = |(_, position): ([f64; 3], Geodetic)| {
        json!({
            "longitude_deg": position.longitude_deg,
            "latitude_deg": position.latitude_deg,
            "ellipsoid_height_m": position.height_m,
        })
    };
    let error = truth
        .zip(estimate)
        .map(|((reference, ground), (target, navigation))| {
            let delta = local_enu(reference, target);
            json!({
                "horizontal_m": delta.horizontal_m,
                "height_difference_m": navigation.height_m - ground.height_m,
                "spatial_m": delta.range_m,
            })
        });
    json!({
        "truth": truth.map(coords),
        "estimate": estimate.map(coords),
        "error": error,
        "provenance": "derived",
        "diagnostic": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geodesy::WGS84_A;

    #[test]
    fn flight_positions_use_the_same_reference_point_and_preserve_missing_outputs() {
        let truth = [WGS84_A, 0.0, 0.0];
        let output = flight_position(Some(truth), Some([WGS84_A - 3.0, 4.0, 0.0]));
        assert_eq!(output["truth"]["ellipsoid_height_m"], 0.0);
        assert_eq!(output["error"]["horizontal_m"], 4.0);
        assert_eq!(output["error"]["spatial_m"], 5.0);
        let vertical = output["error"]["height_difference_m"].as_f64().unwrap();
        assert!((vertical + 3.0).abs() < 0.000_01);
        let identical = flight_position(Some(truth), Some(truth));
        assert_eq!(identical["error"]["spatial_m"], 0.0);
        let missing = flight_position(Some(truth), None);
        assert!(missing["estimate"].is_null());
        assert!(missing["error"].is_null());
        assert_eq!(missing["truth"]["longitude_deg"], 0.0);
    }
}
