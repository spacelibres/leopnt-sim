# leopnt SigMF extension

The continuous diagnostic gate (v2/v3) and the v4 port gate use the first OCM epoch as their virtual ADC origin. For an elapsed TAI interval of `n` nanoseconds and an integral sample rate `f` in Hz, the latch index is `n*f/1000000000`. Export of a continuous v2/v3 gate and replay of a v2/v3 or v4 gate require an exact, safely representable integer sample index. The browser derives the interval from the original UTC labels and the bundled NAIF leap-second table. A fractional result makes the gate unavailable. An independently generated Code 5 burst records a local sample origin at its own emission epoch. A physical capture requires its own clock evidence.

## Fixed dwells on one ADC lane

The `stream250 --fixed-dwells` acquisition policy consumes each stored complex sample once in chronological order. Each SigMF capture segment starts its own dwell sequence. No samples outside a dwell enter its decoder. A window emits its earliest verified packet; multiple packets on the first rounded arrival tick produce an empty selection. `dwell_status` identifies `verified`, `no_verified_packet`, or `tied_first_arrivals`. The closing event declares `receiver_policy: "fixed_single_adc_dwells"` and `dwell_samples` (derived, complex samples). Window bounds, hashes, identity and fractional arrival offsets retain the continuous receiver's provenance.

On a clocked diagnostic codeword burst, the selected packet and its own measured peak can supply a range under the declared timing model. Raw hardware data without calibrated timing and per-path uncertainties yields no such observations. A full-window comparison is optional. When absent, the per-dwell comparison flag is null. Physical switching and reacquisition latency require hardware records.

## Mounted aperture and range rate at the individual PSS arrival (12.0.0)

The diagnostic header declares `port_model = te10_at_pss_arrival` and `envelope_model = constant_receive_time_range_rate` together with the v11 clock and moving-path declarations. Each transmitter uses its archived emission position and velocity. The generator solves the rotating-Earth vacuum path to the moving phase centre, then evaluates the modeled FEM mount at that arrival. Its axes determine the incoming direction, horizon and front-face tests, and per-harmonic voltage response. A transmitter can enter or leave the front hemisphere during propagation. Missing coverage or orientation prevents generating the affected capture. A visible path also requires velocities at both events.

For emission state `s`, reception position `x`, travel time `τ`, and the transmit-to-receive rotation `R(τ)`, let `d = (R s − x)/ρ` point from receiver to emitter. Differentiating `ρ = cτ` with respect to reception time gives

```text
dρ/dt_receive = d · (R v_emitter − v_receiver) / (1 + d · (R v_emitter − R′ s)/c)
```

Both input velocities are Earth-fixed at their own epochs. The instantaneous derivative sets the carrier offset and the envelope time scale for the short packet. The model holds the receive-event rate and antenna response constant within that packet. The current generator tests positive elevation above the WGS84 tangent plane at the receiving phase centre. Earlier generated files used the launch plane. Replay reads the stored voltage samples and timing declarations. Terrain masking, polarization, scattering, atmospheric delay and real oscillator behavior still require independent evidence.

The generated flight's private `portResponses` entry is marked `diagnostic: true` and `provenance: derived`. Its `range_rate_m_s` is positive for increasing path length, `boresight_enu` is the unit normal in the scenario's east, north and up axes, and `incidence_rad` is the angle from that normal to the arriving ray in radians. These values stay out of the SigMF header and navigation equations. The packet inspector joins the response to the verified recording, metadata, epoch and allocation. Importing the files alone leaves those simulation-only comparisons unavailable. The pilot interval obtained by fitting the IQ remains `fitted_nuisance`.

## Moving receive phase centre at the PSS (11.0.0)

The virtual transmitter places each PSS using its individual vacuum travel time to the integrated flight and FEM antenna trajectory. The archived satellite position is evaluated at emission. At trial delay τ the transmitter compares its rotated emission coordinates with the simulated phase centre at reception time t + τ. The same converged path sets the carrier phase at that PSS. Subsequent phase increments count samples from the burst arrival. Changing only the simulated receiver clock origin by an integer number of samples translates the voltage stream. Missing trajectory coverage prevents generating an affected capture.

The v11 header requires `model = common_pss_epoch_moving_phase_center`, `propagation_model = wgs84_rotating_earth` and the boolean `snapshot_ticks_equivalent`. For every modeled transmitter contributing a PSS to either schedule, the generator compares the two rounded arrival indices for the moving and emission-time-fixed receiver using identical clock and timing perturbations. The boolean describes this whole diagnostic capture. It supplies no per-satellite timing, position, velocity, allocation identity or channel assignment. A standalone importer reads this declaration from the metadata. It cannot validate the simulated trajectory independently from the IQ alone.

A true declaration permits the existing common-epoch position and clock estimator on independently decoded ranges under its nominal correctly detected integer-PSS measurement model. A false declaration preserves every measured peak, decoded fleet, beam centre and individual pseudorange. The common-state rank and coordinates are null, with `independent_receiver_motion_between_arrivals` missing. The same rule applies to the whole-window, fixed-dwell and four-satellite checks. The timing comparison is specific to virtual captures. Physical flight requires independent receiver timing and motion evidence.

The simulator can additionally join a measured peak to its transmitter schedule after decoding by capture/metadata digests, epoch, allocation digest and receive tick. `pss_timing_check.observations[].motion_tick_delta` is derived in ADC samples, moving schedule minus fixed schedule. A missing schedule or unmatched peak leaves this field null with a reason. The 3D flight ray and recording inspector display the result. The short burst retains its epoch-sampled antenna pattern and constant first-order range-rate model. It does not continuously recompute the aperture, path rate or atmospheric delays through every OFDM symbol. The pilot interval fit remains a nuisance parameter.

## Earth rotation during propagation (10.0.0)

The v10 diagnostic header retains the v9 port and envelope declarations. It additionally requires `propagation_model: "wgs84_rotating_earth"` on `leopnt:code5_bursts`. The native decoder propagates that declaration to each eligible range. Versions 6 through 9 retain their original geometric equations. Mixed or unrecognized propagation models cannot be jointly solved.

The transmitting satellite's ECEF coordinates come from the printed OCM epoch encoded in its Code 5. Let S be that emission position, X the receive antenna position held fixed for the timing model, c the speed of light, and R(t) the passive rotation through the Earth's nominal angular velocity times t about the polar axis. Each generated path solves r = ‖X − R(r/c)S‖. This range drives the integer PSS delay and the path phase reference before voltage summation and ADC quantization. The existing per-harmonic antenna gain and short-window Doppler slope use the emission epoch. The model uses the WGS 84 nominal angular velocity, with no measured Earth orientation parameters. [NGA defining parameters](https://earth-info.nga.mil/?action=wgs84&dir=wgs84) · [Emission and reception frames](https://gssc.esa.int/navipedia/index.php/Satellite_Coordinates_Computation)

At reception the inputs are decoded emission states, measured PSS peaks, the declared PSS timing contract and per-path uncertainty. Conditional on a receiver clock bias b in metres, each pseudorange P satisfies P = r + b. For testing branches, emitter coordinates R(P/c)S share a common rotation of the receiver coordinates R(b/c)X. The existing algebraic branch test applies in that frame, and the inverse common rotation restores each candidate to ECEF. The final weighted fit evaluates r at each trial X. Its gradient includes the dependence of R(r/c) on r. Auxiliary rotations use no flight truth, assumed receiver clock or interpolated satellite state. Independent height bounds can constrain eligible branches.

The 3D flight also traces a separate vacuum ray from the same decoded emission to the moving FEM phase centre. It solves for reception time using the integrated trajectory. `vacuum_path` is diagnostic. Its `transit_s` (seconds), `range_m`, `earth_rotation_delta_m`, `receiver_motion_delta_m` (metres) and two ECEF ray endpoints (metres) are derived. The first delta holds the antenna fixed during the converged transit. The second moves the antenna in the same reception frame. Missing geometry or a trajectory ending before reception makes every path quantity null with a reason. Antenna truth is accessible only to this comparison and simulation scoring. The joint receiver never consumes these ray endpoints.

`simulation_check.same_iq_without_rotation_error_m` is a derived diagnostic distance in metres. It compares a second, deliberately uncorrected solve of the same verified v10 ranges to the same epoch and digest-bound antenna reference. Missing truth, earlier formats or a nonunique solution yields null. No physical airborne accuracy is inferred. A fitted pilot interval remains a nuisance parameter.

The post-decode flight inspector matches `simulation_check.pss_timing_check` by the IQ SHA-512, raw metadata SHA-256, and transmit epoch. Each row also identifies its verified allocation SHA-256 and measured PSS sample index. `clock_corrected_pss_m` is derived by subtracting the configured virtual clock offset in metres from the IQ pseudorange. The 3D inspector computes `pss_minus_moving_path_m` by subtracting the simulated moving phase-centre vacuum range from that distance. Both quantities are diagnostic and use metres. Missing clock evidence leaves both null. Missing trajectory leaves the first available if the clock evidence matches and leaves the residual null. Range jitter and timing quantization remain in the comparison. These post-fit values do not enter navigation. The calibration reference is private to the generated case and is absent on standalone file import.

For four valid ranges, `four_range_branches.positive_distance_count` and `within_height_count` are derived counts of discrete range solutions before and after independent height screening. An unresolved branch equation leaves both counts null. An absent or invalid height constraint leaves the second null. Zero indicates that the equations or a supplied height interval excluded every candidate. The receiver reports the reason with the counts.

## Frequency-dependent mounted receive aperture (9.0.0)

The v9 diagnostic transmitter requires `port_model: "te10_per_received_harmonic"`
along with the v8 RF and v7 timing declarations. An earlier capture keeps
its original generation model and its recorded ADC bytes.

At each archived epoch the deformed mount rotates the satellite line of
sight into antenna coordinates. For harmonic index k, the one-way model
evaluates the port at `(fc + k·Δf)·(1 − range_rate/c)` in Hz. It takes the
spatial Fourier transform of the piecewise-linear TE₁₀ aperture eigenfield
and normalizes voltage magnitude to broadside under matched polarization.
The frequency grid comes from the same Rust source that synthesizes the
waveform. The finite aperture's frequency dependence follows the
[MIT aperture transform relations](https://ocw.mit.edu/courses/6-661-receivers-antennas-and-signals-spring-2003/893669e1e175fcba8c6c3674a7a79bee_lecture18.pdf).

The model applies these weights to the PSS useful symbol and its sign-inverted
prefix, SSS, pilots and allocated data. They enter the waveform before ADC
resampling, carrier rotation, summation and ci16 quantization. The supported
PSS grid spans −512 through +511. The ordinary OFDM grid loads 1020 tones,
including 16 pilots and 1004 nonpilot resources. A missing aperture field,
a front-side signal crossing a mode cutoff, or a harmonic outside the ADC
Nyquist interval makes that virtual capture unavailable.

The flight inspector binds the model curve to the generated file SHA-512
and decoded allocation SHA-256. Its first signed harmonic index, lower,
centre and upper receive frequencies (Hz), and per-harmonic relative
voltage (V/V) are **derived diagnostic outputs**. The measured ADC PSD and
modeled port voltage have independent vertical scales and frequency bins.
The gold trace scales to its minimum and maximum calculated voltages, with
the endpoint values printed. The receiver and position solver use only the recorded voltage,
timing declarations and decoded states. A standalone import can show the
v9 model declaration and PSD. It lacks the simulation's per-direction curve.

This is a steady-state scalar response per symbol. Pose and range rate are
held at the packet epoch. The common link-budget scale and count threshold
are referenced to the configured centre. Feed dispersion, cross-polarization,
airframe scattering and installed antenna calibration remain unmodeled.

## Diagnostic RF window and received packet spectrum (8.0.0)

A version 8 single-antenna Code 5 file declares
`rf_reference: "complex_baseband_center"` in addition to the v7 envelope
model. Its configured centre is the complex ADC zero frequency. The nominal
window is half-open, `[centre − Fs/2, centre + Fs/2)`. With a 250 MS/s complex
ADC and the user-specified 10.7–12.7 GHz band, valid centres include both
10.825 GHz and 12.575 GHz. The bundled **diagnostic** flight uses the band
midpoint, 11.700 GHz. No RF channel plan or hardware tuning observation is
used. The transmitter and reader reject a window crossing either edge.

`diagnostic_rf_window_hz` contains the two derived edges in Hz on diagnostic
replay. Earlier files lack this convention and return null with
`rf_window_reason`. Their original trial frequency and replay semantics are
preserved. The physical RF carrier remains unavailable. ADC edges describe
the nominal sampling window. Occupied RF bandwidth, out-of-band emissions,
analog filtering and absolute received power require separate measurements.
Version 8 evaluated the virtual waveguide antenna response at the configured centre.

Both native and browser receivers compute `verified_code5_records[].pss_spectrum`
from the same ADC lane as the decoded packet. Its first sample is the file
sample containing that packet's detected PSS. It uses 1000 consecutive
original I/Q pairs from the same capture segment. The estimator applies a
periodic Hann window and zero-pads that complete window to a 1024-point FFT,
matching a single periodogram in the reference waterfall.
In `pss_spectrum_analysis`, the window sample count and FFT bin count are
derived from this fixed estimator definition. In `pss_spectrum`,
`density_count2_per_hz` is measured in ADC count²/Hz. A short segment
returns null and a reason. A complete all-zero window returns zero density.
All incident signals on that lane contribute to the result.

Bin `j` has baseband frequency `−Fs/2 + j·Fs/1024`. The plot uses relative
MHz for the original capture and the declared diagnostic RF coordinates
for v8 flight captures. The original capture's sidecar separately reports
12075117197.1668 Hz as segment metadata and supplies no independent LO
calibration. Each displayed dB value is relative to 1 count²/Hz.
These 1024 analysis bins have 244140.625 Hz spacing. OFDM demodulation has a
separate symbol clock and its grid uses 234375 Hz spacing. The underlying
frequency convention follows the [DFT bin definition](https://numpy.org/doc/stable/reference/generated/numpy.fft.fftfreq.html).

## Moving Code 5 waveform on one antenna (7.0.0)

Version 7 retains the common transmit PSS epoch and the virtual receive-clock
contract below. It requires `envelope_model: "one_way_constant_range_rate"`.
Version 6 replays with its original constant symbol interval. The reader
rejects a version/model mismatch.

For each synthetic emitter let `v` be the signed line-of-sight range rate in
m/s at the archived OCM epoch, computed with the modeled antenna phase-centre
velocity. With increasing range positive and `c` the speed of light, the
first-order one-way source time advances by `a = 1 - v/c` per receiver second.
The generator evaluates its known 480 MS/s OFDM envelope at that source time on
the 250 MS/s ADC clock, starting at the scheduled arrival. The mixer applies
the corresponding carrier shift `-fc*v/c` at the configured diagnostic RF.
The virtual antenna sums the incident complex voltages before ci16 quantization.
Only the generated envelope is resampled. The OCM states and imported recording
keep their supplied samples. The packet model holds range rate and antenna
pose fixed. Versions 7 and 8 use one antenna gain across the packet and
version 9 evaluates the gain at each received harmonic. All three versions
omit acceleration within a burst, light-time iteration
and physical clock calibration. The receiver has no access to path rates.

Each verified record's `pilot_symbol_interval.offset_ppm` is the fitted FFT
symbol interval relative to nominal, in parts per million. A valid pilot
tracking fit has provenance `fitted_nuisance`. A missing fit has a null value,
provenance `unavailable` and a reason. The flight inspector compares this
fit with the interval shift derived from the virtual path, `1e6*(1/a - 1)`.
Sample-clock error and overlapping pilots also affect the fit. Positioning
continues to use the independently detected arrivals and decoded ECEF states.
The wideband frequency-scaling principle is discussed in
[the discussion of wideband Doppler in Remote Sensing](https://www.mdpi.com/2072-4292/16/10/1809).

## Independent Code 5 emissions on one antenna (6.0.0)

The required `leopnt` v6 extension declares `leopnt:code5_bursts`. Its diagnostic model is `common_pss_epoch_frozen_geometry`. All transmitters place the PSS at their decoded message epoch. Receiver storage sample zero uses that nominal epoch. The virtual receive clock may be biased. All ADC samples through the exclusive end of the window belong to one batch. Individual signal arrivals retain their own ticks.

The global header requires one ci16_le channel at 250 MS/s, zero storage offset and the complete dataset SHA-512. The sole segment starts at zero. The envelope declares the virtual clock identifier, epoch UTC, exclusive end sample, configured frequency in Hz, frequency source and optional independent delay jitter in metres. The physical RF carrier is null. These values are model inputs. Emitter identities, orbit vectors, aircraft state and pseudoranges are absent from the generated envelope.

The fleet ID and ECEF satellite and ground vectors in metres are decoded. The fractional PSS offset in ADC samples is measured. The receive tick is derived by rounding the measured PSS position onto the transmitter model's integer delay lattice. Pseudorange in metres is the tick times the speed of light divided by the sampling rate. The per-path sigma in metres combines the configured delay jitter and one uniform sample-quantization term in quadrature. The batch latch tick is the last stored sample. It identifies a frozen-state solve across distinct arrivals. Missing uncertainty, repeated eligible fleet arrivals and mismatched message epochs cannot yield independent ranges. The H3 reference and solution covariance are derived. The optional per-slot BPSK phase used for demodulation is a fitted nuisance angle in radians. Physical fleet association, uninterrupted tracking and flight accuracy are unavailable.

### Locating an arrival in the recording

Native and browser decoders publish `verified_code5_records[].retained_allocation` when a complete allocation has passed receiver validation. The object has `h1_hex` in transmitted header word order and `codewords_hex` in directory order (corrected codewords). SHA-256 over the concatenated bytes matches the record's allocation digest. A record without a verified digest has a null retained allocation. The same record contains the decoded ECEF position in metres (binary64) and velocity in metres per second (binary32, exactly widened to binary64 for JSON). Any nonfinite component withholds the respective vector. These fields carry spacecraft state from the payload.

A local capture can supply diagnostic transmitter templates to the flight globe. The pairing report lists the input digests and exact original OCM association per occurrence, including the allocation SHA-256, original storage sample-group index and zero-based ADC channel. A matched allocation is reverified before modulation. The resulting receiver sees only the new ADC and its diagnostic SigMF clock contract. Transmitter association and the historical capture digest travel separately for the post-decode audit. An ordinary capture without that contract still needs independent receiver observation times and ranges to support a position.

Native and browser receivers publish the same `verified_code5_records[].pss_sample`
on both imported hardware IQ and diagnostic IQ. Its `storage_index` counts
complex sample groups, including the file's declared offset. It identifies
the interval containing the measured fractional PSS peak by adding the
floor of `pss_sample_offset` to the owning window's first sample. When
the current capture segment declares `core:global_index`,
`original_stream_index` equals that index plus the storage displacement from
the segment start. Both fields are `derived` in samples per channel.
Indices are transported losslessly. Missing segment anchors or unrepresentable
indices yield null and a `missing_reason`. A declared zero is valid.
The original stream index alone supplies no receiver UTC, hardware lock or
pseudorange. In the flight log's content check, `occurrences[].pss_storage_sample`
and `pss_original_stream_sample` refer to these same two derived addresses in
samples per channel. [SigMF capture segments](https://sigmf.org/#captures-array)

In the common-epoch diagnostic model, the distance uses the nearest receive
tick and the virtual transmit PSS is at zero. The waveform excerpt starts at
the containing sample and retains the original interleaved int16 values from
the selected ADC. All incident transmitters contribute to this voltage.

## Continuous single-antenna flight recording (5.0.0)

The flight viewer exports one sample-interleaved ci16_le ADC at 250 MS/s. The virtual receive window starts at the transmitter schedule start and ends at the exclusive end of the displayed receiver gate. Within this window the epoch parameters specify a constant integer delay, complex amplitude at the latch and constant phase rate for each path. Each path is silent outside the finite reference transmission. One saturation and rounding step follows the voltage sum. This model holds amplitude and delay fixed throughout the window. Wideband time dilation and independent receiver noise are unmodelled.

The global object requires the `leopnt` extension version `5.0.0` with `optional: false`, a dataset SHA-512, one channel and one capture at file sample zero. The `leopnt:port_history` object declares the following fields.

| Field | Meaning and provenance |
| --- | --- |
| `diagnostic`, `model`, `clock_id` | Required values `true`, `shared_tape_frozen_epoch` and `virtual-receiver`. |
| `utc` | Virtual latch UTC, derived from the selected OCM epoch. The embedded donor message has its own decoded GPS time. |
| `start_tick`, `latch_tick`, `end_tick_exclusive` | Derived virtual sampling-clock counts in samples. File sample zero corresponds to `start_tick`, which can precede virtual clock zero. The interval exactly determines the dataset size. |
| `reference_sha256`, `donor_sha512` | Declared digests of the broadcast tape and its source recording. The archive manifest describes the original byte spans. The decoder independently verifies the received dataset SHA-512. |
| `diagnostic_frequency_hz`, `carrier_source`, `rf_carrier_hz` | Explicit scenario frequency in Hz with `user_supplied`, or null with `unavailable`. Actual RF carrier is always null. |

The ordinary native and browser receivers decode these bytes. Stream windows carry `diagnostic: true`. The verified end event includes the validated port metadata. The FEC/CRC-verified fleet, state and ground vector are decoded donor fields. A detected PSS offset is measured in file samples. The virtual paths replay a shared recording, so identified simulated transmitter count, independent ranges and receiver coordinates remain unavailable. The decoder fits no physical RF carrier. Older short recordings use the v4 reader below.

## Single antenna port (4.0.0)

The required v4 extension stores one virtual cochannel ADC using the same
ci16_le layout and 250 MS/s sample rate as the project reference. Each sample
is the sum of complex incident voltages, rounded and saturated once per I/Q
component. All configured transmitters share the same tape, timebase and
oscillator convention. This diagnostic adds no independent receiver noise.
Missing propagation input for an enabled possible contributor makes the
complete port unavailable. A muted transmitter contributes exactly zero.

`leopnt:antenna_port` records virtual UTC, clock ID, window start and latch
in sample ticks, tape SHA-256, diagnostic flag and trial-frequency provenance.
Virtual ticks and ADC words are derived model values. Reading the file decodes
the stored counts. The core SHA-512 covers that single stream. The core sample
rate is the declared diagnostic clock in Hz. A user-supplied trial carrier is
labelled in Hz and the physical RF carrier is null. Satellite names, independent
pseudoranges and a position are absent. Replay checks the bytes and the
independent tape before testing whether a single rotating/scaled template is
compatible with the IQ. The compatible tape offset is measured in complex
samples from its start. Gain and initial phase are nuisance parameters.
Silence, clipping, ambiguity and mixtures can all yield no unique match.
Even a compatible template cannot distinguish coincident transmissions of
the same waveform. Identity and simultaneous reception count remain null.
The shared Earth solver has zero identified range observations, rank zero
and no receiver point for this replay.

## Ideal channelized gates (1.0.0–3.0.0)

Version 3.0.0 records a common-clock flight with motion-induced carrier phase rotation. Version 2.0.0 describes common-clock recordings with a fixed template phase. Version 1.0.0 supports replay of the earlier individually tagged diagnostic pulses. The extension is required for interpreting the timing model. Version 1.2.6 of SigMF specifies the core recording format. [SigMF specification](https://sigmf.org/)

## Global field

`leopnt:gate` is an object. It accompanies one capture segment starting at sample zero, a positive core channel count, a SHA-512 dataset digest and a 250,000,000 samples/s ci16_le dataset. The data and metadata filenames share a stem. At each tick the dataset contains one little-endian signed 16-bit I and Q pair per lane in lane order. A gate models the parallel outputs of an ideal channelizer. It is not an on-air aggregate capture.

| Gate member | Meaning and units |
| --- | --- |
| diagnostic | Required true. |
| utc | Printed OCM UTC for the virtual latch geometry. The first stored ADC sample is timed by start_tick. |
| clock_id | Virtual clock session identifier `virtual-receiver`. |
| latch_tick, start_tick | Signed integral virtual-clock sample ticks within the simulation. The latch is inside the stored gate. |
| samples | Number of stored complex samples per lane. |
| sigma_m | Per-observation virtual pseudorange standard deviation in metres, including the ADC sample quantization term. |
| lanes | Ordered list. Each entry has an OCM object name in `object`, original OCM SHA-256 in `ocm_sha256` and an exact geometry digest in `state_sha256`. The latter covers the three ITRF2000 position components in metres as three consecutive little-endian IEEE-754 doubles. |
| lanes[].tx_tick | Version 1 only. Virtual emission tick for the tagged pulse. |
| broadcast | Versions 2 and 3. Common transmission `start_tick` in virtual sample ticks and `reference_sha256` for the complete source tape. |
| template_sha256 | Version 1 only. SHA-256 of the independent reference template in ci16_le format. |
| waveform_mode | Versions 1 and 2 support `exact_template` and `scaled_template`. Version 3 requires `doppler_template`. |
| unavailable_lanes | Required in version 3. OCM objects omitted from the ADC dataset and a reason for each omission. |
| rf_carrier_hz | Null. The measurement needed for a physical RF carrier is unavailable. |
| carrier_source | `unavailable` for the exact-template model and `user_supplied` for the configured FEM frequency. |
| diagnostic_frequency_hz, relative_threshold_db | Scaled and Doppler modes. Explicit trial frequency in Hz in the 10.7–12.7 GHz interval and relative amplitude threshold in dB. |

## Version 2 acquisition

The transmitter plays the same finite tape on each configured channel. The first transmitted sample is clocked one tape duration before the printed OCM epoch. The receiver saves a common window centered on that epoch, with time zero at the first archive epoch. A channel can contain simulated silence. Lane identity is a channelizer configuration input. The receiver must find a unique window in the independent tape before it can assign an emission tick. A version 2 or 3 lane carrying an individual `tx_tick` is rejected.

The case manifest records `source_spans[].first_complex_sample` and `sample_count` as derived zero-based sample offsets and lengths, plus the sampling rate in Hz, tape length and window length in complex samples. These last two lengths are diagnostic model settings or their derived counts. The recorded ADC counts are decoded little-endian integers. The receiver's `reference_sample` is measured from the virtual ADC data in zero-based complex samples along the tape. The range in metres is derived from the difference between the ADC start tick and the matched virtual transmission tick. Scaled matching uses the interval allowed by quantization for every component. Eligibility requires eight successive complex samples with nonzero I and Q to index the search, a complete unrailed window, a unique match and a gain lower bound at or above the configured threshold.

The finite tape concatenates full-length spans of an existing single-channel recording, including the noise in those bytes. All virtual channels use its independently declared clock. The archive supplies no calibration tying this synthetic schedule to on-air Starlink transmit time or to real multi-satellite pseudoranges.

## Version 3 acquisition

The narrowband simulation rotates the reference IQ before ADC quantization. The phase at the latch follows geometric propagation at the configured trial frequency. Its slope uses the same-epoch OCM velocity and the moving antenna phase centre. Each short acquisition has constant amplitude, envelope delay and frequency slope. The receiver receives no emitted phase, predicted shift, true velocity or range.

Magnitude ordering over 16 adjacent comparisons indexes the reference tape. A comparison is usable when its separation exceeds twice the complex quantization radius of √(1/2) ADC counts. The listener checks all samples against a common gain interval. It unwraps the phase of the received IQ times the conjugate reference, allowing any initial phase and a signed frequency within ± one quarter of the sampling rate. Each sample constrains the phase to the arc subtended by its quantization disk. Differences between all pairs must admit one common phase slope. These conservative bounds enclose quantization error under the diagnostic single-path model. Clipped data, a complex magnitude at or below one count, ambiguous reference offsets and inconsistent phases yield no range. The receiver only accepts a candidate whose gain lower bound passes the configured threshold.

`iq_frequency_shift_hz_bounds` is a measured interval in Hz relative to the stored reference. Its sign determines the flight view's approaching or receding link classification under this zero-oscillator-drift model. An interval crossing zero gives undetermined direction. `fitted_template_scale_bounds` is a dimensionless nuisance interval. Unknown satellite or phase-centre velocity removes the affected synthetic lane with an explicit reason. An existing v3 ADC recording can be decoded with the reference and the original position provenance alone.

## Provenance and missing data

For the single-port Code 5 source, the generator can separately retain which modeled paths contributed a nonzero complex voltage at each stored sample before ADC rounding. The exported SigMF pair omits that private simulation reference. A subsequent diagnostic comparison binds it to the IQ SHA-512, the original metadata SHA-256, the epoch and the window length. It reports derived path counts and zero-based, half-open complex-sample indices of the first peak. Without that matching generator reference the overlap fields are null. The receiver estimates neither individual component support nor simultaneous hardware locks from the summed bytes.

The emitted sample integers are derived in the virtual ADC model and become decoded integers when read from the file. Stored lengths, clock ticks, `sigma_m` and hashes are derived diagnostic fields. The object and OCM time come from decoded archive metadata. Trial frequency and threshold are explicit diagnostic settings. Recovered delays are measured from the supplied virtual IQ. The receiver fits a dimensionless template amplitude as a nuisance parameter in scaled mode. Simultaneous hardware lock, actual RF carrier and real aircraft accuracy are unavailable for this input.

Replay verifies the core dataset hash, independent template bytes, same-epoch object states and original orbit-source identity before extracting ranges. A submitted raw OCM must actually contain that exact UTC. Missing data, ambiguous matching and rank deficiency cannot create a position. A zero-lane epoch has no SigMF dataset. The format contains no true aircraft position, injected clock bias, solved coordinates, precomputed pseudoranges or preclassified channel hits.
