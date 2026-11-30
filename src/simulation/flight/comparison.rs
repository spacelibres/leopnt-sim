//! Residuals at hardware epochs shared by a structural solution and measured telemetry.
use super::{index_poses, invalid, Flight, Pose, PoseIndex, PoseSource};
use crate::Result;
use serde_json::{json, Value};

fn same_id(a: &Option<String>, b: &Option<String>) -> bool {
    a.as_deref()
        .is_some_and(|id| !id.trim().is_empty() && Some(id) == b.as_deref())
}

fn product([s, x, y, z]: [f64; 4], [t, a, b, c]: [f64; 4]) -> [f64; 4] {
    [
        s * t - x * a - y * b - z * c,
        (s * a + x * t) + (y * c - z * b),
        (s * b + y * t) + (z * a - x * c),
        (s * c + z * t) + (x * b - y * a),
    ]
}

fn antenna_rotation(pose: &Pose) -> Option<[f64; 4]> {
    Some(product(
        pose.antenna_from_body_wxyz?,
        pose.body_from_ecef_wxyz?,
    ))
}

fn separation(model: [f64; 4], reference: [f64; 4]) -> f64 {
    // For the relative quaternion the common positive scale cancels in atan2.
    // q and -q describe the same rotation. Retain precision near zero and pi.
    let [s, x, y, z] = reference;
    let [w, i, j, k] = product(model, [s, -x, -y, -z]);
    2.0 * i.hypot(j).hypot(k).atan2(w.abs())
}

fn difference(model: Option<[f64; 3]>, reference: Option<[f64; 3]>) -> Option<[f64; 3]> {
    let (a, b) = model.zip(reference)?;
    let v: [f64; 3] = std::array::from_fn(|i| a[i] - b[i]);
    v.iter().all(|x| x.is_finite()).then_some(v)
}

pub(super) fn evaluate(
    model: Option<&Flight>,
    poses: &PoseIndex<'_>,
    reference: &Flight,
) -> Result<Value> {
    if !matches!(reference.source_kind, PoseSource::Telemetry)
        || model.is_some_and(|m| !matches!(m.source_kind, PoseSource::StructuralFem))
    {
        return Err(invalid(
            "pose comparison requires a structural_fem model and a telemetry reference",
        ));
    }
    let measured = index_poses(Some(reference))?;
    let same_receiver = model.is_some_and(|m| same_id(&m.receiver_id, &reference.receiver_id));
    let same_clock = model.is_some_and(|m| same_id(&m.clock_id, &reference.clock_id));
    let same_body = model.is_some_and(|m| same_id(&m.body_frame_id, &reference.body_frame_id));
    let same_antenna =
        model.is_some_and(|m| same_id(&m.antenna_frame_id, &reference.antenna_frame_id));
    let same_origin = match (
        model.and_then(|m| m.antenna_phase_centre_id.as_deref()),
        reference.antenna_phase_centre_id.as_deref(),
    ) {
        (Some(a), Some(b)) if !a.trim().is_empty() && !b.trim().is_empty() => a == b,
        _ => same_antenna,
    };
    let mut epochs = Vec::with_capacity(poses.len());
    let mut compared = 0usize;
    for (utc, &(pose, _)) in poses {
        let candidate = measured.get(utc).map(|&(p, _)| p);
        let (paired, join) = match candidate {
            _ if !same_receiver => (None, "receiver_id_missing_or_different"),
            _ if !same_clock => (None, "clock_id_missing_or_different"),
            None => (None, "no_reference_at_model_utc"),
            Some(p) if p.receiver_tick.is_none() || pose.receiver_tick.is_none() => {
                (None, "missing_hardware_tick")
            }
            Some(p) if p.receiver_tick != pose.receiver_tick => (None, "hardware_ticks_disagree"),
            Some(p) => (Some(p), "matched"),
        };
        let antenna = paired.filter(|_| same_antenna);
        let origin = paired.filter(|_| same_origin);
        let pos = origin
            .and_then(|p| difference(pose.antenna_position_ecef_m, p.antenna_position_ecef_m));
        let vel = origin
            .and_then(|p| difference(pose.antenna_velocity_ecef_m_s, p.antenna_velocity_ecef_m_s));
        let distance = pos
            .map(|[x, y, z]| x.hypot(y).hypot(z))
            .filter(|v| v.is_finite());
        let body_angle = paired
            .filter(|_| same_body)
            .and_then(|p| pose.body_from_ecef_wxyz.zip(p.body_from_ecef_wxyz))
            .map(|(a, b)| separation(a, b));
        let antenna_angle = antenna
            .and_then(|p| antenna_rotation(pose).zip(antenna_rotation(p)))
            .map(|(a, b)| separation(a, b));
        let available =
            pos.is_some() || vel.is_some() || body_angle.is_some() || antenna_angle.is_some();
        compared += usize::from(available);
        let mut missing = Vec::new();
        if paired.is_none() {
            missing.push(join);
        } else {
            if !same_body {
                missing.push("matching body_frame_id");
            } else if body_angle.is_none() {
                missing.push("both body rotations");
            }
            if !same_origin {
                missing.push("common physical antenna phase centre");
            } else {
                if pos.is_none() {
                    missing.push("paired finite antenna position difference");
                } else if distance.is_none() {
                    missing.push("representable separation magnitude");
                }
                if vel.is_none() {
                    missing.push("paired finite antenna velocity difference");
                }
            }
            if !same_antenna {
                missing.push("matching antenna_frame_id");
            } else if antenna_angle.is_none() {
                missing.push("body and mount rotations for both antenna frames");
            }
        }
        epochs.push(json!({
            "model_utc":pose.utc, "reference_utc":paired.map(|p| &p.utc), "time_join_status":join,
            "status":if available {"available"} else {"unavailable"},
            "position_residual_ecef_m":pos, "phase_centre_separation_m":distance,
            "velocity_residual_ecef_m_s":vel, "body_rotation_difference_rad":body_angle,
            "antenna_rotation_difference_rad":antenna_angle, "missing_inputs":missing
        }));
    }
    let reason = if model.is_none() {
        "No structural FEM poses were supplied."
    } else if poses.is_empty() {
        "The model contains no pose samples."
    } else if measured.is_empty() {
        "The telemetry reference contains no pose samples."
    } else if compared == 0 {
        "No matched sample supports a common-frame residual. See epoch missing_inputs."
    } else {
        "Differences are model minus supplied telemetry at matched hardware epochs. Reference accuracy and independence require external evidence."
    };
    Ok(json!({
        "status":if compared>0 {"available"} else {"unavailable"}, "reason":reason,
        "model_source":model.map(|m| &m.source), "reference_source":reference.source,
        "model_body_frame_id":model.and_then(|m|m.body_frame_id.as_ref()), "reference_body_frame_id":reference.body_frame_id,
        "model_antenna_frame_id":model.and_then(|m|m.antenna_frame_id.as_ref()), "reference_antenna_frame_id":reference.antenna_frame_id,
        "model_antenna_phase_centre_id":model.and_then(|m|m.antenna_phase_centre_id.as_ref()), "reference_antenna_phase_centre_id":reference.antenna_phase_centre_id,
        "model_sample_count":model.map(|_|poses.len()), "reference_sample_count":measured.len(),
        "epochs_with_residuals":model.map(|_|compared), "epochs":epochs,
        "residual_uncertainty":{"status":"unavailable","covariance":null,
            "reason":"The joint errors of the FEM solution and the telemetry reference were not supplied."},
        "field_provenance":{"derived":["model_utc","position_residual_ecef_m","phase_centre_separation_m","velocity_residual_ecef_m_s","body_rotation_difference_rad","antenna_rotation_difference_rad","model_sample_count","reference_sample_count","epochs_with_residuals"],
            "measured":["reference_utc"],"decoded":[],"fitted_nuisance":[],"unavailable":["independent navigation accuracy"]}
    }))
}
