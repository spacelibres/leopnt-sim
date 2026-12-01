//! Payloads for the browser's in-process simulation ABI.

use serde::Deserialize;
use serde_json::{json, Value};

use super::{airframe, antenna, port_mixer, propagation};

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
        VirtualDelay {
            range,
            bias,
            sigma,
            key,
        } => json!(port_mixer::virtual_delay_ticks(range, bias, sigma, &key)),
    })
}
