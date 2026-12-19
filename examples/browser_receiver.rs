//! Streaming browser entry to the same SigMF receiver used by starlink-unpack.
//! The worker handles File reads. No JS decoder or capture-specific result table.
#[cfg(target_arch = "wasm32")]
mod browser {
    use serde::Deserialize;
    use serde_json::{json, Value};
    use starlink_downlink::iq::sigmf::Recording;
    use starlink_downlink::navigation;
    use starlink_downlink::receiver::locks::{LockReport, ReceiverLog};
    use starlink_downlink::simulation::{
        self,
        flight::{self, Antenna, Flight, PoseSource},
    };
    use starlink_downlink::{ephemeris::ocm::parse_ocm, scenario::OcmInput};
    use std::{
        cell::RefCell,
        io::{self, Read, Write},
        path::Path,
    };

    #[link(wasm_import_module = "receiver")]
    extern "C" {
        fn read_iq(target: *mut u8, capacity: usize) -> i32;
        fn output_line(bytes: *const u8, len: usize);
    }

    thread_local! { static REQUEST: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) }; }

    #[no_mangle]
    pub extern "C" fn reserve_request(len: usize) -> *mut u8 {
        REQUEST.with_borrow_mut(|bytes| {
            bytes.resize(len, 0);
            bytes.as_mut_ptr()
        })
    }

    struct FileStream;
    impl Read for FileStream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            // SAFETY: the synchronous host call writes at most buf.len() bytes,
            // retaining no pointer after return.
            let n = unsafe { read_iq(buf.as_mut_ptr(), buf.len()) };
            usize::try_from(n)
                .ok()
                .filter(|&n| n <= buf.len())
                .ok_or_else(|| io::Error::other("IQ file read failed"))
        }
    }
    #[derive(Default)]
    struct Events(Vec<u8>);
    impl Write for Events {
        fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
            let len = bytes.len();
            while let Some(i) = bytes.iter().position(|&x| x == b'\n') {
                self.0.extend_from_slice(&bytes[..i]);
                // SAFETY: output_line consumes the buffer synchronously.
                unsafe { output_line(self.0.as_ptr(), self.0.len()) };
                self.0.clear();
                bytes = &bytes[i + 1..];
            }
            self.0.extend_from_slice(bytes);
            Ok(len)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    #[derive(Deserialize)]
    struct Request {
        metadata_filename: String,
        dataset_filename: String,
        size: u64,
        metadata: String,
    }

    #[derive(Default)]
    struct FlightFiles {
        orbits: Vec<OcmInput>,
        telemetry: Option<Flight>,
        structural: Option<Flight>,
        antenna: Option<Antenna>,
        locks: Option<LockReport>,
        inputs: Vec<Value>,
    }

    fn insert_once<T>(slot: &mut Option<T>, value: T, kind: &str) -> Result<(), String> {
        if slot.is_some() {
            return Err(format!("重复输入 {kind}"));
        }
        *slot = Some(value);
        Ok(())
    }

    impl FlightFiles {
        fn add(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
            let input = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
            #[derive(Deserialize)]
            struct Kind<'a> {
                schema: &'a str,
            }
            let role = if input.trim_start().starts_with('{') {
                let kind: Kind = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
                match kind.schema {
                    "leopnt-flight/v1" => {
                        let pose: Flight =
                            serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
                        match pose.source_kind {
                            PoseSource::Telemetry => {
                                insert_once(&mut self.telemetry, pose, "telemetry")?;
                                "telemetry"
                            }
                            PoseSource::StructuralFem => {
                                insert_once(&mut self.structural, pose, "structural FEM")?;
                                "structural_fem"
                            }
                        }
                    }
                    "leopnt-antenna/v1" => {
                        let antenna = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
                        insert_once(&mut self.antenna, antenna, "antenna")?;
                        "antenna"
                    }
                    "leopnt-receiver-locks/v1" => {
                        let log: ReceiverLog =
                            serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
                        insert_once(
                            &mut self.locks,
                            log.evaluate().map_err(|e| e.to_string())?,
                            "receiver locks",
                        )?;
                        "receiver_locks"
                    }
                    schema => return Err(format!("不支持的数据模式 {schema}")),
                }
            } else {
                let ocm = parse_ocm(input).map_err(|e| e.to_string())?;
                self.orbits.push(OcmInput {
                    source: name.into(),
                    ocm,
                });
                "ocm"
            };
            let mut source = json!({"path":name,"role":role,"sha256":starlink_downlink::bits::sha256_hex(bytes)});
            if role == "ocm" {
                source["object_name"] = json!(self.orbits.last().and_then(|o| o.ocm.object_name()));
            }
            self.inputs.push(source);
            Ok(())
        }

        fn evaluate(self, gate_utc: Option<&str>) -> Result<Value, String> {
            let pose = self.structural.as_ref().or(self.telemetry.as_ref());
            if pose.is_none() && self.orbits.is_empty() && self.locks.is_none() {
                return Err("需要飞行姿态、OCM 或接收锁定日志".into());
            }
            let reference = self.structural.as_ref().and(self.telemetry.as_ref());
            let mut report = flight::evaluate_with_reference(
                &self.orbits,
                pose,
                self.antenna.as_ref(),
                0.,
                reference,
            )
            .map_err(|e| e.to_string())?;
            if let Some(mut locks) = self.locks {
                locks.bind_arrival_poses(
                    self.telemetry.as_ref(),
                    self.inputs
                        .iter()
                        .find(|f| f["role"] == "telemetry")
                        .and_then(|f| f["sha256"].as_str()),
                );
                locks
                    .bind_ranges(&self.orbits, &self.inputs)
                    .map_err(|e| e.to_string())?;
                if let Some(pose) = pose {
                    locks.attach(pose, &mut report).map_err(|e| e.to_string())?;
                } else {
                    report["receiver_log"] = json!(locks);
                }
            }
            let mut selected = std::collections::BTreeSet::new();
            for row in report["epochs"].as_array().into_iter().flatten().chain(
                report["receiver_log"]["snapshots"]
                    .as_array()
                    .into_iter()
                    .flatten(),
            ) {
                if let Some(utc) = row["utc"].as_str() {
                    selected.insert(
                        starlink_downlink::ephemeris::ocm::Epoch::parse_utc(utc)
                            .map_err(|e| e.to_string())?
                            .canonical_utc,
                    );
                }
            }
            if let Some(raw) = gate_utc {
                let utc = starlink_downlink::ephemeris::ocm::Epoch::parse_utc(raw)
                    .map_err(|e| e.to_string())?
                    .canonical_utc;
                selected.insert(utc.clone());
                let wanted = std::collections::BTreeSet::from([utc.clone()]);
                let mut digests: std::collections::BTreeMap<&str, Vec<&Value>> =
                    std::collections::BTreeMap::new();
                for (orbit, file) in self
                    .orbits
                    .iter()
                    .zip(self.inputs.iter().filter(|f| f["role"] == "ocm"))
                {
                    let states = starlink_downlink::scenario::printed_positions(
                        std::slice::from_ref(orbit),
                        Some(&wanted),
                    )
                    .map_err(|e| e.to_string())?;
                    if let Some(objects) = states.get(utc.as_str()) {
                        for &name in objects.keys() {
                            digests.entry(name).or_default().push(&file["sha256"]);
                        }
                    }
                }
                report["gate_orbit_sources"] = json!({"utc":utc,"objects":digests});
            }
            let timeline = starlink_downlink::scenario::printed_positions(
                &self.orbits,
                (!selected.is_empty()).then_some(&selected),
            )
            .map_err(|e| e.to_string())?;
            report["printed_positions_ecef_m"] = json!(timeline);
            report["field_provenance"]["printed_positions_ecef_m"] = "derived".into();
            for e in report["epochs"].as_array_mut().expect("flight epochs") {
                let t = starlink_downlink::ephemeris::ocm::Epoch::parse_utc(
                    e["utc"].as_str().expect("flight UTC"),
                )
                .map_err(|e| e.to_string())?;
                e["ocm_epoch_utc"] = json!(t.canonical_utc);
                e["position_ellipsoid_basis_ecef_m"] = if let Some(cov) = e
                    .get("position_covariance_ecef_m2")
                    .filter(|v| !v.is_null())
                {
                    let matrix = serde_json::from_value(cov.clone()).map_err(|e| e.to_string())?;
                    json!(flight::position_ellipsoid_basis(matrix).map_err(|e| e.to_string())?)
                } else {
                    Value::Null
                };
            }
            report["field_provenance"]["position_ellipsoid_basis_ecef_m"] = "derived".into();
            report["input_files"] = json!(self.inputs);
            report["mask_source"] = "geometric_horizon".into();
            Ok(report)
        }
    }
    thread_local! {static FLIGHT_FILES:RefCell<FlightFiles> = RefCell::default();}

    // Input buffer is filename UTF-8, NUL, then the untouched file bytes.
    // Separate calls keep a multi-OCM job from duplicating the raw file set.
    #[no_mangle]
    pub extern "C" fn add_flight_file() -> i32 {
        let result = REQUEST.with_borrow(|raw| {
            let i = raw
                .iter()
                .position(|&b| b == 0)
                .ok_or("missing input filename")?;
            let name = std::str::from_utf8(&raw[..i]).map_err(|e| e.to_string())?;
            FLIGHT_FILES.with_borrow_mut(|files| {
                files
                    .add(name, &raw[i + 1..])
                    .map_err(|e| format!("{name}: {e}"))
            })
        });
        status(result)
    }
    #[no_mangle]
    pub extern "C" fn finish_flight_files() -> i32 {
        let result = REQUEST
            .with_borrow(|bytes| {
                let utc = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
                FLIGHT_FILES
                    .take()
                    .evaluate((!utc.is_empty()).then_some(utc))
            })
            .and_then(|report| {
                writeln!(
                    Events::default(),
                    "{}",
                    json!({"event":"flight_evidence","report":report})
                )
                .map_err(|e| e.to_string())
            });
        status(result)
    }
    fn status(result: Result<(), String>) -> i32 {
        if let Err(reason) = result {
            let _ = writeln!(
                Events::default(),
                "{}",
                json!({"event":"error","reason":reason})
            );
            return 1;
        }
        0
    }

    #[derive(Deserialize)]
    #[serde(tag = "operation", rename_all = "snake_case")]
    enum NavigationRequest {
        RangeCandidates {
            observations: Vec<navigation::RangeObservation>,
            rotating: bool,
        },
        RefineRanges {
            observations: Vec<navigation::RangeObservation>,
            rotating: bool,
            initial: [f64; 4],
            search_center: Option<[f64; 3]>,
            allow_refinement: bool,
        },
        PositionEllipsoid {
            covariance: [[f64; 3]; 3],
        },
        LocalRangeProjection {
            responses: Vec<[f64; 3]>,
            axes: [[f64; 3]; 3],
        },
        InitialCovariance {
            horizontal: f64,
            vertical: f64,
            velocity: f64,
        },
        PropagateCovariance {
            prior: navigation::inertial::Covariance,
            dt: f64,
        },
        ConditionOnPosition {
            prior: navigation::inertial::Covariance,
            innovation: [f64; 3],
            noise: [[f64; 3]; 3],
        },
        ReceiverCorrection {
            input: navigation::inertial::CorrectionInput,
        },
    }

    #[no_mangle]
    pub extern "C" fn calculate_navigation() -> i32 {
        status(REQUEST.with_borrow(|bytes| {
            use navigation::inertial;
            use NavigationRequest::*;
            let request: NavigationRequest =
                serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
            let value = match request {
                RangeCandidates {
                    observations,
                    rotating,
                } => json!(navigation::range_candidates(&observations, rotating)),
                RefineRanges {
                    observations,
                    rotating,
                    initial,
                    search_center,
                    allow_refinement,
                } => json!(navigation::refine_ranges(
                    &observations,
                    rotating,
                    initial,
                    search_center,
                    allow_refinement
                )),
                PositionEllipsoid { covariance } => {
                    json!(navigation::position_ellipsoid(covariance))
                }
                LocalRangeProjection { responses, axes } => {
                    json!(navigation::local_range_projection(&responses, axes))
                }
                InitialCovariance {
                    horizontal,
                    vertical,
                    velocity,
                } => json!(inertial::initial_covariance(horizontal, vertical, velocity)),
                PropagateCovariance { prior, dt } => {
                    json!(inertial::propagate_covariance(&prior, dt))
                }
                ConditionOnPosition {
                    prior,
                    innovation,
                    noise,
                } => json!(inertial::condition_on_position(&prior, innovation, noise)),
                ReceiverCorrection { input } => json!(inertial::receiver_correction(input)),
            };
            writeln!(
                Events::default(),
                "{}",
                json!({"event": "navigation", "value": value})
            )
            .map_err(|error| error.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn replay_orbit() -> i32 {
        status(REQUEST.with_borrow(|raw| {
            let sep = raw
                .iter()
                .position(|b| *b == 0)
                .ok_or("missing OCM payload")?;
            let wanted: Vec<String> =
                serde_json::from_slice(&raw[..sep]).map_err(|e| e.to_string())?;
            let source = starlink_downlink::scenario::replay_ocm_states(&raw[sep + 1..], &wanted)
                .map_err(|e| e.to_string())?;
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"replay_orbit", "source":source})
            )
            .map_err(|e| e.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn inspect_ku_rover() -> i32 {
        status(REQUEST.with_borrow(|raw| {
            let mut parts = raw.splitn(4, |&b| b == 0);
            let input: Value = serde_json::from_slice(parts.next().ok_or("missing rover request")?)
                .map_err(|e| e.to_string())?;
            let reference = parts.next().ok_or("missing reference report")?;
            let settings = parts.next().ok_or("missing rover settings")?;
            let windows = input["windows"].as_array().ok_or("missing IQ windows")?;
            let report = starlink_downlink::iq::station_pair::rover::inspect_with_emission_artifact(
                reference,
                settings,
                &input["end"],
                windows,
                &input["pps"],
                parts.next(),
            );
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"ku_rover", "report":report})
            )
            .map_err(|e| e.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn inspect_station_pair() -> i32 {
        status(REQUEST.with_borrow(|raw| {
            let mut parts = raw.splitn(5, |&b| b == 0);
            let header: Value =
                serde_json::from_slice(parts.next().ok_or("missing pair settings")?)
                    .map_err(|e| e.to_string())?;
            let first = parts.next().ok_or("missing reference station report")?;
            let second = parts.next().ok_or("missing second station report")?;
            let limit = header["additional_margin_ns"]
                .as_f64()
                .ok_or("missing association margin")?;
            let compare_rate = header["assume_common_emission_rate"]
                .as_bool()
                .unwrap_or(false);
            let change_settings = serde_json::from_value(header["closure_change_settings"].clone())
                .map_err(|error| error.to_string())?;
            let emission_files = match (parts.next(), parts.next()) {
                (Some(manifest), Some(artifact)) => Some((manifest, artifact)),
                (None, None) => None,
                _ => return Err("missing independent emission artifact".into()),
            };
            let orbit_age_manifest = header["orbit_state_age_manifest"].as_str().map(str::as_bytes);
            let report = starlink_downlink::iq::station_pair::inspect_with_orbit_age(
                first,
                second,
                limit,
                compare_rate,
                emission_files,
                change_settings,
                orbit_age_manifest,
            );
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"ku_station_pair", "report":report})
            )
            .map_err(|e| e.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn inspect_ku_site() -> i32 {
        status(REQUEST.with_borrow(|raw| {
            let separator = raw
                .iter()
                .position(|b| *b == 0)
                .ok_or("missing site file")?;
            let input: Value =
                serde_json::from_slice(&raw[..separator]).map_err(|e| e.to_string())?;
            let windows = input["windows"].as_array().ok_or("missing IQ windows")?;
            let report = starlink_downlink::iq::fixed_site::inspect(
                &raw[separator + 1..],
                &input["end"],
                windows,
                &input["pps"],
            );
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"ku_fixed_site", "report":report})
            )
            .map_err(|e| e.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn inspect_adc_pps() -> i32 {
        status(REQUEST.with_borrow(|raw| {
            let separator = raw.iter().position(|b| *b == 0).ok_or("missing PPS log")?;
            let input: Value =
                serde_json::from_slice(&raw[..separator]).map_err(|e| e.to_string())?;
            let windows = input["windows"].as_array().ok_or("missing IQ windows")?;
            let timing =
                starlink_downlink::iq::pps::inspect(&raw[separator + 1..], &input["end"], windows);
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"adc_pps_timing", "timing":timing})
            )
            .map_err(|e| e.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn check_adc_clock() -> i32 {
        status(REQUEST.with_borrow(|raw| {
            let input: serde_json::Value =
                serde_json::from_slice(raw).map_err(|e| e.to_string())?;
            let records = input["records"].as_array().ok_or("missing IQ records")?;
            let check = starlink_downlink::receiver::locks::recording_clock_check(
                &input["log"],
                input["log_digest"].as_str(),
                &input["dataset"],
                records.iter(),
            );
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"iq_clock_check","check":check})
            )
            .map_err(|e| e.to_string())
        }))
    }
    #[no_mangle]
    pub extern "C" fn receive_code5_gate() -> i32 {
        status(REQUEST.with_borrow(|b| {
            let event =
                starlink_downlink::iq::sigmf::decode_code5_gate(b).map_err(|e| e.to_string())?;
            writeln!(Events::default(), "{event}").map_err(|e| e.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn receive_passive_adc(
        first_sample: u64,
        adc_gps_origin_ns: u64,
        sigma_m: f64,
        phase_speed_bound_m_s: f64,
        fractional: u32,
    ) -> i32 {
        status(REQUEST.with_borrow(|bytes| {
            let event = starlink_downlink::iq::sigmf::decode_passive_adc_timing(
                bytes,
                first_sample,
                adc_gps_origin_ns,
                sigma_m,
                phase_speed_bound_m_s,
                fractional != 0,
            )
            .map_err(|e| e.to_string())?;
            writeln!(Events::default(), "{event}").map_err(|e| e.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn passive_active_adc() -> u64 {
        REQUEST.with_borrow(|b| {
            starlink_downlink::iq::sigmf::active_adc_samples(b)
                .map_or(0, |(first, end)| ((end as u64) << 32) | first as u64)
        })
    }

    // A waterfall worker owns one instance for one verified capture window.
    // Hash all interleaved bytes, even lanes and short tails excluded from the spectrum.
    thread_local! {
        static SPECTRUM: RefCell<starlink_downlink::iq::spectrum::HannSpectrum> = RefCell::default();
        static POWER: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
        static WINDOW_HASH: RefCell<sha2::Sha256> = RefCell::default();
    }

    #[no_mangle]
    pub extern "C" fn waterfall_row(channels: usize, lane: usize) -> *const f32 {
        use sha2::Digest;
        REQUEST.with_borrow(|raw| {
            WINDOW_HASH.with_borrow_mut(|hash| hash.update(raw));
            let density = SPECTRUM.with_borrow_mut(|s| s.interleaved_row(raw, channels, lane));
            density.map_or(std::ptr::null(), |row| {
                POWER.with_borrow_mut(|out| {
                    *out = row;
                    out.as_ptr()
                })
            })
        })
    }

    #[no_mangle]
    pub extern "C" fn waterfall_window_digest() -> *const u8 {
        use sha2::Digest;
        let digest = WINDOW_HASH.with_borrow_mut(|hash| hash.finalize_reset());
        REQUEST.with_borrow_mut(|bytes| {
            bytes.clear();
            bytes.extend_from_slice(&digest);
            bytes.as_ptr()
        })
    }

    thread_local! {
        static SIM_VECTOR: RefCell<[f64; 4]> = const { RefCell::new([0.0; 4]) };
        static PORT_MIXER: RefCell<simulation::port_mixer::PortMixer> = RefCell::default();
    }

    thread_local! {
        static PHYSICS_INPUT: RefCell<[f64; 59]> = const { RefCell::new([0.0; 59]) };
        static PHYSICS_OUTPUT: RefCell<[f64; 24]> = const { RefCell::new([0.0; 24]) };
    }

    #[no_mangle]
    pub extern "C" fn physics_input() -> *mut f64 {
        PHYSICS_INPUT.with_borrow_mut(|input| input.as_mut_ptr())
    }

    thread_local! {
        static ORBIT_INPUT: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
        static ORBIT_OUTPUT: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    }

    #[no_mangle]
    pub extern "C" fn reserve_orbit_input(len: usize) -> *mut f64 {
        ORBIT_INPUT.with_borrow_mut(|values| {
            values.resize(len, 0.0);
            values.as_mut_ptr()
        })
    }

    #[no_mangle]
    pub extern "C" fn build_orbit_track(span: f64, anchored_end: u32) -> *const f64 {
        use starlink_downlink::simulation::orbit_display::build_track;
        let track = ORBIT_INPUT.with_borrow(|input| build_track(input, span, anchored_end != 0));
        ORBIT_OUTPUT.with_borrow_mut(|output| match track {
            Some(track) => {
                *output = track;
                output.as_ptr()
            }
            None => std::ptr::null(),
        })
    }

    #[no_mangle]
    pub extern "C" fn sample_orbit_positions(span: f64, elapsed: f64) -> *const f64 {
        sample_orbit(
            span,
            elapsed,
            starlink_downlink::simulation::orbit_display::positions_at,
        )
    }

    #[no_mangle]
    pub extern "C" fn sample_orbit_states(span: f64, elapsed: f64) -> *const f64 {
        sample_orbit(
            span,
            elapsed,
            starlink_downlink::simulation::orbit_display::states_at,
        )
    }

    fn sample_orbit(
        span: f64,
        elapsed: f64,
        sample: fn(&[f64], f64, f64, &mut Vec<f64>) -> bool,
    ) -> *const f64 {
        ORBIT_INPUT.with_borrow(|input| {
            ORBIT_OUTPUT.with_borrow_mut(|output| {
                if sample(input, span, elapsed, output) {
                    output.as_ptr()
                } else {
                    std::ptr::null()
                }
            })
        })
    }

    #[no_mangle]
    pub extern "C" fn orbit_output_len() -> usize {
        ORBIT_OUTPUT.with_borrow(Vec::len)
    }

    fn physics_output(values: &[f64]) -> *const f64 {
        PHYSICS_OUTPUT.with_borrow_mut(|out| {
            out[..values.len()].copy_from_slice(values);
            out.as_ptr()
        })
    }

    #[no_mangle]
    pub extern "C" fn fast_airframe_step() -> *const f64 {
        PHYSICS_INPUT.with_borrow(|input| {
            simulation::airframe::packed_step(input)
                .map_or(std::ptr::null(), |v| physics_output(&v))
        })
    }

    #[no_mangle]
    pub extern "C" fn fast_airframe_loads() -> *const f64 {
        PHYSICS_INPUT.with_borrow(|input| {
            simulation::airframe::packed_loads(input)
                .map_or(std::ptr::null(), |v| physics_output(&v))
        })
    }

    #[no_mangle]
    pub extern "C" fn fast_antenna_load() -> *const f64 {
        PHYSICS_INPUT.with_borrow(|input| physics_output(&simulation::antenna::packed_load(input)))
    }

    fn sim_vector(value: [f64; 4]) -> *const f64 {
        SIM_VECTOR.with_borrow_mut(|out| {
            *out = value;
            out.as_ptr()
        })
    }

    #[no_mangle]
    pub extern "C" fn calculate_simulation() -> i32 {
        status(REQUEST.with_borrow(|bytes| {
            let value = simulation::browser::execute(bytes)?;
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"simulation","value":value})
            )
            .map_err(|error| error.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn inspect_gnss_serial() -> i32 {
        status(REQUEST.with_borrow(|bytes| {
            let value = starlink_downlink::gnss_serial::inspect(bytes);
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"gnss_serial","value":value})
            )
            .map_err(|error| error.to_string())
        }))
    }

    thread_local! {
        static KU_TRANSMITTER: RefCell<Option<simulation::gnss_ku::LiveTransmitter>> =
            const { RefCell::new(None) };
    }

    #[no_mangle]
    pub extern "C" fn prepare_gnss_ku_transmitter() -> i32 {
        status((|| {
            let tx = REQUEST
                .with_borrow(|bytes| simulation::gnss_ku::LiveTransmitter::prepare(bytes))
                .map_err(|e| e.to_string())?;
            let metadata = tx.metadata();
            KU_TRANSMITTER.set(Some(tx));
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"ku_transmitter","value":metadata})
            )
            .map_err(|e| e.to_string())
        })())
    }

    #[no_mangle]
    pub extern "C" fn generate_gnss_ku_window(period: usize) -> i32 {
        status((|| {
            let (iq, metadata) = KU_TRANSMITTER.with_borrow(|tx| {
                tx.as_ref()
                    .ok_or_else(|| "Ku transmitter is not prepared".to_string())?
                    .generate(period)
                    .map_err(|e| e.to_string())
            })?;
            REQUEST.with_borrow_mut(|bytes| {
                *bytes = iq;
                writeln!(
                    Events::default(),
                    "{}",
                    json!({
                        "event":"ku_window","value":metadata,"ptr":bytes.as_ptr() as usize,
                        "length":bytes.len(),
                    })
                )
                .map_err(|e| e.to_string())
            })
        })())
    }

    #[no_mangle]
    pub extern "C" fn receive_gnss_ku_window(first: u64, clock: u64) -> i32 {
        status(REQUEST.with_borrow(|iq| {
            let result =
                simulation::gnss_ku::receive_window(iq, first, clock).map_err(|e| e.to_string())?;
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"ku_receive","value":result})
            )
            .map_err(|e| e.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn light_time_step(
        sx: f64,
        sy: f64,
        sz: f64,
        rx: f64,
        ry: f64,
        rz: f64,
        transit: f64,
    ) -> *const f64 {
        sim_vector(simulation::propagation::light_step(
            [sx, sy, sz],
            [rx, ry, rz],
            transit,
        ))
    }

    #[no_mangle]
    pub extern "C" fn light_time_rate(
        sx: f64,
        sy: f64,
        sz: f64,
        rx: f64,
        ry: f64,
        rz: f64,
        range: f64,
        transit: f64,
        svx: f64,
        svy: f64,
        svz: f64,
        rvx: f64,
        rvy: f64,
        rvz: f64,
    ) -> f64 {
        simulation::propagation::range_rate(
            [sx, sy, sz],
            [rx, ry, rz],
            range,
            transit,
            [svx, svy, svz],
            [rvx, rvy, rvz],
        )
        .unwrap_or(f64::NAN)
    }

    #[no_mangle]
    pub extern "C" fn antenna_beam_step(
        q: f64,
        v: f64,
        prior_base: f64,
        prior_spin: f64,
        next_base: f64,
        next_spin: f64,
        h: f64,
        w: f64,
        z: f64,
    ) -> *const f64 {
        simulation::antenna::advance(q, v, prior_base, prior_spin, next_base, next_spin, h, w, z)
            .map_or(std::ptr::null(), |[u, v]| sim_vector([u, v, 0.0, 0.0]))
    }

    #[no_mangle]
    pub extern "C" fn start_code5_port(samples: usize) -> i32 {
        status(
            PORT_MIXER
                .with_borrow_mut(|port| port.reset(samples))
                .map_err(str::to_string),
        )
    }

    #[no_mangle]
    pub extern "C" fn mix_code5_port(
        delay: usize,
        range: f64,
        range_rate: f64,
        frequency: f64,
        gain: f64,
        arrival_fraction: f64,
    ) -> i32 {
        status(REQUEST.with_borrow(|waveform| {
            let runs = PORT_MIXER.with_borrow_mut(|port| {
                port.add_at_fraction(
                    waveform,
                    delay,
                    range,
                    range_rate,
                    frequency,
                    gain,
                    arrival_fraction,
                )
            })?;
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"port_runs","runs":runs})
            )
            .map_err(|error| error.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn finish_code5_port() -> i32 {
        status(REQUEST.with_borrow_mut(|bytes| {
            PORT_MIXER.with_borrow(|port| port.finish(bytes))?;
            writeln!(
                Events::default(),
                "{}",
                json!({
                    "event":"port_iq", "ptr":bytes.as_ptr() as usize, "length":bytes.len()
                })
            )
            .map_err(|error| error.to_string())
        }))
    }

    #[no_mangle]
    pub extern "C" fn code5_harmonic_grid() -> i32 {
        use starlink_downlink::receiver::{loaded_carriers, SUBCARRIER_SPACING_HZ};
        status(
            writeln!(
                Events::default(),
                "{}",
                json!({"event":"code5_grid",
            "first_bin":loaded_carriers().first(), "last_bin":loaded_carriers().last(),
            "spacing_hz":SUBCARRIER_SPACING_HZ,"adc_rate_hz":starlink_downlink::iq::SAMPLE_RATE_HZ})
            )
            .map_err(|e| e.to_string()),
        )
    }

    #[no_mangle]
    pub extern "C" fn make_code5_burst() -> i32 {
        use starlink_downlink::simulation::code5_burst::{
            modulate_path, EmissionState, Propagation,
        };
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Emission {
            diagnostic: bool,
            h1_hex: String,
            codewords_hex: Vec<String>,
            ocm: Option<EmissionState>,
            propagation: Option<Propagation>,
        }
        let result = REQUEST.with_borrow_mut(|bytes| -> Result<(), String> {
            let input: Emission = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
            if !input.diagnostic {
                return Err("Code 5 waveform generation requires a diagnostic input".into());
            }
            let burst = modulate_path(&input.h1_hex, &input.codewords_hex, input.ocm, input.propagation)
                .map_err(|e| e.to_string())?;
            let gps = burst.record.gps;
            let utc = starlink_downlink::gps::calibrate(gps.seconds, gps.nanoseconds).map_err(|e| e.to_string())?.utc_string;
            bytes.clear();
            for z in &burst.samples {
                bytes.extend(z.re.to_le_bytes());
                bytes.extend(z.im.to_le_bytes());
            }
            writeln!(Events::default(), "{}", json!({
                "event": "code5_source", "sample_count": burst.samples.len(), "allocation_sha256":burst.allocation_sha256,
                "fleet_number": burst.record.fleet_number,
                "message_utc": utc, "position_ecef_m":burst.record.orbital_state.position,
                "velocity_ecef_m_s":burst.record.orbital_state.velocity,
                "samples_ptr":bytes.as_ptr() as usize
            })).map_err(|e| e.to_string())
        });
        status(result)
    }

    #[no_mangle]
    pub extern "C" fn receive_file() -> i32 {
        receive(false)
    }

    #[no_mangle]
    pub extern "C" fn receive_fixed_dwells() -> i32 {
        receive(true)
    }

    #[no_mangle]
    pub extern "C" fn track_code5_file(mode: u32) -> i32 {
        let result = REQUEST.with_borrow(|raw| -> Result<(), String> {
            let recording = validated_recording(raw)?;
            let report = match mode {
                0 => recording.track_code5(FileStream),
                1 => recording.track_code5_reusing(FileStream),
                2 => recording.track_code5_fleets(FileStream),
                _ => return Err("unknown frame tracking mode".into()),
            }
            .map_err(|e| e.to_string())?;
            writeln!(Events::default(), "{report}").map_err(|e| e.to_string())
        });
        status(result)
    }

    fn validated_recording(raw: &[u8]) -> Result<Recording, String> {
        let job: Request = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
        let recording =
            Recording::from_metadata(Path::new(&job.metadata_filename), job.metadata.as_bytes())
                .map_err(|e| e.to_string())?;
        recording
            .validate_dataset(&job.dataset_filename, job.size)
            .map_err(|e| e.to_string())?;
        Ok(recording)
    }

    fn receive(fixed: bool) -> i32 {
        let result = REQUEST.with_borrow(|raw| -> Result<(), String> {
            let recording = validated_recording(raw)?;
            if fixed {
                recording.receive_fixed_dwells(FileStream, Events::default())
            } else {
                recording.receive_stream(FileStream, Events::default())
            }
            .map_err(|e| e.to_string())
        });
        status(result)
    }
}
