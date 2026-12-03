use starlink_downlink::simulation::compare_gnss_observations;
use std::{env, fs, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [path] = args.as_slice() else {
        eprintln!("用法：gnss-replay <5 Hz 运行日志.jsonl>");
        return ExitCode::from(2);
    };
    let result = fs::read_to_string(path)
        .map_err(|error| error.to_string())
        .and_then(|log| compare_gnss_observations(&log));
    match result {
        Ok(report) => {
            println!("{report:#}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}
