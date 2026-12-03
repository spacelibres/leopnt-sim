use serde_json::json;
use std::{env, fs, io};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [path] = args.as_slice() else {
        return Err("usage: ku_differential DIAGNOSTIC_ORBIT_CASE.json".into());
    };
    let case_json = fs::read_to_string(path)?;
    let request = json!({"operation":"ku_differential_trial", "case_json":case_json});
    let result = starlink_downlink::simulation::browser::execute(&serde_json::to_vec(&request)?)?;
    serde_json::to_writer_pretty(io::stdout().lock(), &result)?;
    Ok(())
}
