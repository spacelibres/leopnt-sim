//! Validate optional hardware timing and independent position evidence.
use super::{gps_ns, invalid, json, Deserialize, Result, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReferenceInput {
    pps: Option<PpsInput>,
    independent_position: Option<PositionInput>,
    query_utc: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PpsInput {
    source: String,
    nominal_sample_rate_hz: Option<u64>,
    edges: Vec<PpsEdge>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PpsEdge {
    utc: String,
    absolute_sample_index: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PositionInput {
    source: String,
    samples: Vec<PositionSample>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PositionSample {
    utc: String,
    position_ecef_m: [f64; 3],
    sigma_m: Option<f64>,
}

pub(super) fn assess(input: ReferenceInput) -> Result<Value> {
    let query = input.query_utc.as_deref().map(gps_ns).transpose()?;
    Ok(json!({
        "query_utc":input.query_utc,
        "adc_timing":timing(input.pps)?,
        "independent_position":position(input.independent_position, query)?,
    }))
}

fn timing(input: Option<PpsInput>) -> Result<Value> {
    let Some(input) = input.filter(|input| !input.edges.is_empty()) else {
        return Ok(
            json!({"status":"unavailable","reason":"no hardware PPS/ADC anchors",
            "anchor":null,"observed_mean_sample_rate_hz":null,"relative_rate_error_ppb":null}),
        );
    };
    if input.source.trim().is_empty() || input.nominal_sample_rate_hz == Some(0) {
        return Err(invalid("invalid PPS source or nominal ADC sample rate"));
    }
    let mut edges = input.edges.iter().map(|edge| {
        let gps = gps_ns(&edge.utc)?;
        if gps % 1_000_000_000 != 0 {
            return Err(invalid("PPS edge UTC must identify a whole second"));
        }
        Ok((gps, edge.absolute_sample_index))
    });
    let first = edges.next().transpose()?.expect("nonempty edges");
    let mut last = first;
    for edge in edges {
        let edge = edge?;
        if edge.0 <= last.0 || edge.1 <= last.1 {
            return Err(invalid(
                "PPS UTC and absolute ADC indices must strictly increase",
            ));
        }
        last = edge;
    }
    let observed =
        (last != first).then(|| (last.1 - first.1) as f64 * 1e9 / (last.0 - first.0) as f64);
    let drift = observed
        .zip(input.nominal_sample_rate_hz)
        .map(|(observed, nominal)| 1e9 * (observed - nominal as f64) / nominal as f64);
    Ok(json!({
        "status":"available","provenance":"hardware_edge_input","source":input.source,
        "anchor":{"utc":input.edges[0].utc,"gps_ns":first.0.to_string(),
                  "absolute_sample_index":first.1.to_string()},
        "edge_count":input.edges.len(),"observed_mean_sample_rate_hz":observed,
        "relative_rate_error_ppb":drift,"rate_provenance":"derived",
        "rate_reason":if observed.is_none() {Some("one PPS edge provides an anchor only")} else {None},
    }))
}

fn position(input: Option<PositionInput>, query: Option<u64>) -> Result<Value> {
    let Some(input) = input.filter(|input| !input.samples.is_empty()) else {
        return Ok(
            json!({"status":"unavailable","reason":"no independent reference position",
            "position_ecef_m":null,"sigma_m":null}),
        );
    };
    if input.source.trim().is_empty() {
        return Err(invalid("an independent position source is required"));
    }
    let mut previous = None;
    let mut matched = None;
    for sample in &input.samples {
        let gps = gps_ns(&sample.utc)?;
        if previous.is_some_and(|previous| previous >= gps)
            || !super::gnss_broadcast::checked_ecef(sample.position_ecef_m)
            || sample
                .sigma_m
                .is_some_and(|sigma| !sigma.is_finite() || sigma <= 0.0)
        {
            return Err(invalid(
                "invalid reference position, uncertainty, or UTC ordering",
            ));
        }
        if Some(gps) == query {
            matched = Some(sample);
        }
        previous = Some(gps);
    }
    Ok(json!({
        "status":if matched.is_some() { "available" } else { "unavailable" },
        "provenance":"independent_position_input","source":input.source,
        "sample_count":input.samples.len(),
        "position_ecef_m":matched.map(|sample| sample.position_ecef_m),
        "sigma_m":matched.and_then(|sample| sample.sigma_m),
        "reason":if query.is_none() {Some("provide the comparison UTC")}
                 else if matched.is_none() {Some("no reference position at the exact UTC")}
                 else {None},
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_noncoincident_evidence_stays_unavailable() {
        let empty: ReferenceInput = serde_json::from_value(json!({})).unwrap();
        let out = assess(empty).unwrap();
        assert!(out["adc_timing"]["anchor"].is_null());
        assert!(out["independent_position"]["position_ecef_m"].is_null());

        let mut input = json!({
            "query_utc":"2026-12-05T08:08:31.500Z",
            "pps":{"source":"synthetic unit fixture","nominal_sample_rate_hz":250000000,"edges":[
                {"utc":"2026-12-05T08:08:31Z","absolute_sample_index":1000},
                {"utc":"2026-12-05T08:08:32Z","absolute_sample_index":250001001}]},
            "independent_position":{"source":"synthetic unit fixture","samples":[
                {"utc":"2026-12-05T08:08:31Z","position_ecef_m":[6378137,0,0],"sigma_m":0.01}]}
        });
        let out = assess(serde_json::from_value(input.clone()).unwrap()).unwrap();
        assert_eq!(
            out["adc_timing"]["observed_mean_sample_rate_hz"],
            250000001.0
        );
        assert_eq!(out["adc_timing"]["relative_rate_error_ppb"], 4.0);
        assert_eq!(out["independent_position"]["status"], "unavailable");
        assert!(out["independent_position"]["position_ecef_m"].is_null());

        input["query_utc"] = json!("2026-12-05T08:08:31Z");
        let out = assess(serde_json::from_value(input.clone()).unwrap()).unwrap();
        assert_eq!(
            out["independent_position"]["position_ecef_m"],
            json!([6378137.0, 0.0, 0.0])
        );

        input["pps"]["edges"][1]["absolute_sample_index"] = json!(1000);
        assert!(assess(serde_json::from_value(input).unwrap()).is_err());
    }
}
