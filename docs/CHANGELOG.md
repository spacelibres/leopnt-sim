### Changelog
Every commit increments the patch version by exactly one and records the five sections below. Versions refer to the scientific project, not to a claimed decoding capability.
#### [0.0.470] - 2026-11-27
##### Purpose
*  Determine whether residual phase refinement improves exact physical block recovery beyond the full E449 receiver on the same captured Ku signal.
##### Changes
*  Add E457 with complementary carrier refinement, a reversed phase control, fixed receiver and erasures, methods bibliography, complete run and failure receipts, two focused tests and synchronized reports.
##### Scientific record
*  The 512-symbol erasure case rises from 303 to 382 exact blocks on both pilot masks, adding 79 and losing none. The reversed control recovers 83. The 768-symbol case has no common exact block. The only unrecovered block at 512 added erasures already has a 1440-bit unobserved suffix. Median fully visible parity rows after the 0, 512 and 768 erasures are 4096, 628 and 222.
##### Validation
*  911 unit tests pass. Final paired isolated runs match byte for byte at SHA-256 48ca4c02022ec8641520a7ac90f3d32fadf310e57e4192f46d8aaa7e680d2ee1 and leave canonical snapshots intact. Confirm 18 input and 1149 mask hashes, 6894 decoder states and 22276 phase records. Reproduce first-frame E449 decisions and independently recompute one raw block with both masks. Preserve two startup failures and two earlier runs flagged for a concurrent reference-index edit. Report coverage 457/457.
##### Limitations
*  This measures a single 250 MS/s Ku capture with synthetic erasures over previously checked blocks. The Code 28 phase gains in the separate 480 MS/s capture have not been tested with this decoder experiment. No new on-air payload is claimed. External orbital data are excluded.
#### [0.0.469] - 2026-11-27
##### Purpose
*  Compare blind constellation likelihood, its nearest-point approximation and known-symbol phase estimation on held carriers of two measured Ku captures.
##### Changes
*  Add E456, the initial and Code 5 anchored branches, three numerical regression tests, fixed primary literature and GNU Radio references, receipts for both pairs of isolated replays and the synchronized report.
##### Scientific record
*  Without a data phase anchor, the marginal likelihood raises the median held data error by 12.83% and 55.59%. Applying the phase from two earlier verified Code 5 blocks, the method reduces the error by 7.64% and 6.81%, with both interleaved masks improving in all 14 measured frames. The nearest-point approximation performs similarly and the rotated constellation fails on both captures after anchoring.
##### Validation
*  909 unit tests pass. Two isolated replays per setting match byte for byte and emit one artifact each with zero canonical mutations. SHA-256 values 72a2040ba17b6e225c0cf2177c0b731b8723dbadae8f599dd9214c55a6c1bf91 and 0b9ec1745fb6c86fcf2c1b309e22914a45fb47b4153628d153c0062931e0e052. Verify 25 input hashes, each set of 26010 slot-mask-method contributions, and 20 scalar reconstructions from the received samples. Report coverage 456/456.
##### Limitations
*  The Code 5 anchor was added after the negative initial result and needs wider capture validation. Format and target ranges are already known. The measures are carrier-level waveform errors and agreement with re-encoded references. No new FEC recovery, CRC pass, or payload fields are claimed. External orbit catalogs, TLE, and their derived trajectories are excluded.
#### [0.0.468] - 2026-11-27
##### Purpose
*  Test whether measured Code 5 position transitions coincide with timing, frequency-ratio or broadcast clock changes in the same Ku capture.
##### Changes
*  Add E455 with received-field extraction, same-second same-span matched controls, complete event and negative-control receipts, synchronized report and primary method references.
##### Scientific record
*  Of 38 measured position transitions, 29 have matched controls. Arrival residual magnitude medians are 29.069 ns and 42.843 ns for events and controls. Held frequency residuals do not reproduce the full-set direction. The projected geometric delay magnitude is at most 2.593 ps.
##### Validation
*  906 unit tests pass. Two isolated runs each emit one artifact and leave canonical evidence unmodified. Output SHA-256 9676a67136ff3438ca5b4789c13692d747443c6892d3ce3a787f4e6fede71bf2. Verify 11 input hashes, independently recompute 863 residual pairs of observables, check 27 assignment strata with dynamic programming, and enumerate grouped sign patterns. Audited replay reads exactly the 11 inputs and matches the digest. Four historical orbital comparison entry points are rejected. Report coverage 455/455.
##### Limitations
*  One Ku recording with author-estimated timing and frequency-ratio observables. Timing measurements cannot resolve the predicted geometric effect of millimeter motion. There are only two held seconds. Clock differences reuse the decoded timing record. External orbit catalogs, TLE, and their derived trajectories are excluded.
#### [0.0.467] - 2026-11-27
##### Purpose
*  Determine whether the periodic received-state mismatch manifests as a persistent position step or a resolvable velocity change.
##### Changes
*  Add E454 irregular-time polynomial replay, endpoint exclusion, fixed and observed partitions, velocity rounding bounds, source register and synchronized report.
##### Scientific record
*  All 38 E453 anomalous intervals retain millimeter position steps when both defining endpoints are withheld from neighborhood fits. Seven-point cubic same-side endpoint error has median 1.98 nm versus 5.187 mm on the opposite side. Broadcast velocity changes remain inside componentwise representation bounds. Within measured segments, cubic holdout position RMS median is 0.996 micrometers.
##### Validation
*  904 tests pass. Two isolated runs agree byte for byte at SHA-256 52af5bbd2ad6c1541f9f9422a1c69f685a65f38785dffa74329db0f80e11eeac. Verify four input hashes. Use independently scaled least squares to re-evaluate 1738 boundary and 624 arc views. Report coverage 454/454.
##### Limitations
*  Measurements are internal consistency checks from one Ku recording. Neighboring views share physical observations. Position fits condition on frozen observed boundaries or the previously selected cadence. Result does not establish absolute position accuracy, position interpolation algorithm, or a physical maneuver. No external orbital data is used.
#### [0.0.466] - 2026-11-27
##### Purpose
*  Test whether the received position, velocity and time fields show cadence-dependent continuity residuals using only directly observed Ku records.
##### Changes
*  Add E453 raw field and mask replay, position-minus-velocity displacement comparison, rounding budget, transverse projection, whole-second cadence split, resource links, tests and synchronized report.
##### Scientific record
*  Qin has 38 of 900 intervals with 2.128 to 8.207 mm residual and all have at least 1.460 mm transverse residual. A 150-frame phase-75 predictor matches eight of eight held events with zero false positives, and misses one calibration transition. The same-source 250 MS/s raw replay confirms one such interval. The independent 480 MS/s record is too short for a 200 ms cadence test.
##### Validation
*  903 tests pass. Two isolated runs are byte-identical at SHA-256 eefaaaf016910c7a83b6af63295c558dbbe3e178cd2206818e8de3bb9a3771b6. Verify four input hashes and independently re-read 944 direct states, 926 displacement residuals, 532 phase scores and eight common-epoch rows. Report coverage is 453/453.
##### Limitations
*  Cadence is scoped to one received timeline, and the period clue was seen before partitioning. Internal state continuity does not imply absolute positioning accuracy or a proven onboard refresh mechanism. No external orbital catalog is used.
#### [0.0.465] - 2026-11-27
##### Purpose
*  Determine the actual sample support and waveform evidence available for interference cancellation on the 28 weak Ku H2 windows.
##### Changes
*  Add E452 with measured sample interval mapping, cyclic-prefix lag, phase and offset controls, targeted MCS 57 replays with two disjoint masks, and synchronized research and result indexes.
##### Scientific record
*  Zero of 28 weak H2 windows overlap the ten E014 decoded frames. Thirteen windows have a separate main PSS and SSS match. CP pairing directly covers 92 to 96 of 2048 samples per FFT. Correct alignment has the lowest normalized CP residual in eight of those thirteen windows. None of four conditional MCS 57 blocks attains zero syndrome.
##### Validation
*  901 tests pass, report coverage is 452/452. Two isolated replays agree byte for byte at SHA-256 578042e6e40f1481c7a7d3c2c9f1a85ae91065829ae9a7c84278a28e94b9a624. Independently verify 16 input digests, 56 FFT window layouts, 140 IQ residuals, and eight disjoint mask selections. Preserve the first failed replay with missing frame-tail metadata.
##### Limitations
*  One received Ku recording. Unverified timing controls still contain measured RF. CP consistency does not measure isolated interference power or prove cancellation gain. No decoded H2 additions and no external orbital inputs.
#### [0.0.464] - 2026-11-27
##### Purpose
*  Determine whether prefix-trained complex noise models improve weak H2 reliability with the search space and list depth held fixed.
##### Changes
*  Add E451 with four metrics, a quadrature displacement control, triplet permutation, separate synthetic impulse trials, source references, test, and synchronized report.
##### Scientific record
*  All four metrics reproduce 18 of 18 measured legacy controls and yield zero three-view matches on 28 weak windows. Student t recovers 17 of 18 synthetic impulse cases versus three for real-only, but makes a different CRC-valid wrong selection on a known weak window.
##### Validation
*  899 tests pass. Two isolated runs agree byte for byte with SHA-256 1d668c071cd16fdbc2032e33ca6127ca7a5db1a859b629fa48f4b01e124dce7b. Verify 12 input hashes, 837 candidate CRCs, 138 prior baseline views, and 552 length scores computed with independent probability densities. Report coverage is 451/451.
##### Limitations
*  Weak windows come from one capture, the three views share 48 resources, and the H2 location is fixed. Synthetic impulses do not characterize the measured interference. No new verified H2 or external orbital data.
#### [0.0.463] - 2026-11-27
##### Purpose
*  Test whether three synchronized Ku receive streams improve comb detection, and close known reference-discovery gaps using publisher and author sources.
##### Changes
*  Add E450 with fixed forward frequency forecasts, eight array-weight controls, two wrong spacings, paired run receipts, a complex covariance regression, and synchronized report and research index entries.
##### Scientific record
*  At 43945.3125 Hz, coherent combining passes 11 of 17 author-marked windows versus 3 with training-selected single receiver and 10 with full background covariance. The median contrast gain of ordinary combining is 3.97 dB over single-receiver selection. Wrong spacings pass zero windows. Cross-tooth weights pass one outside-tag window. Direct publisher and author routes locate the three known E444 search misses.
##### Validation
*  898 tests pass. Both isolated results match SHA-256 6643d91b0ada5fd0e06758595f0f25bc077469dd3673a0695644738c8f5c2b42 with zero canonical mutations. Verify seven input hashes and recompute 1944 tooth decisions and 1512 held powers directly from raw IQ in three windows. Report coverage is 450/450.
##### Limitations
*  Three recordings use a common apparatus. Chronological held segments and prior author windows do not independently measure a false alarm rate. Off-frequency power includes possible interference. No new decoded fields or external orbital inputs. Direct known-reference checks do not measure comprehensive literature recall.
#### [0.0.462] - 2026-11-27
##### Purpose
*  Check whether the received-waveform improvement from earlier verified Code 5 blocks translates into exact MCS 66 recovery under matched erasures.
##### Changes
*  Add E449 replay and parity-graph control scripts, exact randomized masks shared by receiver arms, three run receipts, and the synchronized report.
##### Scientific record
*  Of 383 MCS 66 blocks from one received Ku capture, both pilot masks recover 303 blocks with agreement shrinkage, 298 with fixed smoothing, and 281 with time-axis phase tracking at 512 masked symbols. No arm recovers a block under both pilot masks at 768. The 382 fully sampled blocks peel completely at both mask levels under ideal pure erasures.
##### Validation
*  897 unit tests pass. Two isolated measured replays agree byte for byte with SHA-256 1f586930bde62158601d055ffe1d54c35d841662a2a30bf1c40fac5b99dccdd5. Independently check 16 input hashes, 1149 erasure masks and graph outcomes, 382 measured reference digests, 9192 decoder states, and the three truncated-block ranks. Report coverage is 449/449.
##### Limitations
*  One received Ku capture and overlapping views of previously verified blocks. Masks are artificial and references are used after decoding. The experiment does not establish independent repetitions, unknown-payload recovery or robustness on new captures. No external orbit catalog, propagation or orbital comparison is used.
#### [0.0.461] - 2026-11-27
##### Purpose
*  Test whether earlier independently checked Code 5 blocks can constrain the measured in-band response of later data allocations.
##### Changes
*  Add E448 with temporally disjoint training and score positions, per-side 17-point smoothing, two-block agreement shrinkage, short-delay projection and wrong-carrier control. Reuse E447 capture acquisition and update the synchronized report.
##### Scientific record
*  The 56 Code 5 training blocks precede 647 reference blocks and 2734603 scored coordinates. Agreement shrinkage reduces median waveform MSE by 6.09 percent for both UT MCS 66 and legacy Code 28 against the time-affine receiver, and by 1.24 and 1.06 percent against fixed smoothing. Both pilot masks improve in all 14 high-order frame observations. All four groups deteriorate under the wrong-carrier control.
##### Validation
*  897 unit tests pass. Two E448 isolated runs match SHA-256 d7f4519aeb5f6877960e80527fd3d1618482af20d9a27d623b77f7080548c2c5. Check 27 input hashes, summary counts and disjoint resource boundaries. Independently re-evaluate shrinkage weights and 48 aggregate losses from two measured IQ frames. E447 output is byte-identical after sharing capture extraction. Report coverage is 448/448.
##### Limitations
*  Tests use re-encoded reference symbols and cross-fitted scoring gains. Two receive captures and their selected formats do not establish blind decoding gain, independent frame repetitions or transport semantics. No external orbital data is used.
#### [0.0.460] - 2026-11-26
##### Purpose
*  Determine whether previously verified improvements on held edge pilots also improve measured waveform predictions on re-encoded data carriers.
##### Changes
*  Add E447 to evaluate Code 5, MCS 66 and Code 28 with fixed pilot-only profiles, complementary pilot masks, independent alternating data-gain folds, distance bands and a near-edge-only control. Reuse E445 affine calibration and synchronize the report archive.
##### Scientific record
*  Score 703 reference blocks and 2868779 received data coordinates. Per-edge weighting increases median error by 6.53 percent for MCS 66 and 2.79 percent for Code 28. Limiting the correction to 32 bins reduces the increases to 2.12 and 1.18 percent. Separately retain startup effects and the physically observed part of the truncated MCS 66 block.
##### Validation
*  895 unit tests pass. Two E447 runs are byte-identical at SHA-256 f4f70f63116ba3eb4e1e3ebba0357a17aec55cf7ce7529266ed6374180f0397c. Independently verify 25 inputs, group totals and 196 region-mask-method errors from two raw IQ frames. E445 output is byte-identical after the calibration refactor. Verified report coverage is 447/447.
##### Limitations
*  Re-encoded reference symbols are for waveform measurement, including the disjoint fitted gain, and do not measure blind data error. The higher-order formats and capture conditions differ. The tested correction was not applied to the default decoder. No external orbital data was used.
#### [0.0.459] - 2026-11-26
##### Purpose
*  Test whether disjoint training pilots can select a useful correction strength on each band edge without using the scored carriers.
##### Changes
*  Add E446 with leave-one-training-pilot-out affine fits, trailing bounded least squares and pooled, per-edge and component weights. Compare fixed half weight and swapped-edge controls. Reuse E445 capture extraction and sync the report.
##### Scientific record
*  Per-edge and per-component weighting improve both held masks in all 28 frames across two Ku recordings. Per-edge median MSE reduction is 1.93 percent on 250 MS/s and 1.40 percent on 480 MS/s. The correct edge assignment beats swapped weights in both masks in 15/18 legacy frames and 4/10 UT frames. Fixed half weight has slightly higher legacy median reduction.
##### Validation
*  893 unit tests pass. Two isolated E446 results match SHA-256 7fc451e8219dd614a8b95add26266efff6dd51e2456b704fcf76a55654aa7583. Verify 48810 E445 slot losses and byte-exact E445 regression. Independently recompute 113890 weights and 5360 inner product and energy scalars, and verify 11 inputs. Report coverage is 446/446.
##### Limitations
*  The two captures also informed the edge-specific hypothesis in E445. Masks only hold out pilots at the prediction stage and the slots share receiver conditions. No inference is made about interior data carriers or payload decoding, and no external orbit data is used.
#### [0.0.458] - 2026-11-26
##### Purpose
*  Test geometry-aware pilot residual estimation at unseen edge carriers on two independent raw recordings.
##### Changes
*  Add E445 with complementary physical pilot masks, the frozen time and frequency affine baselines, same-slot and causal time-frequency LMMSE, and wrong-bin and nearest controls. Reuse the existing SSS channel calculation and sync the report.
##### Scientific record
*  Across 28 frames, 8135 OFDM slots and 130160 held pilot positions, causal LMMSE reduces the median frame MSE by 0.66 percent on the 250 MS/s capture and increases it by 1.60 percent on the 480 MS/s capture. The latter shows 3.14 percent median improvement at the negative edge and 2.67 percent median increase at the positive edge.
##### Validation
*  891 unit tests pass. Two isolated E445 outputs match SHA-256 4002758546ff36816b2d3e3e80e4fc7df7c090aa2f3ed8c4971b7d4d065ad06b. Validated 9 input hashes, 5505 frozen E190 slot losses, 18 frozen E012 frame losses and 4020 independently recomputed slot losses. Report coverage is 445/445.
##### Limitations
*  Frame acquisition is inherited and evaluation holds out carriers only in the pilot-prediction stage. Within-capture measurements are correlated. Only edge pilots were tested, and no data-carrier or decoded field gain is inferred. Uses received Ku samples and no external orbital data.
#### [0.0.457] - 2026-11-26
##### Purpose
*  Update exact citation provenance across the whole project and measure what independent publication, data and code listings recover or miss.
##### Changes
*  Add E444 with a fixed Git corpus, four public metadata services, exact search ranks, source assessments and three GitHub files verified by blob and SHA-256. Update the reference entry point and synchronize the report archive.
##### Scientific record
*  Index 577 documents and 1679 cited locations into 701 locator identities. Preserve 229 external ranked records and 223 candidate identities, including 150 absent from both prior catalogs and project citations. Six of nine exact retrieval controls were found. Screen the high-ranked Anderson repository as D2C rather than Ku.
##### Validation
*  889 unit tests pass. Two isolated replays match SHA-256 4c02793d9a712716a61cbcef4d116df73259bbda44d02a59854590f35242d2fd. Independently verified 577 document hashes, 1679 source positions, 15 response hashes, 229 external result ranks, 11 fixed inputs and three source objects. Report coverage is 444/444.
##### Limitations
*  Initial Crossref capture recorded two HTTP 429 responses. Paced capture recovered all 15 requests. Queries are limited to the chosen terms, first-page scope and public index coverage. Candidate counts include unreviewed entries and possible publication variants. The index adds no new received Ku samples or fields and uses no orbital data.
#### [0.0.456] - 2026-11-26
##### Purpose
*  Distinguish locally recurring adjacent-frame differences from a parity template that generalizes across received Ku recording windows.
##### Changes
*  Add E443, analytic projector and power contrasts, paired local scoring and randomized whole-group WAV holdout. Reuse E442 sample-grid FFT and index the primary literature and fixed GitHub implementation.
##### Scientific record
*  At both half-frame origins, local projector contrasts are positive in 42/65 event WAV views and 4/10 LEO excerpts. The grouped WAV transfer uses 29 calibration and 36 held event windows, and yields 44.79–51.04 percent assignment accuracy. At least 47/127 group label-flip controls reach the highest held score.
##### Validation
*  889 unit tests pass. Two isolated E443 JSON artifacts match SHA-256 5d70261646c645b76f88b732cc320f0fba9d7b0ff03c9b9321e5ce33a6ec99fd with zero canonical mutations. Independently verified 12 input hashes, 98 view summaries, 60 LEO mean and count checks and 720 WAV power margins. E442 regression result is byte-exact. Report coverage is 443/443.
##### Limitations
*  The three contrasts measure local frame parity at a fixed candidate grid. Off-diagonal covariance combines amplitudes and relative phases, and short wideband views allow only one separated pair contrast per origin. Same-recording groups are correlated and label flips are descriptive controls. No external orbital data, new air-interface counter, or decoded payload field enters this result.
#### [0.0.455] - 2026-11-26
##### Purpose
*  Determine whether repeated integer-frame structure across received Ku captures depends on a small set of strong spectral bins and whether the two-frame lag is preferred over one frame.
##### Changes
*  Add E442 with generalized cross-spectrum weights, strong-bin removal and eight subband checks. Reuse E441 capture selection and extend the source index with Chinese and English papers and two hash-verified GitHub files. Sync the report archive and preserve the initial failed receipt.
##### Scientific record
*  After removing the strongest eighth of bins, all three weights retain the two-versus-half-integer result in 33/33 held WAV views and 10/10 LEO excerpts. Eight-band coverage reaches at least six bands in 33/33 and 9/10 respectively. In the original whole-band metric, two frames beat one frame in 22/33 WAV and 4/10 LEO views at both origins.
##### Validation
*  887 unit tests pass. Two successful isolated runs with zero canonical mutations are byte-identical at SHA-256 9eb748bccdfb5b715d2b499e3efa80d7ac3a5f2fcabd7f895ee8f53e56680031. Verified 12 inputs, all 98 view summaries and 1200 independently recomputed LEO scores. The 588 historical E441 overlap scores agree within 1.49e-8. Report coverage is 442/442.
##### Limitations
*  The first run stopped on tuple versus JSON array coordinate comparison and captured a concurrent reference-index edit. The corrected formal runs fixed those inputs and representation. Window, subband and projection comparisons share samples within the original captures. Repeated integer-frame structure does not determine a unique shortest period, physical source or decoded field. Uses received Ku IQ only, with no orbital catalog inputs.
#### [0.0.454] - 2026-11-26
##### Purpose
*  Measure how much cross-side state and frame-cadence evidence survives cancellation of common and frequency-linear phase in received Ku-band recordings.
##### Changes
*  Add E441, three isolated run receipts, two regression tests and a primary-literature and fixed GitHub source note. Reuse E047 wideband projection reads, synchronize the report archive, and cite received Code 5 records for satellite numbers in the current decode map.
##### Scientific record
*  Freeze E173 whole-group labels with seed 20261126441. Across 1392 held WAV frames the amplitude-only balanced accuracy is 47.28–52.73% and exceeds all 199 within-window shifts per spacing. Phase-only advantage is concentrated at the smallest spacing. At both origins, complex overlap favors the two-frame lag in 33/33 held event WAV windows and 10/10 deduplicated LEO clips, versus 2/33 and 2/10 for closure.
##### Validation
*  Both E441 runs exit zero with no canonical mutations and identical JSON SHA-256 3fbdb7afa46864573c9498e65157dd93ea027588c59f80fe55449254f91b5983. Independently checked 21 input hashes, 12 held confusion matrices and 60 LEO phase scores. E047 JSON is byte-identical after the projection refactor. The unittest suite passes 885 tests and report coverage is 441/441.
##### Limitations
*  Labels are three measured negative-side states from one capture. Different projections of one source window are correlated. Observed association does not assign a physical source, payload field or satellite identifier. No external orbit data enters the experiment.
#### [0.0.453] - 2026-11-26
##### Purpose
*  Test whether failure-seeded parity neighborhoods recover blocks whose unmasked iterative decoding leaves small residuals.
##### Changes
*  Compare fixed candidate banks, fixed support, syndrome-seeded support, and relocated reliability using frozen Qin samples and disjoint symbol masks. Record the original literature and fixed source.
##### Scientific record
*  Five of eleven target blocks obtain identical legal unmasked candidates in three nominal methods, and none pass both masks. The ten corresponding masked residuals have minima of 434 to 617 checks. All 46 positive controls reproduce in the fixed bank. The full gap count remains 2517.
##### Validation
*  883 unit tests pass. Two isolated JSON results are byte-identical. Independently verify 97 input hashes, 359 capture pages, 171 frozen nominal traces, and 1136 masked scores. Report coverage is 440/440.
##### Limitations
*  Only the eleven low-residual Qin gaps are targeted. The neighborhood search uses finite column budgets and all captures and masks reuse the same Ku recording.
#### [0.0.452] - 2026-11-26
##### Purpose
*  Test whether earlier parity-check states and accumulated reliability improve recovery in independently masked Ku observations.
##### Changes
*  Capture read-only decoder trajectories and compare bounded parity repairs from final states, minimum residuals, averaged reliabilities, and misaligned reliabilities. Pin the methodological literature and GitHub implementation.
##### Scientific record
*  Four of 115 eligible gaps pass both mask checks, adding 6336 bytes. Final and minimum-residual approaches recover the same four. Averaging and its shift control recover the same two. Remaining Qin physical gaps total 2517.
##### Validation
*  881 tests pass. Two isolated result JSON files are identical. Independently verify 95 input hashes, 445 archive pages, 157 block records, 3312 masked assessments, and all four transmitted sequences. Report coverage is 439/439.
##### Limitations
*  The rerun uses one Ku recording and all 115 gaps with an established unmasked candidate. The other 1062 gaps in these two formats and application semantics remain outside this repair replay.
#### [0.0.451] - 2026-11-26
##### Purpose
*  Apply the evidence rule that satellite identity, trajectory state, and timing claims come from received signal evidence.
##### Changes
*  Retire four orbital-catalog comparison entry points. Omit their external inputs from isolation copies. Recompute the signal-only time and number receipt, redirect active consumers, and regenerate the English and Chinese interim manuscripts.
##### Scientific record
*  Recompute 1037 control records. Decode 31848 in the Qin and 250 MS/s data and 2472 in the separate 480 MS/s capture. Reproduce 46.89 ns held TOA RMS using decoded states and fixed receiver geometry.
##### Validation
*  879 unit tests pass. Two isolated output JSON files are identical. Verify 20 experiment inputs and 1037 rows, two downstream regressions, 25 supplement source hashes and 20 supplement outputs. Inspect all 15 English and Chinese PDF pages and check their text for orbit-comparison content. Report coverage is 438/438.
##### Limitations
*  The previous catalog-comparison receipts remain historical evidence. Qin and 250 MS/s share capture evidence. One Qin frame has only 14 directly visible identifier bits. Long-term trajectories and raw narrowband identifiers remain unresolved.
#### [0.0.450] - 2026-11-26
##### Purpose
*  Compare matched-budget continuation, message damping, and sign self-correction on all 1219 outstanding MCS 85/88 blocks.
##### Changes
*  Replay Qin Ku with fixed signal inputs, three edge-update policies, two disjoint symbol masks, and historical controls. Record primary sources and the fixed author implementation.
##### Scientific record
*  The three branches validate 5, 24, and 41 gap blocks. The union adds 42 physical blocks, 65728 bytes, and three B8 spans. The full Qin inventory retains 2521 gaps.
##### Validation
*  875 unit tests pass on the experiment implementation. Two isolated outputs are identical. Verify 93 input hashes, 1696 physical rows, 2810 frozen checkpoints, and all reconstructed bytes. Report coverage is 437/437.
##### Limitations
*  Only two modulation formats from one Qin Ku capture are tested. The archived gap queue and matched masks do not estimate a population error rate or authenticate application content.
#### [0.0.449] - 2026-11-26
##### Purpose
*  Measure under the same verified byte inputs how full-capacity and short-tail indexing changes cross-frame reassembly.
##### Changes
*  Reconstruct outer spans and original fragment bytes, compare historical paths by physical coordinates, record whole-group partitions, and test swapped roles and alternate counter constraints.
##### Scientific record
*  Find 1193 unique paths versus 663 in the legacy index alone. Reproduce all 1152 E378 paths and log 41 paths absent from E378, 15 of which use expanded boundaries. Swapping direction bits retains 957 paths with both bits already set and adds no paths.
##### Validation
*  872 unit tests pass. Two formal isolated outputs are byte-identical. Independently verify 94 input hashes, 1193 joins, 2390 directed endpoints, and original bytes and timing relations. Report coverage is 436/436.
##### Limitations
*  Uses existing decoded Qin Ku bytes and a fixed timed candidate window. Mixed-group paths are reported separately. The additional paths lack independent Xidian repetition and end-to-end payload authentication.
#### [0.0.448] - 2026-11-26
##### Purpose
*  Measure how many readable allocations were excluded by the historical long-padding or CRC-directory gate and test stronger structure across captures.
##### Changes
*  Enumerate fully observed physical allocations, count new descriptor spans, and check child heads, shifted roots, PN controls, and four independent Xidian Code 28 allocations.
##### Scientific record
*  Among 4062 fully observed Qin allocations, add 340 expanded-condition allocations and 1754 outer record spans. 1056 B8 records have direct child-head support and cover 16220046 previously decoded bytes. All 111 E434 spans reproduce.
##### Validation
*  869 tests pass. Two isolated outputs are byte-identical. Verify 96 input hashes and independently read 340 allocations and all 1754 records. Check 12186 root shifts and three 4062-allocation PN controls. Report coverage is 435/435.
##### Limitations
*  The expanded structural census uses existing system bytes and excludes 402 allocations with erasures. The four independent controls are known Xidian Code 28 full-capacity examples. Application semantics and end-to-end integrity remain open.
#### [0.0.447] - 2026-11-26
##### Purpose
*  Separate waveform byte gaps from legacy record-index admission limits and test two-sided structure for E433 candidates.
##### Changes
*  Overlay seven verified byte batches and add comparisons rooted at allocation offset zero, candidate ends, and shifted starting positions. Archive the exploratory and formal receipts.
##### Scientific record
*  All 111 prior unindexed B8 spans occur in 90 fully readable allocations. Original descriptor chains close exactly at capacity for 108 candidates and at 4, 4 and 15 observed zero bytes for the other three. Fifty-eight receive downstream inner-header support.
##### Validation
*  867 tests pass. Two formal runs are byte-identical. Verify 84 input hashes and 769 original candidate receipts. Independently rebuild 111 candidate extents and 270 shifted-start probes. Report coverage is 434/434.
##### Limitations
*  The capacity and short-tail conditions were expanded after the first probe and are reported separately from the historical CRC or long-padding index. The results use existing decoded bytes, and no new physical blocks or application semantics are asserted.
#### [0.0.446] - 2026-11-25
##### Purpose
*  Test shorter B8 layouts against separate child anchors, observed padding, and neighboring container structure.
##### Changes
*  Add blind two-child B8 nomination, shifted right-edge probes, and receipts for Qin, independent Xidian, and updated E432 data.
##### Scientific record
*  Find all 305 indexed Qin holdout containers, with independent structural right-edge evidence for 238. Confirm supplemental evidence for both new records. Retain 81 unindexed neighbor-supported candidates and one calibration shift that passed because the actual record ends in zero.
##### Validation
*  864 unit tests pass. Two isolated JSON outputs are byte-identical. Independently reread 775 raw spans and 2656 shift controls and verify 74 input digests. Report coverage is 433/433.
##### Limitations
*  The independent Xidian capture offers only four indexed examples. The method covers two complete children. Adjacent containers and observed zero padding supply structural evidence without independently authenticating candidate boundaries.
#### [0.0.445] - 2026-11-25
##### Purpose
*  Test whether suppressing contradictory edge signs unlocks additional dual-holdout recovery at the existing 90-sweep budget.
##### Changes
*  Add optional edge filtering after sweep 45, preserve frozen masks and field-independent reencoding, and archive all 943 remaining targets, 63 controls, and new record bytes.
##### Scientific record
*  Recover 55 blocks across ten Qin groups and two existing folds, with 89760 descrambled bytes and two complete B8 records. MCS 92 has 888 remaining gaps. All previous controls pass.
##### Validation
*  862 unit tests pass. Runs with ten and six workers are byte-identical. Check 98 input hashes, 469 source pages, 116 training receipts, 3364 frozen checkpoints and every new wire digest. Report coverage is 432/432.
##### Limitations
*  Both analyses and the two symbol masks reuse one Ku capture. This compares one fixed activation time on the residual population and does not establish a cross-capture error rate.
#### [0.0.444] - 2026-11-25
##### Purpose
*  Distinguish short-term persistence, return after change, and recurrence at the registered 53-frame phase.
##### Changes
*  Verify exact physical lags and same-source four-versus-eight and four-versus-53-frame comparisons. Preserve direct witnesses, leave-one-cycle sensitivity, and the source and method references.
##### Scientific record
*  Qin has 11 directly observed A-B-A returns on the four-frame grid, including five holdout returns. In matched holdout comparisons, four-frame equality was 4/19 and 53-frame equality was 2/19. The comparison set gives 15/54 and 16/54.
##### Validation
*  861 unit tests pass. Two isolated run outputs are byte-identical. An independent direct-bit and pair enumeration checks 741 frames, 1516 links, 193 matched pairs, 120 triples and six input digests. Report coverage is 431/431.
##### Limitations
*  The matched Qin folds share a single capture and the shortest independent Ku capture cannot test 53 frames. Recurrence bounds a timing hypothesis but does not establish field semantics.
#### [0.0.443] - 2026-11-24
##### Purpose
*  Test a discrete H2 modulation-transition hypothesis for the directly read 60-bit groups, and reconcile their meaning with the zero-timing and shared-value evidence.
##### Changes
*  Compare two fixed physical origins against matched wrong frames and four-frame preview pairs. Preserve per-boundary and per-frame results and synchronize the report archive.
##### Scientific record
*  525 Qin frames support scoring. On holdout, changed-order boundary hits were 5.06 and 7.72 percent, below the matched wrong-frame medians. Same-order hits at the H2 origin reached 25.51 versus 20.62 percent, but the preview target did not reproduce the advantage.
##### Validation
*  859 unit tests pass. Two isolated runs agree byte-for-byte. Independent scalar recomputation verifies 1783 internal boundaries across 525 frames, 1462 donors, and 8 pinned input hashes. Report coverage is 430/430.
##### Limitations
*  The comparison uses one Ku recording and CRC-derived internal boundaries. The 60-bit field semantics and zero-timing trigger remain unresolved. The initial runner import failure is retained and the corrected script passes two isolated runs.
#### [0.0.442] - 2026-11-24
##### Purpose
*  Measure what complementary citation and file indexes add to the same Ku work anchors.
##### Changes
*  Freeze two public-response bundles, archive paired replays, and add a source ledger with pinned author and detector files.
##### Scientific record
*  The native-ID snapshot has 466 directed edges, 64 absent from E341, and 50 previously unmatched identifiers. Four author documentation hits point to one Qin capture lineage.
##### Validation
*  857 unit tests pass. Both snapshot pairs replay byte-identically. All 89 successful response bodies match their receipt SHA-256. Report coverage is 429/429.
##### Limitations
*  The comparison uses different index snapshots. Four rate limits and four missing responses remain in the native-ID snapshot. No new control fields or independent Ku samples were recovered.
#### [0.0.441] - 2026-11-24
##### Purpose
*  Test the analytic and empirical waveform families across all Qin frames and seek direct sequence reuse in fully observed Code 5 units.
##### Changes
*  Add E428, paired hash-pinned replays, a carrier holdout test, the two-reference phase derivation and public source notes. Synchronize the decode map and report.
##### Scientific record
*  All 61,745 admitted slots in 851 frames match one analytic 60-bit family and the H2 endpoint residue. The reference-product formula predicts all 31 empirical cyclic families. None of 24,264 directly visible Code 5 units matches either family set.
##### Validation
*  All 855 tests and staged integrity checks passed. Paired isolated artifacts are byte-identical. Independent checks covered 33 inputs, 106 source pages, 60 spectrum phase rereads, the complete held family relation and all control family comparisons.
##### Limitations
*  This is one Qin Ku archive. Its spectral gate and cyclic equivalence convention differ from the published count. Results constrain direct sequence reuse under the tested transforms. The independent 480 MS/s evidence still has a distinct terminal waveform.
#### [0.0.440] - 2026-11-24
##### Purpose
*  Test whether the directly observed Code 5 optional value only changes at a 15-second assignment boundary and whether both endpoints of a verified preview contain the field.
##### Changes
*  Add E427, frozen interval and preview witnesses, a public timing and terminal diagnostic source audit, and the synchronized decode map and report.
##### Scientific record
*  At fixed satellite and reference point the complete Qin sequence requires at least 368 changes in 7.551 seconds and the independent 480 MS/s sequence at least 16 in 22.667 ms. Each span admits at most one boundary at any 15-second phase. All 82 preview targets omit the optional section.
##### Validation
*  All 854 tests passed. Paired isolated artifacts match byte for byte. An independent bit-slice audit checked 6 hashes, admission across 1,037 frames, 516 direct timestamps and all interval and preview coordinates.
##### Limitations
*  Observations span one nominal assignment interval per capture. The 250 MS/s view overlaps Qin. Field semantics and the relation to concurrent or dynamically selected beams remain unresolved.
#### [0.0.439] - 2026-11-24
##### Purpose
*  Compare exact small corrections with bounded local and global syndrome inversion on all low-residual gaps reported by E424.
##### Changes
*  Add E426, paired isolated receipts, tests for whole-symbol masks and the partial Cross-32QAM symbol, and a source review of inversion and published Ku data. Preserve the two early boundary-failure receipts.
##### Scientific record
*  Four of 21 targets pass both disjoint symbol masks and full re-encoding, yielding 6,528 new descrambled bytes. Exact three-flip search accepts all four, local inversion the same four, and global inversion three. No new outer record closes.
##### Validation
*  All 852 unit tests passed. Both final outputs are byte-identical. Independently checked 96 input hashes, 93 archive pages, 33 donor receipts, 688 original receive traces, and all new rescrambled system hashes.
##### Limitations
*  The sample is a low-residual subset of one Qin Ku capture. Four accepted blocks leave 943 MCS 92 erasures. The examined public sources did not provide a new independent full-channel recording.
#### [0.0.438] - 2026-11-24
##### Purpose
*  Test whether H2 resource load can be compared between zero and active timing frames within the same reception cycle, phase, and H1 allocation size.
##### Changes
*  Add E425, its frame tables, two isolated runs, and tests for unknown-state preservation and joint matching. Synchronize the E425 report and current status.
##### Scientific record
*  All 112 Qin zero-timing frames have two initial Code 5 blocks, along with three nonzero-timing counterexamples. None of 827 same-axis links matches either four-frame phase or H1 size. The matched H2 contrast is unestimable.
##### Validation
*  The 849-test suite passed. Both isolated artifacts match byte for byte. Independent direct bytes, masks, and CRC8-passing H1 were checked for 1,037 frames and all 827 links were reconstructed from receive times. Four direct input hashes matched.
##### Limitations
*  The Qin frames come from one satellite and capture. The two additional Ku datasets contain no two-block first allocation in the evaluated sample, and the UT view overlaps Qin. Timing, traffic, and physical trigger semantics remain unresolved.
#### [0.0.437] - 2026-11-24
##### Purpose
*  Test whether averaging extrinsic LLR over five sweeps improves held-symbol recovery at a matched 90-sweep budget.
##### Changes
*  Add E424, source review, paired isolated runs, and feedback boundary tests. Preserve the archived receiver by default and synchronize the experiment report.
##### Scientific record
*  Thirty-seven of 984 physical erasures pass both symbol masks under mean feedback. Both matched newest-feedback baselines recover zero. Restore 60,384 descrambled bytes and one complete B8 record. Qin has 61,902 unconditional block acceptances.
##### Validation
*  The 847-test suite passed. The two isolated results match byte for byte. A second audit confirmed 96 input hashes, 469 archive pages, 116 training receipts, 3,072 45-sweep and 2,444 90-sweep checkpoints, and all restored byte and record ranges.
##### Limitations
*  All measurements come from one Qin Ku capture. The two masks reuse that capture. The results do not identify payload semantics or establish per-bit oscillation suppression. MCS 92 still has 947 erasures.
#### [0.0.436] - 2026-11-24
##### Purpose
*  Transfer the E420 soft demapping treatment to all 1,484 remaining MCS 85 and 88 positions and compare full-graph synchronous and layered schedules under a common iteration cap.
##### Changes
*  Add E423, four receiver arms, records and byte exports, a synchronized report, literature and pinned AFF3CT implementation notes. Parameterize the shared replay path with a byte-exact E420 regression.
##### Scientific record
*  Synchronous feedback recovered 235 blocks. Layered feedback recovered those and 30 more, delivering 411,584 decoded bytes and 39 newly readable outer records. The Qin Ku archive now has 61,865 unconditioned blocks of 64,528 and 2,659 remaining gaps after separately accounting for four PN15-aided blocks.
##### Validation
*  All 845 tests passed. Eight- and six-worker replays agree byte-for-byte with SHA-256 1d6c124844934cc4996ef6f30b9858255dae9b65dcc53c4b68226c59116a4fd7. Independently checked 79 inputs, 844 pages, 1,484 targets, 212 controls, two masks and recovered source bytes. E420 remains byte-identical.
##### Limitations
*  Both folds are from one Qin Ku capture. Layered feedback reproduced 200 of 212 historical controls. Equal sweep caps do not imply equal runtime. The outer records have remaining application-level ambiguities.
#### [0.0.435] - 2026-11-24
##### Purpose
*  Test whether Edfors-style continuous-delay covariance improves on the fixed 17-dimensional integer-delay model under the E395 scoring protocol.
##### Changes
*  Add E422 with matched waveform scoring, Code 5 inter-word penalty selection, a shifted carrier control, frozen source comparisons and report coverage. Preserve the two exploratory JSON export failures.
##### Scientific record
*  On Qin Ku, the unshrunk model beat same-frame smoothing in 63 of 67 frames and the integer projection in 16 of 67. On four Xidian frames, neither continuous model beat same-frame smoothing. Code 5 penalty selection failed to give consistent Code 28 improvements.
##### Validation
*  All 843 tests passed. Both isolated runs produced SHA-256 fcc0b2f2bfa7a850aeb83f17a9656bbf166eca18de111c56dc5a70f17e61ca3b. Independently checked 23 input hashes, 291 source pages, all 71 penalty choices and 3,831 exact historical waveform scores. A SciPy DPSS cross-check confirmed the full-grid covariance eigensystem.
##### Limitations
*  The 17-dimensional support and penalty grid are fixed and applied to a smoothed residual profile. The two captures have unequal frame coverage. This tests waveform error with accepted references and contributes no new decoded bytes.
#### [0.0.434] - 2026-11-24
##### Purpose
*  Refresh the cross-index of worldwide paper, code and recording discovery and verify which public assets provide reusable signal evidence.
##### Changes
*  Add E421, freeze two origin GitHub release responses, refresh the indexed corpus, and document eight primary-source checks and two pinned implementations.
##### Scientific record
*  Index 541 documents and 637 locator identities, including 112 GitHub repositories with 87 pinned at least once. Verify exact local equality to the currently published 50 MB IQ asset. Distinguish Qin distribution mirrors, the withdrawn CSV, VLA correlator products and simulation from independent sample-level evidence.
##### Validation
*  All 839 tests passed. Offline runs produced identical SHA-256 72e2dda071c7d0f34e340ba2dfee27735c500cd87070cd28231c692d9be50fa1. Independent Git reads checked 541 document hashes, 1,555 locator occurrences and 14 pinned inputs.
##### Limitations
*  The index covers one fixed project revision and four frozen external catalogs. Catalog entries can be aliases, methods or non-Ku observations. The new primary-source checks yielded no newly available independent Ku capture and decode no new bytes.
#### [0.0.433] - 2026-11-24
##### Purpose
*  Measure transfer of Code 5 carrier variance and decoder-to-demapper feedback to all 620 E417 gaps in MCS 71, 75, 78 and 81.
##### Changes
*  Add E420 replay, byte exports, a synchronized report, current coverage, fixed literature and source comparisons, and positive control selection tests. Preserve both target-only trials and both final run receipts.
##### Scientific record
*  Recover 459 physical blocks and 632,320 descrambled bytes, including 165 newly readable outer records. Fixed static, weighted static, weighted feedback and shifted feedback passed 328, 367, 459 and 444 targets. The Qin archive still has 2,924 physical gaps.
##### Validation
*  All 836 tests passed. Parallel runs with eight and six workers produced SHA-256 4772e34ef3134232178012489e3786cf482324a8e204c4eccc6a9ad36a24c3ae. Audit checked 86 pinned inputs, 820 source pages, 703 distinct physical targets and controls, and the wire-system digest for each exported block. All four arms reproduced all 83 historical controls.
##### Limitations
*  One Ku capture supplies both group folds. Twenty group-format strata lack an available historical control. The first trials used the gap list for control selection and therefore had no positive controls. The completed replay corrected the source and retained identical target results. Outer byte structure does not settle application semantics.
#### [0.0.432] - 2026-11-24
##### Purpose
*  Test whether removing frame-specific translation and scale reveals a stable mapping from directly observed third-record positions to H2 allocation cuts.
##### Changes
*  Add E419 and its report, per-frame JSON with 3,595 donor matches, two isolated run receipts, and affine and donor-selection tests.
##### Scientific record
*  Across 134 matched held frames in 34 cycles, the cycle-mean normalized distance was 0.24124 versus 0.23686 for the wrong-frame median. In 22 held preview pairs across 15 target cycles, six cycles favored the target and nine favored the source.
##### Validation
*  All 832 unit tests passed. Two isolated outputs matched SHA-256 601b5e7fdf1287eb85885b24cbca7d71bbf9b5d1697482841056b9bee45e5734. Independently checked eight input hashes, all 470 same-frame distances, and the matching conditions for 3,595 donor links.
##### Limitations
*  Only the Qin Ku archive was used. Held preview sides differed in descriptor count. Correlated cycles and reused donors limit generalization. Subset and nonlinear interpretations remain open.
#### [0.0.431] - 2026-11-24
##### Purpose
*  Measure the remaining recovery available from extending the Code 5 per-carrier variance arm beyond the frozen E400 45-sweep limit.
##### Changes
*  Add E418 and reuse the original gain/capture preparation with a pluggable word decoder. Compare three matched-budget variance arms, export the new block, and archive both preliminary failures and the final replays.
##### Scientific record
*  Of 163 nominated missing blocks, 1 passes both masks with on-carrier Code 5 variance and 0 pass in either comparator. Each masked view of the restored block needs more than 45 sweeps. The 1632 bytes leave 984 MCS 92 gaps in the Qin inventory.
##### Validation
*  All 829 unit tests passed. Final replays with seven and six workers are byte-identical with SHA-256 6b57e743ac4b9e1e80e262015d7e4c9a2f1e0f1c912b4894b3eca334966d44e2. Verified 94 input hashes, 383 source pages, 59 donor receipts, 1062 frozen checkpoints, and independent full reencoding of the new block. The staged verifier checks 418 reports.
##### Limitations
*  The target panel was selected with prior Code 5 convergence, so nominal comparisons are selection-dependent. Thirty-eight targets pass just one mask. The added block does not complete an outer record. Two preliminary runs failed at record export due to an omitted PN15 argument and emitted no artifacts.
#### [0.0.430] - 2026-11-24
##### Purpose
*  Measure current Qin Ku H2 coverage and bound where low-weight syndrome repair can still work on archived decoder states.
##### Changes
*  Add E417 physical-coordinate reconciliation, checked recovery provenance, block-level residual and holdout inventory, column-weight bounds for three decoder graphs, and synchronized documentation.
##### Scientific record
*  E398, E399, E400, E403 and E416 add 465 physical blocks and 748736 bytes to the E397 baseline. 3384 physical gaps remain. Among 2469 missing MCS 85, 88 and 92 blocks, 2435 have a recorded view above the three-flip bound in every included branch, and 34 have incomplete receipts in at least one branch not ruled out.
##### Validation
*  All 827 unit tests passed. Two isolated runs emitted byte-identical JSON with SHA-256 132c7c641a27b46eeed002d51e9c8e3a79aa16eeeba5ebef623cf8e398825c66. Independent checks recomputed 15 input hashes, all 3849 physical offsets, three matrix bounds, and 12362 branch receipts. Staged project verification covers all 417 reports.
##### Limitations
*  The census uses a single Qin Ku capture and frozen experiment receipts. The radius bound is necessary and applies only to recorded states, not unrecorded decoder trajectories or altered channel estimation. This step reconciles existing results and adds no new recovered payload.
#### [0.0.429] - 2026-11-24
##### Purpose
*  Test whether explicit low-weight full-graph syndrome repair can recover previously erased MCS 92 blocks whose 90-sweep Qin views nearly converged.
##### Changes
*  Reuse frozen E403 receiver with optional final-state capture, add E416 exact one-to-three flip enumeration and greedy comparator, preserve full replay receipts, export verified system bytes, and synchronize reports.
##### Scientific record
*  Five selected targets and seventeen historical controls were replayed. Two targets passed full reencoding and both whole-symbol masks, adding 3264 descrambled bytes. Each repaired view needed one flip. Exact and greedy agreed on the accepted blocks. The E403 residual inventory falls from 987 to 985 without overwriting prior bytes.
##### Validation
*  All 824 unit tests passed. Two isolated outputs are byte identical with SHA-256 29151933c8cfb95f4bc2779f11f488a1b481cb25105cb8acd7c1eb87a2a51dc2. The independent audit checks 90 input hashes, 69 frozen archive page receipts, seventeen historical controls, two full parity reencodings and both masking results. Staged project and report verification checks all 416 experiment reports.
##### Limitations
*  Five cases are selected for low residual checks from one capture. The exact search covers up to three flips in the full punctured graph. Two repaired allocations still have other erasures, and the outer record parser exposes no newly complete record. The cited short-code noise-guessing results do not determine performance on the remaining Ku blocks.
#### [0.0.428] - 2026-11-24
##### Purpose
*  Use public sequence-counter and allocation references to test what the directly read 13-bit shared value can be predicted from across Ku captures.
##### Changes
*  Add E415 with source pins for CCSDS, F Prime, 3GPP and srsRAN, a time-axis-qualified transition audit, verified JSON and corresponding synchronized experiment report.
##### Scientific record
*  Qin holdout has 55 decreases over 141 valid consecutive observations. Independently acquired 480 MS/s has six decreases in seventeen one-frame intervals. One-, four-, 53-, and 750-frame increment rules do not beat persistence on holdout. Two exact H2 count signatures carry different IDs. Eight overlap frames match between the two Qin-family views.
##### Validation
*  All 822 unit tests pass. Independent verification confirms eight input hashes and 555 recorded pair differences. Two isolated runs are byte identical, SHA-256 e52b894fa5c1344e221afbe9c6ea0f6a6c38a2a8baa5d4c077b1d3d0993057a9. Verified the Git blobs and SHA-256 of two fixed public source files, the staged project verifier, and 415-report coverage.
##### Limitations
*  Qin and UT250 share frames. The H2 signature drops order and hidden contents, and no repeated uniquely supported training profile recurs in holdout. The temporal models test a single state and cannot resolve hidden streams or prove an assignment role. External data search did not identify a new full-band source for this experiment.
#### [0.0.427] - 2026-11-24
##### Purpose
*  Test whether Code 5 third-record coordinates describe H2 resources, whether zero timing denotes an idle cycle, and whether the optional 13-bit value is a static satellite or ground-cell identifier.
##### Changes
*  Add the E414 Ku-only masked cross-layer audit, 1037-row JSON, two stages of paired replay receipts, numerical tests, report, and synchronized report index.
##### Scientific record
*  All 112 Qin zero-timing cases carried directly observed nonzero bitmap values and had active neighbors on the same reception axis within a 53-frame cycle. H2 empty Code 5 appeared in 27 of 112 zero cases and 0 of 897 active cases. All 61 directly readable exact preview pairs preserved coordinates while H2 composition and span changed. At fixed satellite and H3, Qin showed 42 distinct optional IDs.
##### Validation
*  All 819 unit tests passed. Every one of 20 pinned input hashes matched. An independent byte-slice audit reproduced 1037 timing words, 112 nonzero bitmap cases and 746 shared IDs. Both final isolated outputs were byte-identical with SHA-256 bace2159a4f534891022eae1f5f093fd8595dfabaab28493830792d55f53cdca. The staged verifier and report hook check coverage through E414.
##### Limitations
*  Archive and 250 MS/s replay overlap. The 18 independent older frames use a different coordinate format. The two acquisitions change both satellite and ground cell, and neither recorded a direct within-capture ground-cell transition. H2 spans are declared resources. Whole-cycle control is descriptive and the field business meanings remain unresolved.
#### [0.0.426] - 2026-11-24
##### Purpose
*  Restore the report archive after E247 and test whether widely separated narrow Ku bands preserve symbol-cycle evidence with differential delay.
##### Changes
*  Archive 175 full report snapshots and index E001–E413 without changing the historical report files. Verify the exact staged report set in the project verifier and pre-commit hook. Add E413, share the existing E412 synthetic generator, and save the three run receipts.
##### Scientific record
*  E413 compared four OneWeb-model and four noise windows with 37 measured Starlink Ku windows. Every supported synthetic signal passed at a 230.4 MHz separation down to 1 MHz per band. All measured Starlink and noise cases rejected. All 24 injected differential delays were recovered on the search grid. Historical report backfill adds no new scientific result.
##### Validation
*  python -m unittest discover -s tests passed 816 tests. Staged project and report checks verified 413 experiment IDs, 143 immutable files and 70 dependency snapshots. Real hook tests rejected a missing report. Audited all index destinations and historical report blobs. E413 repeats and the E412 generator replay were byte-identical to their respective reference outputs.
##### Limitations
*  Report snapshots inherit scope and uncertainties from their source records. E413 uses two Starlink acquisitions, recycled synthetic seeds, a known separation and one shared sampling clock. No OneWeb capture, independent receiver clocks or out-of-grid timing was verified.
#### [0.0.425] - 2026-11-24
##### Purpose
*  Check whether known Starlink OFDM and a published OneWeb single-carrier model remain distinguishable under reduced receiver bandwidth.
##### Changes
*  Add E412 native IQ windows, fixed spectral-line and paired prefix tests, two periodicity measures, offline RRC QPSK controls, and primary paper and source references.
##### Scientific record
*  Four OneWeb-like synthetic windows pass the 230.4 MBd line under native capture bandwidth and none pass after 200 MHz projection. All 22 verified-frame-start Starlink windows pass the paired prefix test at native bandwidth and 19 pass after central 50 MHz projection. No measured Starlink or noise window passes the cyclic-line test.
##### Validation
*  Two isolated runs gave byte-identical 120290-byte outputs with zero evidence mutations. Direct complex sums checked both periodic lags and cyclic amplitude on all 37 native windows and six input hashes matched. python -m unittest discover -s tests passed 811 tests. Both staged LFS pointers matched. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  Two archived Starlink acquisitions and a synthetic OneWeb control. Ideal frequency-domain passbands are a sensitivity model and do not reproduce any particular analog receiver. Results do not estimate field false-alarm rates or determine the waveform from absent peaks.
#### [0.0.424] - 2026-11-24
##### Purpose
*  Retest earlier 1416-byte nominations and find variable-length child boundaries in verified byte regions without indexed outer records.
##### Changes
*  Add E411 physical alias reconciliation, three adjacent anchor checks, local packed B8 descriptor corroboration, structural controls and a fixed-source variable-length inference survey.
##### Scientific record
*  Latest parsed outer chains verify 23 of 120 E394 candidates. The latest archive provides 10363 unindexed candidate spans, including 10266 coordinates outside E394. There are 1071 spans with unique nonoverlapping local outer support. Xidian matches 288 of 288 nominations as a separate control capture.
##### Validation
*  Two isolated runs produced byte-identical 41312219-byte outputs without evidence mutations. Independent readback checked 74 input hashes, all 120 prior spans, all 10363 raw spans, 1111 descriptor witnesses and 1581 hidden-position controls. python -m unittest discover -s tests passed 808 tests. Both staged LFS pointers matched. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  The Qin results reuse one capture and pre-existing accepted system bytes. Local descriptor and inner-header agreement do not establish a full allocation chain or application integrity. Unindexed candidates and ambiguous layouts retain their evidence status.
#### [0.0.423] - 2026-11-24
##### Purpose
*  Determine whether raw adjacent headers and sequence checks can locate child boundaries with the internal length descriptors hidden.
##### Changes
*  Add E410 raw-byte scanning, three fixed path comparisons, duplicate and missing anchor controls, matched E409 results and a framing literature and software review.
##### Scientific record
*  Raw adjacent headers exactly delineate 19788 of 19788 proposed Qin held spans and 305 of 305 Xidian spans. The unrestricted mutually unique sequence rule skips observed intervening children in 1990 Qin held spans. Adjacent headers recover 21 of 30 Qin label failures.
##### Validation
*  Two isolated runs produced byte-identical 28328600-byte outputs without canonical evidence changes. Independent regex scans and pair enumeration verified 6684 containers, 44909 reference spans and 62 input hashes. python -m unittest discover -s tests passed 804 tests. Both staged LFS pointers matched. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  Container extents and previously identified capture-specific anchor patterns are given. The last child or an erased header can prevent a bounded interval. Pressure controls alter detected anchors and are not new captures. The post-hoc intersection reuses the same measured sample.
#### [0.0.422] - 2026-11-24
##### Purpose
*  Find which inner header fields improve masked length prediction and which held observations refute deterministic label-based boundaries.
##### Changes
*  Add E409 grouped prediction, cross-capture applicability and verified same-parent collisions. Record LTE and NR field definitions and the pinned srsRAN receiver comparison.
##### Scientific record
*  Qin held matched predictions improve from 556 to 825 of 855 when retaining the two-byte label. Qin and Xidian contain 16 and one internal same-signature conflict sets, respectively. The observed label vocabularies are disjoint.
##### Validation
*  Two isolated runs produced identical JSON without evidence mutations. Independent checks confirmed 53 Qin and 13 Xidian conflict witnesses, recomputed all 4880 held predictions and verified six input hashes and both staged LFS pointers. python -m unittest discover -s tests passed 801 tests. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  One Qin and one Xidian Ku recording with different formats and selected complete child families. Scoring is limited to frozen group splits and applicable inputs. The tested headers omit the counter only in the signature comparisons. Length candidates still need independent boundary checks.
#### [0.0.421] - 2026-11-24
##### Purpose
*  Test the short header CRC hypothesis suggested by public RLC designs and measure sequence continuity across label transitions.
##### Changes
*  Add E408 with validated allocation geometry, same-group affine CRC difference tests, adjacent sequence and label receipts, synthetic controls and a fixed-source survey.
##### Scientific record
*  Across 331 complete inner records, the 130 Code 21 records of length 1318 reject all 5032 tested CRC-16 configs for bytes 4 and 5. There are 1048 same-input conflicts and 3984 low-degree gcd exclusions. All 126 paired counters advance by one, including 16 label transitions.
##### Validation
*  Two isolated runs exited zero without canonical evidence mutations and produced byte-identical JSON. Independent raw slice checks verified all 331 headers and a separate polynomial implementation reproduced all 5032 primary layout outcomes. All eight input hashes and both staged LFS pointers matched. python -m unittest discover -s tests passed 797 tests. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  One Xidian capture with four frames in the main length stratum. The tested coverage is within 32 bytes with fixed-width, byte-aligned contiguous coverage and per-frame-identity affine offset. Alternate coverage, labels in low-diversity strata and operational meaning remain open.
#### [0.0.420] - 2026-11-24
##### Purpose
*  Revalidate the physical 384-bit interval and distinguish system PN15 phase from hidden register clocking.
##### Changes
*  Archive E017, E298, E305 and E348 current-checkout replays. Add the observational equivalence condition, update the Liu v2 comparison, and check publicly described Ohio State acquisition and the pinned Starlink LEO-PNT source.
##### Scientific record
*  The 384 received bits are first parity in the complete Code 37 transmitted block. All seven masked blocks recover, with 2687 of 2688 raw nearest bits agreeing. Both multi-block allocations close under per-block PN15 reset, against zero for each continuous phase control.
##### Validation
*  Four isolated runs exited zero with no canonical evidence changes. Direct byte comparison and SHA-256 checks reproduced all five baseline artifacts. The E389 audit was read back at all seven block coordinates. python -m unittest discover -s tests passed 794 tests. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact evidence files and 70 dependency snapshots. All five staged LFS pointers matched the recorded sizes and hashes.
##### Limitations
*  The seven blocks are from one Xidian 480 MS/s Ku recording. No newly verified independent Code 37 capture was found. With block reset and no emitted PN15 output during parity, pause and advance have identical transmitted bits.
#### [0.0.419] - 2026-11-24
##### Purpose
*  Measure transfer of the Qin two-sided counter prediction to the independent legacy480 Ku waveform evidence.
##### Changes
*  Add E407 with allocation and byte provenance rechecks, blind split-header nominations, masked internal-head tests and current public capture lineage references.
##### Scientific record
*  Six Code 21 and Code 28 split headers match both anchor predictions; all 271 internal counters also match. The 25 internal full-header exceptions are Code 21 tag transitions confined to bytes 4 and 5.
##### Validation
*  python -m unittest discover -s tests passed 794 tests. Two isolated runs reproduced bytewise with no evidence mutations. Independent verification checked eight input hashes, 32 allocations, 36 containers, six split paths, and 271 internal predictions. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact evidence files and 70 dependency snapshots. Both staged LFS pointers match the result size and hash.
##### Limitations
*  One independent 24 ms Xidian capture, with two correlated split sequences and internally overlapping triplets. Verified protocol geometry and counter positions do not certify inner end-to-end integrity or the Qin frame-52 erased block.
#### [0.0.418] - 2026-11-24
##### Purpose
*  Test whether constellation symbols outside the disputed header independently support its unresolved bit.
##### Changes
*  Add E406 with exact local joint-syndrome marginalization, two whole-symbol masks, a shifted-symbol comparator, masked layered min-sum, and fixed published references.
##### Scientific record
*  Frame 52 bit 6873 favors zero in both local projections and original carrier profiles after masking all 33 header symbols. The nearest-donor eight-check LLR is +0.511. Masked 60-sweep layered min-sum favors one while 852 checks fail. The MCS 88 held controls have 17 of 19 correct local signs against 11 of 19 shifted. The block remains erased.
##### Validation
*  python -m unittest discover -s tests passed 792 tests. Two isolated runs match bytewise with zero evidence mutations. Independent verification checked 85 input hashes, 306 source pages, 64 sites and 1716 joint-syndrome probabilities via Walsh summation. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact evidence files and 70 dependency snapshots. Both staged LFS pointers match the full output sizes and hashes.
##### Limitations
*  One Qin Ku capture with shared observations across masks and channel profiles. Local scores condition on selected rows and approximate independent symbols; nonconverged iterative output and local signs cannot establish an accepted block.
#### [0.0.417] - 2026-11-24
##### Purpose
*  Independently score the erased E404 B8 header against the pre-decision waveform, with known non-target headers to measure ranking accuracy.
##### Changes
*  Add E405 with target-excluded gain fitting, four channel models, exact marginalized constellation likelihoods for all 65536 counters, raw sample receipts, and pinned literature and implementation references.
##### Scientific record
*  Frame 52 candidate 0xEE0A ranks 13th without a template and second with the template under Code 5 and neighbor calibration. Conditional winner 0xEC0A differs at system bit 6873, by 2.539 modeled nats. The Code 5 no-template branch ranks all 82 observed controls within 32. The missing block remains erased.
##### Validation
*  python -m unittest discover -s tests passed 790 tests. Two isolated runs produced identical output with no canonical mutation. An independent pass checked 95 input hashes, 426 source pages, 83 raw windows, and 332 full candidate rankings and header scores. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact historical evidence files and 70 dependency snapshots. Both staged LFS pointers match their complete output hashes and sizes.
##### Limitations
*  Single Qin Ku capture, one frozen head per evaluated span and a complex Gaussian model with approximate carrier variances. Template conditioning is not independent of E404, and ranking is not FEC acceptance or a calibrated error probability.
#### [0.0.416] - 2026-11-24
##### Purpose
*  Measure whether observed outer framing and two neighboring inner headers predict a split B8 header with the target bytes withheld.
##### Changes
*  Add E404 with the E403 byte overlay, physical-clock pairing, replayed two-sided fragment-header predictions, explicit erasures, counter controls, and pinned CCSDS and Yamcs comparisons.
##### Scientific record
*  All 83 descriptor-compatible edges have outer step one before checking the outer count. The two-sided predictions match 13 of 13, 39 of 39, and 13 of 30 observed headers across the three families. One additional observed header validates without a complete body; a second predicted header remains wholly erased.
##### Validation
*  python -m unittest discover -s tests passed 788 tests. Two isolated runs reproduce bytewise with zero canonical mutations. Independent verification checked 78 input hashes, all 83 pair coordinates, observed header byte provenance, predicted fields, the outer-step distribution before filtering, and available full-body path digests. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact historical evidence files, and 70 dependency snapshots. Both staged LFS pointers match the output size and digest.
##### Limitations
*  Single Qin Ku acquisition, two-frame candidate window and readable flanking anchors. The 1538-byte family retains substantial sequence exceptions. Predicted fields cannot replace erased observations. Inner end-to-end integrity and application semantics remain unknown.
#### [0.0.415] - 2026-11-24
##### Purpose
*  Transfer check-message boosting from published LDPC research to frozen Qin Ku residuals and separate the effect of extra iterations.
##### Changes
*  Add E403 with paired 45-sweep anchor and same-degree random row boosts, an unweighted 90-sweep branch, independent whole-symbol holdouts, byte exports, and pinned external source checks.
##### Scientific record
*  Of 1099 missing physical blocks, extended decoding accepts 112 and reads 182784 bytes plus five new complete B8 records. Anchor and random boosting accept zero and two, both random successes reproduced by extended decoding. The two held views require more than 45 sweeps for at least one mask on all 112 accepted blocks.
##### Validation
*  python -m unittest discover -s tests passed 786 tests. Two clean isolated replays match bytewise with zero canonical mutations. The first two matching trials retain isolation-guard failures caused by a concurrent reference-index edit. Independent verification checked 88 input hashes, 1161 physical coordinates, 469 pages, 112 re-encodings, 224 held waveform scores, five raw records, and the unchanged bytes of 3232 prior children. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact evidence files, and 70 dependency snapshots. All four LFS pointers match the output size and digest.
##### Limitations
*  One Qin Ku acquisition, one selected check row and a fixed boost of eight. The 987 remaining physical positions include 301 with nominal convergence and insufficient holdout evidence. Inner application semantics and transfer to another acquisition remain unresolved.
#### [0.0.414] - 2026-11-24
##### Purpose
*  Test whether the counter exceptions inside 1538-byte B8 child runs are predicted by earlier headers of the same label.
##### Changes
*  Add E402 with frozen physical-group calibration and holdout, paired counter scores for three child lengths, per-event observed headers and predecessor indices, plus primary papers and pinned NetPlier code references.
##### Scientific record
*  The 1538-byte family has 93/98 held same-label hits against 83/98 adjacent hits on the same targets, with ten gains in two groups and no losses. Thirteen of 111 held adjacent targets have no same-label predecessor. The 1402- and 1416-byte controls retain 1078/1078 and 635/637 hits.
##### Validation
*  python -m unittest discover -s tests passed 784 tests. Two isolated outputs match bytewise with zero canonical mutations. Independent readback checked 76 input hashes, 2900 source-header pairs, four learned transitions and 42 paired summaries. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files, 143 byte-exact evidence files and 70 dependency snapshots. Both staged LFS pointers match the complete JSON size and hash.
##### Limitations
*  One Qin Ku capture. The full-header and short-tag models agree on these observations. Five scoreable 1538-byte held targets remain unexplained, and the label semantics, post-parent continuity and transfer to independent captures remain unknown.
#### [0.0.413] - 2026-11-24
##### Purpose
*  Use independently accepted new Qin bytes to test B8 descriptor coverage, counters and cross-frame reconstruction across three formats.
##### Changes
*  Add E401 two-snapshot comparison with physical alias merging, partial parent handling, 1402/1416/1538-byte signatures, raw child exports and primary-source comparisons.
##### Scientific record
*  351 accepted blocks enable 169 newly bounded complete children and 10 new unique two-frame joins. Of the 169 children, 38 were already byte-visible. All 65 previous joins remain and all 75 unique paths have outer unit steps.
##### Validation
*  782 unit tests passed. Isolated JSON outputs match bytewise with no evidence changes. Independent readback verifies 76 input hashes, 351 overlay positions, all 169 child bytes, 10 joined spans, source blocks and Code 5 times. git diff --cached --check and python tools/verify_project.py --staged passed, accounting for 183 original files and 143 byte-exact evidence files.
##### Limitations
*  One Qin Ku capture. Counter results are conditioned on three frozen families and the capture window. New child extents include already visible bytes. Source and target fragments pass structural validations, while application semantics and end-to-end inner checks remain unresolved.
#### [0.0.412] - 2026-11-24
##### Purpose
*  Isolate carrier-variance effects under the historical full MCS 92 affine and punctured feedback receiver.
##### Changes
*  Add E400 physical backlog replay, frozen Code 5 and QAM references, four variance branches, raw record exports, and a paper survey with pinned source.
##### Scientific record
*  Across 1,335 physical gaps, fixed, Code 5, fused and shifted variance accept 10, 190, 228 and 1 block. Aligned union recovers 236 blocks and 385,152 bytes, yielding 16 newly readable records and 13 closed allocations.
##### Validation
*  780 unit tests passed. The isolated 8-worker and 6-worker outputs are byte-identical with zero canonical mutations. Independent readback verified 94 input digests, 469 archive pages, 62 physical controls, 225 unchanged comparable E363 receipts, donor separation, both masks and all 16 raw record spans. git diff --cached --check and python tools/verify_project.py --staged passed, accounting for 183 original files and 143 byte-exact evidence files.
##### Limitations
*  All strata are from one Qin Ku capture. Six archive groups contain 1,206 target blocks. The experiment measures effective variance transfer and does not identify the propagation or interference model, and remaining traffic semantics are unresolved.
#### [0.0.411] - 2026-11-24
##### Purpose
*  Check whether independent Code 5 residual variance improves all remaining physical coordinates in MCS 85, 88 and 92.
##### Changes
*  Add E399 fixed, aligned and shifted variance replays across 57 archive groups, two Code 5 reference scores per frame, verified record byte exports and fixed Sionna references.
##### Scientific record
*  Of 2,932 distinct missing blocks after E398, fixed, aligned and shifted variance accept 56, 113 and 40. The aligned branch includes all other passes and adds 57 beyond fixed. New accepted bytes total 174,400, exposing 14 readable outer records and eight closed allocations.
##### Validation
*  778 unit tests passed. Two isolated decodes (8 and 6 jobs) and two record exports are byte-identical within each pair and have zero canonical mutations. Independent readback verified 93 and 68 input hashes, 856 pages, 2,932 physical targets, 132 controls, all dual masks and 14 raw record spans. git diff --cached --check and python tools/verify_project.py --staged passed, accounting for 183 original files and 143 byte-exact evidence files.
##### Limitations
*  All samples come from one Qin Ku capture. The variance is an effective residual on a fixed receiver and does not identify a source of interference. MCS 92 has no new doubly validated block with this layered receiver; dedicated feedback and channel models were tested in earlier experiments.
#### [0.0.410] - 2026-11-24
##### Purpose
*  Distinguish low-syndrome LDPC failures from receiver-dependent erasures across MCS 85, 88, and 92.
##### Changes
*  Add E398 grouped replay with syndrome trajectories, greedy postprocessing control, Code 5 mutually held waveform scoring, accepted byte and B8 child exports, and primary papers and pinned AFF3CT references.
##### Scientific record
*  On 145 physically distinct missing blocks, 2 pass exact reencoding and both symbol holdouts with aligned Code 5, adding 3,136 bytes. Flat and shifted controls recover no missing blocks. Sole nominal low-syndrome repair does not survive the masks. Frame 726 now has readable 1,416-byte children F7FA and F7FB.
##### Validation
*  776 unit tests passed. Two isolated decodes (8 and 6 jobs) and two child exports are byte-identical within each pair, with zero canonical mutations. Independent checks verified 91 decode input hashes, 856 archive pages, 66 child export input hashes, 191 CRC8 H1 references, finite masks and exact child bytes. git diff --cached --check and python tools/verify_project.py --staged passed, including 183 original files and 143 corroborated evidence digests.
##### Limitations
*  Panel and controls come from a single Qin Ku capture. Both added blocks occur in one archive fold. No MCS 92 target passes this receiver. The frame 726 parent still lacks two blocks. Low syndrome weights do not identify actual bit error counts or a trapping set.
#### [0.0.409] - 2026-11-24
##### Purpose
*  Aggregate verified receiver advances and expose the physical backlog across all 19 Qin H2 formats.
##### Changes
*  Add E397 baseline reconstruction, verified overlays, archive and physical gap inventories, frame 125 byte export, and a survey of LDPC postprocessing sources with fixed GitHub files.
##### Scientific record
*  The 63 additional positions contribute 98,976 bytes. Of 65,569 archive blocks, 61,651 are available without forced target bits, 4 use a PN15 suffix prior, and 3,914 remain erased. The 3,849 physical gaps concentrate in MCS 92, 85, and 88. Reanalysis yields 1,007 CRC24 directories and 3,642 closed allocations.
##### Validation
*  774 unit tests passed. Both final isolated runs each produced two byte-identical results and no canonical mutations. Independent readback verified 71 input digests, 4,580 archived and 4,491 physical allocations, 103 overlay receipts, 63 new blocks, every gap coordinate, and the frame 125 bytes. Initial raw Python-to-JSON representation comparison failed without producing an artifact and was corrected. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files accounted for and 143 byte-exact evidence files.
##### Limitations
*  Coverage applies to the CRC8-confirmed H2 inventory of one Qin Ku capture. Whole physical blocks identify repeat observations, and four PN15-conditioned blocks retain their separate acceptance. This census imports already verified bytes. Listed external decoders have not been benchmarked on the remaining Ku gaps.
#### [0.0.408] - 2026-11-24
##### Purpose
*  Test whether fixed Fourier projection and a weighted delay covariance improve validated same-frame MCS 88 decoding.
##### Changes
*  Add E396 experiment, frozen donor controls, raw descrambled record exports, two estimator tests, and a survey of primary papers and pinned source. Update the project evidence index.
##### Scientific record
*  On 545 comparable missing blocks the same-frame, short-delay, covariance, and shifted covariance arms passed dual holdout for 40, 32, 33, and 5 blocks. The structured estimates add 3 physical blocks and 4,800 bytes. The shifted passes all reproduce prior blocks. Two newly readable records are 30-byte 0x80 and 480-byte 0xB8.
##### Validation
*  772 unit tests passed. The isolated 8-job and 6-job runs produced byte-identical JSON and zero canonical mutations. Readback verified 58 input digests, 509 archive pages, frozen same-frame receipts, new block digests, dual masks, record source bytes, and the frame 125 zero tail. git diff --cached --check and python tools/verify_project.py --staged passed with 183 original files accounted for and 143 byte-exact evidence files.
##### Limitations
*  Nine targets lack same-frame donor support. Both archive folds are from one Ku capture. On a separate waveform reference the structured estimates have higher median error than ordinary smoothing. The fixed prior models the residual equalized response and does not identify physical paths or application semantics.
#### [0.0.407] - 2026-11-24
##### Purpose
*  Check whether local carrier-response estimation transfers across independent Ku acquisitions and make existing Code 37 evidence directly discoverable.
##### Changes
*  Add E395 Code 28 waveform comparison with two reproducible runs, frequency-basis tests, and source survey. Update the decoding index and Code 37 external acquisition survey.
##### Scientific record
*  Code 5 same-frame calibration reduces Code 28 mean waveform error in 67/67 Qin and 4/4 Xidian frames, with median reductions of 10.44% and 5.00%. Fixed short-delay projection improves on ordinary same-frame smoothing in 65/67 Qin and 0/4 Xidian frames. E389 readback confirms 2,687/2,688 Code 37 nearest decisions agree with masked predictions.
##### Validation
*  python -m unittest discover -s tests passed 770 tests. E395 dual isolated artifacts were byte-identical and both reported no canonical evidence changes. Independent readback verified 21 input digests, 291 pinned Qin pages, 1,277 system-bit digests and per-frame score counts. E389 readback verified both outputs, 16 inputs, the single raw disagreement and all seven PN15 arms. git diff --cached --check and python tools/verify_project.py --staged passed, accounting for 183 original files, 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  The E395 target waveform uses already verified bits, and the Xidian side contains only four frames from one capture with a different processing path. This adds no newly decoded bytes. The seven Code 37 blocks still represent a single capture, and the internal PN15 register behavior across parity remains unobservable.
#### [0.0.406] - 2026-11-24
##### Purpose
*  Look for complete contiguous records outside parsed descriptors and independently test the contents of direct and reconstructed 1416-byte observations.
##### Changes
*  Add E394 with a frozen three-header extent rule, spacing and counter controls, raw inferred span receipts, separate direct and reconstructed integrity comparisons, and pinned literature and source references.
##### Scientific record
*  All 802 predictions landing on known descriptor starts match their exact spans. A further 120 fully visible spans across 16 frames contain 169920 previously decoded bytes with newly inferred boundaries. The 944 direct and 31 joined records yield no tested complete encapsulation, and each of four CRC partitions excludes all 9504 tested layouts.
##### Validation
*  768 unit tests pass. Two E394 artifacts match SHA-256 8313894ce0216078fe5823362b84dc6ae9eaa18b9bb5c46e6698b15618a00eb2. Reopened and verified 64 input files, all 975 direct and joined byte digests, and all 120 proposed spans and supporting headers. git diff --cached --check and python tools/verify_project.py --staged pass. All 143 frozen evidence files are byte-exact.
##### Limitations
*  The proposed spans have fully observed bytes and inferred boundaries. Qin group holdouts share one capture. The tested contiguous CRC layouts and bounded encapsulation families do not resolve inner semantics.
#### [0.0.405] - 2026-11-24
##### Purpose
*  Test whether the header and length recovered from the recent MCS 88 bytes predict child boundaries and cross-frame lengths on other archive groups and modulation formats.
##### Changes
*  Add E393 with a frozen header scan, group-preserving archive overlay, counter and fragment controls, and a cross-source framing survey. Parameterize the previous 1512-byte helper with unchanged defaults.
##### Scientific record
*  The fixed header occurs on 944 complete 1416-byte children spanning MCS 85, 88, and 92, including 532 on held groups. Of 528 held adjacent counter pairs, 526 increment big endian and none little endian. Thirty-one unique joins satisfy observed lengths and paired counters with flags hidden, including 17 with both endpoints held. Revealed end and start flags agree on all 31.
##### Validation
*  766 unit tests pass. Both E393 runs match SHA-256 bafcc4e037e2a0e5f2ae94b2507deeb57b72f67c65758c04d80287d8bb730cc8. Independently checked 62 inputs, 122 record spans, and all 31 joins. The E387 replay is byte-identical to the earlier 1512-byte artifact. git diff --cached --check and python tools/verify_project.py --staged pass. All 143 frozen evidence files are byte-exact.
##### Limitations
*  Qin held groups are from one capture. The fixed header has been tested on a separate Xidian capture with no observed matches in the available data. Inner protocol checksums and application semantics remain unresolved.
#### [0.0.404] - 2026-11-24
##### Purpose
*  Test whether the large MCS 88 residuals respond to carrier calibration transferred from separately verified data resources.
##### Changes
*  Add E392 with frozen same-frame donors, left-out waveform references, a disjoint-group calibration and a shifted-carrier control. Archive renewed decoder receipts and validated system bytes and record boundaries.
##### Scientific record
*  Across 554 targets, 545 support the same-frame branch. It recovers 40 physical blocks and 64000 bytes, versus zero baseline and other-group and one shifted-carrier pass reproduced by same-frame. Eight allocations close to received zero tails, yielding nine newly readable records plus six in partially recovered allocations. Held donor waveform error improves at all 112 common allocations with a median 12.82 percent reduction.
##### Validation
*  764 unit tests pass. Eight-worker and six-worker E392 artifacts match byte for byte at SHA-256 750f1e7b26950c18801134e8433b3fc753712474b8a246ad1d4e9c7b8b2e2ab3. Independently verified 60 inputs, 509 page receipts, 554 baseline trials, donor exclusions, 40 double-mask passes, and all 15 new record spans. git diff --cached --check and python tools/verify_project.py --staged pass. All 143 frozen evidence files are byte-exact.
##### Limitations
*  All measured groups belong to one Qin Ku recording. Archive folds measure disjoint-group transfer inside that recording. The estimates test fixed frequency smoothing and specified cohorts. 514 targets retain erasures, and the outer records do not establish application semantics.
#### [0.0.403] - 2026-11-24
##### Purpose
*  Test whether residual MCS 88 parity-check failures can be solved in small independent components using the same received likelihood and fixed comparison budgets.
##### Changes
*  Add E391 with two bounded GF(2) repair methods, graph component and elimination receipts, frozen measured and synthetic controls, and primary-source comparisons. Retain a read-only optional posterior result from the existing minimum-sum implementation.
##### Scientific record
*  Of 554 measured targets, 547 remain at 477 to 938 failed checks after fixed iteration and seven converge only nominally. With 2048 candidate columns, global and local branches cover 125 and 276 of the 547 failed syndromes respectively, solve none, and accept zero new blocks. The local largest component has median 2048 columns. Eleven historical controls pass both masks with matching bytes, and both synthetic injections are recovered exactly.
##### Validation
*  762 unit tests pass. E391 with eight and six workers is byte-identical at SHA-256 76cd544fa8124889cb8ddb3bb38e07581d1091c4704bd8f715d67024db13acef. Independently verified 54 hashes, 509 archive page receipts, 554 target positions, and 14 masked baselines. git diff --cached --check and python tools/verify_project.py --staged pass. All 143 frozen evidence files are byte-exact.
##### Limitations
*  All measured examples are from one Qin Ku acquisition. The unsuccessful repairs are specific to the tested posterior, selected sets, and column and list limits. Coverage is necessary for syndrome solvability and zero syndrome alone cannot verify the transmitted bits.
#### [0.0.402] - 2026-11-24
##### Purpose
*  Make global source discovery searchable at the original citation line and connect published methods to reproducible Ku receiver and decoding tests.
##### Changes
*  Add E390, a fixed-revision citation cross-index, links to four hash-verified catalog snapshots, explicit source aliases, and seven primary-source assessments with three pinned GitHub file digests.
##### Scientific record
*  Resolve 1366 citation occurrences in 482 documents to 541 locators, including 97 GitHub repository identities with 68 full-commit references. Four catalogs yield 1132 merged candidate identities, of which 38 overlap the citation corpus, with 41 unresolved title records also retained. Source checks add a Chinese Doppler simulation, two documented ESA narrowband acquisitions, and a localized inversion decoding comparator.
##### Validation
*  760 unit tests pass. Two isolated E390 outputs match byte for byte at SHA-256 b787a211e0cb42aacfc6ef2cb6cf47820e9347b8ad0eb09e8bc3b314a5581ee3. Independently verified all 482 document hashes, all 1366 citation locations, ten additional input hashes, and every catalog row assignment. git diff --cached --check and python tools/verify_project.py --staged pass. All 143 frozen evidence files are byte-exact.
##### Limitations
*  Catalog coverage is bounded by the frozen queries and publicly supplied locators. Normalized identifiers need not represent distinct publications or independent recordings. General coding benchmarks and simulated channels have not yet been validated on the target Ku frames.
#### [0.0.401] - 2026-11-24
##### Purpose
*  Link the Code 37 raw nearest decisions and independent algorithmic predictions at each known received coordinate.
##### Changes
*  Add a hash-checked E389 evidence export, archive three fresh isolated replays, and record external Ku literature, source code and acquisition routes.
##### Scientific record
*  All 2688 first-parity bits recover from outside the whole-symbol mask. Nearest decisions agree at 2687 positions, and all 1152 historical holdout positions agree. Two multi-block allocations close only with per-block systematic PN15 reset. The Graz literature adds a 100 MHz reception reference.
##### Validation
*  756 unit tests pass. Three fresh input replays match their historical artifacts byte for byte. Two E389 runs match at SHA-256 34f5b23d512c5315b0f9b17a4972d87ad51c351bb0778b02caad712fbd695f01. Independently checked 16 input digests and seven casewise waveform controls. git diff --cached --check and python tools/verify_project.py --staged pass, with all 143 frozen evidence files byte-exact.
##### Limitations
*  All seven Code 37 blocks belong to the same historical Xidian Ku recording. Systematic restart does not identify transmitter register behavior inside parity. The public source survey does not establish a second Code 37 capture.
#### [0.0.400] - 2026-11-24
##### Purpose
*  Evaluate inner integrity and packet structure of the newly verified long and interleaved short B8 children using standards, controlled scans, and equal-length polynomial differences.
##### Changes
*  Add E388 with byte provenance reconstruction, paired ULE and GSE direct-IP checks, an RFC CRC fixture, inherited IP and compression tests, grouped affine CRC layout tests, and descriptive body comparisons.
##### Scientific record
*  Across 670 records in four families, no supported inner wrapper passes its complete acceptance checks. Calibration and holdout both exclude all 9504 tested affine CRC layouts for the directly read 1512-byte 4509 and 76-byte 8709 families. All 970922 within-family 16-byte windows are unique.
##### Validation
*  754 unittest tests passed. Final independent runs produce SHA-256 6c948cafd0e283fb29cd438d3669dac2ea5e876e66299f38b9970a7da628a013. Verified 62 input hashes, 670 record receipts, 980302 IP and compression offsets, 978962 link offsets, four CRC sweeps, and the controls. Both runs report zero canonical mutations.
##### Limitations
*  The short 4509 and joined families lack enough within-group CRC witnesses. Tested CRCs cover only the defined contiguous affine layouts. The wrapper checks cover direct UDP or TCP and self-contained encapsulations. Byte statistics alone cannot determine the underlying format.
#### [0.0.399] - 2026-11-24
##### Purpose
*  Locate early MCS 85 tag and spacing observations in FEC-accepted bytes and determine whether the 1512-byte structure transfers across Ku formats.
##### Changes
*  Add E387 with physical-frame deduplication, masked archive scanning, tag and length receipts, two-endian interleaving and carry checks, cross-frame reconstruction, and a separate legacy Ku control. Record primary papers and pinned implementations.
##### Scientific record
*  Qin yields 653 complete 1512-byte children with one 18-byte signature across MCS 71, 75, 78 and 85. Held 4509 pairs increment 474 of 476 in big endian and zero in little endian. Frame 156 shows interleaved 4509 and 8709 counters and a carry. Four held MCS 71 fragment pairs reconstruct 1512-byte children and confirm the expected flags after pairing.
##### Validation
*  751 unittest tests passed. Two isolated outputs match SHA-256 9c04d4a4e30a3be44b863ac4cd89f25f92aec7816ce165fc526003f64e7484e8. Independently verified 62 input hashes, 1,928 child coordinates and digests, both frame 156 sequences and all four joined byte strings. Both runs report zero canonical mutations.
##### Limitations
*  Qin panels come from one Ku capture, with selected historical discovery groups assigned to calibration. Tag lengths have measured exceptions and the 03E9 tag has no held example. No anchor hit in the limited legacy Ku comparison. Reconstructed bytes have structural support; inner integrity and application semantics remain unknown.
#### [0.0.398] - 2026-11-24
##### Purpose
*  Apply the receiver model selected in E385 without refitting to the full frozen two-format gap inventory.
##### Changes
*  Add E386 with paired fixed and conditional likelihood decoding, explicit prior-group exposure, physical-coordinate conflict checks, and a frozen byte and outer-record export. Register literature and GitHub references for transfer and post-FEC benchmarking.
##### Scientific record
*  Replay all 1,661 original gaps in 59 groups and reproduce the one E385 block. Obtain 15 additional MCS 85 blocks at distinct physical coordinates, adding 23,040 bytes. Qin frame 156 closes a 37,925-byte B8 across 25 blocks, and frame 282 yields a complete 327-byte B8 inside an incomplete allocation. All 554 MCS 88 gaps remain.
##### Validation
*  749 unittest tests passed. Two isolated full-archive runs matched decoder SHA-256 8b26a66f2a18ed72760bfd0b570709ce1385b110f1a05f21fed14152c803c709 and record SHA-256 1edccc55f511fc9231ca7532ca11d1c676d10287a8fdb0aa457090d38aeae7a2. Verified 48 input hashes, 884 pinned soft-symbol pages, 1,661 frozen target coordinates, 106 exact prior trials, and complete byte and boundary receipts for both new records. No canonical evidence mutations.
##### Limitations
*  Only six target coordinates belong to groups and physical frames unused in E385. Most gains measure within-archive transfer to other blocks. No test used a second Ku capture or resolved inner payload semantics.
#### [0.0.397] - 2026-11-24
##### Purpose
*  Transfer symbol-dependent Gaussian and heavy-tail models from published demapping work to the measured MCS 85 and 88 holdouts.
##### Changes
*  Add E385 with supervised calibration of real I/Q moments, five likelihood arms, whole-group and physical-frame separation, exact frozen decoder baseline, holdout scores, and raw payload and record export. Register original literature and pinned GitHub sources.
##### Scientific record
*  On 106 previously erased held blocks, point-dependent Gaussian gives seven nominal convergences and one double-holdout acceptance. The MCS 85 result adds 1,536 bytes and two B8 records ending at 198 and 568. Point Student t improves held known-block bit log loss from 0.138889 to 0.124583 nats per bit, with zero new double-holdout acceptances.
##### Validation
*  747 unittest tests passed. Paired decoder runs match SHA-256 3a7f546326abb0908a960c16447bce9b7a8e62a6cc7df7e876490cfc8a382861 and paired record runs match 4a2c5fb94109143bbcb344ca8ab20711620f48062cc2da644b27d8a5d54e0440. Independently checked 48 input hashes, 159 holdout baseline receipts, archive group and physical frame separation, two holdout masks, decoded bytes, and record checks. Zero canonical evidence mutations.
##### Limitations
*  Calibration uses 16 already accepted blocks from one Ku acquisition. The 106 targets are a stratified subset with unknown ground-truth bits. Measured metrics rank the tested receiver models, with no inference to hardware cause, archive-wide recovery, or business semantics.
#### [0.0.396] - 2026-11-24
##### Purpose
*  Transfer dynamic scheduling ideas from public LDPC research to measured missing Cross-32QAM blocks and compare them with a work-matched fixed schedule.
##### Changes
*  Add E384 with frozen whole-group sampling, four schedules on the same observations and disjoint held symbols, explicit edge-work counters, and validated record and byte export. Register primary research and pinned GitHub reference code.
##### Scientific record
*  Among 298 prior erasures in six formats, residual-first 30 sweeps and fixed 60 sweeps each recover two distinct blocks, adding 5,600 decoded bytes and three closed outer records. Fixed 30 sweeps and residual-last recover none. All 139 sampled MCS 85 and 88 erasures remain. Actual work is 1,105,371,648 and 1,102,320,896 check-edge evaluations for residual-first and fixed 60 respectively.
##### Validation
*  744 unittest tests passed. Two decoder runs matched SHA-256 d44e74b9f62d0ef4e89c183e4172df501a71a2f2a3ac7bc0c1ef57042ca00012. Two payload runs matched 9078ac29667d9eec6d30c364d36eef8d59e7dc0239dd22b12049ef8eef1b97e2. Independently checked 50 input hashes, 453 census coordinates, matched holdout waveform and digest receipts, and three raw record spans. All four final runs reported zero canonical mutations.
##### Limitations
*  This stratified sample uses one Ku capture. The 60-sweep arm was added after the preview to match the check-edge budget. Neither the sample results nor edge evaluations directly measure archive-wide recovery or elapsed time. Business semantics remain unknown.
#### [0.0.395] - 2026-11-24
##### Purpose
*  Establish one archive-wide coordinate and byte-availability denominator for all 19 Qin Ku H2 formats.
##### Changes
*  Add E383 with hash-checked historical byte inputs, separate MCS 93 suffix-conditioned soft-symbol replay, physical duplicate accounting, record-boundary controls, and an on-demand frame JSON.
##### Scientific record
*  Of 65,569 declared blocks in 4,580 allocations, 61,588 have 82,576,288 complete bytes without forcing target payload bits, four are suffix-conditioned, and 3,977 have erasures. There are 1,007 CRC24 directories, 8,706 closed-chain records, and 80 complete records in partial allocations. Three wrong descrambling arms yield zero in all those record categories.
##### Validation
*  741 unittest tests passed. Two isolated runs matched census SHA-256 a868dc430de03cf112c0ab20304e5cfd59ad4fe1e3d2f8d1ba14c094faa97f14 and frame SHA-256 23647d10e07904cb887c200a80b86a06cee99f341eab149f6a62cc1ee0edab65 with zero canonical mutations. An independent check recomputed 62 input hashes, 4,580 allocation coordinates, 65,569 block states, 80 partial-allocation record spans, and the sample allocation digests for 92 blocks.
##### Limitations
*  This is one Ku capture and one H2 block denominator. Historical receiver training and post-decoding polarity checks remain in their source receipts. Only replayable bytes are counted. MCS 93 uses a known PN15 suffix during FEC. Outer record closure leaves inner semantics and integrity unresolved.
#### [0.0.394] - 2026-11-24
##### Purpose
*  Reconstruct and export systematic bytes from all blocks accepted by the archived baseline and schedule experiments in the four Cross-32QAM formats.
##### Changes
*  Add E382 with exact source-to-byte replay, explicit erasures, partial record parsing, duplicate observation accounting, and PN15 controls.
##### Scientific record
*  Export 2162 of 2792 declared blocks as 2985312 bytes. The union closes 721 allocations with 922 records, plus 17 complete records in partial allocations. Four same-frame time-domain blocks match both digests.
##### Validation
*  738 unittest tests passed. The seven- and five-worker isolated runs match SHA-256 6dd06a42b50e11a0036b0f599f3fa55ee26f75d34c55ef8e7c468bb7954c5a4a with zero canonical mutations. Independently verified 2162 wire and byte digests, 630 erasures, 17 complete and 21 incomplete spans, 1138 source page receipts, and all 14 input hashes.
##### Limitations
*  The 72 additional exported blocks come from frozen E319 schedule acceptance. The archive is one Ku reception. The 250 MS/s comparisons overlap that reception. Inner integrity and payload semantics remain open.
#### [0.0.393] - 2026-11-24
##### Purpose
*  Replay all archive allocations of the three lower-order H2 formats, independently erase system and parity symbols, and verify their record structure.
##### Changes
*  Add E381 with fixed receiver and GF(2) encoding checks, exact systematic byte export, the zero-record Code 5 directory parser, and two focused regressions.
##### Scientific record
*  All 278 declared blocks and 69 allocations passed. The export has 168704 bytes, 65 CRC24 directory observations, and 42 outer records. All 27 Code 5 H2 units carry the same eight-byte empty directory and 120 zero bytes.
##### Validation
*  737 unittest tests passed. Two final isolated runs have no canonical mutations and match SHA-256 d4389a19f0e56ff3e568704a65d35b757b3cc394e5bab696cbda55fa7a90f817. Verified 418 archive pages, 278 block receipts, 69 closure digests, 65 CRC flips, 12 input hashes, and all 43 E063 held coordinate bytes.
##### Limitations
*  The measurements use one Qin Ku archive with author-side preprocessing. The 27 empty directories are repeated identical content. The allocation trigger and application record semantics remain unresolved.
#### [0.0.392] - 2026-11-24
##### Purpose
*  Transfer Qin fragment coordinates to independent legacy Ku observations and resolve codeword complement ambiguity using verified record geometry.
##### Changes
*  Add E380, export all ten non-Code-5 formats from verified H2 coordinates, record archived and complement PN15 controls, and add two fragment tests.
##### Scientific record
*  All 32 allocations and 534 blocks close after choosing the complement for four Code 10 and one Code 12 allocations. Six split and ten complete-inner continuities reproduce public Xidian receipts, with all measured outer steps equal to one.
##### Validation
*  735 unittest tests passed. Two final isolated replays exited zero without canonical mutations and match SHA-256 755c89f17cb9db5be07c9690f27e60b7e8f2ffe12af3285c48e5eaa80f5c4fa4. Independently verified 32 byte streams and 32 fragment spans, 16 serial CRCs and flip controls, 25 input hashes, and six published fragment lengths.
##### Limitations
*  The independent Xidian capture spans 24 ms. Record evidence selects the complement despite symmetric FEC parity, and one complemented allocation lacks a directory CRC. Payload semantics and an independent inner integrity check remain unresolved.
#### [0.0.391] - 2026-11-24
##### Purpose
*  Compare outer counter behavior across continued records and ordinary inner sequence boundaries, and test outer-only global assignment.
##### Changes
*  Add E379 with ordinary record census, intermediate counter receipts, two graph regressions, fixed algorithm references, and an optional all-records mode in the shared parser.
##### Scientific record
*  Outer increment one occurs on 819 of 832 same-key ordinary boundaries and 33 of 1070 different-key neighbors. Of 1504 outer-only two-frame edges, 354 fail the fixed inner criteria despite the same unique maximum matching.
##### Validation
*  733 unittest tests passed. Two isolated final runs exited zero without canonical mutations and match SHA-256 9183c2500cba50814b71e6cac9014d0865cadac31dd8fc04453c19c8512b38b8. Independently verified 1504 edge endpoints, all 512 miniature graph optima, 46 input hashes, and all 1152 E378 path digests.
##### Limitations
*  All measured records came from one Qin Ku reception. The ordinary and control cohorts differ in frame relation. Maximum matching gives consistency within the candidate graph. The specific scope of the outer counter and inner integrity remain unresolved.
#### [0.0.390] - 2026-11-24
##### Purpose
*  Transfer the published Ku continuation rules to independently recovered local bytes and test whether outer counter values are needed to select paths.
##### Changes
*  Add E378, fixed source and standard comparators, directed two-frame and three-frame candidate search, explicit counter removal, source byte receipts, and two regression tests.
##### Scientific record
*  Recover 1150 unique two-frame paths and two unique three-frame paths on one Qin capture. Counter zeroing leaves all 1152 path coordinates and joined digests identical. Reproduce the public MCS 70 path and identify a 1538-byte MCS 85 path at archive frames 211, 212 and 214.
##### Validation
*  731 unittest tests passed. Two isolated final runs report zero canonical mutations and identical JSON SHA-256 d3cbc629afb130a913c36c76d4b34c180fafc49e234f5374f0551f66d586a3e1. Independently verified 2306 original source spans, 1152 reconstruction digests, and 44 input hashes. Staged integrity and whitespace checks gate the commit.
##### Limitations
*  Only the Qin Ku recording and eligible verified spans are covered. Twenty-seven of 123 upstream two-frame reference paths do not have a usable source endpoint under this scope. Reassembly is structurally supported without an independently identified inner integrity check.
#### [0.0.389] - 2026-11-24
##### Purpose
*  Reproduce a published 13-bit field from accepted Ku allocations and test it against independently decoded Code 5 clocks.
##### Changes
*  Add E377, record field and phase tests, a pinned upstream methodology and parser entry, a whole-group transfer receipt, and the decode-map update.
##### Scientific record
*  Independently match all 32 published byte-pair coordinates. In 58 additional archive groups, 147 closed 0x80 records pass the fixed profile and have a median 4-tick error against the frozen 750 Hz model. Twenty physical frames show multiple field values.
##### Validation
*  729 unittest tests passed. Two isolated replays exited zero with zero canonical mutations and identical JSON SHA-256 3e5f50f1d758f9703fd145c3b084f51526151caaf10da02229d665c33611a503. Independently checked 196 records, 32 upstream coordinate matches and all 34 input hashes. Staged integrity and whitespace checks gate the commit.
##### Limitations
*  The upstream and transferred records come from the same Qin Ku capture; the external discovery set fixes the phase. Frame timing supports correlation while the specific event and profile units remain unresolved.
#### [0.0.388] - 2026-11-24
##### Purpose
*  Test whether the Code 28 and Code 37 middle parity can be reconstructed directly from the legacy outer coordinates under whole-symbol masking.
##### Changes
*  Add E376, two regression tests, a zero-based local equation map, generator-rank certificates, measured majority and consensus receipts, and a decoding-map update.
##### Scientific record
*  All 1920 local equations agree with the full generators on the systematic bases. From raw unmasked decisions, strict majority matches the full reference at all 48384 Code 28 and 2688 Code 37 positions. Tail-only nullities are 256 and 384 for the first parity segments.
##### Validation
*  727 unittest tests passed. Two isolated runs exited zero with zero canonical mutations and identical JSON SHA-256 ff6f6c86b03dacdc55f80e3e569a85cc4db8ce25ba3e1b5e512b7b4b0ac702a9. Independently checked ten payload hashes, 1920 equations, 51072 majority decisions, and every full syndrome. Staged integrity and whitespace checks gate the commit.
##### Limitations
*  The two formats share the historical Xidian Ku capture. The three equations have disjoint input positions per target, while multi-bit outer errors and receiver correlations remain possible. This is a first-parity reconstruction and leaves the transmitter's internal PN15 clock during parity unresolved.
#### [0.0.387] - 2026-11-24
##### Purpose
*  Trace available independent RF samples, freeze representative public ranges, and test whether the known Ku center comb transfers beyond StarLoc obs_0.
##### Changes
*  Audit the 11 public observation folders and import 30 precise IQ ranges from obs_1 and obs_2. Validate the publisher calibration exclusion, transfer the frozen detector, and record candidate wideband sources with their actual publication limits.
##### Scientific record
*  The 43.9453125 kHz two-tooth method passes power in five of six author-period windows and phase in three, with at least one three-tooth phase pass per recording. Both outside-period windows, both wired controls and four wrong spacings reject. These additions only span 2 MHz.
##### Validation
*  Verified all 30 source range hashes, 30720000 snapshot bytes and the calibration boundaries. Two independent second requests reproduce the selected range hashes. Isolated offline reruns exit zero with no mutations and identical SHA-256 1d2f19e8dd94096900e49613e3e28e9c543b54fb5771c41e2ecfb3e9f433547d. All 725 unit tests passed.
##### Limitations
*  Two near-in-time capture sessions on the same type of array. Short deliberately stratified windows do not identify unknown transmitters or population error rates. No new full-width header or payload verification.
#### [0.0.386] - 2026-11-24
##### Purpose
*  Check full allocation context and distinguish earlier nonzero spare labels from a fitted local OFDM interference model.
##### Changes
*  Add E374 with full allocation masked replay, physical FFT adjacency, same-donor affine and leakage fits, 2256 known masked controls, simple bit-copy comparisons, and fixed public paper and source references.
##### Scientific record
*  Re-encoded 94 of 97 blocks and reproduced all five prior systematic digests. Two nonzero labels survive the adjacent fit, with MCS 78 frame 411 also improving both held waveform fits. Two are ambiguous and one lacks a known right neighbor. All three proposed adjacent-bit copy rules have counterexamples.
##### Validation
*  Two isolated successes with zero canonical mutations and byte-identical SHA-256 16287eb9a6e4eb637b3977f65d40f009d8df3f835bcd14c2d5a4148b9ba207d5. Checked 12 artifact and 68 page hashes, five frozen digests and 2256 control masks. All 723 tests passed.
##### Limitations
*  Five retrospectively selected Qin allocations from one reception. This models only direct physical neighbors in the same OFDM symbol and does not establish the mechanism or population rate for nonzero labels.
#### [0.0.385] - 2026-11-24
##### Purpose
*  Determine which previously nonzero Qin terminal-label candidates survive protected-bit erasure and remodulation.
##### Changes
*  Add E373 with 104 preserved candidate locations, 95 matched zero controls, dual protective erasures, cross-carrier gain fits, local MCS 85 polarity anchors, and a fresh same-frame raw-IQ replay.
##### Scientific record
*  Thirty-five archive candidates pass dual reencoding. Five retain strong nonzero evidence, four MCS 85 and one MCS 78. Three archive candidates and a fourth same-frame raw-IQ candidate strongly support zero. The tested 95 matched zero candidates yield no strong nonzero.
##### Validation
*  Four isolated runs exited zero with no canonical evidence changes and byte-identical pairs at SHA-256 90ed8462f76ebcfeb2891e4148f9925226de6a05c180900aaa0bde193b130986 and c5c52493e78901a006d9852360f132127b4766cb7fd68788471c0c806083ac4e. Verified 27 reported input digests, every plan mask and score gate, and all 104 coordinates. All 721 unit tests passed.
##### Limitations
*  Candidate and controls were retrospectively selected in one Qin capture. Both IQ views of the paired case share one physical reception. Six gain failures, 21 ambiguous scores and 68 unresolved candidate decodes remain after the raw replay. The five positive samples do not identify the transmitter rule or application semantics.
#### [0.0.384] - 2026-11-24
##### Purpose
*  Separate protected coded bits from the remaining modulation labels and test the earlier apparent Code 27 nonzero label.
##### Changes
*  Add E372 with whole-symbol masked decoding, all-format terminal label census, Code 27 complement and PN15 branches, raw byte export, and standards and pinned source comparisons.
##### Scientific record
*  The 4096 Code 27 checks preserve full complement. PN15 and outside-last-symbol reconstruction select one polarity in six blocks across two receptions and every extra label is zero. Five Qin compact directories pass CRC24 with seven outer records. The wider census scores 13107 paired Qin terminal observations and retains 104 strong nonzero candidates after the Code 27 correction.
##### Validation
*  Four successful isolated runs have no canonical mutations and pairwise identical output. SHA-256 f3ff60761bf2dfebdb8dbf9f8c4c629f794d7badf8ecde5db32d736ef5d7d022 and 7ea606114592838bb4e2db2ce17b69e513d9182e066c883e343dc29f9fb787b9. Checked all artifact input hashes, five CRC residues, flipped-bit controls, six zero tails and contiguous spans. The two first geometry failures are retained. All 719 unit tests passed.
##### Limitations
*  Two Ku captures, with six Code 27 blocks. Other Qin nonzero candidates use paired views of the same observations and lack a complete masked protected-bit check. No application-layer semantics are assigned.
#### [0.0.383] - 2026-11-24
##### Purpose
*  Confirm the variable-data boundary without gating on known child signatures and test additive integrity alternatives to CRC.
##### Changes
*  Add E371, archive-group boundary ranks, nine checksum relation tests across 7425 layouts, three numerical controls, and a primary paper and pinned code comparison.
##### Scientific record
*  The 20-byte boundary ranks first among 1517 coordinates in 2508 calibration and 2786 held children, with 14 eligible held groups each ranking it first. The four preceding bytes are 00 B3 FF D0 across both partitions, including ten children outside frozen signatures. None of 400950 checksum layout-model-side combinations has a common constant.
##### Validation
*  Both isolated runs exited zero with no canonical mutations and identical JSON SHA-256 b507ef403f7aa8421a0aa4c00f3891fe6cd555acc6f87e837e7f408fc329993e. Independently verified six inputs, selected byte counts from E368, and all published partition boundary scores. All 717 unit tests passed.
##### Limitations
*  All groups share one Qin reception. Boundary evidence describes byte marginals. Complete-body semantics, integrity across records, alternative coverage, longer checks and conditional models remain open.
#### [0.0.382] - 2026-11-24
##### Purpose
*  Test whether the dominant 1524-byte B8 children carry an unknown fixed affine CRC near their tail.
##### Changes
*  Add E370, 2640 byte-aligned layouts per signature, separate whole-group checks, a measured 72-byte directory control, arithmetic tests, layout certificates, and primary literature plus pinned source comparison.
##### Scientific record
*  Across 2505 calibration and 2779 held children, all 15840 signature-layout-partition tests gave a polynomial degree upper bound below candidate CRC width. Recovered 0x11F21C5 from six measured directories and matched all five held directories. Reversed byte order and flipped controls were rejected. The 25 joins remain without an inner integrity model.
##### Validation
*  The first run exposed tuple versus JSON array normalization. Both corrected isolated runs exited zero with no canonical mutations and identical JSON SHA-256 7e7ecd7ef37617448684d046be63e3f453b567403f402b82d21f343c5d0e97fc. Verified eight input hashes, 15840 output bounds and an independent serial check of eleven measured controls and eleven flips. All 714 unit tests passed.
##### Limitations
*  One Qin reception and three previously selected signatures. The result bounds fixed-parameter CRCs shared by all observed children within each covered layout. Sparse subfamilies, corrupt observations, hidden state, different coverage and non-CRC integrity are unresolved.
#### [0.0.381] - 2026-11-24
##### Purpose
*  Identify recurring B8 child headers and check whether bytes already recovered from Ku MCS 57 can close children across allocation boundaries.
##### Changes
*  Add E369, deterministic whole-group split, exact signature scan, flag-blind dual-counter matching, slice and digest receipts, and a primary-literature and source-code comparison.
##### Scientific record
*  Freeze three signatures and match 2779 of 2786 held child starts. Reassemble 25 distinct 1524-byte children, including 16 with both endpoints held. One archived MCS 66 child shares an exact signature. The tested MCS 85 windows have no exact signature match.
##### Validation
*  Two final isolated runs exited zero with no canonical mutations and identical JSON SHA-256 0d30a19e6ccadf6014da03393cd6f9ae47bec6e85835799fe476ce4264737580. Independently checked 12 input hashes and both source slices for all 25 joins. All 712 unittest tests passed.
##### Limitations
*  The width was investigated retrospectively. Whole archive groups share one Qin reception. The templates omit three rare signatures, all 500 existing tail-check controls miss, and inner integrity and application semantics remain unresolved.
#### [0.0.380] - 2026-11-24
##### Purpose
*  Convert previously hashed MCS 57 FEC results into inspectable system bytes and validate the allocation record boundaries.
##### Changes
*  Add E368 nominal replay gated by historical dual-erasure receipts, byte export with explicit holes, PN controls and same-frame digest checks.
##### Scientific record
*  All 14245 accepted blocks replay and export 9572640 bytes. From 481 complete allocations, 467 yield unique record chains and 708 outer records. There are 379 CRC24 directories, no wrong-phase closure and four matching raw-IQ directories. Physical deduplication yields 14077 of 14162 available blocks.
##### Validation
*  Two isolated runs using seven and five processes are byte-identical SHA-256 da4e190300124413622345a9991c80b01e9b0f1415f666c27f698576c097bee6. Verified 1125 pages, 18 input hashes, all exported wire digests, 379 CRC residues and 708 spans. All 712 unittest tests passed. Staged integrity and whitespace checks gate the commit.
##### Limitations
*  Qin and the four matched raw IQ allocations share a reception. Eighty-five blocks are withheld by the prior dual-erasure gate. Directory CRC and exterior geometry alone do not establish inner application semantics.
#### [0.0.379] - 2026-11-24
##### Purpose
*  Test whether fixing one prefix suppresses the recoverable weak H2 candidates and compare unknown-length scoring on equal observation windows.
##### Changes
*  Add E367 with normalized forward trellis evidence, a same-length merged list, independent legacy waveform extraction, matched permutations and known-reference noisy controls.
##### Scientific record
*  Legacy full headers reproduce 18 of 18. At synthetic sigma 1.5 correct lengths improve from 13 to 18 and correct headers from 10 to 13 of 18. Nominal and permuted weak legal matches rise to 16 and 14 of 28. No weak header meets full and split consensus even in the checked body-conditioned cases.
##### Validation
*  Two isolated runs exited zero with byte-identical SHA-256 ba3df67ac9fcafecf99ab7ce69488996257082a671977aaebb4cc5d6eab5ab14 and zero canonical mutations. Rechecked 12 input hashes and 425 candidate CRCs. All 712 unittest tests passed. Staged integrity and whitespace are commit gates.
##### Limitations
*  A single weak reception, fixed H2 start, empirical minimum block packing and a fair BPSK tail model. Three relative score scales are checked, not fitted as measured noise. Synthetic controls share a paired noise direction.
#### [0.0.378] - 2026-11-24
##### Purpose
*  Test whether CRC-aided lists close weak H2 and calibrate accidental CRC passes with matching controls.
##### Changes
*  Add E366 with exact prefix-conditional terminated lists, whole-header composition, paired symbol permutations, complementary waveform partitions and reference-based AWGN controls.
##### Scientific record
*  At depth 128 the offset recording has 11 of 28 nominal CRC and layout matches versus five permuted. One nominal match contradicts an archived header. No weak timing opportunity passes full and split consensus, while legacy controls reproduce 18 of 18. Synthetic sigma 1.5 improves from nine to eleven true recoveries, with one incorrect match at depth 128.
##### Validation
*  Two final runs were byte-identical at SHA-256 4750ef404ed25025a01fb5c7dfe760ef9338d6202e3d8b2a6bbd1fbf28509a2d. Verified 11 input hashes and recalculated 208 candidate CRCs with an independent byte recurrence. All 709 unittest tests passed. Staged integrity and whitespace are commit gates.
##### Limitations
*  Lists condition on a single prefix estimated independently for each arm. Weak events share one reception and the split arms reuse the prefix and calibration. The synthetic trial uses the known number of header blocks.
#### [0.0.377] - 2026-11-24
##### Purpose
*  Evaluate a newly traced regional proceedings claim about Ku pilot allocation and the opening header slots.
##### Changes
*  Add E365, verify the original Russian pages and a pinned public MATLAB mapper, recalculate archived CRC8 and geometry, and test disputed carriers in Qin H2 and legacy Code 5.
##### Scientific record
*  The 1037 header observations represent 1013 distinct clock keys across two receptions. Qin H2 exact replays are 195/195 native, 132/195 with fixed erasures and 0/195 with 956 packing. All 1728 Code 5 exterior labels in the legacy capture agree with parity-only recovery.
##### Validation
*  Two final isolated runs have zero canonical mutations and byte-identical SHA-256 6209cb6636740838ff583a67dc9cc8f443dc6065400b3a958ad5b529ac4bdb9c. Checked 906 archive pages and 13 input artifact hashes. Preserved the initial dtype failure receipts. All 707 unittest tests passed. Staged integrity and whitespace gate the commit.
##### Limitations
*  Qin uses author-processed waveforms with frozen acquisition and H1 calibration. The focused mapping control does not cover all possible pilot models. The conference recording and its lineage remain unverified.
#### [0.0.376] - 2026-11-24
##### Purpose
*  Test the fragment role of B8 bits 04 and 08 without using them to select fragment pairs.
##### Changes
*  Add E364 with a flag-blind descriptor pass, physical frame deduplication, directed inner counter and length graph, and byte-exact joins.
##### Scientific record
*  Forty-two unique primary joins across two Ku captures all carry the predicted flags and outer step. The Qin 1518-byte sensitivity run recovers all 48 prior joins plus five and exposes one short headed tail with bit 08 clear and no resolved continuation.
##### Validation
*  Two isolated final runs exited zero with no canonical mutations and SHA-256 61eb22444bad5c7e05c676bff26e75402155a34d0e2d3e8606249ec4af42aec7. Checked all 23 input and receipt hashes, archived joins and byte digests. All 707 unittest tests passed. Staged integrity and whitespace are commit gates.
##### Limitations
*  The five additional joins and the one-header sensitivity comparison are retrospective. The four Xidian records have no fully observed negative fragment-role control. Inner application meaning and end-to-end integrity remain unresolved.
#### [0.0.375] - 2026-11-24
##### Purpose
*  Recheck the middle parity and PN15 evidence and explain the single disagreement with the nearest symbol.
##### Changes
*  Document a fresh direct parity check and the two nearest constellation distances at legacy resource 299184.
##### Scientific record
*  All seven reconstructed blocks pass all 3456 transmitted-domain checks. At bit 4961 the unconstrained nearest label is 001 and the parity-consistent second-nearest label is 000. Substituting the raw nearest bit causes exactly three failed checks.
##### Validation
*  E298, E305 and E348 each exited zero with byte-identical output against v0.0.366 and zero canonical mutations. Recomputed all 24192 parity equations and checked the empirical PN15 controls. All 705 unittest tests passed. Staged integrity and whitespace checks gate the commit.
##### Limitations
*  This rereads the same Xidian Ku capture and existing calibration. It does not resolve internal scrambler clocking or provide an independent Code 37 capture.
#### [0.0.374] - 2026-11-24
##### Purpose
*  Test alternative same-frame references for blocks excluded by the eight-donor receiver and validate the remaining archived strict digest.
##### Changes
*  Add E363 with observed Code 5 references, short QAM and fused carrier estimation, aligned/shifted comparisons, and new byte and payload boundary receipts.
##### Scientific record
*  Seven sparse-donor frames yield 31 new system-byte blocks, including 30 first strict passes. Code 5 alone passes 50 of 128 versus 29 of 128 for affine equalization. Exact frame 81 digest replay yields a 421-byte B8 and 1211-byte zero tail. Three difficult frames still yield no new strict blocks.
##### Validation
*  Three isolated successful runs give byte-identical JSON SHA-256 bbaa6d8f0e30cced1b892020ea29ed78b951d4da2a8038e9524de79d40d1918d, including four versus six workers, and 114 verified archive pages. All 31 new byte receipts and earlier E359 waveform controls were checked. The original failed scope checks are preserved. All 705 tests passed. Staged integrity and whitespace checks gate commit.
##### Limitations
*  Retrospective scope and a single Qin capture. The incomplete reference group and positive controls have different conditions. Neither the observed Code 5 channel transfer nor the test passes establish all underlying propagation or interference mechanisms.
#### [0.0.373] - 2026-11-24
##### Purpose
*  Extend application-independent record reconstruction beyond complete allocations and test continuity of the 1402-byte B8 family.
##### Changes
*  Add E362 physical-frame union with immutable observed-byte masks, independent descriptor and template checks, directed clock/dual-counter joins, and byte provenance audit JSON.
##### Scientific record
*  Recovered 1665 byte-distinct directly readable children and 11 additional 1402-byte joins from 358 chronological pairs. All 11 have unique endpoints. Six pairs have observed zero tails on both sides and five have at least one exact H2-capacity endpoint. All 220 existing trailer checks missed.
##### Validation
*  Two isolated outputs are byte-identical with SHA-256 c08be5ba7dc48be13cbe0af0e2dea2b13502188b297a8416446227b9eadbd563 and zero canonical mutations. Independently reconstructed all spans from original block sources. All 705 unittest tests passed. Staged integrity and whitespace checks gate commit.
##### Limitations
*  One Qin capture. Some source allocations have incomplete blocks or an unvalidated overall boundary. Pairing evidence supports the fragment geometry and source bytes. Application semantics and end-to-end integrity remain unresolved.
#### [0.0.372] - 2026-11-24
##### Purpose
*  Apply the validated cross-format channel transfer to every remaining eligible Qin allocation and quantify the unreadable remainder.
##### Changes
*  Add E361 full H2 and block provenance ledger, skip already verified bytes and already replayed allocations, and export accepted bytes and record boundaries with PN15 controls.
##### Scientific record
*  Attempted 2144 previously unexported blocks in 148 allocations. Verified byte coverage grows from 968 to 2037 of 3459, including 857 first double-erasure passes. Sixty-six allocations close for the first time and add 89 outer records. Physical frame deduplication leaves 1974 of 3340 blocks represented.
##### Validation
*  Two isolated archive runs produced identical JSON SHA-256 8cd3635323146ecc0c7b78eee8dfb24bc67f80aad9acb4d2c6a31697e437d949. All 466 source pages, all new strict receipts, zero tails and repeated-frame byte agreement were checked. E358 default replay is byte-identical. All 705 unittest tests passed. Staged integrity and whitespace checks gate the commit.
##### Limitations
*  Only one Qin capture. The byte ledger still has 1422 unavailable archive blocks, including 100 with insufficient earlier donors and one previously accepted digest without bytes. Header-only matches do not establish the meaning or integrity of inner application content.
#### [0.0.371] - 2026-11-24
##### Purpose
*  Measure how much of the E359 gain transfers to other Qin archive groups with no equalizer retuning.
##### Changes
*  Add E360 seeded group-respecting benchmark and block/system byte output. Reuse the E358 geometry and E359 receiver setup while preserving the original experiment output.
##### Scientific record
*  On 55 allocations and 395 blocks in 29 groups, the original/aligned/shifted methods pass 131/273/134. Aligned transfer adds 142 without loss, 121 from two groups. Fourteen new complete allocations close to zero tails, yielding 18 outer records.
##### Validation
*  Two isolated E360 JSON outputs are byte-identical SHA-256 afa7254e0bb0f6cc247dce8da4eeed5e69a216f6af12ef84b28b56d1d062f3dd. All 440 read pages were checked, no canonical evidence mutated, and byte digests and selection uniqueness were rechecked. E359 compatibility output is byte-identical. All 705 unittest tests passed. Staged integrity and whitespace checks are commit gates.
##### Limitations
*  One Qin capture. Only allocations with at least eight accepted earlier same-frame reference blocks are eligible. Blocks and nearby groups may be correlated. Header hits without validated spans remain candidates.
#### [0.0.370] - 2026-11-24
##### Purpose
*  Test whether same-frame verified waveform references can improve difficult MCS 92 allocations without using target payload assumptions.
##### Changes
*  Add E359 with other-format remodulation, held donor waveform tests, three equalizer arms, and systematic bytes and PN15/record-boundary checks for complete deliveries.
##### Scientific record
*  Retains the 12 E358 blocks and confirms 51 more under dual erasure. Aligned transfer passes 63 of 188 versus 22 with displaced carriers. Frames 529 and 530 close to zero tails and contain 72 consecutive 1402-byte child records, separate in template and count range from the previous 1518-byte family.
##### Validation
*  Two initial comparisons and two final isolated replays completed. Final JSON files are byte-identical with SHA-256 6a8adcca8847bd152f67fc79a439d5297b1f32311b12ae346a8033beb5b70a08, zero canonical mutations, and 35 verified source pages. Checked all 72 child boundaries and counter progression against the final bytes. All 705 unit tests passed. Staged integrity and whitespace checks gate the commit.
##### Limitations
*  Five retrospectively chosen frames from one Qin capture. No complete blocks in frames 501, 527 or 528, and neither missing counter appears in the tested family. Record layout and FEC are validated in these two allocations while higher-layer semantics and cross-capture transfer are open.
#### [0.0.369] - 2026-11-24
##### Purpose
*  Check whether the skipped B8 counters appear in another verified H2 allocation and locate missing decode coverage.
##### Changes
*  Add E358 with CRC8 header geometry and verified high-format byte overlays, targeted MCS 71 and 92 soft replays, four measured controls, and a synthetic block-boundary control.
##### Scientific record
*  286 of 462 blocks and 394112 system bytes searched across seven frames and six formats. All 115 complete family templates were read in MCS 35, with zero hits for 8F06 and 8F99. MCS 92 accounts for all 176 missing blocks. Frame 530 yielded 12 dual-erasure passes.
##### Validation
*  Two isolated replays exited 0 with identical JSON SHA-256 c3b768aacf28b54063a888dd0c203adb11e1b7b587912848f7286fa25e854797, 35 hashed source pages and zero canonical mutations. Coverage and measured/scanner controls passed. All 705 unittest tests passed. Staged project and whitespace checks gate the commit.
##### Limitations
*  Retrospective scope covers seven frames from one capture. The H2 search matches a fixed child header variant. MCS 92 is entirely unverified in the three frames bearing the two observed discontinuities, so the cause and possible other transmissions remain open.
#### [0.0.368] - 2026-11-24
##### Purpose
*  Test whether length and outer continuity alone resolve cross-frame Qin child fragments and verify actual inner-counter exceptions.
##### Changes
*  Add E357 with byte reparse, physical deduplication, chronological comparisons, counter field erasure and waveform scoring of forced single-step alternatives. Preserve initial iterator-failure receipts.
##### Scientific record
*  All 49 outer-step pairs close at 1518 bytes but only 48 are inner-step pairs. One of 879 in-record steps also jumps by two. Across frames 501, 528 and 529, erasure decoding reproduces five code blocks and all six selected fields. Both held waveforms favor the read counter.
##### Validation
*  Two isolated successful runs exited 0, changed no canonical evidence, and yielded identical JSON SHA-256 f6af8c5af28bb8ad76e0c03b2a714d2a46cc1c2cc8726aa8f08f61e529728144. All 35 read archive pages checked by hash, individual observation and alternative-waveform assertions passed, and all 705 unittest tests passed. Staged integrity and whitespace checks are the commit gates.
##### Limitations
*  Retrospective selection of two exceptions from one Qin capture. A counter gap cannot distinguish a reserved number, an intervening stream, or a missing reception. The length-only candidate is excluded by the existing dual-counter acceptance rule.
#### [0.0.367] - 2026-11-24
##### Purpose
*  Distinguish checksum-valid standard encapsulation from incidental headers, and check body structure beyond the verified record boundary.
##### Changes
*  Add E356 with a byte-offset scanner, verified synthetic packets and compression controls, sliding 16-byte repetition and within-group sequence comparisons for two Ku captures.
##### Scientific record
*  No complete IPv4/IPv6 direct TCP/UDP or gzip/zlib hit in 1169 unique decoded records. The scanner examined 1718279 eligible starts. All 828 zlib signatures failed complete checks. No repeated 16-byte windows were observed within either capture, and adjacent-counter match counts lie within both group-shift control ranges.
##### Validation
*  Both isolated replays exited 0 with no canonical evidence mutations and byte-identical JSON SHA-256 bf85a037f556833ddc8c88183de7e88892cbbc78f33c0b8e021c0e3457b8b1eb. Six synthetic positives and their corruption/truncation checks passed. All 705 unittest tests passed. git diff --cached --check and python tools/verify_project.py --staged are commit gates.
##### Limitations
*  Only the two known complete record families and byte-aligned encapsulation are tested. The 64 KiB cap, no IPv6 extension headers, nonzero UDP checksum and no preset zlib dictionary narrow that scope. Entropy and within-group matches do not identify cipher or compression semantics.
#### [0.0.366] - 2026-11-24
##### Purpose
*  Resolve the scope of the Code 37 middle 384-bit and PN15 hypotheses across the archived receiver stages.
##### Changes
*  Archive four isolated replays of E017, E298, E305 and E348 and link the original soft decisions, complete parity audit and system-byte evidence.
##### Scientific record
*  All seven complete Code 37 blocks recover from outside the 387-bit whole-symbol erasure. The predictions agree with 2687 of 2688 nearest decisions, with the only difference at legacy frame index 15, block 2, bit 4961. Per-block PN15 reset closes both multi-block allocations and each continuous phase control closes neither.
##### Validation
*  Four isolated replays exited 0, produced five byte-identical artifacts compared with historical hashes, and reported zero canonical mutations. Recomputed discrepancy coordinates, waveform controls and PN15 closure assertions all passed. python -m unittest discover -s tests passed 705 tests. git diff --cached --check and python tools/verify_project.py --staged are the commit gates.
##### Limitations
*  All seven Code 37 blocks come from one historical Ku capture. The observable reset boundary is the systematic input. No transmitter register clocking or independent Code 37 acquisition is established.
#### [0.0.365] - 2026-11-24
##### Purpose
*  Determine whether CRC widths of 8, 16, 24, or 32 bits could explain the tail fields of two well-evidenced fixed-length child families.
##### Changes
*  Add E355 verified record extraction, group-local polynomial differences, independent layout grids, and received and synthetic checksum controls.
##### Scientific record
*  Both captures exclude all 9504 byte-oriented placements independently in their calibration and held groups. Six measured compact directories recover generator 0x11f21c5. Synthetic CRC8, CRC16 and CRC32 controls recover their generators.
##### Validation
*  705 unit tests passed. A separate known-layout grid retained a 16-bit generator with distinct per-group seeds. Two isolated audits succeeded without input mutation and matched SHA-256 25e6a1561db3d25637461d6bf8dfd5a9610666f8ffaf654d55f070692d01ae31.
##### Limitations
*  Results apply to contiguous covered bytes, starts within the first 33 bytes, adjacent check fields ending within the last nine byte boundaries, tested bit orders, and fixed affine parameters within a group. Integrity mechanisms outside these hypotheses remain unresolved.
#### [0.0.364] - 2026-11-24
##### Purpose
*  Compare residual frequency transfer between the moving tone, periodic sidebands and fixed references at several time scales.
##### Changes
*  Add E354 validation of frozen phasors, three frequency estimators, group-scoped delays, fitted gain, and paired synthetic controls.
##### Scientific record
*  Maximum coherence and three-lag correlation select zero-lag sideband transfer at 21.3 and 42.7 ms. At 85.3 ms, sideband gains are approximately one and movement tone gains are 0.725 and 0.795. The +13 kHz receiver reference changes in the opposing direction.
##### Validation
*  705 unit tests passed. Reproduced the E155 32-cycle arrays exactly, recovered the known one-window half-gain control, and checked both phase estimators on five noiseless tones. Two isolated runs were byte identical, SHA-256 3067245cf6b9fa62984efd0b22ee328557944513085af7d871ce915e1911c9c2.
##### Limitations
*  One capture and opposite subsets of the same receiver. The three-lag estimator was added after the first analysis. Results concern candidate integer windows and digital projection controls, and cannot identify the underlying RF oscillator or propagation contribution.
#### [0.0.363] - 2026-11-24
##### Purpose
*  Evaluate whether the original narrowband recording distinguishes the termination times of its sidebands and moving tone at subframe time scales.
##### Changes
*  Add E353 joint complex projections at three resolutions, half-bin phase controls, arbitrary sample-index synthetic gates, and measured-background block resampling.
##### Scientific record
*  All four fine-window settings detect injected sideband offsets of approximately 1.333 ms at 98.5 percent or higher. On the actual edge, sideband offsets vary from -0.333 to +1.333 ms with bin origin. Moving-tone lags remain inconsistent. Fixed-frequency reference powers change by less than 0.4 dB.
##### Validation
*  705 unit tests passed. Verified six truncation positions against explicit complex least squares. Two isolated runs succeeded without canonical evidence mutation and agreed byte for byte, SHA-256 42c9824ce8f017a73ca32ae7ce987be4d605bf1da0c26185c6c7fd737e1a7fc3.
##### Limitations
*  One event with shared raw samples. Injection assumes calibrated templates, sharp gates, estimated amplitudes and post-event background only. Unknown analog group delay and pre-edge interference prevent cross-capture physical attribution or microsecond synchronization claims.
#### [0.0.362] - 2026-11-24
##### Purpose
*  Measure discovery gaps across data repositories and author code and verify actual release artifacts.
##### Changes
*  Add E352 public metadata snapshot, offline query and known-source coverage report, and multilingual author-source checks.
##### Scientific record
*  28 of 29 requests succeeded and 417 candidate identifiers were recorded. Keywords hit 4 of 5 pinned dataset versions and 3 of 5 code repositories. Direct links recovered StarAngle and StarLoc misses. The published 250 MS/s asset hash matches the local capture.
##### Validation
*  705 unit tests passed. Verified the 28 raw member digests and all run manifests. Snapshot SHA-256 57b63271298ccf9fe9a99c1450d9313699861b2a134a48efc8831b4a8528fb5c. Both offline audits were byte-identical at SHA-256 18718896a12fc154d4c8ae1cdf51498fa325792837fe0641963cd0e092211cf8.
##### Limitations
*  Public index results depend on query, rank, and snapshot time. The Zenodo Chinese query retained 25 of 144 results. Target D2C API returned 401. Candidate identifiers do not imply independent RF captures, available raw bytes, or usable algorithm source.
#### [0.0.361] - 2026-11-24
##### Purpose
*  Test whether Qin fragment framing and continuation persist when the observed physical coding format changes.
##### Changes
*  Add E351 frozen template scans across five formats, dual-counter and Code 5 clock controls, coframe deduplication, paired byte reassembly, and frozen DVB-GSE reference sources.
##### Scientific record
*  Across 231 full allocations, match 776 Code 28 and 303 MCS 35 headers, all at the described positions. Of 6480 directed pairs, 52 pass all gates and 48 remain after duplicate observations merge. The MCS 35 to Code 28 pair spans 704 and 814 received bytes, with both counters advancing by one.
##### Validation
*  705 unit tests passed. Two isolated runs returned zero with no canonical mutations and matching SHA-256 a94a6d6d1b1555ffffe7a519412739aa1957bf3fa3b8fa8136636298f3c34e84. Independently reconstructed all joined bytes from the source slices and confirmed all output hashes.
##### Limitations
*  One Qin capture and one putative cross-format join. The frozen template covers one child-record family. None of the scoped trailer checks confirms end-to-end integrity or application semantics.
#### [0.0.360] - 2026-11-24
##### Purpose
*  Extend the legacy Code 28 framing and continuation experiment to the independent Qin Ku capture and expose all recovered system bytes.
##### Changes
*  Add E350 masked soft-symbol replay, pinned payload export, retrospective group split, independent masked header scan, exhaustive directed pairing and Ethernet FCS controls.
##### Scientific record
*  Reproduce 1088 systems across 67 allocations from 291 pinned pages and export 1218560 bytes. Match 738 headers including 490 in the group-held subset. Recover 27 joined 1518-byte records, including 18 entirely in held groups. Only 16 joins are four frames apart. Zero of 720 complete records match standard Ethernet FCS.
##### Validation
*  705 unit tests passed. Both isolated reruns per stage were byte-identical, with SHA-256 16d54e601dbb14dbed863c9ddb6608c0ded4f622643dabf0b028167b83d4a20a and 51e7a41a4c31b3a6af484eef3db47124bba9694c607e258f50f79cba1579b6a2. Independently verified all replay bytes, joined slices, contiguity and branch totals.
##### Limitations
*  The grouping is retrospective and Qin groups are segments of one capture. Reassembly requires matching fragment lengths and counters, and the checked FCS hypothesis supplies no application semantics or end-to-end integrity.
#### [0.0.359] - 2026-11-24
##### Purpose
*  Test CRC-free full-capacity boundaries using independent fixed child headers and continuity across recorded allocations.
##### Changes
*  Add E349 descriptor parsing, blind byte scanning, seven pinned PN arms, directed fragment pairing, raw joined bytes and Qin Code 28 shape comparison.
##### Scientific record
*  Four legacy Code 28 allocations close at full capacity with eight B8 records totaling 211680 bytes. All 158 child headers match exact descriptor starts and consecutive counters. All three adjacent joins yield 1316 bytes and nine nonadjacent directions fail. Qin has 616 of 617 interior child lengths equal to 1518 across 23 full-capacity terminal B8 records.
##### Validation
*  705 unit tests passed. Two isolated runs returned zero with no canonical mutations and identical SHA-256 de524c71bac5d2c10b2e76a6ac126d8b3aa84ea6e3c553fc6a70f80b0432d76a. Independently checked the source slices, raw joined outputs and branch summaries.
##### Limitations
*  Calibration and subsequent frames are correlated within a single legacy capture. Qin comparison uses archived boundaries. Two edge fragments are incomplete. Tested trailer checks and direct MPEG-2 TS synchronization do not validate inner payload integrity or application semantics.
#### [0.0.358] - 2026-11-24
##### Purpose
*  Export the verified legacy Code 28 and Code 37 system bytes and distinguish PN15 block counting from cross-format record similarity.
##### Changes
*  Add E348 with prior parity-receipt and branch replay, full byte exports, three continuous PN15 controls and fixed-offset child-header comparisons with Code 68 and Qin.
##### Scientific record
*  Export 211680 Code 28 and 4144 Code 37 systematic bytes. All four Code 37 allocations close to received zero tails. Both multi-block allocations close only with per-block reset. The Code 68 12-byte motif matches zero of four same-type Code 37 children, including a shared-frame comparison.
##### Validation
*  705 unit tests passed. Two isolated runs returned zero with no canonical evidence mutations and matching SHA-256 0fc7a44aeaf8b5034f29add344960fdc95cb5026ba48c97ede78ee3e96ad22fb. Independently verified byte totals, hashes, child slices and zero tails.
##### Limitations
*  All legacy allocations come from one Ku capture. Two multi-block Code 37 allocations distinguish the tested phase rules. Code 28 record boundaries, the causal source of child-header diversity and inner payload semantics remain unresolved.
#### [0.0.357] - 2026-11-24
##### Purpose
*  Connect verified Code 68 parity to complete systematic bytes and test previously reported child fields on fully decoded comparisons.
##### Changes
*  Add E347 Code 68 allocation byte export, independent parity and re-encoding, padding waveform controls, old mask comparison, frozen motif transfer, counter fit and trailer CRC checks.
##### Scientific record
*  Seven blocks yielded 5376 systematic bytes and four zero-closed 90 records. The earlier motif matches 5 of 6 observed legacy children and 0 of 71 Qin children. The Qin anchor matches 70 of 71. Trailer checks found no exact hit in 1540 trials.
##### Validation
*  705 unit tests passed. Two isolated results matched SHA-256 bdd5cb78eb44ccc86f1cdf16a50c129f5de1820fb2334ebda2c6c36bcafea57f. Recomputed partition lengths, byte hashes, old-mask differences and child motif comparisons. Recorded matching external CRC parameter definitions.
##### Limitations
*  Only one Code 68 capture, with one different Qin capture for structure comparison. Rate, date, receiver and application mix are confounded. Four evenly spaced records do not determine counter semantics. Trailer results apply only to tested CRC models and coverage starts.
#### [0.0.356] - 2026-11-24
##### Purpose
*  Reconstruct full received low-format allocation bytes and corroborate outer record spans via independently encoded directory and record lengths.
##### Changes
*  Add E346 full byte export for MCS 6, 35 and 42, exact FEC digest matching, CRC and PN controls, padding waveform tests, and historical mask comparison.
##### Scientific record
*  Replay 573 blocks and export 681504 bytes. All 115 directories pass. Close 112 allocations containing 124 records, 77 crossing block boundaries. Reproduce 61 E233 coordinates and add 63 relative to that ledger. The front directory length rule matches 114 of 115 allocations.
##### Validation
*  703 unit tests passed. Two isolated runs matched SHA-256 7581ae92e68549dc73b30996d8cf62b7268cc614ddd3c982389299130dfe127b and recorded zero canonical mutations. Independently recomputed record lengths, zero tails and all payload digests. Fixed pycrc bitwise, fast bitwise and table modes verified 115 directories and 115 one-bit controls.
##### Limitations
*  All allocations share one Qin capture. Three short tails retain a separate designation. One full-capacity record has no matching directory span descriptor. Structural integrity does not resolve application semantics.
#### [0.0.355] - 2026-11-24
##### Purpose
*  Test whether the robust-score gain transfers from the original calibration day to unseen dates and survives paired changes in line width.
##### Changes
*  Add E345 four stratified noon archive members with frozen ZIP range receipts, fixed E344 thresholds, Gaussian and narrow power injections, and pinned Setigen source references.
##### Scientific record
*  For fast amplitude-one cases, raw recovered 47 of 72 narrow and 22 of 72 Gaussian traces. Row ranks recovered 72 of 72 for each profile with no losses versus raw. Across all 12 injection conditions row ranks recovered every case. Untouched and shuffled scores did not recover any of the 144 planned trace coordinates.
##### Validation
*  700 unit tests passed. Independently verified all eight ranges, four member CRC32 and SHA-256 values, and 3456 scoring decisions. Two isolated runs had zero canonical mutations and matched SHA-256 2964c042dab204cc98e84e25fdf2244cc52ce8d443bcdb18f2ab8a2d86719875. Retained the initial TLS failure.
##### Limitations
*  All four dates are from one site and the same archive series, with two IF configurations. Signal additions are in the power domain and repeat backgrounds. No independently labeled air observation or physical false-alarm rate was established.
#### [0.0.354] - 2026-11-24
##### Purpose
*  Determine whether sparse high-power cells can control the winning Doppler path and compare bounded or compressed scores on three sources.
##### Changes
*  Add E344 four-score paired replay, single-cell and stronger trace controls, threshold-saturation analysis, and primary-source inventory with fixed IQRM and AOFlagger implementations.
##### Scientific record
*  Altrincham weakest fast-line recovery increased from 36 of 54 to 54 of 54 with row ranks. A one-cell stress produced 98 of 118 new raw crossings and zero for each robust score. Weak receiver-IQ cases still produced no accepted recovery, and clipping saturated the StarAngle calibration threshold.
##### Validation
*  698 unit tests passed. Independent checks recomputed 3264 trial decisions and 472 pulse decisions. Two isolated runs matched SHA-256 3402126aece1bcadc22af94189a0750c2f8107c43fb7d9b47cd071de21c14bfb with zero canonical mutations.
##### Limitations
*  The paired analysis reused prior windows and known failure modes. Additions are synthetic in the power domain. Original winning path concentration does not identify an interference source, and actual candidate purity lacks independently tagged tracks.
#### [0.0.353] - 2026-11-24
##### Purpose
*  Check whether narrowband drift recovery from Altrincham power scans transfers to independently collected StarAngle and StarLoc IQ.
##### Changes
*  Add E343 whole-campaign calibration, 13 ranged StarLoc extensions, 40 Hz spectrum formatting, shared injections and documented independent Ku observatory archives and fixed SDtracker source references.
##### Scientific record
*  All 1024 held method and injection decisions were below the joint recovery criterion. Slow higher-amplitude peak votes localized 22 of 38 StarAngle and 20 of 26 StarLoc subbands but fell below the frozen threshold.
##### Validation
*  695 unit tests passed. Independently checked 13 StarLoc windows, 26 ranges, 1024 decisions and four threshold ranks. Valid replays had zero canonical mutations and matched SHA-256 5e6de7057fecf7830ff1ced2c707e4014aff906d621ae3f6cd54cd2cc3eb38c7. Retained the short-body failure and the confirmation affected by a concurrent source-note edit.
##### Limitations
*  StarLoc windows share one observation. Receiver hardware and spectrogram geometry changed together. Injection operates on relative power, not receiver samples. No independently labeled real tone or full ZIP checksum was claimed.
#### [0.0.352] - 2026-11-24
##### Purpose
*  Measure sensitivity of externally sourced narrowband drift accumulation ideas on the same power archive used for continuity tracking.
##### Changes
*  Add E342 four-arm detector comparison, whole-hour calibration and holdout, row-order controls, labeled power-domain injections and fixed upstream implementation references.
##### Scientific record
*  Held weakest fast injection recovery was 0 of 54 for peak votes, 36 of 54 for single-bin power and 8 of 54 for three-bin compensation. Both power methods localized the strongest candidate in 40 of 54 before the score gate. Single-bin held background counts were 16 original and 7 shuffled.
##### Validation
*  692 unit tests passed. Two isolated replays yielded SHA-256 72eccb06789ce44bfb18cb34e64b5f7b3a55e7fd0c31868d1cdb47ea9b009548 and zero canonical mutations. Independently verified the frozen source digest, calibration ranks, shuffle permutations and all 1296 method decisions.
##### Limitations
*  Three held hours come from one site and one day. Synthetic additions operate on measured spectrum power and do not yield platform labels or blind false-alarm rates. Fixed three-bin compensation does not model the full receiver response. External kernels were read only.
#### [0.0.351] - 2026-11-24
##### Purpose
*  Expand the Ku literature and source inventory through directional references and compare retrieval against frozen prior searches.
##### Changes
*  Add eight seed families, archive bibliographic and GitHub responses, normalize directional citations, and verify selected works and fixed source files. Preserve the unsuccessful cursor paging pilot.
##### Scientific record
*  Record 393 work entries and 475 directional edges. Seventeen of 38 title-screened entries had unseen exact links, and 14 of 33 repository identifiers were unseen. Three exact paper-ID README queries returned zero, including an ID confirmed in a fixed author README.
##### Validation
*  689 unit tests passed. Verified 47 HTTP receipts, all 38 successful response hashes, and ten forward coverage summaries. Two offline replays matched SHA-256 44bb59d4a41b73a68b37dd7ba956d44d6bef5d668598d6075bcb44ebf4bd7aed. Isolated runs reported no canonical evidence mutations.
##### Limitations
*  Coverage is limited by the public index snapshot and explicit seed aliases. Both Chinese seed DOIs returned 404 in the two index APIs while publisher links remained available. Title candidates include adjacent bands. The GitHub spectrum query retained the first 30 of 40 results. No new RF measurements.
#### [0.0.350] - 2026-11-24
##### Purpose
*  Identify how many free-coordinate changes a fixed OSD basis would require to reach the existing assisted result.
##### Changes
*  Add a reference-conditioned GF(2) rank diagnostic, syndrome-neighborhood ordering comparison, position receipts, and paired synthetic controls using E339 samples and seeds.
##### Scientific record
*  Original channel and sum-product bases require 86 to 346 and 61 to 363 free-bit changes. Error supports are independent and the minimum over all bases is zero. Neighbor weighting worsens all 12 posterior conditions.
##### Validation
*  687 tests passed. Checked 128 exhaustive miniature matrices and 96 result receipts. Two isolated runs match SHA-256 99e3381f122b1d75765014f932f894fa030c68b74211bbe2e93c36483bdcfbdb with 51 fixed input pages.
##### Limitations
*  Reference-dependent diagnostic on four terminal words of one Ku recording. The arbitrary-basis minimum is not an unassisted algorithm. No higher-order enumeration or new decoded payload.
#### [0.0.349] - 2026-11-24
##### Purpose
*  Test whether valid syndrome repair or joint constellation ranking recovers the four unresolved unassisted Ku blocks.
##### Changes
*  Add E339 order-zero and 32 order-one alternatives from channel and BP reliability, exact symbol scoring with spare-lane marginalization, and optional BP posterior export. Preserve the first run failure and corrected runs.
##### Scientific record
*  No reference appears in 24 measured lists, and all four blocks fail double withholding. Joint scoring changes 19 of 24 winners; measured candidate pair differences are 1198 to 1458 bits. Synthetic recovery is unchanged from factor-graph sum-product at 13 to 15 dB.
##### Validation
*  685 unit tests passed; independently checked 51 input pages, 12 prior measured sum-product receipts, 24 ranking inequalities, and 12 synthetic comparisons. Isolated replays match SHA-256 2332cca9a1859de1d237b6899d3c4687a5ffc094a67c47d4c85988f7197f13a6.
##### Limitations
*  Four terminal blocks of one Qin capture, two reliability bases and 33 candidates per list. PN15-assisted recovery is diagnostic only. Neither a zero syndrome nor a relative score alone verifies unknown payload.
#### [0.0.348] - 2026-11-24
##### Purpose
*  Measure whether a directly observed ground point can be identified from clock correction among geographically close alternatives.
##### Changes
*  Add two-scale H3 neighbor candidates, equal-group held scoring, a projected local delay Jacobian, and quantized synthetic controls. Record cross-standard timing references.
##### Scientific record
*  The Qin constant-only one-way model ranks the decoded point 10th among 37 local points; the held optimum is 2.61 km away. Independent 480MSps favors the decoded center in the constant-only twice-delay model, while all 37 local scores fall within 0.01 ns of it with a linear term.
##### Validation
*  683 Python unit tests passed. All 27 original-point E171 models reproduce to below 3e-9 ns RMS difference. Replays match SHA-256 0832ced56953bd3d307ec8d5a30681f8451178125e91ab37545db33e159f79f1 with no canonical mutations.
##### Limitations
*  Two independent captures with an overlapping raw subset. Local neighborhoods use the published coordinate as origin. Clock nuisance terms can obscure the geometric reference. No new identification of beam role or round-trip semantics.
#### [0.0.347] - 2026-11-24
##### Purpose
*  Check whether a single time shift transfers across the six Altrincham hours and whether low Doppler residual identifies the simulated source.
##### Changes
*  Pin two historical TLEs and eight transit files; reuse LEO Tracker frame conversions; compare one and five sites in reciprocal whole-hour splits with fixed timing controls. Preserve the initial catalog-name failure and corrected replays.
##### Scientific record
*  Five-position measured shifts are +69 and -8 seconds across calibration groups; the +600 second control has lower median held error in one direction. Injected +37 seconds is recovered at +38 and +36; fixed truth offset identifies 47 of 117 simulated sources.
##### Validation
*  681 unit tests passed. Two isolated outputs are byte-identical at SHA-256 6cb045ae7596507ba728440549bb6cc5d8b8095bf12824c327fee665afb3f8b4. Independent distance finite differences at three catalog samples agree within 3.854 Hz.
##### Limitations
*  One station and date, with UTC interpretation and archived transit gates. No measured clock truth, position estimate, or satellite identity label. Synthetic tracks share the propagator and diagnose ambiguity under the tested model.
#### [0.0.346] - 2026-11-24
##### Purpose
*  Test how peak selection and competing peak associations affect Ku Doppler traces on the six archived hours in Kim et al.
##### Changes
*  Pin six Watson members and source ranges, add E336 one-to-one tracking comparisons and labeled crossings, and catalog relevant primary sources including an independent Basel recording lead.
##### Scientific record
*  All 21600 scans present. Fixed rules give 124 to 150 segments with 117 to 133 moving candidates; 16 within-hour permutations give at most one moving candidate in any arm. Slope prediction raises the mean best-segment recall on crossings from 49.22 to 75.05 percent without increasing moving counts on measured spectra.
##### Validation
*  678 unit tests passed. Checked 8043 exported point occurrences against original peaks and their time and frequency gates. Two isolated outputs match SHA-256 2bf4fd724963082af012a8c1390fc10e62251aa079d41b8a897ac0df30fbc27d with zero canonical mutations.
##### Limitations
*  Single monitoring station and date. Mixed constellation power data constrain tracks without supplying satellite truth or payload symbols. Published 137-segment count is not exactly reproduced. Basel original IQ and author implementation were not located.
#### [0.0.345] - 2026-11-24
##### Purpose
*  Measure how much held Ku payload becomes structurally readable after the E334 receiver improvement.
##### Changes
*  Add E335 full allocation and partial prefix analysis, byte JSON with null gaps, PN15 and padding waveform controls, two isolated receipts, and focused regressions.
##### Scientific record
*  All 763 strict-block digests reproduced. Of 177 allocations, 49 are complete and 45 close with a zero tail, yielding 58 records including 13 that cross blocks. Six closed allocations became complete relative to fixed layered decoding. All three PN15 controls give zero closures.
##### Validation
*  675 Python unit tests passed. Both isolated runs completed without canonical mutations and match at SHA-256 e1b639e7eea0a050f9b6f58dbb6eeebcd179162048cf1ff1d3efc13d9f2057bc. Exported bytes round-trip to all 763 frozen wire digests.
##### Limitations
*  One Qin Ku capture with 30 held groups. No matching CRC24 directory under the tested grammar. Four exact-capacity candidates lack a padding or CRC anchor. Inner field semantics remain unresolved.
#### [0.0.344] - 2026-11-24
##### Purpose
*  E334 tests whether the E333 feedback improvement extends to the entire frozen MCS 92 holdout census.
##### Changes
*  Replay the fixed feedback arm on 2627 archived words, reuse E309 erasures, and compare paired acceptance, digest agreement and group sensitivity against both E323 schedules.
##### Scientific record
*  Feedback yields 763 strict passes versus 522 for fixed layered decoding and 496 for fixed flooding. All previous strict passes are preserved and common decodes agree. Two Qin same-frame unmasked digests match the verified UT250 IQ but neither passes both masks.
##### Validation
*  673 unit tests passed. Thirty E333 panel receipts and 452 archive pages matched. Both isolated runs exited zero without canonical mutations and output SHA-256 16ddd97eb689bca773fe3a822ca62d4115549878bfa3de16b3113121bf9cb5d3.
##### Limitations
*  Measured groups share one RF capture. The fixed baselines use frozen receipts. Reported sweep counts exclude demapping overhead and the wrong-position feedback control is limited to E333.
#### [0.0.343] - 2026-11-24
##### Purpose
*  E333 measures whether stateful decoder-to-demapper feedback improves real MCS 92 and MCS 93 decoding.
##### Changes
*  Use fixed per-group sampling, preserve LDPC messages, exclude the target lane prior and compare fixed, aligned and displaced feedback with identical erasures and iteration limits.
##### Scientific record
*  MCS 92 held strict passes are 10, 13 and 5 of 30. Aligned feedback retains all baseline hits and adds three blocks not accepted by any E323 arm. MCS 93 remains zero of four.
##### Validation
*  672 unit tests passed. All 604 accessed pages matched their frozen hashes. Fixed baselines reproduce their source receipts. Two isolated outputs have identical SHA-256 29d69a9c0076025c4c137233bf348a0a28fa86dbce8b3ee7a0c5dd0b6266443c and no canonical mutations. The initial missing alphabet key log is retained.
##### Limitations
*  The panel selects one block per group using previous outcomes and does not estimate whole-archive conversion. All measured blocks are from one collection, and the added demapping overhead was not timed.
#### [0.0.342] - 2026-11-24
##### Purpose
*  E332 extends the parity-factor analysis to all 20 distinct public Ku matrices and tests coordinate sharing across coding rates.
##### Changes
*  Solve all systematic parity maps over GF(2), check all equal-length unequal-rate pairs and two positional controls, and match auxiliary graph topology when dimensions agree.
##### Scientific record
*  45 of 89 pairs satisfy prefix shortening with equal leading-parity deletion, including eight pairs across public base-parameter groups. Twenty-three also match expanded topology. All 20 graphs unfold to their original 87936 rows.
##### Validation
*  670 unit tests passed. Both isolated executions exited zero with no canonical mutations and identical SHA-256 2ba1128e2a08ac3b4a1828a3470b3210abe84f14ccdc9f0dba5bdb909e5fc931.
##### Limitations
*  The result establishes exact algebraic relations for fixed public matrices. It gives no coefficients for new high-rate systematic directions and adds no independent RF captures or payload verification.
#### [0.0.341] - 2026-11-24
##### Purpose
*  E331 tests whether shared XOR subexpressions restore sparse graphs and change high-rate MCS 93 decoding.
##### Changes
*  Build and invert deterministic parity factorizations, compare the recovered MCS 92 graph to the pinned published joint graph, and use paired measured and AWGN decoder trials.
##### Scientific record
*  MCS 70, 92 and 93 recover 512, 768 and 1280 auxiliary nodes. MCS 92 matches the published graph under row and auxiliary permutation. MCS 93 four-cycles fall from 110848 to 512, and unassisted measured passes remain zero.
##### Validation
*  668 unit tests passed. All original rows unfold exactly, 24 measured baseline trials reproduce E330, 51 pages match, and both isolated runs emit identical SHA-256 58ac44421cead6553590308f1d2b6c875152338e200a4e9f9d6ad314bff7e93c with no canonical mutations.
##### Limitations
*  An equivalent graph does not identify the transmitter implementation. All four measured MCS 93 blocks share one capture. AWGN controls reuse four words, and edge visits approximate computational cost.
#### [0.0.340] - 2026-11-24
##### Purpose
*  E330 evaluates why complete unassisted decoding still fails on the four observed MCS 93 blocks.
##### Changes
*  Compare four receiver and decoder settings under two disjoint parity masks and score a separate conditional waveform reference. Add same-code AWGN controls and references to bit and symbol rate estimators.
##### Scientific record
*  All 48 measured unassisted trials failed. Affine equalization raises conditional bit metrics for all four frames. With matched receiver input, sum-product leaves fewer failed checks in all 12 trials. Synthetic exact recovery is 0 of 4 at 12 dB and 4 of 4 at 15 dB for both decoders.
##### Validation
*  666 unit tests passed and 51 used archive pages matched their frozen digests. Both isolated runs exited zero with no canonical mutations and identical SHA-256 5c7dc8873db039deB46fdd3eb4125421e6dc3a9a6fa3e3a8fcbdb203f664776f.
##### Limitations
*  Measured information scores use conditional E307 labels and a scanned auxiliary noise variance. They do not establish channel capacity. The four received blocks come from one capture, and synthetic outcomes are limited to the tested AWGN settings.
#### [0.0.339] - 2026-11-24
##### Purpose
*  E329 reconciles the CRC-checked MCS inventory with subsequent measured complete-code results.
##### Changes
*  Generate a hash-traced per-format evidence table and update the decoding overview. Register SatPipe and SNIFFLES I and pin the reviewed source links alongside the recording evidence limits.
##### Scientific record
*  Of 25 observed formats, 24 have at least one complete-code measured pass without payload priors. MCS 93 is 0 of 4 without a padding prior and 4 of 4 with frozen PN15 and the two light symbol masks. The public table has 20 distinct matrix digests.
##### Validation
*  664 unit tests passed. Local links, unique source IDs, artifact paths, and the 25-format classification were checked. Two isolated runs exited zero with no canonical mutations and byte-identical SHA-256 f0e1e55b468e609e67453ec3a3a2987515095834f55539e6887d0c1eac17322c.
##### Limitations
*  The audit reads frozen results. Original acceptance tests and denominators differ by format. Qin and UT have recording overlap, and full-length channel coding does not establish application semantics or unseen-format coverage.
#### [0.0.338] - 2026-11-24
##### Purpose
*  E328 tests whether hard analysis boundaries caused missed frame proposals.
##### Changes
*  Compare equal-length time grids with shifted origins and continuous prefix chains, keeping the same local PSS and SSS gates. Record two streaming receiver source references and test cross-boundary event handling.
##### Scientific record
*  The shifted grid raises common-span Xidian recall from 9/13 to 13/13 under an equal sample budget. Continuous processing locates all 18 Xidian and 10 UT references with zero passes in 28 shifted controls.
##### Validation
*  662 unit tests passed. Two isolated runs exited zero without canonical mutations. Both JSON files have SHA-256 ab547ddbaf426163221f6755b187ef8f9c08da0d5b8d9e20e234604f0662e0a6.
##### Limitations
*  Continuous processing uses more samples than either tiled branch. Reference epochs use the same IQ. UCSD supplies no eligible prefix events, and offline array processing does not measure streaming throughput.
#### [0.0.337] - 2026-11-24
##### Purpose
*  E327 checks whether cyclic-prefix events can guide exact Ku frame start acquisition.
##### Changes
*  Add local PSS timing and frequency fitting, a frozen SSS witness, equal-budget shifted and randomized controls, and a synthetic timing and CFO test.
##### Scientific record
*  All 12 Xidian and 9 UT prefix events match known frame starts within 0.121 and 0.021 samples respectively. Sixteen require one or two symbol corrections. No shifted or UCSD random-window control passes. Xidian coverage inside complete groups is 12 of 17.
##### Validation
*  660 unit tests passed. Two isolated runs exited zero without canonical mutations. Both result files have SHA-256 192214271ff89f34b0a7199245b498eae3b314c370c673ff56fb4753b2a7fa8c.
##### Limitations
*  Local search windows were motivated by the same captures. Reference epochs are from the same IQ. Nonoverlapping group guards exclude five Xidian reference starts. The tested windows do not establish weak-frame coverage or the shortest physical frame period.
#### [0.0.336] - 2026-11-24
##### Purpose
*  E326 checks the whole-symbol start ambiguity exposed by the E325 event analysis.
##### Changes
*  Fit bounded integer timing alternatives on frozen event groups, compare wrong symbol spacings, and record harmonic alternatives in measured and synthetic cases.
##### Scientific record
*  The legacy record gains a reciprocal 6/6 and 6/6 prediction near 1.333355 ms. UT in-sample fits rise to 9/9 near 1.333335 ms, but its two independently chosen held-out periods disagree by fourfold.
##### Validation
*  659 unit tests passed. Two isolated runs exited zero with no canonical mutations and identical SHA-256 1b7fe94a1f661652c4dbba3434d4e422a7169619e50c3217110ab32305d9a9ed.
##### Limitations
*  Hypothesis motivated by the same recordings. Half-period aliases remain, and joint phase and event slips are not identifiable as an absolute frame epoch.
#### [0.0.335] - 2026-11-24
##### Purpose
*  E325 tests whether template-free prefix chains recover a frame cadence despite unobserved transmissions.
##### Changes
*  Extract long prefix events, compare sparse timing lattices with whole-window holdouts, and preserve harmonic alternatives and post-fit frame references.
##### Scientific record
*  Twelve legacy and nine UT events were extracted. The selected full-record periods are approximately 1.333354 and 5.333340 ms. Neither real capture passes reciprocal holdouts, and the UT short alternative shares six events with the longer period.
##### Validation
*  658 unit tests passed. Both isolated runs exited zero with no evidence changes and byte-identical SHA-256 0fa29a6f9adfc6c8c38285a95e66fb7f4df660d82007ae791c6bb097ae4c83a9.
##### Limitations
*  The 264-sample symbol geometry is prior knowledge. Candidate starts can move by whole symbols; activity intervals alone cannot resolve finer frames. UCSD supplies no eligible events in these windows.
#### [0.0.334] - 2026-11-24
##### Purpose
*  E324 measures transfer of a public Ku detection sequence and checks which stage fails in real recordings.
##### Changes
*  Pin the patent PDF, compare circular and overlap-normalized correlations, audit local prefix chains and phase-invariant synthetic controls, and record the adopted reading of inconsistent equations.
##### Scientific record
*  The global frame-lag gate rejects every confirmed positive window. All fourteen wideband or projected views pass the local two-window prefix chain, while UCSD has no chain of eight. The legacy-wideband maximum lies at twice the nominal frame period.
##### Validation
*  656 unit tests passed. Independent isolated repeats each exited zero with no canonical mutations and returned byte-identical SHA-256 c7fe840be5d6c95a93b7ac933ed05b377fc0e55aff22e75bf68e3290516cb6ba.
##### Limitations
*  Forty-four processing windows represent seventeen source time windows. The public text lacks its peak-picker implementation, so local normalization and peak-chain thresholds are explicit adaptations. Prefix chaining does not identify an absolute frame boundary.
#### [0.0.333] - 2026-11-24
##### Purpose
*  E323 separates the effects of the MCS 92 graph representation and message schedule with one frozen affine receiver and a 45-round limit.
##### Changes
*  Compare four paired configurations on the complete Qin archive, count exact graph four-cycles, add held waveform receipts, and register primary literature and fixed source snapshots.
##### Scientific record
*  The calibration-selected punctured layered configuration strictly passes 522 of 2627 held blocks, retaining all 496 for punctured flooding and adding 26. The effective graph passes 374 and 443. The two equivalent graphs contain 512 and 61952 four-cycles.
##### Validation
*  654 unit tests passed. Both graph and replay outputs are byte-identical under isolated repeats, and all 604 used Qin pages matched. The decoder output SHA-256 is 40496f3d46a18d829c7afcdb813fff81a6221107b23ef64ac07a0e57b5a09c2d.
##### Limitations
*  The experiment uses one Qin acquisition and equal full-graph sweeps rather than equal execution time. Graph degree and cycle changes co-vary. The three raw-IQ successes paired to nonconvergent archive blocks remain unrecovered from archive inputs.
#### [0.0.332] - 2026-11-24
##### Purpose
*  E322 registers the CTU independent Ku measurement publication and determines the actual observability of the supplemental archives.
##### Changes
*  Pin both public ZIP files, inventory scientific members, deduplicate derived tracks by measured time and frequency, and check the source FFT grids.
##### Scientific record
*  Nine MATLAB scripts and twenty-three MAT files are available. Thirty-seven displayed tracks reduce to nineteen measured series with 7272 points across eleven referenced WAV names. Six pairs of MAT files are byte identical. The maximum frequency-grid difference is 0.0153 Hz.
##### Validation
*  652 unit tests passed. Two isolated runs exited zero with no canonical changes and produced identical result SHA-256 0210b17d87bffa86b09f5b093d4c877d09bb44d68abec0db15af6a6866708d99.
##### Limitations
*  These are peak tracks selected near reference Doppler curves. The released attachments lack the raw IQ and a full time-frequency array, and the deduplicated WAV basenames are evidence-group labels.
#### [0.0.331] - 2026-11-24
##### Purpose
*  E321 compares symbol-likelihood noise calibrations on every Qin MCS 92 block with the same affine equalizer, punctured graph and iteration budget.
##### Changes
*  Add opposite-carrier noise estimates, measured double holdouts and the primary literature and pinned demapping source audit.
##### Scientific record
*  Of 2627 held blocks, fixed, allocation and slot-subband noise scaling pass both masks on 496, 494 and 492 blocks. The measured three-arm union is 499. All 246 fixed first-block controls reproduce.
##### Validation
*  652 unit tests pass. Two isolated runs produce byte-identical SHA-256 ece55307860759cc0fce7734a9a156ee5f7942b5314c455adf6329808182ef90, with 604 pinned Qin pages and no canonical changes.
##### Limitations
*  Fixed baseline masks were only run on held groups. The tested local estimator uses a single posterior update and coarse bands on one processed recording. The union is descriptive rather than a held policy.
#### [0.0.330] - 2026-11-23
##### Purpose
*  E320 tests the full MCS 71 and 78 checks from the recorded 250 MS/s Ku samples and compares the finished results with same-frame Qin processing.
##### Changes
*  Parameterize the existing time-domain extraction, record truncated declarations, reuse the frozen dual-mask decoder, and add per-block digest comparisons with E318 and E319.
##### Scientific record
*  All six recorded MCS 71 blocks and the one MCS 78 block pass independent re-encoding and both 24-symbol holdouts. Six allocations close eight outer records to zero padding. Four same-frame blocks have matching systematic digests.
##### Validation
*  python -m unittest discover -s tests passed 650 tests. Two isolated runs exited zero with no canonical evidence mutation and identical result SHA-256 35a10bef2be1236c15cb28e570f264ba9d3744b4cdffcaf71ef7ba970aa271f9. git diff --cached --check and python tools/verify_project.py --staged passed, verifying 143 byte-exact evidence files.
##### Limitations
*  One MCS 71 declaration lies entirely beyond sample coverage. Three accepted MCS 71 blocks have no strict Qin frame match. All comparisons use one acquisition, and no compact CRC24 directory or inner service semantics were established in these six allocations.
#### [0.0.329] - 2026-11-23
##### Purpose
*  Retest the four-format Cross-32QAM residual with matched observations and grouped calibration of decoder choice.
##### Changes
*  Add E319 with collision-free layered checks, a normalized self-corrected branch, matched 30 and 60 sweep flooding controls, and strict paired symbol holdouts.
##### Scientific record
*  On 538 held targets, 30-sweep flooding, 60-sweep flooding, 30-sweep layered, and 30-sweep self-corrected decoding validate 0, 55, 56, and 12 blocks. Calibration selects 60-sweep flooding. The two leading held methods are complementary for seven blocks and agree on 52; all 58 prior controls reproduce.
##### Validation
*  All 647 tests passed. Two isolated runs exit zero with no canonical evidence mutations and byte-identical JSON SHA-256 19ecc10170598ae92eeb5341d8531cffe1138781a4bd5cb889c2025058b0b472. All 887 accessed pages match E270. Common successful candidates have identical system digests.
*  Staged diff and project checks passed with 143 byte-exact evidence files and 723 active Python files checked.
##### Limitations
*  All groups share one archived Ku reception and are selected from baseline failures. Equal sweeps need not imply equal wall time. The held union is descriptive and does not estimate performance on new RF captures.
#### [0.0.328] - 2026-11-23
##### Purpose
*  Test all four previously partial FEC formats against the full archive and explicitly verify the formerly unresolved parity region.
##### Changes
*  Add E318 with bitset systematic basis checks, complete archive replay, low and high whole-symbol masks, historical digest agreement, and distinct first-block and complete-allocation parsing.
##### Scientific record
*  Full parity is compatible with all 4096 frozen checks for each format. Of 2792 blocks, 2159 re-encode and 2090 pass both masked checks. All 1648 prior system digests agree and 442 additional coordinates pass. There are 705 closed allocations and a separately checked 12-byte MCS 75 directory.
##### Validation
*  All 644 unit tests passed. Final isolated replays exit zero without canonical changes and produce identical JSON SHA-256 285c34016958f2400285e5a982942a6630d37f9f325cdd3354b356aec3ecbe71. Input matches all 1138 accessed E270 page hashes. Shifted parity and wrong PN tests are recorded.
*  The staged diff and project checks passed with 143 byte-exact evidence files and 721 active Python files checked.
##### Limitations
*  All target blocks share the Qin reception, which also informed the published model. The fixed decoder misses some ordinary and masked blocks. The 12-byte CRC directory does not close its entire allocation, and the outer record checks do not establish application meaning.
#### [0.0.327] - 2026-11-23
##### Purpose
*  Compare the public MCS list with all frozen wideband headers and extend corrected Code 28 and 37 streams through the record boundary checks.
##### Changes
*  Add E317 with the pinned 25-format inventory, waveform-digest replay, fixed PN15 controls, a bit-serial CRC verifier and padding or capacity closure tests.
##### Scientific record
*  All 25 unit widths agree. Qin Code 28 yields 67 CRC24 directories, 44 zero-tail chains and 23 full-capacity chains. Its 69 outer records include 48 spanning systematic block boundaries. Four Xidian Code 37 allocations close to zero padding and four Xidian Code 28 allocations remain unresolved.
##### Validation
*  All 642 unit tests passed. Two isolated final runs exited zero with no canonical mutations and identical JSON SHA-256 60e861e0e94b5cd69538a8cfa3e13744d2c3954b2778f77c6ebbc16b68100b94. All 291 external page hashes match the frozen input. No phase or CRC one-bit control accepted. No shifted start reaches the nominal end.
*  The staged diff and project checks passed with 143 byte-exact evidence files and 719 active Python files checked.
##### Limitations
*  Header coverage and public width agreement do not imply per-format decoding. Qin and UT250 overlap in eight entries from the same acquisition. Zero-tail and CRC-anchored terminal conditions have different validation scopes, and outer lengths do not give business semantics.
#### [0.0.326] - 2026-11-23
##### Purpose
*  Evaluate whether the established Ku line spacing transfers to a geographically independent power-spectrum archive and verify archive geometry.
##### Changes
*  Add E316 with six pinned byte range receipts, repeat-ended CSV handling, a held half-window comparator, spacing and stationary controls, and a method and source survey.
##### Scientific record
*  All three noon spectra contain 3600 one-second rows and a 976.56 Hz bin step. Zero of 360 30-second windows pass the 43.945 kHz three-tone gate. Injection at 2 and 4 dB each passes 48 of 48, and zero injection passes 0 of 48. The CSV middle frequencies are 915.0 and 542.28 MHz.
##### Validation
*  All 637 tests passed. Both pinned isolated replays exited zero with no canonical evidence mutations and identical JSON SHA-256 01d34a3752acbcd37fe6359190ba9cb35d81c9d3d113274e9e154d333dd16fc7. All three member CRCs and six range hashes passed.
*  The staged diff and project checks passed with 143 byte-exact evidence files and 717 active Python files checked.
##### Limitations
*  The three hours share a receiver. The earlier absolute RF conversion is ambiguous. Power-only records and injection on dB values constrain only the tested slopes, intervals and amplitudes. They supply no waveform phase or decoded fields.
#### [0.0.325] - 2026-11-23
##### Purpose
*  Test whether the archived dual-receiver Ku pilot matrices support reproducible peer phase prediction under held-waveform squared error.
##### Changes
*  Add E315 with checked LEO source epochs, baseline and weighted phase predictors, 23 blocked peer permutations, shared and independent injection controls, and an algorithm source survey.
##### Scientific record
*  Of six held receiver-directions in three paired visits, one peer-only result passes and no fused result passes. The peer-only reduction is 0.0435 percent in DS9 visit 3 toward RX0. At the 0.6 radian injection bound, fusion gates pass 53 of 192 shared and 3 of 192 independent cases. Three unmatched visits remain offset by 52 to 313 microseconds.
##### Validation
*  All 634 unit tests passed. Two isolated final runs exited zero with zero canonical evidence mutations. Both result bytes hash to adb9b34b9e5fea94abeea8253589eb3fe403f78ec2b05dd98606ce2d906423c6. E165 frame pairs and input hashes reproduced.
*  The staged diff and project checks passed with 143 byte-exact evidence files and 715 active Python files checked.
##### Limitations
*  These are pre-demodulated upper-edge pilot matrices for three paired visits across two sessions. The three unpaired visits were excluded from predictive scores. Injection trials replay the same matrices, and some directions show poor sensitivity. The gate does not identify a transmitter or receiver origin.
#### [0.0.324] - 2026-11-23
##### Purpose
*  Test the complete Code 28 first parity segment on a distinct Ku capture and quantify independent Code 37 coverage.
##### Changes
*  Add E314 with three CRC-checked header inventories, a full Qin soft replay, whole-symbol holdouts, shifted and zero controls, and frozen early-witness comparison.
##### Scientific record
*  All 1088 Code 28 blocks across 67 Qin frames re-encode both with and without 86 erased symbols. Predictions match 277560 of 278528 nearest bits and have lower waveform error than both controls on every block. Three historical system digests match. The checked Qin and UT250 headers contain no Code 37 allocation.
##### Validation
*  The full unittest suite passed all 631 tests. Two final isolated runs exited zero, left baseline evidence unchanged, and produced identical JSON SHA-256 25a594fea6d534079be13f8b65e4506dc80b4f6a93ef1e23f5a347800c4f2636. All 291 input page hashes match E270.
*  The staged diff and project checks passed, with 143 byte-exact evidence files and 713 active Python files checked.
##### Limitations
*  Qin symbols are author-processed and grouped within one reception. Both decoder branches share that reception, and the pinned external matrix may have used the same archive. The independent reception relative to Xidian is for Code 28 only. Code 37 covers the seven existing Xidian blocks and the operational bit semantics remain outside this test.
#### [0.0.323] - 2026-11-23
##### Purpose
*  Test whether the WAV event shows common additive frequency in disjoint spectral components after accounting for sampled-frequency wrapping and the two stationary reference lines.
##### Changes
*  Add E313 split-half template spectrum projections, bidirectional held-frequency predictions, reference-line subtraction, two model-specific injection controls, and a primary-source literature and software survey.
##### Scientific record
*  Across 23 held groups the additive model reduces held-band MSE by 93.4 to 96.5 percent in all four fit and lag settings. Neither pure proportional nor affine prediction improves the held-band error relative to additive. The fixed-tone subtraction and wrapped-frequency sensitivity controls retain the result. The additive term explains part of the moving-line residual but raises the errors for both fixed references.
##### Validation
*  python -m unittest discover -s tests passed all 629 tests, including existing E155 tests and three new cases. Two final isolated runs exited zero without canonical mutations and produced byte-identical JSON SHA-256 2243647cdd0a9a9547b4c5202cd273c5ba8a06e75fd4c0178c33c36323a4238c. Both injected hypotheses are selected in 32 of 32 trials for each fit direction. The staged diff and project checks passed, including 143 byte-exact evidence files and 711 active Python files.
##### Limitations
*  Use one immutable sample archive and previously selected templates and held blocks. Split residuals and subbands are from the same receiver and the fixed lines have unknown origins. Model discrimination does not locate the physical source or establish simultaneous termination of all components.
#### [0.0.322] - 2026-11-23
##### Purpose
*  Apply the full validated MCS 57 matrix to the weak allocation and distinguish observed decoder failure from the behavior of the same code on known-label AWGN.
##### Changes
*  Add E312 with the four frozen receive metrics, equal-scale same-capture fusion, NMS and sum-product, cyclic full-symbol controls, and deterministic information-rate and decoding benchmarks.
##### Scientific record
*  The 72 blocks yield no zero syndrome in 720 nominal or 720 shifted trials. The matched synthetic benchmark reaches 7 of 24 and 10 of 24 exact blocks at 9 dB, then 24 of 24 for both decoders at 10 dB. At 8 dB its bit-metric rate is 2.675 bits per symbol and all 24 still fail both decoders.
##### Validation
*  python -m unittest discover -s tests passed all 626 tests. Two isolated runs exited zero with no canonical mutations and identical JSON SHA-256 85978a26d1d622dceb1cf3a7049c89d72fb4e4534b0a186bc671f6f5b5bdb3a2. Synthetic acceptance checks zero syndrome and complete bitwise equality with the transmitted data. The staged diff and project checks passed, including 143 byte-exact evidence files and 709 active Python files.
##### Limitations
*  E287 likelihoods are conditional on 16QAM and all five paths share one RF observation. Measured payload SNR and capacity are unresolved. Pilot cosine only chooses two surrogate noise levels under a specific ideal model. Synthetic reuse across SNR levels is paired and the 45-iteration results do not give a general convergence threshold.
#### [0.0.321] - 2026-11-23
##### Purpose
*  Test full parity decoding on time-domain IQ and separate independent decoder input from post-decode agreement with the same-waveform archive.
##### Changes
*  Add E311 fresh CI16 resampling, full-symbol masking, Qin waveform controls, directory byte receipts and record boundaries. Register a geometry regression and the nonconverged JSON export regression.
##### Scientific record
*  All seven MCS 57 and three MCS 92 blocks re-encode and pass two disjoint full-symbol masks. Six MCS 57 directories pass CRC24 and zero pass the shifted PN control. Two unmatched frames supply three validated blocks. Four paired MCS 57 system digests agree. Three raw MCS 92 candidates predict the paired Qin parity symbols better than one-bit shifts even though the Qin baseline does not converge.
##### Validation
*  python -m unittest discover -s tests passed all 623 tests. Both stable isolated runs exited zero with no canonical mutations and byte-identical JSON SHA-256 565d8370f7e2ebee7280d2f8f5bda9fe668be1d189c410e7d6402a68d23a189d. All 19 read Qin page receipts match. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 707 active Python files. Preliminary logs record the JSON serialization failure and the run-specific SSS path.
##### Limitations
*  Uses frozen timing, frame geometry and Code 5 gain references acquired from the same raw signal. Paired time and frequency observations originate from one capture. Only the ten declared high-quality blocks are assessed. Treat compact directory checks and outer record lengths as separate evidence, with higher-layer semantics unresolved.
#### [0.0.320] - 2026-11-23
##### Purpose
*  Separate the receiver equalizer and check node update effects on Qin MCS 92 using a shared punctured graph and frozen receiver input.
##### Changes
*  Add E310 paired receiver comparisons, group-stratified calibration, common whole-symbol holdouts and a primary-source survey of estimation and decoding implementations.
##### Scientific record
*  Across 30 held groups, affine carrier gain raises normalized min-sum convergence from 392 to 619 blocks at the common 45-iteration budget. The selected configuration passes both symbol masks on 496 blocks, including 174 previously unconverged blocks. The full-archive convergence for that configuration is 844 of 3459. The tested flooding sum-product configurations converge less often at both equalizers.
##### Validation
*  python -m unittest discover -s tests passed all 621 tests. Both isolated runs exited zero without canonical mutations and yielded JSON SHA-256 b0c4c234bcf1429410d3ada53d8b93e031df38b42be1bbad4e6c0049cb1514a2. The matched 30-iteration baseline reproduces all 504 E309 systematic byte hashes, and 604 Qin page receipts match. The staged diff and project checks passed, including 143 byte-exact files and 705 active Python files.
##### Limitations
*  All groups share one capture. The fixed noise scale and tanh saturation bound the message-update comparison. Two full-symbol masks were replayed only on held groups for the selected configuration, while whole-archive 844 describes re-encoding. The majority of blocks still did not converge.
#### [0.0.319] - 2026-11-23
##### Purpose
*  Measure whether an explicit neutral puncture span helps MCS 92 soft decoding and reconcile both published matrices with locally validated checks.
##### Changes
*  Add E309 systematic-basis equivalence audit, paired full-symbol holdouts, archive-wide decode receipts and literature and source provenance. Cover puncture indexing and inequivalent encoders with focused tests.
##### Scientific record
*  The published check graphs agree on every transmitted parity response across 13056 systematic basis vectors. All 2048 previously accepted local checks are entailed. Of 3459 measured blocks, the effective graph recovered 403 and the punctured graph 504, with 253 and 365 passing both masked trials. All 403 joint successes agreed. The punctured graph recovered 24 single record and zero-tail boundaries.
##### Validation
*  python -m unittest discover -s tests passed all 618 tests. Two isolated runs exited zero without canonical mutations and produced byte-identical JSON SHA-256 503579a9a3de38057c04712e5cd69a9772f0e180f1ea27a96208843e6b36b56d. All 604 read page hashes match the frozen Qin receipts. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 703 active Python files.
##### Limitations
*  The external matrices and replay use the same Qin capture. This controlled normalized-min-sum baseline leaves 2955 blocks unconverged and uses a fixed variance and iteration budget. No compact-directory CRC24 passed. The external pipeline reports a higher cumulative count with additional receiver configurations.
#### [0.0.318] - 2026-11-23
##### Purpose
*  Verify the complete published MCS 57 transmit-domain relation on Qin complex symbols without assuming payload bytes or terminal padding, and revisit the eight E250 erasures.
##### Changes
*  Add E308 with per-block decoder traces, independent re-encoding, paired full-symbol masking, held waveform scores, directory checks, and frozen historical-target receipts. Extend the existing gain mask to support a single selected historical block.
##### Scientific record
*  Across 14,330 declared blocks, 14,259 reach zero syndrome and match binary re-encoding, and 14,245 pass both held-symbol trials. There are 379 CRC24 directories and zero with the wrong PN15 phase. Four separate target replays recover 01111011 after withholding 100 bit coordinates, revising three previous conditional selections. The restricted ranks are 8 and 100.
##### Validation
*  All 616 unit tests passed. Two isolated E308 runs exited zero with no canonical mutations and identical JSON SHA-256 6f3afb1ac6248d3cb9fa1f6a33136a97f653c2c18d5c47343dbe8f5e6e42a027. All 1,125 Qin byte pages match frozen receipts. The staged diff check and python tools/verify_project.py --staged passed, covering 143 byte-exact evidence files and parsing 701 active Python files.
##### Limitations
*  The matrix is imported from a pinned public implementation and verified using the same Qin capture. The two target frames share a group and their recovered bits are FEC inferences. 71 blocks did not converge and 14 further blocks failed the full masking requirement. Preserve E250 masks and the previous conditional candidate. High-level semantics and transfer to the separate weak frame remain open.
#### [0.0.317] - 2026-11-23
##### Purpose
*  Explain the MCS 93 failure in the unassisted full-archive replay and test its effective matrix under explicit padding constraints.
##### Changes
*  Add E307 with a fixed unknown prefix, measured suffix checks, three nested complete-symbol mask levels, independent reencoding, and no-prior and shifted-prior controls.
##### Scientific record
*  All four complete blocks reencode with a PN15 suffix prior. Masking 24 parity symbols and 16, 32, or 64 padding symbols recovers the same block in 8 of 8, 5 of 8, or 4 of 8 trials. No unassisted or shifted-prior trial converges. Recovered outer records end at 68, 187, 68, and 68 bytes.
##### Validation
*  613 tests pass. Both isolated runs access checked pages and yield identical JSON SHA-256 119450abbfb85cccb454745e0b27784c718913f15bbae8b856bcc0dd12ffe740.
##### Limitations
*  Same Qin capture, four terminal blocks, and a padding start fixed after an unmasked pilot. Nested sensitivity masks and repeated observations are related. Larger masks do not all converge and this does not certify unassisted decoding.
#### [0.0.316] - 2026-11-23
##### Purpose
*  Validate published AR4JA effective matrices over the complete measured low-format allocation inventory.
##### Changes
*  Add E306, independent GF(2) systematic reencoding, reusable sparse decoder edges, and gain calibration that excludes each held symbol set.
##### Scientific record
*  MCS 6, 35, and 42 pass for all 48, 509, and 16 measured blocks with two full-symbol holdouts. All 115 first directories pass CRC24 and fail the shifted PN control. No MCS 93 block converges without padding priors under the tested receiver.
##### Validation
*  612 tests pass. The two isolated runs access 401 checked pages and produce identical JSON SHA-256 a46f2e7ef368b74c19ebdd395f979d5d3f1a90f8eef9f9d09738bc320213bef3.
##### Limitations
*  One Qin acquisition; archive preprocessing precedes the holdouts. MCS 93 remains a recorded negative for this receiver and unassisted decoder, and the published effective matrices are upstream inputs.
#### [0.0.315] - 2026-11-23
##### Purpose
*  Resolve the physical middle intervals and reconcile the published full AR4JA supports with the previously recovered legacy cores.
##### Changes
*  Add E305 with all-basis GF(2) erasure projection, whole-symbol masking, direct hard erasure completion, an outer-only min-sum fallback, and parity-phase controls.
##### Scientific record
*  Eliminating 256 or 384 columns reproduces the complete legacy core spaces. Whole-symbol masking recovers 189 of 189 and 7 of 7 complete blocks. Each format differs from its frozen nearest hard decisions at only one middle bit. The Code 37 historical holdout matches 1152 of 1152 bits.
##### Validation
*  609 tests pass, 96 independent small systems agree with exhaustive erasure enumeration, and isolated runs match byte for byte at SHA-256 1dfc3a83753415bc5531a812e2d7d101174cb2c8189988bdb6f9fe2765145ac5.
##### Limitations
*  Single Xidian capture and externally supplied effective matrices. Masks apply after existing receiver calibration. Prior algebra-only pilot had 145 and one hard-erasure completions; the formal replay adds soft fallback without filling gaps from the withheld symbols.
#### [0.0.314] - 2026-11-23
##### Purpose
*  Verify an external effective Code 68 matrix against the local legacy Ku complex observations.
##### Changes
*  Add E304 with pinned-upstream integrity checks, normalized min-sum replay, an independent systematic encoder, two whole-symbol holdouts per block, and parity-offset controls.
##### Scientific record
*  All seven measured blocks converge in one iteration at all three scales and reencode exactly. The same output is recovered in all 14 masked runs. The correct parity predicts 445 of 448 held nearest symbols versus 26 of 448 shifted. All 16520 terminal PN15 bits match without a padding prior.
##### Validation
*  607 unit tests pass. Independent bitwise syndrome checks verify all 14336 row products and the 41 corrected hard bits. Two isolated receipts agree at SHA-256 2e812448b0ab0c62f2927a0717753191b7ac2354d37be18aad9b7a5c80f57e54.
##### Limitations
*  Externally supplied receive-equivalent matrix and one shared Xidian acquisition. Full-symbol masks apply to decoding after legacy receiver calibration. No independent RF capture or transmitter graph is inferred.
#### [0.0.313] - 2026-11-23
##### Purpose
*  Reaudit source coverage beyond broad keywords and bring independently published receiver implementations into the project evidence map.
##### Changes
*  Add E303 with bounded multilingual, citation, dataset and GitHub searches, two raw capture receipts, and a fixed-source technical review.
##### Scientific record
*  The prior bibliography remains 5 of 9 and repository coverage rises from 5 of 6 to 6 of 6. DataCite identifies two versions of one Qin archive. A newly located public repository reports 25 MCS parameters and 20 effective matrices on the known Qin and Xidian recordings.
##### Validation
*  605 unit tests pass. The retry capture receives HTTP 200 for all 16 requests. Two offline isolated replays agree byte for byte at SHA-256 d0292a99f2bd3967a0b5a0ddcfe44caa69c7252e29decc78e79f9d6ddf5468f8.
##### Limitations
*  First capture had two DataCite timeouts. Bounded indexes and the reviewed benchmark cannot measure global recall. Candidate listings and external validation counts do not represent independent acquisitions.
#### [0.0.312] - 2026-11-23
##### Purpose
*  Assess whether seven Code 68 blocks can identify sparse cross-region checks without assuming a known mother code.
##### Changes
*  Add E302, grouped search receipts, independent search regression tests, and a multilingual primary-paper and fixed-source method survey.
##### Scientific record
*  Across five lifts and six two-frame splits, 145 measured nominations fail all-phase training verification. Two planted mixed-region checks pass in all six splits. A low-variation planted check cannot beat one-position shifts in every pair.
##### Validation
*  602 unit tests pass. 96 independent exhaustive small-word comparisons agree. Both isolated E302 executions exit 0 with no canonical mutations and identical JSON SHA-256 a5ab9073600fa16a3227db31af09968788c722df7e6adce420b37d82bb4f97e6.
##### Limitations
*  One Ku capture, seven correlated blocks, two or three taps only, and restricted lifts and receiver order. Shared padding, erasures and low differential variation can hide true checks. Initial runs exposed zero-signature multiplicity and a low-variation positive-control failure. A concurrent reference index update invalidated another pair of runs, superseded by the clean replays.
#### [0.0.311] - 2026-11-23
##### Purpose
*  Resolve the hard-input sensitivity of the E300 mother-code search on a measured Ku terminal block.
##### Changes
*  Add E301 and regression tests for exact erased-prefix compatibility with Code 10 and Code 28, preserving the formal measured and synthetic receipts.
##### Scientific record
*  With 544 free systematic bits, 5600 PN15 reference bits, four parity erasures and one additional error per lane, none of the 2688 Code 10 or 3528 Code 28 lane models fits. The synthetic control recovers the full prefix with four equivalent Code 10 completion combinations.
##### Validation
*  600 unit tests pass. Independent brute force agrees on 756 eight-bit instances. Two isolated runs exit successfully with no canonical mutations and identical JSON SHA-256 5f72cb4c96825147c3a18eb5cb4edecb334e4b0cc8bb4eac05961c2c18a670ca.
##### Limitations
*  One terminal block from one capture, conditional on its PN15 mask, the enumerated placements and readouts, and the per-lane error budget. Code 68 FEC remains unresolved.
#### [0.0.310] - 2026-11-23
##### Purpose
*  Test known Ku mother encoders with whole-circulant shortening and punctured parity at the Code 68 bit boundary.
##### Changes
*  Add E300 FFT phase search, alternating parity readouts, Code 10 completion effects, PN-assisted comparison, and synthetic error controls.
##### Scientific record
*  Measured held parity remains near half agreement in every fitted format. Synthetic exact systematic input recovers the known model in all four folds, but one systematic error per block defeats the search.
##### Validation
*  python -m unittest discover -s tests passed all 598 tests. Two isolated runs produced identical 196864-byte JSON (SHA-256 5960c9bfef69ad1f6d343b6d4f39b6f2479c7097d292780bbc063ab554e3a75b) with zero canonical mutations. Input hashes and all four held records were checked. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  Seven words in one capture, finite tested maps, and an input-error confound. Source PN replacements are reference-assisted. No Code 68 encoder is recovered.
#### [0.0.309] - 2026-11-23
##### Purpose
*  Discriminate zero-timing phase origins with direct countdown events, independent record pointers and neighbors.
##### Changes
*  Add E299 direct-nibble alignment, six boundary and origin candidates, same-axis preview receipts, shift controls and two regression tests.
##### Scientific record
*  Held active reload neighbors agree 200/200 after absolute-counter alignment. All 82 paired previews point four frames ahead. Two zero-source boundary models remain indistinguishable at 14 held links to six reload targets. All 173 incoming held links to 48 zero-timing frames are clear at the original and shifted nibbles.
##### Validation
*  python -m unittest discover -s tests passed all 596 tests. Two isolated runs produced identical 375706-byte JSON (SHA-256 e410e1fa394f53f39d7332dc9091a1f3a30df0128c4cf7199779ba226a840040) with zero canonical mutations. The shared reload coordinates, pair delays and all incoming shifted bits were checked separately. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  A single filtered Qin capture with internal whole-cycle holdout. Zero-timing frames have no first-allocation preview pointer, and no immediate reload neighbor is available at tested negative or one-frame offsets. Matching bits do not establish transmitter behavior in unobserved slots.
#### [0.0.308] - 2026-11-23
##### Purpose
*  Test whether the 384 transmitted gap bits can occupy the omitted mother-code positions, and evaluate physical symbols and PN15 transfer.
##### Changes
*  Add E298 sparse soft decoding, GF(2) omission projection, equal-sized raw-symbol controls, held cyclic copy tests and PN15 restart comparisons.
##### Scientific record
*  Seven cores agree with E017 at three NMS settings. All observed gaps violate the omitted-column equations of rank 384. Two non-first blocks show 640-bit and 2776-bit exact systematic PN15 tails under per-block reset. Copy and tested CRC hypotheses have no measured support.
##### Validation
*  python -m unittest discover -s tests passed all 594 tests. Two isolated runs produced identical 35556-byte JSON (SHA-256 69ddf744de288e13f2d608143a8829dfb179c7b9566c789955a47042c842c99d) with zero canonical mutations. Input pins and all 21 mixed-symbol unprotected decisions were separately checked. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  Seven blocks from one Ku capture and a frozen receiver convention. Tests cover specified PN, CRC and copy models. App-layer fields and gap clock behavior are unresolved.
#### [0.0.307] - 2026-11-23
##### Purpose
*  Disentangle the apparent fixed plus-three offset from a four-frame phase rule and measure whether the zero-timing bitmap identifies actual frame indices.
##### Changes
*  Add E297 same-axis matching on pinned arrivals, whole-cycle phase comparisons, one-grid translations, adjacent opposite-status controls and two regression tests.
##### Scientific record
*  For held status-one candidates the phase rule improves 86/227 to 130/227. On shared opportunities a further four-frame shift improves 111/205 to 121/205 for status one and 4/11 to 10/11 for status zero. The absolute slot index remains ambiguous.
##### Validation
*  python -m unittest discover -s tests passed all 592 tests. Two isolated runs gave byte-identical 260945-byte JSON (SHA-256 bac09b478207d873e26e7088a30f658efe89a67e74646b94e84d002cb906f0e7) with no canonical mutations. An independent calculation checked 3517 arrival-match receipts, boundaries, source counters and input pins. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  One quality-filtered Qin Ku capture and historical whole-cycle partition, with repeated target opportunities. Only ten adjacent opposite-status held pairs are available. Neither raw wideband run contains a zero-timing source. Match absence is archive absence.
#### [0.0.306] - 2026-11-23
##### Purpose
*  Test the supplied NMS diagnostic on the single legacy Code 21 hard-decision failure with the recovered multi-tap matrix.
##### Changes
*  Add E296 frozen-constellation max-log metrics, multiple-tap matrix expansion, resource lookup, matched-carrier controls and three regression tests. Record primary NMS literature and pinned AFF3CT source.
##### Scientific record
*  Each alpha from 0.5 through 1.0 converges in one iteration and changes only zero-based bit 2313, giving zero failed checks and exact re-encoding. The bit is in Slot 221, carrier +486, Q lane, two carriers from the nearest pilot. Uniform reliability gives the same candidate.
##### Validation
*  python -m unittest discover -s tests passed all 590 tests. Two isolated runs produced identical 8242-byte JSON (SHA-256 c8ec8f6aea35386a48d7fec1b7357a6281ae594bc65428cf6074229092bb8e87) with zero canonical mutations. An independent run of the attachment scalar decoder with the full CSR matrix confirmed the iteration count, flip and posterior. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  One hard-decision failure in one legacy Ku acquisition. This diagnosis uses inherited equalization and relative max-log units. Neither a population error rate nor a concrete source of the observed phase or amplitude deviation is established.
#### [0.0.305] - 2026-11-23
##### Purpose
*  Reproduce the sparse parity-check ranks in Liu et al. and test separate Code 9 and Code 21 graph recovery.
##### Changes
*  Add E295 exact multiset residue refinement, finite-field parity rank selection, generator recovery, frame-aggregate hard checks, two synthetic controls and primary paper and source anchors.
##### Scientific record
*  Full expanded ranks 768 and 3072. The six block-multiplicity rows agree across the two separately fitted formats, with different exponent values. Whole-frame holdout counts are 13 of 13 and 207 of 208. The one original Code 21 failed block agrees with the previous unique bit-2313 diagnosis.
##### Validation
*  python -m unittest discover -s tests passed 587 tests. Two isolated runs produced identical 21813-byte JSON (SHA-256 f62f0c667034332e5442faa35eea345033df5c7d814728ddc26da45a67dceb2a) with zero canonical mutations. Independent packed elimination checked both full binary ranks, all hard syndromes, and cross-format multiplicities. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  Same legacy Ku IQ and prior receiver conventions for both fits. Weight-limited and multiplicity-pair-limited search of receiver-equivalent bases; no claim of global minimum weight or unique transmitter implementation. Holdout frames are not new acquisitions.
#### [0.0.304] - 2026-11-23
##### Purpose
*  Cross-check the interim manuscript Frame 0 benchmark directly from a fresh raw-IQ replay and test the proposed CRC24 implementation.
##### Changes
*  Add E294 measured allocation bytes, independent serial remainder, first-record bit extraction, ten-frame comparison, and a CRC vector regression.
##### Scientific record
*  The replay agrees byte for byte with the earlier receiver artifacts. Frame 0 has four Code 5 blocks, 512 descrambled bytes, a complete-directory remainder of 0x530AC1 and trailer 3D69C6. The first proposed function returns 43D69D. The second returns F73945 when the affine XOR is skipped before per-byte reflection. All ten header pairs, directories and first records match the manuscript supplement. All 18 archived legacy directories also pass the serial remainder and trailer checks.
##### Validation
*  python -m unittest discover -s tests passed 585 tests. Two isolated audits produced identical 15004-byte JSON (SHA-256 f5eefe72c0f240f652476a3ac12bdab9248488b3cd40f025540591c16a9c360e) with zero canonical mutations. Separate checks confirmed input pins, the 24-byte directory, the three resource ranges and the raw timing anchor. Two early directory-attribute failures are retained. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  Receiver, symbol labeling, PN15 and field conventions are frozen and used on the same Ku recording as the manuscript. This reproduction uses no orbital catalog, and absolute orbit accuracy and application semantics are outside its scope.
#### [0.0.303] - 2026-11-23
##### Purpose
*  Reproduce the rank-deficient Code 10 selection in Liu et al. before looking at the published sparse matrix.
##### Changes
*  Add E293 one-defect ring elimination, exhaustive residue refinement, all 256 completion evaluations, three synthetic regression checks, and the updated paper crosswalk.
##### Scientific record
*  Nine Code 10 blocks give input rank 8191. Eight weight-six sparse seed rows yield one full-rank completion, mask 168 in the stated gauge, with rank 8192. The normalized rows and reconstructed generator match Figure 12. The separate historical frame has 8192 parity predictions in agreement for every mask.
##### Validation
*  python -m unittest discover -s tests passed all 584 tests. Two isolated runs produced identical 27854-byte JSON (SHA-256 24909a2cbb6547815ca8c2aa82904fc45a6e32dd010de59ebec5c5a62395a1b4) with zero canonical mutations. A separate coordinate implementation verified all 81920 sparse constraints across ten blocks, input pins and frame separation. The initial JSON path-key failure is retained with no result. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  One legacy Ku capture, with frozen equalization, block boundaries, QPSK labeling and QC1024 geometry. The sparse family permits one tap per block and three or four parity-side taps. A held word in the same input hyperplane cannot separately identify the missing direction. Code 39 and higher-layer semantics were not investigated in E293.
#### [0.0.302] - 2026-11-23
##### Purpose
*  Close the independent parameter-fitting gap identified in the Liu v2 replication audit.
##### Changes
*  Add E292 polarity-invariant cross-output equations, parameterized terminated decoding, a bounded CRC8 search, synthetic test fixtures, and primary literature and fixed code references.
##### Scientific record
*  Two complementary fits recover octal taps 155/123/137 and CRC8 0x4D with init 0xFF, zero xorout, and no reflection. All 36 held headers pass CRC; all 9,006 received coded resources re-encode exactly. A shift by an integer output triple can preserve the recovered taps.
##### Validation
*  python -m unittest discover -s tests passed all 581 tests. The two isolated E292 runs exited zero with identical JSON and no canonical evidence mutations. Held-frame disjointness, CRC comparisons, archived word checks and byte counts were independently checked. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  The receiver uses established timing, PN, BPSK and three-channel termination and layout hypotheses on one historical capture. Equalities on known symbol windows do not identify all header boundaries or imply independent RF generalization.
#### [0.0.301] - 2026-11-23
##### Purpose
*  Test whether preserving circulant shift residues gives stable MCS 35 checks and distinguish the paper results already replayed from open reproduction work.
##### Changes
*  Add E291 affine quotient and two-branch holdout, measured Code 5 controls, and a section-by-section Liu v2 audit with pinned external code references.
##### Scientific record
*  Known Code 5 projected ranks 8, 16, and 32 are recovered without held disagreements. MCS 35 lift-256 observations saturate, and lift-128 branch kernels have no shared affine direction and no jointly accepted row. The Table I length multiset and all 12 R02 Table III coordinate intervals match. Existing Code 10 and Code 39 inputs cannot distinguish 256 QC completions.
##### Validation
*  python -m unittest discover -s tests passed all 578 tests. Two isolated E291 executions returned identical JSON and mutated no evidence. The projected residue controls, affine intersections, and paper coordinate arithmetic were independently checked. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  MCS 35 receiver branches share one capture and hard ranks do not determine noise-free code rank. The Liu audit documents open independent parameter discovery, sparse graphs, and figures without assigning unknown fields.
#### [0.0.300] - 2026-11-23
##### Purpose
*  Test blind transfer of PSS and SSS pooling on measured center-band projections and the existing UCSD IQ.
##### Changes
*  Add three equal-grid selection statistics and explicit timing guard frames, retain preliminary and final run pairs, and register primary OFDM and LTE references with fixed GNU Radio and srsRAN code.
##### Scientific record
*  All methods recover the 28 positive-control reference points in both directions within four samples. Held group passes are 4 of 4 for legacy and 7 of 9 for UT per method. Both UCSD polarities yield 0 of 18 passes per method. Two noise arrays also fail the joint trajectory gate.
##### Validation
*  python -m unittest discover -s tests passed all 575 tests. The two formal isolated runs exited zero with identical JSON and no canonical evidence mutations. Group support, leave-out coverage, and emitted ranks were independently checked. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  The preliminary run admits boundary-crossing template support and is retained as a diagnostic only. Formal results use a limited CFO and clock grid, published templates, and two noise arrays without field false alarm calibration. The two UCSD polarities reuse the same RF capture.
#### [0.0.299] - 2026-11-23
##### Purpose
*  Compare single and joint synchronization sequences under identical local timing search and separately test frame pooling.
##### Changes
*  Add E289 whole-group held-out coherent and power pooling, phase reversal and band-limited noise controls. Record Starlink and GNSS papers plus fixed GNSS-SDR and PocketSDR files.
##### Scientific record
*  At -18 dB the single-frame PSS, joint power, and joint coherent methods recover 13, 47, and 63 of 108 local peaks. With four-frame power accumulation those counts become 81, 106, and 108. The reversed phase control recovers 2 of 108 four-frame peaks.
##### Validation
*  python -m unittest discover -s tests passed all 572 tests. Two isolated runs exited zero with byte-identical JSON and no canonical evidence mutations. The JSON group assignments are disjoint across training and holdout, and recorded peaks agree with the published selection rule. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  Known full-band timing, frequency, and clock corrections define the local search grid. Noise is simulated. Combined counts reuse two captures and three frequency projections, so no blind-acquisition success or field false-alarm estimate is given.
#### [0.0.298] - 2026-11-23
##### Purpose
*  Test transfer of the 80 ms RF cluster time scale identified in the KAIST library record to the original narrowband WAV.
##### Changes
*  Add E288 full-frame power integration, 31 common-support lag comparisons, deterministic injection controls and original Korean, Russian and English source and GitHub records.
##### Scientific record
*  At 60 frames no measured band or offset ranks first in 20 event and 3 post-event windows. 60-frame injections rank first jointly in 23 of 23 windows at equal difference RMS and 0 of 23 at half RMS. The earlier 750 Hz coherent-lag evidence remains a separate measured observable.
##### Validation
*  python -m unittest discover -s tests passed all 569 tests. Two isolated runs exited zero with no canonical evidence mutations and identical SHA-256 output. The 23 measured and 138 injected arrays passed independent shape, range and lag-ranking checks. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files and 70 dependency snapshots.
##### Limitations
*  One narrowband WAV of unconfirmed absolute RF frequency. Overlapping offsets and observations from the same recording are dependent. The power-domain injection does not provide RF SNR calibration or exclude intermittent or weaker cluster patterns.
#### [0.0.297] - 2026-11-23
##### Purpose
*  Assess a large MCS 57 allocation declared by a previously CRC8-verified weak Ku H2.
##### Changes
*  Add E287 pilot-conditioned constellation likelihood, per-bit conditional metrics with masks, two isolated run records, and original literature and code references.
##### Scientific record
*  The 72-block allocation has no exact H2 match among 1,009 Qin headers. In the 148 OFDM slots all four receiver settings leave modulation unresolved. The stronger measured controls support 16QAM in 20 of 21 fragments. Conditional bit masks and the terminal PN15 comparison do not confirm new complete blocks or CRC24 directories.
##### Validation
*  python -m unittest discover -s tests passed all 567 tests. Two isolated runs exited zero with no canonical evidence mutations and identical JSON and NPZ hashes. Array shapes, finite values, LLR signs, and mask counts match the emitted JSON. git diff --cached --check and python tools/verify_project.py --staged passed, with 143 byte-exact evidence files and 70 dependency snapshots verified.
##### Limitations
*  One existing Ku capture and four dependent receiver settings. Stronger controls do not establish weak-frame BER. LLR values are conditional on 16QAM, and no payload, FEC rank, or independent acquisition is verified.
#### [0.0.296] - 2026-11-23
##### Purpose
*  Separate the contribution of a common late region from evidence carried by changing early symbols.
##### Changes
*  Added E286 whole-symbol posterior XOR, conditional late cancellation, early-change strata and paired rotation controls. Compared the frozen candidate against a verified MCS 92 source orbit and registered primary XOR and factor-graph references with fixed Sionna source.
##### Scientific record
*  Across held MCS 93 groups the ordinary difference ranks nominal first 0 of 8 times and the conditional variant 5 of 8. The early-change subset ranks nominal first in 1 of 8. The verified MCS 92 pair ranks first in 4 of 4 early-change comparisons. Candidate evidence remains conditional.
##### Validation
*  python -m unittest discover -s tests passed 565 tests. Both isolated runs exit 0 with no canonical evidence changes and a matching script hash. Outputs are byte identical with SHA-256 e21042597e09c000121a09555b5d5e6127d69f91a5c13282681fa1cafe7a4525. Verified 213 cache pages, E273 replay within 2.81e-9 and stratified decision counts. git diff --cached --check and python tools/verify_project.py --staged passed. Both LFS pointers match the output digest.
##### Limitations
*  One Ku reception with four MCS 93 terminal blocks. Held pairs reuse frame 66. Setting the late differential to zero relies on a shared-region assumption. Difference syndromes measure relative agreement. No new accepted MCS 93 calibration rows or payload.
#### [0.0.295] - 2026-11-23
##### Purpose
*  Identify what the frozen MCS 93 candidate constrains after erasing the inferred repeated region and test whether measured symbols can reproduce a gain without using PN15 truth in the estimator.
##### Changes
*  Added E285 with exact binary projection rank and private-column certificates, a fixed Qin donor and whole held groups, two receiver gains and two variance settings. Registered primary literature and pinned M4RI and srsRAN source.
##### Scientific record
*  The 256 candidate rows lose all remaining constraints when the late region is erased. Aligned measured combining raises the held equal-group scores at variance 0.03 from 53.58 and 54.84 percent to 57.39 and 58.90 percent. Frame 101 becomes first among all 562 rotations in all four receiver and variance comparisons.
##### Validation
*  python -m unittest discover -s tests passed 562 tests. Both isolated runs exit 0 with no canonical evidence changes and matching source hashes. Both JSON files have SHA-256 d7805f800b460199f35a35cb1e654c361a64ca9084bf173e4d57f0fde708b07d. Fixed E273 rotation scores match exactly. The 213 cache pages, rank certificates, group assignments and donor shifts were verified. git diff --cached --check and python tools/verify_project.py --staged passed. Both LFS pointers match the output digest.
##### Limitations
*  All four MCS 93 blocks are terminal and from one Qin Ku acquisition. Both held groups reuse one donor. Combining assumes a repeated late region with conditional independence. Frame 66 still has a competing rotation in one branch. No new validated MCS 93 check matrix or unknown payload.
#### [0.0.294] - 2026-11-23
##### Purpose
*  Find what raw H2 symbols can distinguish between resource-equivalent paths and test whether blind CRC evidence adds information.
##### Changes
*  Added E284 common-symbol channel fit, Gaussian and Student t differential-symbol scoring, disjoint subsets and exact finite CRC marginalization. Registered log-domain APP methods and pinned CRC-aided list Viterbi source.
##### Scientific record
*  Each target has 30 differential symbols. All 16 comparisons and both complementary subsets favor MCS 92 at 15.425910 ms and MCS 85 at 26.092421 ms, agreeing with E218. Each absolute aligned gap exceeds its nine wrong-coordinate and wrong-PN controls. Free CRC tails are identical within each bank. Blind CRC results disagree.
##### Validation
*  python -m unittest discover -s tests passed 560 tests. Both isolated runs exit 0 with zero canonical mutations and the same output SHA-256 bb73bd176456ae8d8485caed2e663055cf6b1a1ce8d2ea5544903c6588fc7972. Both manifests match the checked source file. The JSON passes per-branch score and uniform CRC invariance checks. git diff --cached --check and python tools/verify_project.py --staged passed. Both LFS pointers match the output digest.
##### Limitations
*  One reused IQ recording with frozen paths and timing. Receiver and likelihood branches are dependent. One known positive control fails split consistency in 14 of 16 comparisons. No new complete H2 admission or payload decode.
#### [0.0.293] - 2026-11-23
##### Purpose
*  Test whether a nonzero cyclic statistic recovers the useful symbol length and total period after fixed global autocorrelation missed the short Ku cyclic prefix.
##### Changes
*  Added E283 joint lag and period search, bidirectional whole-window holdouts, two positive and two negative synthetic controls, and a comparison of original papers and pinned GitHub implementations.
##### Scientific record
*  Both legacy Ku windows select 256 and 264 samples and pass both held directions. All four UT windows select coordinates within two samples, but held ratios 3.049 and 3.086 fall below the fixed floor of 4. Neither UCSD branch confirms the geometry. Two synthetic geometries pass and both synthetic stationary controls fail.
##### Validation
*  python -m unittest discover -s tests passed 557 tests. Both isolated runs exit 0 with one output and zero canonical mutations. The script hash matches both manifests and both output JSON files have SHA-256 33449da1609691b8c385eca5f27443c147a20ca70a6d8624a08c6abab2677101. git diff --cached --check and python tools/verify_project.py --staged passed. Both staged LFS pointers match the output digest.
##### Limitations
*  Finite lag and prefix ranges with six sparse subwindows per observation. Same-reception windows are related and the two stationary controls do not establish a population false alarm rate. This estimates symbol geometry, with no newly confirmed frame boundaries, headers, or payload fields.
#### [0.0.292] - 2026-11-23
##### Purpose
*  Test whether a pinned GitHub global-lag baseline identifies the known Ku useful symbol and establish independent template availability.
##### Changes
*  Added E282 with equivalent linear FFT correlation, fixed prominence rules, three measured sources and four synthetic prefix controls. Registered the Padova, Qascom and ESA pilot estimator and deposit, and inspected alternative receiver and simulation implementations.
##### Scientific record
*  The 0.05 rule missed all six windows from two folded-prefix positive recordings. All UCSD windows selected eight samples in both branches, with no confirmed cyclic prefix. Synthetic prefix lengths of eight, sixteen and thirty-two explain the duty-cycle sensitivity and the ambiguity of a single detected lag.
##### Validation
*  python -m unittest discover -s tests passed 555 tests under single-thread BLAS. The verified GitHub blob and four direct-source comparisons agree within 4.17e-17. Two isolated corrected runs exit 0 with zero canonical mutations and the same SHA-256 b1cf1bab7d161aaea328a4c87776b365a97a848a36b21d9d275cb69408116fa7. git diff --cached --check and python tools/verify_project.py --staged passed. Both staged LFS pointers have the matching SHA-256.
##### Limitations
*  The folding comparator has known timing hypotheses and a different accumulation span. Derived UCSD branches share the same recording. Synthetic controls use shared useful symbols. The independent MAT is listed on DataPort with sign-in required and was not read. No new RF, frame confirmation or payload fields.
#### [0.0.291] - 2026-11-23
##### Purpose
*  Measure whether calibration on verified MCS 92 checks improves held probabilities and whether the candidate-row contrasts persist.
##### Changes
*  Added E281 soft-metric calibration and source review with pinned literature and implementation references. Records both demappers, eight variance values, held groups, PN15 controls and fixed-score comparison with E280.
##### Scientific record
*  Both gain branches select effective variance 0.06 instead of 0.03. Verified held checks and 19 PN15 terminal records show lower log loss. Weighted advantages for candidate families 6 and 7 shrink to 0.16-0.26 percentage points in the seven held groups. Verified rank stays 2048.
##### Validation
*  python -m unittest discover -s tests passed 553 tests. Two isolated runs exit 0 with one artifact and zero canonical mutations each. Their result SHA-256 is b24ca9547a836069ef3dc14a6342a7740ccea795dd7abb7c0eb92d3cefdd9641. Both match the E280 fixed conditional scores exactly. git diff --cached --check and python tools/verify_project.py --staged passed, accounting for 143 byte-exact evidence files.
##### Limitations
*  Same Qin Ku reception throughout. Known syndrome rows share samples and the PN15 controls use inherited boundaries and phase. The fitted scale is an effective soft metric. No new parity rank or unknown payload is established.
#### [0.0.290] - 2026-11-23
##### Purpose
*  Test whether MCS 92 candidate rows still outperform matched shifts after conditioning on verified parity checks and accounting for shared modulation symbols.
##### Changes
*  Add E280 with fixed geometric row pairing, exact two-row moments, overlap-preserving controls, a published marginal replay gate, two archived runs, and source notes with pinned SciPy code.
##### Scientific record
*  Across 3,213 nonterminal blocks and 14 archive groups, candidate families 6 and 7 retain small positive cohort advantages under joint scoring. Opportunity-weighted extra-group gains are 0.48 to 0.79 and 0.35 to 0.58 percentage points. The verified rank stays 2,048.
##### Validation
*  All 550 unit tests passed. Verified 4,096 overlap-preserving row shifts. Reproduced baseline marginals within 3.66e-9. Both isolated runs checked 216 input pages and produced byte-identical JSON, SHA-256 343e1ffb74223f5e307f365443a4b94bf4b7168882823f6087be01096a9cd540, with zero canonical mutations.
##### Limitations
*  Two gain paths share one capture, variance is fixed, and the extra four groups hold only 53 blocks. These descriptive conditional scores provide neither a whole-code posterior nor acceptance of further rank or payload.
#### [0.0.289] - 2026-11-23
##### Purpose
*  Test transfer of the two-of-three Ku comb rule on independent three-channel StarLoc IQ and distinguish a doubled-spacing hit from shared tooth coordinates.
##### Changes
*  Add E279 with pinned raw ranges, calibration crosswalk, historical pair replay, common frequency offsets, pair and triple phase checks, two archived runs, and publisher data and source-code links.
##### Scientific record
*  On 16 sky windows, common three-receiver nominal power passes increase from four to seven, with five two-tooth phase confirmations. The sole doubled-spacing phase confirmation reuses the nominal pair at 200 seconds. Three nominal phase-confirmed pairs have odd separations on the nominal lattice.
##### Validation
*  All 547 unit tests passed. Each isolated run exactly reproduced the historical E252 rows, recovered one separately labeled cable window, and had no canonical mutations. Result JSONs match byte-for-byte, SHA-256 81eee89556241be27ba2a3215a447750418e96ea17bda587cb662747315b286b. Staged integrity and cached diff checks are precommit gates.
##### Limitations
*  One StarLoc acquisition with selected short windows and correlated baselines. Between-project recording length and receiver setup differ. Evidence concerns conditioned frequency and differential phase, with no new payload fields or population false-alarm rate.
#### [0.0.288] - 2026-11-23
##### Purpose
*  Measure whether two common teeth retain Ku comb detections when one tooth weakens, and quantify conflicting control responses.
##### Changes
*  Add E278 paired scoring with frozen E258 training and receiver calibration, same-offset cross-receiver support, phase agreement and a score-level deletion control. Resolve four previously missed bibliography records at publisher pages and pin a cross-channel coincidence code reference.
##### Scientific record
*  In the 153 calibrated StarAngle windows the power pass count increases from 139 to 145, with five added cases also phase supported. The two phase classifications gain twelve and lose two windows relative to the historical three-tooth phase criterion. All 417 masked controls preserve two-tooth power; all six wrong-spacing families remain unaccepted.
##### Validation
*  All 543 unit tests passed. Two isolated runs reproduced E258 three-tooth values, checked raw holdout hashes and produced byte-identical JSON (SHA-256 6a469fa72817e6af01a4e828db25c1eea16130c91b81b604301e2d5833e406e5) without canonical evidence mutations. The staged integrity check and cached diff check are precommit gates.
##### Limitations
*  The ablation changes the spectral score array and preserves recorded IQ, background, and spectral leakage. Existing windows and related control bands are correlated. This establishes no field semantics, transmitter identity or general background false-alarm rate.
#### [0.0.287] - 2026-11-23
##### Purpose
*  Make the worldwide Starlink Ku source survey reproducible and measure retrieval gaps before drawing on published algorithms or recordings.
##### Changes
*  Add E277 search queries for public indexes, an immutable response ZIP, identifier-based grouping, an existing-source retrieval control, two offline runs, and primary-paper and fixed-code review notes.
##### Scientific record
*  Freeze 16 successful public query responses and one arXiv HTTP 429. Group 198 literature candidates and 117 GitHub repository candidates. Recover 5 of 9 existing paper controls and 5 of 6 repository controls. Keep query hits distinct from validated data availability.
##### Validation
*  All 540 unit tests passed. ZIP and 16 response SHA-256 checks passed. Two isolated offline audits exited 0 with no canonical mutations and byte-identical JSON (SHA-256 ff9884ba7f145b68d7d88a012c6018a5a25be589a1263eebd123f38ff03e90b7). The staged integrity checks are precommit gates.
##### Limitations
*  Bounded first-page candidate retrieval remains ranking and vocabulary dependent. Native-language publications and an established receiver repository were missed. Hardware descriptions, public source listings, synthetic controls, and available RF samples have distinct evidentiary scope.
#### [0.0.286] - 2026-11-23
##### Purpose
*  Test whether the two carrier-index transitions described in Qin Figure 11 account for the measured MCS 35 geometry or for the historical four-corner hard decisions.
##### Changes
*  Add E276 cache-only six-model soft-symbol scoring, two training-only switch searches, deterministic synthetic controls, per-symbol JSON receipts, two isolated runs, and the corrected dated source register.
##### Scientific record
*  In 79 frames from one Ku capture, all 253 sampled complete OFDM symbols favor the frozen eight-point QAM on both held carrier folds, including all 16 historical four-corner cases. The two-switch model trails by at least 0.592 nat per held subcarrier. Eight synthetic controls identify their generating model.
##### Validation
*  538 unit tests passed. Both isolated runs exited 0 with no evidence mutations, read 166 E270-pinned pages, and produced byte-identical JSON (SHA-256 6d666c682397a9aef61f93a090d86858e5e8aa5ca914c8c5209e40300628a0af). git diff --cached --check and python tools/verify_project.py --staged are the precommit integrity gates.
##### Limitations
*  Deterministic within-allocation sampling and interleaved carrier folds from one capture are correlated. The sliced models share an unconditional 8PSK gain and variance. The result does not reproduce the distinct Qin Figure 11 observation or infer new bits or parity.
#### [0.0.285] - 2026-11-23
##### Purpose
*  Compare practical reference template choices with measured Ku windows at frozen synchronization coordinates.
##### Changes
*  Add E275 with frequency-translated anti-alias filtering, direct decimation, five quantization widths, three time/template controls, aggregate loss statistics, and a multilingual receiver source survey.
##### Scientific record
*  Across 28 CRC-admitted frames and three windows, direct decimation loses 7.197 and 6.994 dB of median normalized correlation power for PSS and SSS and passes 0 of 84 fixed-coordinate gates. Filtered templates at 3 bits per I/Q component lose 0.162 and 0.219 dB and pass 84 of 84.
##### Validation
*  python -m unittest discover -s tests passed 536 tests. Two isolated runs agree at SHA-256 01ec379eff8c6845af731b8ced1deeedc4aaf4a7b03c1dcccdb7ce0ca8175e96 with zero canonical mutations. Independently recomputed the fixed gate and medians from all 84 frame-window pairs. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files.
##### Limitations
*  The timing and frequency coordinates are frozen from earlier wideband processing. Frequency windows from one frame are related. Results do not estimate blind-search false alarms, weak-beam sensitivity, or receiver throughput.
#### [0.0.284] - 2026-11-23
##### Purpose
*  Determine whether the nominal Starlink cyclic-prefix lattice is detectable in independent limited-band measurements using longer accumulation.
##### Changes
*  Add E274 with complex lag and cadence controls, reciprocal whole-group training and validation, fixed narrow-line removal, six calibrated synthetic noise repeats per level, and applicable literature and code.
##### Scientific record
*  Both measured wideband projections pass. The independent UCSD native and notched views both fail. On a single measured projection with six independently seeded additive band-limited noises, dual-direction detection passes 6 of 6 at minus 12 and minus 6 dB, and 0 of 6 at minus 18 dB and noise only.
##### Validation
*  python -m unittest discover -s tests passed all 534 tests. Two isolated runs agree at SHA-256 602e07c727b876c940837692de20bedfb19bc1cca4276fd6bab8cd6918c91f67 with zero canonical evidence mutations. Recomputed held-group margins and synthetic pass counts. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files.
##### Limitations
*  The lattice constrains symbol timing and can repeat at several frame phases. The UCSD result is conditional on the 100 ms public clip and clock grid. All injected signals share the same legacy acquisition, and the noise trials do not determine the UCSD in-band SNR.
#### [0.0.283] - 2026-11-23
##### Purpose
*  Test whether the E272 score survives stronger alignment controls and quantify dependence on measured PN15 padding.
##### Changes
*  Add E273 with complete parity-symbol rotations, two receiver branches, conditional and wrong-PN views, pairwise differential controls and a primary-method survey.
##### Scientific record
*  The frozen candidate leads all 561 rotations in both grouped observed soft views, but frame 101 fails on its own and one grouped hard view loses to a shift. Late PN15 replacement changes grouped nominal soft scores from 53.58 and 54.84 percent to 64.99 and 67.21 percent. No new matrix rank or payload is established.
##### Validation
*  python -m unittest discover -s tests passed 532 tests. Two isolated runs agree at SHA-256 99c8531232cae87121de85a9c1f547176addf7908092d3dbe37e03569714de21 with zero canonical mutations. Recomputed group averages and rotation ranks across the four target and twelve control blocks. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files.
##### Limitations
*  All target samples are terminal blocks in one Ku acquisition. Candidate selection and rotation controls use the same archive, so the ranks are descriptive. PN replacement is a reference-assisted diagnostic, and the IQ-derived parity positions retain their receive uncertainty.
#### [0.0.282] - 2026-11-23
##### Purpose
*  Bound three unresolved code families with common receiver paths, explicit alignment models and measured holdouts.
##### Changes
*  Add E272 with 20 input parity families, four alignment rules, hard and full-constellation soft scores, grouped Qin comparisons, three regression tests, and literature and open implementation references.
##### Scientific record
*  All 68 target blocks were scored against 194 nonempty transfer mappings. No MCS 6 or 42 reserved result meets all numeric thresholds. A 256-row MCS 92-to-93 transfer exceeds offsets in both reserved groups and crosses the thresholds in only one hard branch. It remains a candidate.
##### Validation
*  python -m unittest discover -s tests passed 530 tests. Two isolated runs agree at SHA-256 5a9f0a18ac786a1757114eda72ad16417d23d5cac412944b097844322eff04cd with zero canonical mutations. Checked all group counts, 595 page hashes and the single-branch result. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files.
##### Limitations
*  The MCS 93 comparison contains three reserved terminal blocks in two groups of one capture. The sole MCS 42 nonterminal block has one group and MCS 6 nonterminal blocks all belong to earlier calibration groups. The test does not establish a new matrix or independence across receiver branches.
#### [0.0.281] - 2026-11-23
##### Purpose
*  Measure whether existing parity models resolve two equal-width and same-constellation H2 ambiguities on held waveform resources.
##### Changes
*  Add E271 with grouped Qin controls, raw Ku IQ replay, complete-constellation parity moments, same-model alignment controls, variance sensitivity, and a primary-source survey.
##### Scientific record
*  Of 42 Qin CRC-labeled control blocks in 38 groups, 38 select the correct model and four abstain. Neither weak event has consistent model selection across all receiver folds at any of three variance settings. Both ambiguities remain and no new H2 CRC is admitted.
##### Validation
*  python -m unittest discover -s tests passed all 527 unit tests. Two isolated sensitivity runs agree at SHA-256 c9c8dc9e26626d15b7d83b7ce18de526a508c9101fb410a882d8928b0da17fbc with zero canonical evidence mutations. Recomputed per-label counts and confirmed four receiver combinations per variance. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files.
##### Limitations
*  Qin and weak IQ differ in signal quality. Receiver folds and variance branches reuse the raw reception. MCS 81 and 92 use only accepted partial matrices, and row averages are descriptive. The initial receipt-format failure is archived.
#### [0.0.280] - 2026-11-23
##### Purpose
*  Establish full archive reproducibility from existing ranges and measure numeric support for future soft decoding.
##### Changes
*  Add E270 with streaming full-cache checks, per-page SHA-256, paired hard and soft symbol census, two regression tests, and a primary source survey for archive integrity and independent wideband capture.
##### Scientific record
*  The full 5,415,856,507-byte stream matches the Zenodo ZIP64 member length and CRC-32 3e02fb66. The local SHA-256 is 86ca4b20970e79d4ab5b6612262b1dc0a1335f4e6e54bf8b381aedcc6054c77b. All 309,783,180 tested positions in 1,009 frames are finite and nonzero in both arrays.
##### Validation
*  python -m unittest discover -s tests passed 524 tests. Two isolated runs produced two byte-identical artifacts with zero canonical evidence mutations. Re-summed frame counts, verified all 1,292 page ranges and checked artifact hashes against both manifests. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files.
##### Limitations
*  Mirror agreement uses length, CRC-32 and the previously matched prefix. Only the local full stream has a SHA-256. Both arrays are from one Ku capture and numeric support cannot establish decode reliability. modEst cell contents and time-domain PSS are outside this census.
#### [0.0.279] - 2026-11-23
##### Purpose
*  Determine whether H2 wire order constrains otherwise equivalent resource allocations.
##### Changes
*  Add E269 with a three-source CRC census, exact single and paired label-erasure searches, weak-path comparison, three regression tests, and a primary method survey.
##### Scientific record
*  The 20-bit H2 label sequence is strictly increasing in all three archives. The Qin single-label exact-tail trials increase unique answers from 20 to 1424 of 4474 and paired trials from 0 to 878 of 9398. Ordering halves the three weak tail-only path sets. The body-constrained labels and CRC admissions are unchanged.
##### Validation
*  python -m unittest discover -s tests passed all 522 tests. Two isolated runs agree at SHA-256 94b31824cb6fdf0e1a193f9d8418d1493436272d989ad89fcce441119b84ee96 with zero canonical mutations. The per-frame totals, CRC census and weak path counts were rechecked. git diff --cached --check and python tools/verify_project.py --staged passed, including 143 byte-exact evidence files.
##### Limitations
*  Ordering is empirical and conditional on these Ku captures and the 20-bit layout. Qin and the 250 MS/s data overlap. Erasure trials share previously observed tails, and one Qin frame has a measured minus 60 resource residual. There are no new CRC-admitted headers.
#### [0.0.278] - 2026-11-23
##### Purpose
*  Test whether MCS 35 itself supports sparse block parity relations and quantify the sensitivity of the corresponding receive projections.
##### Changes
*  Add E268 with exact bounded enumeration in two quotient dimensions, a matrix-derived measured Code 5 positive control, held-out PN15 projections, two regression tests, and primary literature with pinned reconstruction code.
##### Scientific record
*  Per gain branch, 9456867 and 583749 mixed supports spanning two through four projected coordinates were ranked at 128 and 256 bits. No frozen support passed both gains on 219 held nonterminal blocks. All fourteen known Code 5 four-term projections were recovered. Held 256-bit known-fill soft scores are about 66 percent.
##### Validation
*  519 tests passed. Two final isolated runs produced the same SHA-256 9220a6e79847aaa507eaec25b69fe17a37db86c6af765fec2f60b69a2a9a87bf with zero canonical mutations. Independently verified combinatorial counts, group means, control coordinates, selected PN positions and artifact hashes. Staged integrity and whitespace checks passed.
##### Limitations
*  Results concern the highest-ranked frozen projected supports and do not identify within-block rotations. Both gain branches share samples. PN15 controls cover terminal systematic data. No new parity rank or unknown payload was established.
#### [0.0.277] - 2026-11-23
##### Purpose
*  Quantify whether calibrated soft demapping rescues any of the eighty frozen parity mappings using measured terminal PN15 as a receiver control.
##### Changes
*  Add E267 with grouped PN15 variance calibration, measured projected parities, joint constellation factors, all nonterminal block comparisons, two regression tests, and a primary-literature and pinned-source survey.
##### Scientific record
*  430 nonterminal blocks were scored, with 219 primary holdout and 120 near-duplicate sensitivity blocks. The held 32-bit PN15 soft scores are 85.84 and 85.27 percent versus about 49 percent for shifted PN. The best held fixed-zero transfer soft scores round to 50.49 percent and all eighty candidates fail.
##### Validation
*  517 unit tests passed. Two isolated runs produce byte-identical SHA-256 c40c063a41c3a502f3fffb8d792c9ac57880336dedccf75b9327ec1e5679fb9e with zero canonical mutations. Recomputed 1280 candidate-branch decisions, calibration choices, and group partition counts. Staged integrity and whitespace checks passed.
##### Limitations
*  Both gain branches share one capture. PN15 controls cover selected terminal system positions, not unknown parity truth or all SNR conditions. Conclusions address only the frozen mappings and add no decoded payload or parity rank.
#### [0.0.276] - 2026-11-23
##### Purpose
*  Establish which Ku archives supply distinct received evidence for unresolved formats and verify a reproducible public mirror path.
##### Changes
*  Add E266, four pinned Zenodo ranges, ZIP64 and header-pair verification, a seven-format coverage census, two regression tests, and a primary source survey including Westford and its fixed Digital RF reader.
##### Scientific record
*  Seven reference members and the first 4 MiB of the 5415856507-byte Qin MAT match. The mirror directory lists 27 file members without a time-domain IQ member. Eight 250 MS/s raw frames match Qin headers and timing. All three raw MCS 92 blocks are matched, while two unmatched main-grid frames declare three MCS 57 blocks.
##### Validation
*  515 tests passed. Two isolated reruns with zero canonical mutations produce byte-identical SHA-256 b49a355ece27da9ce0fb2cb5b9617370d0ff7e2d93c86ceb8dbd924e39fe718b. Independently checked range totals, input hashes, frame states and partition arithmetic. The initial run retains a caught null completeness handling failure. Staged integrity and whitespace checks passed.
##### Limitations
*  Only the enumerated ZIP ranges and MAT prefix were compared, and unmatched frames share the same raw recording. Coverage reflects CRC-admitted declarations rather than newly verified payload. Public independent wideband samples from the additional reports were not obtained.
#### [0.0.275] - 2026-11-23
##### Purpose
*  Test whether frozen MCS 92 parity supports survive a symbol-aware scoring rule and small-cohort weighting sensitivity.
##### Changes
*  Add E265 with three normalized variance settings, hard-decision control, two gain branches, four coordinate shifts, whole-group aggregate comparisons, two enumeration tests, and a primary-literature and pinned-source survey.
##### Scientific record
*  The Qin archive yields 3213 nonterminal blocks in 14 groups. Orbit 6 exceeds the best shifted model by 0.41 to 1.38 percentage points on opportunity-weighted main results. Omitting its leading tap reduces the soft score on rows that use the tap. Orbit 7 is also a candidate. The verified partial rank remains 2048.
##### Validation
*  513 tests passed. The two formal runs with five and four workers agree at SHA-256 213e9a1de0ac9e30d9894092ac93a2736474f64eca6021816eb74d2c1fa07d90 with zero canonical mutations. Recomputed 432 cohort comparisons. The preliminary receipt preserves an isolation failure caused by a concurrent edit to the literature index. Staged integrity and whitespace checks passed.
##### Limitations
*  Only Qin Ku frequency-domain data were used. Both gain branches share observations. Three of four extra archive groups have a single nonterminal block. Model variances are assumed, and candidate families are not whole-code outcomes or new decoded payloads.
#### [0.0.274] - 2026-11-23
##### Purpose
*  Classify the local research archive by independently traceable band, sample representation and evidence level.
##### Changes
*  Add E264, CAMRAS byte-range and observation receipts, a streaming sample-quality audit, two isolated run receipts, and a linked band and release provenance survey.
##### Scientific record
*  All 18 bounded upstream byte ranges match nine local recordings. SatNOGS lists eight distinct UHF transmitter entries across the nine recording events. Full-file rail hits are 95.04 percent for observation 9305704 and 89.19 percent for 12890310, with zero endpoint hits in the other seven. The URESAT-1 sidecar matches the author log. The withdrawn 480 MS/s Ku release is identified separately from the replacement.
##### Validation
*  511 unit tests passed. The two isolated runs have identical artifact SHA-256 25aef89b32c28cb9fea97ff53a4c31505ab9e494b42c271415088dd1b693b417 and no canonical mutations. Verified the nine observation-to-transmitter joins, all 18 range matches, and the inventory totals. Staged integrity and whitespace checks passed.
##### Limitations
*  Remote identity covers the probed byte ranges. Scheduled targets and nominal frequencies are metadata. Rail hits quantify digital endpoints only. The URESAT-1 sidecar is an upstream record. No new waveform packet decode or RF acquisition.
#### [0.0.273] - 2026-11-23
##### Purpose
*  Determine how much of H2 can be recovered from measured body geometry and which allocations remain indistinguishable.
##### Changes
*  Add E263 with CRC census, single and paired count erasures, exhaustive weak two-allocation labeling, four tests, two pairs of isolated receipts and primary-source survey.
##### Scientific record
*  A single erased Qin count is uniquely reproduced in 4469 of 4474 cases, versus 6575 of 9398 for two erased counts. Three selected weak events have unique counts from body evidence. Only 19.425854 ms also has a unique pair of labels. Existing CRC8 acceptance is unchanged.
##### Validation
*  511 unit tests passed. Full reruns have byte-identical SHA-256 00be74037a6adc635410a559a5353ab815e9d2c94b9482a6662641f27e039222. The quantity-only receipts independently reproduce the same masked counts. All four isolated runs have zero canonical mutations. Staged integrity and whitespace checks passed.
##### Limitations
*  Frozen data and per-label units constrain the results. The 250 MS/s and Qin datasets overlap. Weak body markers and earlier head evidence come from the same recording. No CRC bytes or new payload bits are read.
#### [0.0.272] - 2026-11-23
##### Purpose
*  Test whether E261 directory candidates can be corroborated without fitting candidate labels or their scored symbols.
##### Changes
*  Add E262 comparing local averaging with a finite-delay channel basis, disjoint prefix replay, two tests, primary sources and measured run receipts.
##### Scientific record
*  The finite-delay method rereads 20 of 45 known directories in both branches versus 16 for local averaging. Neither reaches dual direct acceptance on any of 28 candidates. Of 147 proposed bits, the delay model supports 64 in both branches and strongly opposes 39.
##### Validation
*  507 unit tests passed. Two isolated runs verified 553 pinned source pages and produced byte-identical SHA-256 7b7d1828db3d6d23ea599edf7e141b9705630b6691e3c5b046d6daf81db66980 with no canonical mutations. All 292 wrong-PN branches failed and paired outcomes were recomputed. Staged integrity and whitespace checks passed.
##### Limitations
*  Qin complex soft symbols share the same source samples as earlier archive views. Frozen length fixes the reserved prefix and one-slot gain transfer may fail. No new direct directory is admitted.
#### [0.0.271] - 2026-11-23
##### Purpose
*  Measure which MCS 57 gaps are reachable by the independently recovered directory CRC and distinguish directory inferences from received bits.
##### Changes
*  Add E261 with affine GF(2) CRC solving, 45 masked positive controls, 487 observed allocation scans, target coverage, three tests, and primary references.
##### Scientific record
*  All 45 masked directory controls recover the original bytes. Of 55 CRC-and-grammar-consistent solutions, 28 are new candidates and none has all inferred bits corroborated by the reserved views. No audited directory or validated sparse check covers the eight target erasures. Their constraint rank is zero.
##### Validation
*  505 unit tests passed. Two isolated outputs are byte-identical with SHA-256 179549eb3646fb0f2424451924e0792ae7e83244077da46f286707ccad4a23e7 and zero canonical mutations. Bit-serial CRC replay independently passed for all 45 controls and 55 candidate solutions. Staged integrity and whitespace checks passed.
##### Limitations
*  Received checksum and fixed length are required. Frozen receiver views share the same Qin soft symbols. Directory candidates are conditional affine inferences and are not counted as direct reception. This audit does not establish unknown MCS 57 FEC.
#### [0.0.270] - 2026-11-23
##### Purpose
*  Test the missing low-margin regime from E259 and compare Gaussian and heavy-tail scoring under frozen group holdout.
##### Changes
*  Add E260 with exhaustive label-class controls, whole-group temperature calibration, original-target sensitivity, three tests, source survey and two isolated receipts.
##### Scientific record
*  Four distinct held groups contain one below-target single-frame observation each and both models misclassify all four. The paired holdout has no such low-margin support. The Student t model preserves the cooperative target winner but reproduces both leave-one-frame disagreements. All eight erasures remain open.
##### Validation
*  502 tests passed. Two isolated runs were byte-identical with SHA-256 7b053a02c05ac62a1cfa625f401cb6aa2313af31fd6418105e50eeb5fb049883, verified 761 pinned source pages and had no canonical mutations. Recomputed holdout error counts and target sensitivity. Staged integrity and whitespace checks passed.
##### Limitations
*  Matched controls are known terminal systematic PN15 symbols. Four weak holdout bits do not estimate a population error rate, real paired controls do not cover the weak target, and the original target still has two correlated frames and no known parity truth.
#### [0.0.269] - 2026-11-23
##### Purpose
*  Test the MCS 57 eight-erasure scorer with real matched constellation labels and determine whether the controls cover the target likelihood gap.
##### Changes
*  Add E259 with masked record-boundary qualification, a disjoint PN15 check, fixed single-frame and same-group paired controls, two tests, literature comparison and reproducible receipts.
##### Scientific record
*  Among 90 eligible frames in 49 groups, 48 of 50 single controls and 15 of 15 paired controls recover all eight bits. Both single-frame panels agree with 11 of 15 paired winners. None of the controls reaches the original target gap range. The MCS 57 eight erasures are preserved.
##### Validation
*  499 unit tests passed. Both isolated runs verified 745 pinned source pages and produced byte-identical JSON SHA-256 c4f6b393d2a72272be6e3b6e3dfad1c74758db3ea0c5777dcac66113db36d6ba without canonical mutations. Recomputed cohort geometry, measured error and holdout counts. Staged integrity and whitespace checks passed.
##### Limitations
*  Measured controls are Qin Ku soft symbols after capture processing. All controls have systematic PN15 truth, with no eligible frame from the target archive group and no parity truth. Two-frame controls do not establish independence or a threshold for the weak target.
#### [0.0.268] - 2026-11-23
##### Purpose
*  Test whether frequency-calibrated Ku spectral lines transfer as a three-tooth grid and retain shared differential phase.
##### Changes
*  Add E258 with frozen three-tooth selection, six spacing controls, paired zero offset, differential phase, two tests, measured results and primary references.
##### Scientific record
*  The 43.9453125 kHz grid passes power in 139 of 153 calibrated windows and additionally passes differential phase in 128. All six spacing controls and the paired zero-offset branch pass zero. The successful cohort spans 52 recordings and ten acquisition directories.
##### Validation
*  497 unit tests passed. Two isolated runs had zero canonical mutations and byte-identical output SHA-256 c0f65b38d18f4aef62f118207947f56fab34171fb4d157840884e1e4cb325eec. Recomputed all control and coverage counts and matched both upstream hashes. Staged integrity and whitespace checks passed.
##### Limitations
*  Three trained teeth in a known spacing hypothesis. Differential phase is conditional on power and measured within the same held quarter-second. The result covers correlated Ku recordings and gives neither all tone counts nor absolute transmitter phase.
#### [0.0.267] - 2026-11-23
##### Purpose
*  Test whether four frozen prior hypotheses recover receiver offset estimates lost to single-ridge selection without moving the E256 target.
##### Changes
*  Add E257, three focused selection tests, two isolated runs, source comparison and a Ku capture row in the decoding evidence map.
##### Scientific record
*  Blind prior offset estimates cover 153 of 156 windows. The unchanged held target qualifies in 147 windows across all 52 traces versus 26 in E256. Paired zero compensation passes 22 and reversed slope zero. The 26 earlier wins are retained.
##### Validation
*  495 tests passed. Two isolated outputs are byte-identical with SHA-256 4d84f97173a65153777b6e70df6cc9047100697eea18300c1bedc3feef1a7295 and no canonical mutations. Verified E256 input hash, exact first track replay and matched coverage counts. Staged project verification and whitespace checks passed.
##### Limitations
*  Same StarAngle Ku recordings and fixed target searches. Multiple hypotheses can come from the same physical signal. The cohort has three uncalibrated windows and six calibrated windows that fail scoring. Frequency-path agreement is the measured endpoint.
#### [0.0.266] - 2026-11-23
##### Purpose
*  Remove author candidate frequency and slope from the StarAngle acquisition and receiver offset control path.
##### Changes
*  Add E256 with signed spectrogram tracks, coherent refinement, preceding-second raw calibration, two synthetic tests, measured run receipts and a fixed literature/source comparison.
##### Scientific record
*  All 26 windows with blind offset estimates passed the held calibrated test, spanning 11 recordings and six acquisition directories. Paired zero offset passed three and reversed slope passed zero. All 26 agree with an author candidate read after scoring. The remaining 130 windows lacked calibration, with first prior candidates clustered at 12.48 to 15.28 kHz baseband.
##### Validation
*  492 unit tests passed. Two isolated executions exited zero with no canonical mutations. Stripping post-score label fields from the reference-enabled result produces the raw-only JSON exactly after normalizing the line ending. Raw-only SHA-256 8285f4eee718b03482fe7e10f54bd3d15e0583134f1c25ec1846c6c6591d87bf. Staged integrity and whitespace checks passed.
##### Limitations
*  Ku only. Prior calibration is conditional on the first predicted track and fails in 130 of 156 windows. The author match uses the same recordings, windows are correlated and shifted controls do not estimate a population false alarm rate.
#### [0.0.265] - 2026-11-23
##### Purpose
*  Test whether relative downconverter offsets explain the StarAngle same-bin mismatch and whether offset estimates transfer to a disjoint target window.
##### Changes
*  Add E255 calibrated replay, three focused tests, source audit, run receipts, and an E254 qualification.
##### Scientific record
*  In 142 matched windows, previous-second IQ calibration passed 133, current-author correction 131, previous-author correction 128, reversed correction 10, and zero correction 6. Every acquisition directory improved. Correcting the E253 training frequency difference with same-second author offsets gives a 2.65 Hz median absolute residual.
##### Validation
*  490 unit tests passed. Verified exact E254 zero-compensation replay for 152 windows and checked matched groups. Two isolated passes had zero canonical mutations and byte-identical result SHA-256 579ace453b43227472c6558843861d4def1b42580b786b13c7b732c6857e42e2. The first receipt records a concurrent literature-index edit. Staged integrity and whitespace checks passed.
##### Limitations
*  Ku only. The previous-second raw calibration uses an author slope, and target acquisition uses candidate frequencies and slopes conditioned on the same captures. Same-second offsets are reference-assisted. Windows share recording conditions. This verifies frequency transfer within fixed subbands.
#### [0.0.264] - 2026-11-23
##### Purpose
*  Compare raw-IQ chirp-rate estimators under a common candidate-frequency prior and require the same held frequency on both antennas.
##### Changes
*  Add E254, two estimator tests, two isolated runs, a survey of chirp algorithms and a clarification of E253 scoring.
##### Scientific record
*  Across 152 windows the shared-bin results were 7 coherent, 3 delayed product, 7 author slope and 0 zero slope. Three windows passed both raw-IQ estimators. The E253 per-receiver selection differed by a median of 903.65 Hz across its 58 reported windows.
##### Validation
*  487 unit tests passed. Both isolated runs exited 0 and had zero canonical mutations. Result JSON SHA-256 matched d7b5e3ffa726bfda872bf40aa4b470212ecf8faf928c80b9f38d1d68409588ad. Recomputed shared-bin, offset-control and E253 paired summaries. Staged project verification and whitespace check passed.
##### Limitations
*  Candidate frequency still comes from the same trace. Several shifted controls pass, so this does not estimate a blind false-alarm rate. Campaigns and estimator arms share capture context. The scope is Ku tone tracking.
#### [0.0.263] - 2026-11-23
##### Purpose
*  Test whether correcting the author-estimated slope improves temporal prediction of a Ku beacon tone across two receivers.
##### Changes
*  Add E253 with fixed windows, signed-slope controls, two unit tests, source revisions, and two measured run receipts. Update the Ku research index.
##### Scientific record
*  Among 152 evaluable windows, 58 passed the two-receiver held-time criteria with the author slope, versus zero with either zero or reversed slope. The 58 windows span 27 recordings and eight acquisition directories.
##### Validation
*  485 unit tests passed. Two isolated results are byte-identical with SHA-256 6126f795cfbc76313b1c7d915c6001e4ee0ecc465efbb15e9c01701758733a82, both with exit code 0 and an empty canonical mutation list. Staged verification and whitespace checks passed.
##### Limitations
*  The candidate frequency and slope are conditioned on author measurements of the same recordings. Windows share capture context. The analysis tests a single Ku tone per window; frame and payload interpretation remain outside this measurement.
#### [0.0.262] - 2026-11-23
##### Purpose
*  Assess independent Ku recordings and account for local data without copying archives.
##### Changes
*  Register the 18838-file inventory, original sources and E252 two-antenna checks.
##### Scientific record
*  One of 156 windows passed the 43.945 kHz power criterion. Its adjacent windows did not jointly confirm power and phase.
##### Validation
*  483 tests passed and the final two runs matched SHA-256 2c7c814a0b258fa70dd7e1947f2eec747c6ff13e3ee5e130b0b019943c299eba.
##### Limitations
*  The detected window is a local Ku waveform observation. No emitter attribution or payload recovery.
#### [0.0.261] - 2026-11-23
##### Purpose
*  Compare a published class of ordered-statistics methods with the paired Qin receiver and pin external algorithms for the other research branches.
##### Changes
*  Add E251, four solver tests, measured paired receipts, a multi-direction literature survey, and current coverage summaries.
##### Scientific record
*  Solve 150 previously nonconvergent branches algebraically across 55 scorable targets. All 55 disagree across masked branches and no new full word passes. All 14 positive controls reproduce archived bytes.
##### Validation
*  480 tests passed. Both final runs returned byte-identical JSON SHA-256 b5afcb450e167a1fd5d5f46bad1a496dc5233f19798d8a46087330898c47742d and no canonical mutations. Staged integrity and whitespace checks passed.
##### Limitations
*  Bounded zero-order method on the selected known-code targets. This experiment does not establish parity constraints for MCS 57 or characterize all higher-order candidate searches.
#### [0.0.260] - 2026-11-23
##### Purpose
*  Test the conditional likelihood template and quantify the actual two-frame ambiguity without changing observed masks.
##### Changes
*  Add E250, six focused unit tests, pinned JSON and NPZ receipts, per-frame sensitivity checks and 50 separately labelled simulated erasure trials.
##### Scientific record
*  Both measured frames together yield a 0.056969 nat gap. Each single-frame rerun selects a different pattern. No complete nonterminal word is admitted and direct masks remain separate from inference.
##### Validation
*  All 476 unit tests passed. The two final runs reproduced JSON SHA-256 46b13da9c3fccab48bfdfd373171c134372807a13048e137ce58edd2a3dec97b and NPZ SHA-256 3a1d85efb51885915fb8ee2f0ad427647a8c484e01607a118cc4c3ea91c66dd2. The staged project evidence verifier and whitespace check passed.
##### Limitations
*  Two frames share the same archive group. Synthetic controls share the target geometry. No measured matching eight-position truth set covering parity was established, so no admission threshold is inferred.
#### [0.0.259] - 2026-11-23
##### Purpose
*  Cite the journal of record consistently with DOI metadata.
##### Changes
*  Replace the journal name with npj Wireless Technology in the stage II manuscripts and Chinese interim manuscript, regenerate three PDFs and point the reproducibility index to the corrected release.
##### Scientific record
*  DOI 10.1038/s44459-026-00075-6 identifies volume 2, article 69. Measurements and equations retain their reviewed values.
##### Validation
*  Verified DOI metadata, 470 unit tests and the three-paper package with vector equations and 40 source hashes. Staged project integrity checked.
##### Limitations
*  The original signed English interim PDF is retained as published.
#### [0.0.258] - 2026-11-23
##### Purpose
*  Deliver submission-ready manuscripts with legible mathematics, scientific wording and a complete Chinese interim edition.
##### Changes
*  Replace internal identifiers with scientific labels, remove local references from the papers, typeset 21 numbered formulas as vectors across three PDFs, and add the full Chinese interim manuscript.
##### Scientific record
*  Retain the stage II quantitative results, figures and data pins. Translate the signed interim study with eight figures, five tables and 13 public references.
##### Validation
*  470 unit tests passed. Verified 40 source hashes, exact prior interim PDF, all 21 PDF equations, three PDF layouts and public-only links. Staged project verifier checked.
##### Limitations
*  Figure labels share conventional English technical wording. This editorial release leaves the numeric evidence at the published study scope.
#### [0.0.257] - 2026-11-23
##### Purpose
*  Recover unresolved Qin systematic bytes with an independently observed suffix.
##### Changes
*  Add E249, a cross-source literature record, three measured receipts and an updated decoding map.
##### Scientific record
*  The complete 174-target cohort yields 26 new high-address cores, 22 closed systematic allocations and 23 readable outer records. Six of eight controls exactly recover archived bytes.
##### Validation
*  470 unit tests passed. Two corrected runs produced byte-identical JSON with SHA-256 2aaffa6d6f9e11eb7214ed2a13c11e88538a2f2928f619f81a41823645e41ea9. Staged project integrity checked.
##### Limitations
*  The first prototype omitted the boundary detector guard and is kept as a negative control. Unknown low parity and unverified application semantics remain.
#### [0.0.256] - 2026-11-23
##### Purpose
*  Publish the second research stage and recruit collaborators using matching Chinese and English signed articles.
##### Changes
*  Add editable manuscripts, 11-page PDFs, nine vector figure pairs, eight tables per edition, equations, algorithms, measured JSON vectors, and check scripts.
##### Scientific record
*  Report 41169 of 43040 full word acceptances, 2184 of 2792 partial cores, eight new MCS 57 CRC directories, and all 98 low-address projection outcomes while carrying forward existing Code 5 evidence.
##### Validation
*  467 unit tests passed, both PDFs and nine vector pairs checked, 40 stage II and 27 interim source hashes matched, and six CRC-8, eight CRC-24 and eight shortened parity vectors verified with mutation controls.
##### Limitations
*  The paper package reproduces charts and selected algebraic checks. Full IQ replay requires the original inputs and run archive. Application payload semantics and low-address parity remain unresolved.
#### [0.0.255] - 2026-11-23
##### Purpose
*  Distinguish structural missing projections, rank deficiency and inconsistent low-address equations under the verified 512-bit alignment.
##### Changes
*  Add E248 masked windows, right-shortened models, separate per-format and pooled fits, and two archived experimental runs.
##### Scientific record
*  All 28 known high controls pass. The 98 low-address tests include 70 without complete observations, 17 rank deficient and 11 inconsistent. The 32 and 64 pooled projections reach rank 737 and 1473 but contain contradictory calibration equations.
##### Validation
*  Two runs produced identical JSON SHA-256 e3f60704cc1654ede59dc989abf6ec247fdb95bc2ee8e0d9ff96f493bc957357. All 467 unit tests passed, including tests for proper right alignment and masking partial windows.
##### Limitations
*  This establishes no complete low-address code. The test applies to the recorded masks, coordinates and fold family.
#### [0.0.254] - 2026-11-23
##### Purpose
*  Extend the verified high-address code cores to failures in the four Qin partial formats and evaluate observable low-parity projections.
##### Changes
*  Add E247 Code 5 calibration, disjoint system and high-parity holdouts, independent shortened re-encoding, per-word observation planes and low-address GF(2) fold receipts.
##### Scientific record
*  Add 536 verified partial cores, 177 newly closed systematic allocations and 240 complete outer records. Low parity is fully erased during decoding. No one of 80 low-address fold fits has full calibration rank.
##### Validation
*  Both runs agree byte for byte. JSON SHA-256 173b9e9c1b20f4014018dd30cd8d3619d7a02222496bd9d94500f759dc1b139f and NPZ SHA-256 781bbfbce83b0775da74e980a2b4db942a476f62dabbd2b0a596d1d08ebce17f. All eight controls agree in both arms. Independently verified high parity, raw record slices, CRC and the 27 signed report source hashes. python -m unittest discover -s tests -q passed 465 tests and python tools/verify_project.py --staged passed.
##### Limitations
*  The 256-bit folding hypothesis also fails on the known high parity half-block. An independent correctly aligned 512-bit aggregate check passes for three known cores. The 608 unaccepted words and full low-address code remain unresolved.
#### [0.0.253] - 2026-11-23
##### Purpose
*  Use calibrated two-frame and three-frame observations to test formerly erased MCS 57 coordinates against the target waveform.
##### Changes
*  Add E246 full nonterminal pair search, bidirectional held-symbol checks, weighted constellation likelihoods, and separate donor and native agreement masks.
##### Scientific record
*  All 181 qualifying pairs pass both directions, covering 286 target words and adding 219 waveform-confirmed repeat coordinates. 1,145 donor-supported erasures have corroborating native soft observations and 53 have opposed native observations. The closest word still lacks eight bits.
##### Validation
*  Two wrapped runs agree byte for byte with SHA-256 7f8e6bdb1c554bfe1839b48c9b34371c935b17c5b1c35239d44ea66edd304895. Re-read pinned waveforms and checked masks, native signs, timing, header identity and all 27 signed report inputs. python -m unittest discover -s tests -q passed all 462 tests and python tools/verify_project.py --staged passed.
##### Limitations
*  All qualified pairs share their own archive group and matching Code 5 frame counter and UTC. The repeat mechanism and complete MCS 57 channel code remain unresolved. The new evidence does not replace any earlier bits.
#### [0.0.252] - 2026-11-23
##### Purpose
*  Use the validated Code 5 residual gain estimate to improve MCS 57 measurement and test sparse parity without treating erased bits as known.
##### Changes
*  Add E245 with three receive views, full packed observations, CRC24 and partial outer record evidence, whole-group masked parity search, and primary method references.
##### Scientific record
*  Replay 487 allocations and 14,330 words. Add eight CRC24 directory coordinates and 24 partial outer records. The joint view makes 612 rather than 651 errors on 237,930 shared known PN15 bits. A total of 285 low-weight candidates are each nominated once; no full code is verified.
##### Validation
*  The two runs produced byte-identical JSON and NPZ. SHA-256 values are 3ff0ddb3658d67bd64a24619edb60edc5ba86d2112265612579b6ecf2d62e23a and 760519f109b13ddb34243d502a2f55a2e4bc6708fb2b9192e84a2b48896c78d4. Independently checked measured bit planes, serial CRC24, group isolation, and signed paper integrity. python -m unittest discover -s tests -q passed all 460 tests and python tools/verify_project.py --staged passed.
##### Limitations
*  All views share one capture. The 24 new record coordinates have erasures. The experiment records 528 disagreements on old shared record bits. No complete high-margin nonterminal word becomes available.
#### [0.0.251] - 2026-11-23
##### Purpose
*  Apply measured Code 5 channel estimates to all previously untested gaps and test newly available same-frame QAM references on earlier failures.
##### Changes
*  Add E244 full-backlog routing, paired receivers, per-word and BPSK crossfit receipts, and partitioned raw record evidence. Register public channel-estimation methods and two Starlink tracking studies.
##### Scientific record
*  Verify 775 of 2,473 Code 5 targets and 33 of 80 QAM-reference targets. Close 77 additional allocations, read 184 more complete outer records, and independently verify four additional CRC24 directories. Aggregate four-format coverage is 41,169 of 43,040 words.
##### Validation
*  Two wrapped runs agree byte for byte with SHA-256 5a645f848185892bc007d565b903d5d6e3e21eb151644d530e346fdcdfd9e347. All 11 positive controls reproduce the established bytes in both branches. Independently verified the coordinate sets, donor provenance, holdouts, record slices, CRC24 values, and 27 signed report inputs. python -m unittest discover -s tests -q passed all 457 tests and python tools/verify_project.py --staged passed.
##### Limitations
*  Same-capture reference transfer with fixed FEC models. There are 1,871 unresolved words in the four modeled formats, and other formats and application semantics remain separate. The 126 failed targets with no new reference retain their previous results.
#### [0.0.250] - 2026-11-23
##### Purpose
*  Use directly observed Code 5 symbols as channel references in frames lacking verified high-order words.
##### Changes
*  Add E243 using archived observation masks, mutually predicted BPSK donor waveforms, a four-receiver gain and variance comparison, complete target receipts, and primary-source references.
##### Scientific record
*  Verify 141 of 347 previously unresolved words, including 133 with gain correction alone and eight additional with combined gain and variance. Read three new CRC24 directories and seven complete outer records. Cumulative four-format coverage is 40,361 of 43,040 words and 371 CRC24 directories.
##### Validation
*  Both wrapped runs agree byte for byte with SHA-256 649631b2008e42b2ed9d0dbc3acb6d58da10efb5b5d044e9a01803b7a6d1cc85. All eight combined-receiver controls match. Independently checked donor masks, holdout coordinates, raw record slices and serial CRC24, and all 27 signed report input hashes. python -m unittest discover -s tests -q passed 455 tests and python tools/verify_project.py --staged passed.
##### Limitations
*  Same capture and frozen channel codes. The cohort covers 10 target frames. There are 206 unresolved target words, and no new complete allocation. No changed claims for H1, H2, Code 5, or application semantics.
#### [0.0.249] - 2026-11-23
##### Purpose
*  Recover words from entire undecoded allocations by transferring measured channel information from other MCS allocations in the same frame.
##### Changes
*  Add E242 paired receivers, measured cross-MCS donor provenance and per-word receipts, record-level closure evidence, and public method references.
##### Scientific record
*  Fully verify 500 of 1,709 target words in 260 allocations. All selected donors have a different constellation for 351 verified targets. Another 70 allocations close and 137 full outer records become readable. Cumulative coverage is 40,220 of 43,040 words, 2,284 of 2,635 allocations closed, and 368 verified CRC24 directories.
##### Validation
*  Both wrapped runs agree byte for byte with SHA-256 507fefc57a9d169e128e5b03e726b8d26428a6d0e469d6c13180c2e6642f48d6. All eight cross-MCS controls match historical bytes. Independently verified the coordinate sets, disjoint holdouts, record slices, applicable CRC24 values, and signed report inputs. python -m unittest discover -s tests -q passed all 453 tests and python tools/verify_project.py --staged passed.
##### Limitations
*  Same-capture transfers with frozen code and constellation models. The gain and variance changes were bundled. There are 1,209 unsuccessful targets and 2,820 total unaccepted words in four formats. Header and Code 5 results retain their original evidence.
#### [0.0.248] - 2026-11-23
##### Purpose
*  Fill interior gaps in allocations whose verified terminal words are already available.
##### Changes
*  Add E241 with a paired flat receiver and a per-carrier estimate from re-encoded words in the same allocation, record every attempt, and register the public estimation references.
##### Scientific record
*  222 of 298 gaps verified, 219 only with neighboring words. Another 20 allocations close and 51 outer records are now readable. Four-format coverage is 39,720 of 43,040 words, 2,214 of 2,635 closed allocations and 368 CRC24 directories.
##### Validation
*  Two official runs produced identical JSON with SHA-256 b7a4a64464c576f7297e9bf87b27d6524d469520f8124b7cfaa4694300907b47. Eight controls passed both receivers. Rechecked coordinates, masks, byte slices, available CRC24s, and all 27 signed report input hashes. Passed all 451 unit tests and the staged project verifier.
##### Limitations
*  Both receivers use the same capture and frozen FEC. Gain and residual variance change together. 76 target words remained unresolved. H1, H2, Code 5 and application semantics have no new claims.
#### [0.0.247] - 2026-11-23
##### Purpose
*  Recover unresolved last words in four complete Qin code models using directly measured padding while retaining blinded waveform tests.
##### Changes
*  Add E240 independent padding detection, two disjoint holdouts, cross-32 control calibration, and immutable word and record overlays.
##### Scientific record
*  Of 408 previously unresolved terminals, 83 new verified words close 48 allocations and complete 69 outer records totaling 25119 bytes. Cumulative coverage is 39498 of 43040 words.
##### Validation
*  All 448 tests passed. Both final receiver variants repeat byte for byte. Independently checked 43040 archived coordinates, mask separation, decoded record intervals and applicable CRC24. Signed report and supplemental hashes match.
##### Limitations
*  The cross-32 margin was selected using four known controls from the same capture, and two controls remained inadmissible. The first two cross-32 runs halted on an empty historical entry treated as a conflict. The corrected guard compares actual archived bytes. Application semantics remain open.
#### [0.0.246] - 2026-11-23
##### Purpose
*  Test whether the legacy MCS 68 signal uses a direct half-length version of a known code or a recurring low-weight terminal parity relation.
##### Changes
*  Add E239 raw-symbol demapping, three half-length projections, controlled whole-frame conditional search, ranks, and positive witnesses.
##### Scientific record
*  All 24 projections failed. The MCS 68 held zero syndrome rate reached 53.31 percent and folded MCS 66 direct controls reached 72.89 to 74.27 percent. Five one-off sparse nominations did not repeat. The constructed control passed 244 of 244 reserved rotations.
##### Validation
*  All 448 tests passed. Final JSON reruns match byte for byte. Independent elimination reproduced three ranks of 2048. Source and signed report hashes were checked.
##### Limitations
*  Seven words in four frames from one capture restrict coverage. The initial transfer gate was reduced to the prior E172 threshold after measuring the direct positive control. Tested supports and coordinate maps do not exhaust possible encoders.
#### [0.0.245] - 2026-11-23
##### Purpose
*  Determine readable record structure in all legacy MCS 68 allocations using the unmodified 480 MS/s samples.
##### Changes
*  Add E238 two-demapper raw replay, separate PN15 endpoint measurement, strong observation masks, and the legacy and Qin child-field comparison.
##### Scientific record
*  Four type 90 outer records of lengths 68, 1838, 897 and 508 bytes and six child spans close exactly to measured padding. There are 26406 strong observations of 26488 record bits and 82 erasures. The child motif matches five legacy cases and none of 39 Qin controls.
##### Validation
*  All 448 unit tests passed. Both pairs of runs produced identical JSON. Recomputed packed child lengths, exact endpoints and masks separately. The signed PDF and 20 supplement hashes match.
##### Limitations
*  Two demappers share a capture and equalization front end. Two outer headers require agreeing finite low-margin decisions with independent endpoint support. Channel coding, complete body integrity and child-field semantics remain open.
#### [0.0.244] - 2026-11-23
##### Purpose
*  Use the second 21CMA voltage event to test the GPS epoch and state read from the first CRC-validated VHF packet.
##### Changes
*  Add E237 paired-chirp measurements, rotating state propagation, counterfactual epoch and velocity checks, and a survey of public sweep data and receiver source.
##### Scientific record
*  Two voltage replays measured -3523.92 and -3523.89 Hz. The GPS and ECEF model predicts -3525.00 Hz. The alternative Unix epoch gives about 636 Hz residual.
##### Validation
*  All 448 unit tests passed. The final runs match byte for byte. Synthetic chirps verify the timing sign and group gate. An independent rotating-equations integration reproduces the nominal range and Doppler. The signed PDF and all 20 supplemental hashes match.
##### Limitations
*  The initial gate rejected the weaker event and the repeat gate was revised on the same pair. The outcome does not independently calibrate oscillators, receiver timing or propagation and only constrains the Unix time interpretation in this packet.
#### [0.0.243] - 2026-11-23
##### Purpose
*  Determine which weak H2 CRC candidates survive independent ranking of the reserved coded resources.
##### Changes
*  Add E236 with unweighted, complex Gaussian, and Student t CRC ranking plus a complementary partition based on the convolutional distance spectrum.
##### Scientific record
*  Five offset-grid events were replayed. At 19.425854 ms the full CRC region selected EC in all 24 comparisons and in none of 216 incorrect-coordinate comparisons. No event passed the complementary-half gate.
##### Validation
*  All 448 unit tests passed. Both replay variants produced byte-identical reruns. Verified all 256 synthetic tail patterns, the disjoint coordinates, independently recomputed CRC values, and hashes of the signed PDF and 20 supplements.
##### Limitations
*  All comparisons reuse a single 250 MS/s capture with frozen information words. Three previously accepted controls also failed the stricter half gate. The validated H1 and H2 totals remain 37 and 26 of 51.
#### [0.0.242] - 2026-11-23
##### Purpose
*  Test near-repeat observations as a source of candidates for missing MCS 57 bits.
##### Changes
*  Add the E235 whole-symbol holdout, direct-bit donor replay, 16QAM waveform replay, and separate candidate masks with run manifests.
##### Scientific record
*  Among 13,843 screened nonterminal words, one Qin archive group yielded 69 waveform-supported targets with 3,745 candidates. The paired holdout differed at 34 of 129,664 visible decisions and its permuted counterpart differed at 64,437.
##### Validation
*  python -m unittest discover -s tests -q passed all 448 tests. Both replay outputs matched their reruns byte for byte. Checked the hashes of 20 complex-sample pages, the target and donor masks, exact candidate overlap, and the signed report supplements.
##### Limitations
*  Candidate values are conditional on three frames from the same archive group. Every target still has erased positions. A complete MCS 57 code, payload meaning, and independent capture replication remain unverified.
#### [0.0.241] - 2026-11-23
##### Purpose
*  从完整 Qin 档案恢复 MCS 57 的新目录和外层记录，封存可继续研究信道码的原判掩码。
##### Changes
*  新增 E234 三路判决前解调、目录补读、纠错码覆盖审计及冻结观测 NPZ。登记最大对数文献与公开软星座源码。
##### Scientific record
*  全档案复放 487 项分配、14,330 个码字。35 个实收目录通过 CRC24，33 个为新增。64 条记录链闭合，72 个记录中 30 个为新增坐标。
##### Validation
*  对主跑、补读和最终独立复核分别复跑，四份结果文件逐字节一致。核对 487 项坐标、1,125 个数据页、35 个目录和 72 个记录位掩码。448 项测试通过，署名报告及 20 个附件哈希吻合。
##### Limitations
*  强裕量下没有完整可见的非末字，样本秩记为 null。CRC24 覆盖目录，完整信道码和正文独立完整性未验收。
#### [0.0.240] - 2026-11-23
##### Purpose
*  从判决前实收符号补齐 MCS 6、35、42、93 的目录、外层记录与掩码覆盖。
##### Changes
*  新增 E233 的全坐标双软判、CRC24 目录和位掩码正文 JSON，并用按位移位寄存器独立验证。登记公开 CRC 论文和源码。
##### Scientific record
*  复放 119 项分配共 577 个码字窗，新增 MCS 35 的 13 个直接 CRC24 坐标和两档共 19 个记录坐标。对重复目录、正文缺位和冲突逐项记录。
##### Validation
*  两个主跑和两个复核各自产物逐字节一致。核对 119 个坐标、401 个固定数据页、35 个 CRC24 与紧凑布局、61 个记录掩码。448 项测试通过，署名报告及 20 个附件哈希吻合。
##### Limitations
*  CRC24 有效范围限于目录。四档完整信道码和正文独立完整性仍未验收，MCS 42 和 93 无新增记录坐标。
#### [0.0.239] - 2026-11-23
##### Purpose
*  判断 E167 的第 6 组校验是否在两套接收估计和整组留出上可重复。
##### Changes
*  新增 E232 的双接收循环互相关、1,025 项校准排名和五路共同掩码留出评分。登记软综合论文与实数 FFT 源码。
##### Scientific record
*  重放 14 个档案组的 3,213 个非末字。全组及两个半组均重选偏移 248。两套留出的逐时隙校正全组零综合为 56.25% 和 63.13%，固定头部增益未通过。
##### Validation
*  两次运行返回零且逐组输出逐字节一致。显式索引复算 FFT，独立核对 216 个数据页、留出门槛、条件秩、署名报告及 20 份补充哈希。448 项测试通过。
##### Limitations
*  对照验证通过，但两个行半组均未达到联合验收条件。已验秩仍为 2,048。第 6 组对增益模型敏感，完整码仍缺 1,280 个独立约束。
#### [0.0.238] - 2026-11-23
##### Purpose
*  将冻结的 MCS 92 局部校验扩展到全档案实测坐标，并从接收波形复验外层记录头。
##### Changes
*  新增 E231 双解调复算、九组原位及错位校验、整符号擦除验证和标准记录 JSON。更新证据图谱与归一化最小和源码登记。
##### Scientific record
*  核验 246 项分配和 3,459 个码字窗口。138 项单字分配中 19 项长度通过，12 项是新长度坐标，14 项有支持的头部字节。公开第 351 和 450 帧的五处头位改动获双路遮蔽复验。
##### Validation
*  同一最终流程在 7 和 6 个工作进程下输出两个逐字节一致的 JSON。核对 604 个数据页、全部 H2 坐标、记录头与 PN15 边界，以及 3 个历史原 IQ 正对照。448 项测试通过，署名报告与 20 份补充文件哈希吻合。
##### Limitations
*  既有五组部分校验复现，四个候选组未增加已验约束。完整码还缺 1,280 个独立约束，119 个单字分配未验收长度，记录内容和完整性未验收。
#### [0.0.237] - 2026-11-23
##### Purpose
*  以全部实测帧尾为边界，扩大 MCS 71、75、78、81 的系统区恢复并检验未解低地址校验。
##### Changes
*  新增 E230 的全坐标软判、逐字 JSON、位与掩码 NPZ 及整组留出评分，更新解码证据总表和公开论文源码登记。
##### Scientific record
*  2,792 个坐标中 1,648 字通过共享校验，1,526 为新坐标，122 个历史结果逐字相同。586 项系统布局闭合，一处 MCS 75 目录 CRC24 为 1cdef6。绑定跨组重复后 480 项模板均未过。
##### Validation
*  主实验和最终整组检验各运行两次，返回值均为零，各自产物逐字节相同。复算 1,648 个码字的校验综合及目录 CRC24。448 项单元测试通过，署名 PDF 与 20 份补充材料哈希吻合。保留首次复跑的文献登记隔离告警及最初未绑定重复组的候选评分。
##### Limitations
*  四档低地址奇偶位和 1,144 个未验坐标仍未恢复，目录校验只覆盖 12 字节，后续长记录仍有擦除。
#### [0.0.236] - 2026-11-23
##### Purpose
*  Resolve the last thirteen Qin frame endpoints and decode their supported word coordinates from archive measurements.
##### Changes
*  Add two complementary short-window template fits, phase-only cross-checks, fixed shuffled controls, and a cumulative coordinate and CRC audit.
##### Scientific record
*  The complex branch confirmed eleven frames and validated 500 of 536 words. Phase-only checks confirmed two additional frames and validated all 57 words. All 1009 frames now match measured H2 allocation ends. The four known complete codes total 39415 validated of 43040 attempted words.
##### Validation
*  Both branches repeated byte-for-byte with 900 negative control trials rejected. Verified range fingerprints, independently recomputed the whole coordinate union and CRC directories, preserved 20 interim hashes, and ran 448 passing tests.
##### Limitations
*  Control windows are truncated measured long tails and both branches use the same archive. One raw short-window control did not pass and 3625 attempted codewords, other models, and record content remain unresolved.
#### [0.0.235] - 2026-11-23
##### Purpose
*  Complete the sweep of all Qin coordinate windows supported by an independently measured frame end and the four frozen complete codes.
##### Changes
*  Add a pinned full archive range receipt, remaining and mixed-descriptor allocation replays, a soft-tail recheck, and independent cross-stage coverage and CRC verification.
##### Scientific record
*  Downloaded 588 fixed public ranges and matched 586 prior hashes. Added 23925 verified words in three disjoint cohorts, including four additional soft-measured frame ends. The union is 38858 verified of 42447 measured-end coordinates in 955 frames, with 2109 closed allocations and 365 CRC24 directories.
##### Validation
*  Byte-identical primary and confirmation JSON for all three decoder cohorts and full-cache provenance, independent coverage-set and acceptance audit, full file SHA-256 86ca4b20970e79d4ab5b6612262b1dc0a1335f4e6e54bf8b381aedcc6054c77b, four measured controls per replay, 20 preserved interim hashes and 448 passing tests.
##### Limitations
*  Preserved aborted gain-fit runs. Revalidated one masked-only gain failure with two disjoint masks and preserved the unmasked gain failure as unresolved. Thirteen frame ends and 3589 attempted words remain unresolved, alongside other coding models and content semantics.
#### [0.0.234] - 2026-11-23
##### Purpose
*  Expand measured whole-codeword coverage beyond the E195 cache cohort, and compare a registered raw-IQ overlap.
##### Changes
*  Add cache availability inventory, grouped receiver replay for MCS 66, 70, 85 and 88, a raw-overlap crosscheck, and byte and allocation receipts.
##### Scientific record
*  In 162 archived frames, 9418 of 11408 codewords pass, including 5159 of 6326 holdout coordinates. Verified 309 closed allocations, 123 CRC24 directories and 1240 complete outer records. On 276 common accepted words, 427136 bytes agree with the pre-existing 250 MS/s raw path.
##### Validation
*  Two replays with 7 and 6 workers produce JSON SHA-256 bc6abaec516fdfed12e281d2f899810d703ea8763b3e0830cc4df2d641b51c60. Verified all 11408 coordinates and acceptance receipts, 226 source page hashes, 123 CRC24 checks, 377 raw comparisons, four measured controls, 20 protected supplement hashes and 448 tests.
##### Limitations
*  The raw overlap is one acquisition observed through two processing paths. Keep 1990 expanded failures and the 19367 additional eligible words lacking complete local ranges. Other channel models and application content remain unresolved.
#### [0.0.233] - 2026-11-23
##### Purpose
*  Distinguish original inner-header bit decisions from E225 lookup predictions using targeted predecision symbols.
##### Changes
*  Add pinned selective HDF5 replay, two disjoint carrier fits, joint constellation lane scores, and archived original and alternative header receipts.
##### Scientific record
*  Read 5536 complex symbols in 27 frames. For 32 target conflicts, three MCS 57 positions favored the lookup and three favored the original. The other 26 remain unresolved. Two measured positive controls passed and all three original-favored cases reproduced all 160 observed header bits in both fits.
##### Validation
*  Two formal runs reproduced JSON SHA-256 5aee9f85530c98a65e65ce037147151643c58b5a33038baea6905d241ce1d264. Verified 118 pinned pages, 34 coordinates, disjoint fitting and scoring, 331 full-array comparison samples, 20 interim supplement hashes and 448 unit tests.
##### Limitations
*  Both fits act on the same Qin capture. These are conditional likelihood comparisons without full MCS 57 or MCS 92 codeword verification. The first sequential metadata run was stopped after identifying excess range reads and its receipt was retained.
#### [0.0.232] - 2026-11-23
##### Purpose
*  Explain two observed child-header fields and test whether their correspondence is sufficient for ordering B8 child records.
##### Changes
*  Add E225 field readout, whole-group dictionary validation, alternate receive path and MCS comparisons, and same-record modulo counter receipts.
##### Scientific record
*  Read 44 distinct one-to-one pairs in 7844 channel-validated headers. Calibration lookup matched 3846 Qin whole-group holdout and 460 wideband reference headers in both directions. Preserved 32 conflicts in partial observations and 370 reverse counts when the prefix differed in Qin holdout.
##### Validation
*  Reproduced JSON SHA-256 43d34a7057364f45f5493b6e1c62a5094995272de049bc9a9a3574361c294bdb in two runs. Independently verified 8053 receipts, 18092 shifted-key controls, 6272 counter edges, 20 interim supplement hashes and 448 unit tests.
##### Limitations
*  Offsets were nominated by exploratory inspection. Matching labels are empirical within the tested cohorts, Qin and the 250 MS/s reference overlap in source, and no new recovery or semantic interpretation is claimed for partial bytes.
#### [0.0.231] - 2026-11-23
##### Purpose
*  Verify pending Qin words with two disjoint measured waveform holdouts and separate channel-fit perturbations from erasure effects.
##### Changes
*  Add E224 measured replay, fixed masks, a diagnostic full-fit branch outside byte acceptance, and append-only word and allocation receipts.
##### Scientific record
*  Of 94 prior unresolved targets, one MCS 88 word passed both independent-coordinate replays. Its 1600 bytes close one B8 record with three nested extents. Ten measured controls passed, four targets passed only one mask, and original fixed-gain diagnostics changed only one target outcome.
##### Validation
*  Both runs exited zero and produced identical JSON SHA-256 b09eac2a1ee34a2bcedb18f54ac3201a5aaccfd0a99394c5fac58ed987555adb. Verified 104 receipts, 214 pinned pages, mask ranks, no hidden-symbol impact on decoder priors across five cases, the byte layout, 20 interim supplement hashes and 448 unit tests.
##### Limitations
*  The recovered word is from an E195 calibration group. All 44 prior holdout targets remain unresolved. The same Qin archive supplies both replays. B8 content semantics and the remaining 388 attempted E195 codewords are unresolved.
#### [0.0.230] - 2026-11-23
##### Purpose
*  Test masked-only recovery of E195 Qin words that passed full-observation channel checks while remaining unverified.
##### Changes
*  Add E223 replay, deterministic GF(2) erasure completion and experiment records with frozen waveform and allocation comparisons.
##### Scientific record
*  Reuse 125 hash-verified measured Qin pages, the E195 64-symbol masks and original whole-group assignments. No recovery for 42 target words at four checkpoints and up to 1280 added coordinates. Three measured positive controls reproduced their archived bytes, including a unique GF(2) completion at one checkpoint.
##### Validation
*  Both full runs exited zero with identical JSON SHA-256 a652b2f97b57a5a7cdfae98367f1faca0d5f0de421ebb3bc3f80ace5c6bf3037. Verified E195 coordinates and word controls, 900 exhaustively enumerated GF(2) fixtures, 20 interim supplements and 448 unit tests.
##### Limitations
*  The selected words share an archive. Full-observation channel decisions are conditional comparisons. The 347 other unresolved E195 words, including 52 with successful unmasked mixture decisions, were outside this test.
#### [0.0.229] - 2026-11-23
##### Purpose
*  Separate QPSK-like truncation, resource shifts, and gain or noise changes in the MCS 57 observations that feed parity recovery.
##### Changes
*  Add E222 per-slot held constellation scores and PN15 comparisons for 417 Qin and seven raw IQ words, two preserved runs, and a report.
##### Scientific record
*  Of 1215 scorable archive slot segments, 1210 support 16QAM, five are unresolved and none support QPSK. Held PN15 errors improve from 324 to 229 out of 26624 versus 226 for archive hard decisions. Group 988 archive versus soft disagreements drop from 9653 to 4417.
##### Validation
*  Both runs exited zero with no canonical mutations and identical JSON SHA-256 ef49feeeeb7b1f1043b839977ed70c5ed0d4628815cb5a538dc557ccf6d8dabb. Verified per-fold scores, allocation controls and PN counts, all 448 unit tests and 20 interim supplement hashes.
##### Limitations
*  The examined predecision symbols cover a subset of the archived words. PN15 is a known reference, so the count of verified unknown coded words does not increase. Raw and archive captures overlap.
#### [0.0.228] - 2026-11-23
##### Purpose
*  Distinguish whether the available Qin hard words can fit one systematic code and test sparse mixed checks independently of terminal PN padding.
##### Changes
*  Add E221 full and systematic rank calculations, bounded signature-based QC search, a constructed control based on measured MCS 66 and two run receipts.
##### Scientific record
*  Combined 13096 fully observed nonterminal words span all 8192 dimensions. A 5376-dimensional common affine model requires at least 2816 inconsistent observed rows. All 5011 tested low-weight nominations were singletons and no MCS 57 parity relation was admitted.
##### Validation
*  Both runs exited zero with identical JSON SHA-256 33ce06b9c97b91440693dc14af30f7bdc6bcf3b918377fd14ff61e68eb924687 and no canonical mutations. Recomputed the ranks separately, checked mask and group membership, verified the constructed 100 percent control, passed 448 unit tests and checked 20 interim supplement hashes.
##### Limitations
*  One archive with correlated groups. The hard-decision bound cannot distinguish detection errors, misalignment or format mixture. The short-check search covers only 128 or 256 bit lifts under its declared sparsity and sampling rules.
#### [0.0.227] - 2026-11-23
##### Purpose
*  Extend the LEO 2.5 MS/s projection from 28 reference headers to the full Qin collection and test simultaneous reception and exact-end ambiguity.
##### Changes
*  Add E220 receiver mask and raw member checks, affine rank projections, real collision witnesses, experiment runs and coverage notes.
##### Scientific record
*  Among 1009 Qin H2 records 175 have visible symbols and 87 have positive descriptor rank. A paired receiver mask reaches rank five with zero unique complete recoveries. Frames 239 and 699 retain unequal decoded allocations after matching physical endpoints and all five visible coded bits.
##### Validation
*  Two runs exited zero with no evidence mutations and identical JSON SHA-256 aeec419b1f76d0e0e79944b0b22a9f68e9da88352e61e7063d3bb4134444de11. Verified 10 distinct IQ member hashes, 1037 projected headers, the real collision with an independent CRC and convolution implementation, 448 tests and 20 interim supplement hashes.
##### Limitations
*  An ideal projection of measured wideband headers with exact geometry, padding and phase. No native unknown H2 bits were decoded and no new independent acquisition is implied.
#### [0.0.226] - 2026-11-23
##### Purpose
*  Test the measured allocation geometry from E218 against frozen FEC models without treating unresolved H2 CRC as decoded.
##### Changes
*  Add E219 receivers, complementary PN marker calibration, held symbol and coordinate controls, two runs, and a per-allocation report.
##### Scientific record
*  Four allocation terminal words pass PN15 holdout on both calibrations. The 87 full and one partial codeword windows yield zero accepted bytes in 352 attempts. Seven measured controls pass their modeled checks and held-symbol witnesses.
##### Validation
*  Both runs exited zero with no canonical mutations and identical JSON SHA-256 954fddaffaf053fe50bbbe05cd6b443fbe7b18d5bd2a1056f334bccb99f18cac. Verified all positions against E218, tested 448 unit cases, and confirmed the 20 interim supplement hashes.
##### Limitations
*  The two fits share a raw capture. For MCS 78, 768 low parity bits remain outside the model. The PN witness only certifies the measured terminal words and the H2 CRC remains unresolved.
#### [0.0.225] - 2026-11-23
##### Purpose
*  Test complementary coded samples independently at all 14 offset-grid events with verified H1 and distinguish information stability from CRC agreement.
##### Changes
*  Add E218 receiver, four run records, disjoint code and CRC receipts, physical allocation consensus, and coverage documentation.
##### Scientific record
*  The 19.425854 and 26.092421 ms events have consistent 56 information bits and measured allocation stops. The latter adds MCS 70 by 3 and MCS 85 by 41. The 15.425910 ms control information repeats, while no full CRC passes both partitions. Full coverage remains 37 H1 and 26 H2 over 51 events.
##### Validation
*  Final runs exited zero with no canonical mutations and identical JSON SHA-256 08cd99e671f5af47d60bbeddcf49f7435732b10723971df34173dc5b4f81f342. Verified disjoint coordinates, 256 distinguishable CRC patterns per half, independent CRC arithmetic, all 448 tests and the 20 interim supplement hashes.
##### Limitations
*  One recorded capture and shared timing calibration. The complementary partitions are not independent acquisitions. All three known H2 controls fail the complete new gate. CRC fields for partial reads remain null.
#### [0.0.224] - 2026-11-23
##### Purpose
*  Use independently measured tail and allocation stops to test all 14 offset-grid events with verified H1.
##### Changes
*  Add E217 replay, two run records, explicit H2 erasure and shift controls, updated coverage and an external source check.
##### Scientific record
*  Ten tail intervals passed with three new. The 19.425854 ms H2 candidate has full-sample CRC8 and two verified PN15 stops but fails the complete erasure gate. One known H2 was reproduced and the verified aggregate remains 37 H1 and 26 H2.
##### Validation
*  Both runs returned zero with no canonical mutations and byte-identical JSON SHA-256 746f3e81eb8227d0ac23bc68c718ba0f6686010ec1016e2ca138c34cae3b87cd. Independently recomputed two CRC8 values and checked physical endpoints and controls. All 448 unit tests passed and 20 interim supplement hashes matched.
##### Limitations
*  Same capture for both timing fits. Wrong-PN and header shifts use the same raw samples. The complete gate failed on two historical H2 positive controls and the new candidate.
#### [0.0.223] - 2026-11-23
##### Purpose
*  Test whether the established short first-allocation range resolves weak H1 and evaluate H2 geometry independently.
##### Changes
*  Add E216 receiver replay, deterministic controls, paired run records and the updated coverage report.
##### Scientific record
*  H1 CRC8 and lane holdouts verify two new assemblies at 8.759332 and 19.425854 ms. The 51-event union reaches 37 H1 and 26 H2. A new H2 CRC candidate at 16.759223 ms fails the output holdout.
##### Validation
*  Two runs returned zero with no canonical mutations and byte-identical JSON SHA-256 3a31c245c885b8fcbd9f207856d731ddb42754842974428b7006c79cfb974e2a. Recomputed 13 H1 CRC bytes and H2 offsets. No shifted PN or circular trellis control passed. Verified all 20 interim supplement hashes and passed 448 unit tests.
##### Limitations
*  The 1 to 10 count range is a model restriction. Both timings use the same capture. H2 location at 19.425854 ms lacks independent geometry support. No additional complete H2 passed.
#### [0.0.222] - 2026-11-23
##### Purpose
*  Extend per-event head verification to the older offset grid and count its overlap with the center-band acquisition.
##### Changes
*  Add E215 receiver replay, two run manifests and control archives, a report and a coverage update.
##### Scientific record
*  Among 28 synchronized offset events 12 H1 and three body-assisted H2 passed. The latter match E110 word for word. After deduplication the two covered sets contain 51 events with 35 H1 and 26 H2 passes. None of 146 same-length Qin H2 records matches the 42.092196 ms leading path with CRC masked.
##### Validation
*  Both runs exited zero with no canonical mutations and byte-identical E215 JSON SHA-256 c6a1de4cc6ee76c865e083c1cbaa2104a1207ac0eeabef731e5615aa59e5fce9. Independently recomputed CRCs for 12 H1 and three H2, checked position and control decisions, verified 20 interim supplement hashes, and passed 448 unit tests.
##### Limitations
*  One capture and two timing fits. Counts refer to two explicit synchronization lists only. Three offset H2 passes are historical reproductions with body evidence. The 42.092196 ms H2 remains unresolved.
#### [0.0.221] - 2026-11-23
##### Purpose
*  Test a weak head without an accepted tail phase by independently measuring frame-body marker paths and fitting common non-CRC carriers.
##### Changes
*  Add E214 body-only path search, fixed-symbol equalization, CRC erasure diagnostics and shifted-head controls.
##### Scientific record
*  At 43.413235 ms the eight complete settings agree on a CRC8-verified word and all three measured terminal codeword markers. Every erased lane selects the same information, while reduced CRC observations remain unstable. This adds a body-assisted H2 to the 22 earlier results.
##### Validation
*  Two isolated formal results match SHA-256 f7f330bc1c3ddd676e502ae358e769e2b6c7f47910896357eda029433ca57309. Verified raw CRCs, 25 measured marks and eight paths, allocation arithmetic, partition masks and 320 shifted-head settings. All 448 unit tests passed.
##### Limitations
*  One recording and known H1 positions. Only 16 of 32 CRC triplet erasures agree at the new event. 42.092196 ms remains CRC-invalid. An older 45.833355 ms result does not fully transfer to this equalizer.
#### [0.0.220] - 2026-11-23
##### Purpose
*  Recover additional allocation headers by separating short-tail estimation, physical allocation constraints, and measured CRC reading.
##### Changes
*  Add E213 complementary frequency-block tail fits, full and terminal-unmarked allocation paths, independent shifted-header controls and verified per-frame results.
##### Scientific record
*  Three newly accepted H2 words at 13.833364, 35.166705 and 43.166684 ms. An exact endpoint at 141359 confirms the 10.080017 ms H2. Together with E212, eight assisted results and fourteen head-only results cover 22 of 24 events.
##### Validation
*  The two release runs match SHA-256 d020b867463b9e64cceadb1d0eba67ec41d88a94b271c1b4a23914f2d74708a2. Checked the wire CRCs, allocation arithmetic, 192 rankable shifted-header controls with zero CRC matches, and old evidence. All 448 tests passed.
##### Limitations
*  The first-stage observations share one recording. The late 42.092196 ms H2 remains CRC-invalid and 43.413235 ms lacks an accepted tail phase. Several final MCS 70 markers and their payloads are still unverified.
#### [0.0.219] - 2026-11-23
##### Purpose
*  Test the two remaining weak Ku headers with synchronization-domain equalization and a count selected from disjoint frame-body samples.
##### Changes
*  Add E212 PSS/SSS channel anchors, whole-block BPSK coherence splits, boundary and PN controls, and conditional H1/H2 JSON.
##### Scientific record
*  Twenty-two established head-only H1 words reproduce. Two additional weak H1 words are supported by independently selected body counts 7 and 4 and measured CRC8. At 16.500037 ms the new count reproduces the archived H2, and the 42.092196 ms H2 remains unresolved.
##### Validation
*  Two isolated formal bytes match SHA-256 6426eed073b7a083763f30f51b1d02f7efa36381a1b55ee98ba144b60087cb77. Verified H1 CRCs, coordinates, 21 exact old words, and zero wrong-PN passes in 184 conditional branch attempts. All 448 unit tests passed.
##### Limitations
*  One recording and a body search limited to one through ten codewords. The two new H1 results are body-assisted. No new weak H2 or payload was accepted.
#### [0.0.218] - 2026-11-23
##### Purpose
*  Verify the interpretation of the 87-byte VHF velocity triplet against a withheld successive packet without orbital catalogs.
##### Changes
*  Add E211 measured-interval orbit prediction, coordinate and unit controls, and a survey entry for the independent LACAP 137 MHz campaign.
##### Scientific record
*  A 100 s forward prediction for one consecutive protocol-ID pair is within 182.48 m and 0.874 m/s. Inertial-component, reordered-axis and different-ID controls have much larger errors. The two raw 81-byte packet arrivals are separated by a nominal 99.987024213 s.
##### Validation
*  Two isolated JSON files match SHA-256 11c0f60ecc8f0a21f7ddb30618ffdba47ce8f227d96ac0bab12d5de2a7efa166. A separate rotating-frame RK4 integration agrees within 0.1 mm. All 448 tests passed.
##### Limitations
*  One historical same-ID pair, forward and reverse share evidence, nominal receiver time lacks absolute calibration, and the second raw 81-byte packet has no valid state.
#### [0.0.217] - 2026-11-23
##### Purpose
*  Test the 81-byte VHF state interpretation against distinct legacy packet layouts and audit the unknown header field.
##### Changes
*  Add E210 deduplicated packet transcriptions with pinned source PDF hashes, raw-versus-documentary JSON, an endian control and an exhaustive fixed-prefix CRC16 test.
##### Scientific record
*  Byte 12 agrees with remaining length for 11 samples. Five 87-byte examples independently reproduce their geodetic location from ECEF within 14 m. The published 81-byte holdout rejects all 22 preamble CRC16 candidates.
##### Validation
*  Two release replays match SHA-256 45483be5bf8e2ecc0fd19d84408978f82efec26a2d30fbc2e3180521112d6a54. Verified the canonical LF input, length, endian, forward WGS84, synthetic CRC and historical archive evidence. All 448 tests passed.
##### Limitations
*  Only two records have raw-voltage PHY receipts. A fixed-prefix rejection does not determine bytes 10 and 11. Published variants and unidentified data remain explicit.
#### [0.0.216] - 2026-11-23
##### Purpose
*  Test full payload recovery at the three E208 H2 allocations using two channel anchors and fixed MCS 70 checks.
##### Changes
*  Add E209 pilot- and tail-assisted full decoding, systematic and parity holdouts, whole-group offset controls, and per-word output receipts.
##### Scientific record
*  All 140 weak words were tested in four branches. No full decode converged, and the minimum failed projected checks by allocation were 944, 813 and 873. Three measured strong controls pass and match the E131 bytes.
##### Validation
*  Two isolated results match SHA-256 5645fef05eede6113058f826753d1ea5b7909a2fd128f31483b76028b520267f. Verified all coordinates, masks, 560 branch outcomes, three byte-exact controls and original archives. All 448 tests passed.
##### Limitations
*  One recording and inherited pilot/constellation models. Correct offset score passed only three of 24 group comparisons with no cross-calibration confirmation. Weak payload bytes remain null.
#### [0.0.215] - 2026-11-23
##### Purpose
*  Recover a weak H2 allocation from the independently measured short frame tail and measured body boundaries.
##### Changes
*  Add E208 raw-IQ short-tail replay, paired-frequency holdouts, exact-edge allocation search, physical allocation witnesses and isolated results.
##### Scientific record
*  At 45.833355 ms, eight folds locate resource 299464. Two independent header rankings read the same CRC8-verified H2 with MCS 57 by 72 and MCS 70 by 36. The first allocation has a measured stop at resource 152008. Two earlier exact-tail heads reproduce.
##### Validation
*  The two final JSON files match byte for byte at SHA-256 21c4c8b879235a30b6adf8e41db73d17ef9c06e8479dab9cfc5780c9976bda11. Separately verified CRC8, allocation arithmetic, prior manuscript supplements and 156 negative combinations. 448 tests passed.
##### Limitations
*  One measured capture. The MCS 70 terminal marker and payload are still unverified. The 10.080017 ms exact endpoint is unresolved. Two negative combinations had candidates to rank.
#### [0.0.214] - 2026-11-23
##### Purpose
*  Test whether fixed H1 convolutional outputs improve equalization near the channel edge without using H2 to select the Code 5 count.
##### Changes
*  Add E207 isolated raw-IQ replays, carrier-domain holdouts, H2 checks at newly obtained H1 coordinates, and an experiment report.
##### Scientific record
*  Four additional H1 results pass the two pilot fits, three convolutional holdouts and measured CRC8. Sixteen overlap E203 and two remain supported only by E203, for 22 of 24 total. At 30.079987 ms the H1 locates the previously body-assisted H2 at resource 8420.
##### Validation
*  Two isolated formal results match SHA-256 6f8985956fe098e2a6275d60481779e905223c239e5bd16f8cf3323bf73fdc27. The initial and final H1 fields agree. The count and CRC basis, independent bytewise CRCs, H2 coordinates and published archive hashes also verified. Unit tests passed 448 of 448.
##### Limitations
*  One raw capture and inherited fixed H1 format. Wrong PN passes zero of 24. New H2 tests do not satisfy the full head-only gate. Two H1 events remain unresolved, along with H1 field-width ambiguity and weak payload data.
#### [0.0.213] - 2026-11-23
##### Purpose
*  Reproduce both published 21CMA VHF event windows from original voltage and validate raw payload bytes separately from orbital attribution.
##### Changes
*  Add pinned selected-window acquisition and SHA-256 provenance, two offline DDCs, shared pinned LoRa backend, independent payload CRC and direct state-field JSON, and the VHF evidence entry.
##### Scientific record
*  Both receivers recover messages 3441186 and 3441187 with valid headers and CRC, matching both 83-byte published frames. Event 1 provides a state vector and WGS84 ellipsoid height 323586.903 m. Event 2 retains observed zero state. Neither replay uses orbit input.
##### Validation
*  448 unit tests passed. Both final first-principles input replays changed no canonical files and produced byte-identical JSON, SHA-256 467e320d77ed9c97deeeffea570215393e28301d92ddc4c777dc3ace92fc1ad9. The shifted channel yields zero packets, LDRO-disabled CRC fails, and all 1296 single-bit corruptions are rejected in a separate CRC audit.
##### Limitations
*  The author-known 3.072 GB windows are a subset of the full voltage files, and the two DDCs share the LoRa backend. Earlier replay receipts record a concurrent citation-register edit. The VHF data do not increase Ku header coverage.
#### [0.0.212] - 2026-11-23
##### Purpose
*  Evaluate all recording objects in the pinned UCSD dataset for evidence that can support waveform synchronization and header decoding.
##### Changes
*  Add E205 pinned envelope reader, Welch replay, held power peak tests, cross-period raw IQ sync, result archive, and 21CMA VHF primary source registry with a byte-range receipt.
##### Scientific record
*  Five public envelopes reproduce their original PSD and peaks. No held spectral peak ranks first. The sole 100 ms IQ object has zero joint sync passes across 48 group comparisons versus five of five on a wideband reference restricted to the center band.
##### Validation
*  448 unit tests passed. Paired artifacts are byte-identical, SHA-256 e2583b9baed5132fcea7d4db8dcc7467e2870c1af1581a18adc203c994524eb1. Audited five original PSDs, ten envelope folds, and 48 native plus five reference raw groups.
##### Limitations
*  The envelope files preserve no complex phase and are author-selected. The raw sync test is limited to the nominal center passband, fixed period family and tested carrier grid. The two conjugations use the same samples. VHF metadata and range access are recorded without packet replay.
#### [0.0.211] - 2026-11-23
##### Purpose
*  Test whether measured H1 allocations and the frozen Code 5 model recover weak-frame bits, including whole-event repetition and PN15 controls.
##### Changes
*  Add E204 masked parity decoding, independent systematic re-encoding, weak and archived event coverage, whole-event transfer, frozen PN15 reference tests and paired JSON artifacts.
##### Scientific record
*  All 38 archived words reproduce, none of 50 weak windows pass full decoding. In the 246.6 microsecond group, system halves transfer in 19 of 20 comparisons, parity halves in one, and the system residual in ten after selected PN15 cells are omitted.
##### Validation
*  448 unit tests passed. Independent audit re-encoded 38 words and checked all old byte matches, weak erasures and repeat counts. Two final outputs are byte-identical, SHA-256 f627e7d63b08f9dd299483eadfb5d67104820641018e37ecb9d4793280cd222a.
##### Limitations
*  Single physical recording, intersecting pilot views, and only five offset events. Soft correlation and known PN15 cannot identify unknown bits. AWGN sensitivity measures only synthetic inputs.
#### [0.0.210] - 2026-11-23
##### Purpose
*  Recover H1 counts from received convolutional outputs and use them to locate H2, then test the first Code 5 windows independently.
##### Changes
*  Add E203 CRC-free count search, held generator arms, H1-predicted H2 verification, fixed Code 5 parity-window diagnostics, archived JSON and experiment report.
##### Scientific record
*  18 of 24 H1s pass, including ten archived and eight weak events. 13 H1-located H2s pass CRC and holdouts. Three of those are weak events, including 16.746673 ms with both allocations independently observed in E201.
##### Validation
*  448 unit tests passed. All ten archived dual headers match word for word. Check all accepted CRCs, 72 CRC-free ranking coordinates and the 71 versus 1 parity-window comparison. Two final artifacts are byte-identical, SHA-256 bbfd1b74b9e0eb7ad1734e98f9677108a6b09827cfacf259245fdb2ce6223851.
##### Limitations
*  Receivers are two fits to the same physical IQ. The 30.079987 ms H1 count 4 passes CRC and body checks but fails one held lane. The 16.500037 ms count 7 CRC is conditional. No new Code 5 word is fully decoded.
#### [0.0.209] - 2026-11-23
##### Purpose
*  Recover the unresolved 30.079987 ms H2 from independent body markers and the exact E201 end measurement, with CRC held out of selection.
##### Changes
*  Add E202 blind PN15 marker scan, three endpoint-constrained path families, dual-pilot and wrong-endpoint controls, replicated result JSON and research archive links.
##### Scientific record
*  The 30.079987 ms winner has words 342262AC 08A800AA 8001A800 00000051 and four marked allocations ending at 235795. The 3.413354 ms candidate repeats exactly.
##### Validation
*  448 unit tests passed. Paired runs are byte-identical, SHA-256 30a08d7468598f2b9f36e8abd8ec69c17a897241a437ce5c2e74a1667f82fbeb. Independently recomputed CRC and layout, checked all six allocation endpoint markers, and counted 0 matching CRCs in 156 wrong-control combinations, 36 of which had paths.
##### Limitations
*  Both frames use the conditional 8420 starting resource and the same physical capture. No new H1 CRC or full body codeword or application data is claimed.
#### [0.0.208] - 2026-11-23
##### Purpose
*  Validate frozen weak H2 predictions using nonpilot body resources outside the header and obtain signal-derived exact endpoints for offset events.
##### Changes
*  Add E201 matched PN15 stop tests, blind 60-resource tail phase and onset replay, held exact endpoint search, paired data artifacts, and narrowband literature and receiver notes.
##### Scientific record
*  Confirm 11 of 14 testable marker predictions for three newly admitted H2s and all nine allocation-end word markers in four offset CRC candidates. Independently localize endpoints 224098 and 235795. The first exactly closes the frozen two-allocation H2 at 3.413354 ms.
##### Validation
*  Both replay pairs are byte-identical. Audit checks all 24 event identities, reported marker counts, predicted endpoints, and exact tail coordinates. Nine complete control tail phases match, and 34 of 43 control allocation-end markers pass. 448 unit tests passed.
##### Limitations
*  All IQ is from one recording. An exact terminal marker tests the last codeword rather than validating a full allocation. Three H2-admitted events still have no usable H1. The 30.079987 ms exact endpoint has no confirmed H2.
#### [0.0.207] - 2026-11-23
##### Purpose
*  Test whether full-band original IQ and disjoint pilot tracking can recover H1 and H2 at the extra synchronization events found by E199.
##### Changes
*  Add E200 wideband receiver replay, CRC-free H2 start search, conditional fixed start, shifted PN controls, immutable run manifests and JSON, and links in the experiment index and decode map.
##### Scientific record
*  Reproduce 10 archived H1s and nine complete archived H2s word for word. Three of 14 extra events meet the autonomous H2 criteria, yielding 15 per-event allocations. The 246.6 microsecond cluster has zero admitted H2s, with four conditional CRC-only candidates retained.
##### Validation
*  448 unit tests passed. Two full 24-event runs produced byte-identical JSON, SHA-256 9722a5c9b8ae7b792569fd9151b6660dfd3e48240bf18257eaf77d561a99762c. Audit recomputed 12 CRCs, descriptor layouts and frame capacity budgets. Shifted PN passed 0 of 24 events in either location mode.
##### Limitations
*  Pilot splits and repeating computation use the same IQ. The three new H2 readouts lack matching H1 and signal-derived payload endpoint verification. One H1 CRC candidate in the 246.6 microsecond cluster still needs independent evidence. The archived truncated frame does not meet the late-pilot gate.
#### [0.0.206] - 2026-11-23
##### Purpose
*  Remove the archived frame timing and CFO dependence from E198 and independently test any additional acquisition opportunities in two held frequency bands.
##### Changes
*  Add E199 autonomous PSS acquisition, fixed-timing SSS confirmation, H2 replay at acquired timing, and disjoint sideband checks with E043 post-decode comparisons.
##### Scientific record
*  The receiver acquires 18 legacy and 24 UT events. All 28 strong reference frames recover the H2 start, 961 descriptor bits, 38 complete allocations and four measured CRC8 words. Five UT events form a 246.568-246.687 microsecond timing cluster supported by both sidebands. Fourteen UT events have no admitted H2, and neither UCSD polarity acquires.
##### Validation
*  448 tests passed. All three successful experiment pairs are byte-identical and report zero canonical mutations. Two early sideband runs failed on an absent E043 sync key and are preserved. Independent checks repeated the output counts, CRC comparisons and all 24 double-sideband holds.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The interim report and sealed E174/E198 output paths have no Git diff.
##### Limitations
*  The algorithm assumes a nominal tuning range, public sync and the H2 start family. The timing cluster is a within-recording observation without transmitter attribution. No complete native UCSD packet or broad corpus completion is inferred.
#### [0.0.205] - 2026-11-23
##### Purpose
*  Remove the per-frame H2 starting position and prefix from the E197 narrowband replay assumptions and test CRC-free length discrimination.
##### Changes
*  Add E198 measured first-block search, three held convolutional lanes, CRC-union padding exclusion, and consensus decoding across unresolved lengths.
##### Scientific record
*  All 28 measured replay frames have one admitted start among 146 candidates per frame. Twenty-six prefixes are unique. Both ambiguous frames have identical projections for four lengths on 209 measured coordinates. The receiver retains 961 descriptor bits, 38 complete allocations and four independently read CRC8 headers.
##### Validation
*  All 448 unittest tests passed. Five runs completed without canonical evidence mutations. Search and final decoding runs matched their isolated repetitions byte for byte. Independent checks verified all 28 start matches, CRC exclusion and the two identical affine projections.
*  git diff --cached --check and python tools/verify_project.py --staged passed. There is no Git diff for the paper or the sealed E174 and E197 output folders.
##### Limitations
*  Synchronization and CFO still come from the frozen wideband timing. Search assumes the nominal start family and common first byte 0x34. Conditional results do not establish UCSD native narrowband H2 or complete any database.
#### [0.0.204] - 2026-11-23
##### Purpose
*  Test the E196 ideal 50 MHz aperture with measured IQ from two wideband captures and determine which H2 bits and received CRC can be recovered.
##### Changes
*  Add E197, phase and polarity fits without CRC-dependent inputs, three convolutional-lane holdouts, confidence-ordered binary recovery with explicit erasures, and independent CRC observations.
##### Scientific record
*  Across 28 reference layouts the receiver recovers 961 of 1620 descriptor bits with zero disagreements and 38 complete allocation entries. Nine headers have all descriptors readable and four also yield independently read CRC8. All 3615 held descriptor-dependent outputs agree and no shifted-PN fold passes.
##### Validation
*  All 448 unittest tests passed. Five runs recorded zero canonical mutations. The final two outputs are byte-identical with SHA-256 7e89d1646d133a9d018a065c248dde73d067cff06a78a390d8f8aa160324de66. A separate artifact check verified 28 frames, 961 bits, 3615 lane coordinates, 4 received CRCs and 38 complete entries.
*  git diff --cached --check and python tools/verify_project.py --staged passed. Sealed paper, E174 JSON and E196 outputs have no Git diff.
##### Limitations
*  Timing, frequency tracking and H2 position, prefix and padding are supplied by the wideband baseline. The two anchorless polarity cases informed the acceptance threshold. Results are software-limited observations and give no native UCSD header claim.
#### [0.0.203] - 2026-11-23
##### Purpose
*  Use an independently published 50 MS/s recording to test the reported narrow peak, Starlink waveform acquisition, and whether published H1 and H2 would be observable in its nominal band.
##### Changes
*  Add E196 with frozen raw, template and positive-control hashes, seeded group splits, time and frequency controls, conditional binary rank projections, and separate waveform and header JSON.
##### Scientific record
*  The full recording reproduces +6 kHz while the training bin does not transfer. The outer -6.988 MHz feature transfers. PSS/SSS yield zero of 94 scored UCSD predictions and CP yields zero of 189, with 7/12 and 41/45 measured control passes. The ideal 50 MHz mask covers no H1 and is sufficient for 9 of 28 reference H2 descriptor sets when their structure is given.
##### Validation
*  Four isolated runs returned zero and recorded zero canonical evidence mutations. Waveform and aperture reproduction hashes were 39afb94a3f490ce69d64349875435966aa71d6d08c8b50eabc4799edfa54ad19 and 4bdb94716a996c1e473b0deddebd15266943e22dc543122af4bb21a35f111b92. Independent output checks confirmed scoring and rank summary.
*  All 445 unittest tests passed, git diff --cached --check and python tools/verify_project.py --staged passed, and the interim report and prior E174 exports have no diff.
##### Limitations
*  One 100 ms recording and the tested CFO, phase and waveform models bound the negative result. The nominal channel aperture uses supplied layout and error-free in-band bits. No UCSD synchronization, header, field or source identity is verified.
#### [0.0.202] - 2026-11-23
##### Purpose
*  Expand complete-code decoding from selected words and pairs to every geometry-qualified MCS 66, 70, 85 and 88 allocation in the 17 pinned archive groups.
##### Changes
*  Add E195 per-word reception results and allocation closure, summarize H1/H2 field evidence without touching its sealed exports or the interim report, and record the verified public UC San Diego IQ source.
##### Scientific record
*  173 Qin frames and 506 allocations supply 5,903 attempts. A total of 5,514 words verify, including 4,550 coordinates outside the four named baseline tables, with 425 closed allocations and 35 CRC24 directories.
##### Validation
*  Both isolated experiments returned zero, recorded no canonical mutations, and produced SHA-256 695bfd2fa9626c8cf83e67be34959c82b6dfc67c6e4f494bca6631e0a66628fa. An independent JSON check verified all 5,903 coordinates, 506 allocation spans and 35 directory CRCs.
*  All 445 unittest tests, git diff --cached --check and python tools/verify_project.py --staged passed. Git diff confirmed no changes to the interim-report or prior E174 export paths.
##### Limitations
*  389 attempted words remain unresolved. Another 30,775 supported-format words with exact geometry lie outside the pinned cohort. Archive observations share a capture and do not establish business-message semantics.
#### [0.0.201] - 2026-11-23
##### Purpose
*  Test whether Qin references transfer from later pilots to the first data slot of the original DSX01 IQ and whether the passband contains any unknown first-header input.
##### Changes
*  Add E194 with exact input and array hashes, whole-pair group assignments, a projected generator rank audit, per-frame pilot controls, and exhaustive held SSS-to-H1 phase and bit scores.
##### Scientific record
*  The true pilot wins both controls in 95 of 137 eligible frames and all ten pooled windows. Five encoded locations collectively have rank four and constrain only the known prefix. The expected data assignment uniquely wins two of twenty held folds and no reciprocal window.
##### Validation
*  python -m unittest discover -s tests -q passed all 445 tests. Runs v201-leo-raw-h1-final and v201-leo-raw-h1-confirm returned zero with identical JSON SHA-256 3423c0d13f770b72b01511df70725527c279e9ea45faa166d3967b5c6544659c and no canonical mutations.
*  git diff --cached --check and python tools/verify_project.py --staged passed.
##### Limitations
*  Early pilot scores are conditional on historical timing and later-pilot selection. The aperture is nominal, the folds share a capture, and the tested transfer provides no stable new H1 decision. Initial trial rejected fractional epochs against integer values and is archived.
#### [0.0.200] - 2026-11-23
##### Purpose
*  Verify the author calibration times against the immutable IQ and test the strongest off-target cyclic power feature using held receivers and a different filter.
##### Changes
*  Add E193 with a pinned calibration receipt, sample-range overlap checks, direct FIR envelope estimates, complementary half-window and receiver comparisons, and high-ranked spectral bin removal.
##### Scientific record
*  The 164 s window is entirely on wire, with plus 100 kHz accounting for about 99.6 percent of all receiver powers. After excluding it, 12 of 16 windows retain the comb and 0 of 48 band-windows pass at 750 Hz. At 200 s the 298.5 Hz fitted feature spans eight subbands and remains after peak-bin deletion, while neither full-band held receiver beats its maximum frequency control.
##### Validation
*  python -m unittest discover -s tests -q passed 444 tests. Independent replay produced byte-identical outputs with SHA-256 684ed9ca795ca90fd472b24776b5cafbcce9a48543e5e1331d2d8b8c60403f04 and zero canonical mutations. Recomputed all actual input hashes, the Git blob ID, 163 interval durations, window classifications and withheld projections.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact files and parsed 500 Python files. Both numerical outputs are staged as Git LFS pointers.
##### Limitations
*  These samples share one receiver array and recording. The 200 s anomaly is retrospective, the fit grid is finer than its resolving power, and the evidence does not identify a transmitter, source mechanism or payload.
#### [0.0.199] - 2026-11-22
##### Purpose
*  Determine whether the residual three-channel StarLoc bands show common modulation at the public 750 Hz frame rate.
##### Changes
*  Add E192 with IQ provenance checks, frozen comb rejection, two cross-receiver statistics, fixed frequency controls, synthetic sensitivity trials, and a same-band WAV lag-versus-power comparison.
##### Scientific record
*  Zero of 51 StarLoc band-windows exceed either empirical control at 750 Hz. The strongest off-target bin is 302.08 Hz at 200 s. Both statistics detect all 30 percent strong envelope injections and none of the nominal short guard injections. WAV event data show 32 of 32 outer-band lag passes but only 2 local power ranks of one.
##### Validation
*  python -m unittest discover -s tests -q passed 443 tests. Two isolated run pairs reproduce identical JSON with SHA-256 ba8f0db7fb74ccb35a201e903e4fd17bb9d309f9a4f5d3ebdf656ac8572e49ff and 005c18e066e4344de5eeea966e02adb1c98166495b03c30e1ce5284addd2c555. Independently verified 51 range hashes, 357 injections, and all 25 WAV windows. Canonical mutations were zero.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 498 Python files. All four staged numerical results are Git LFS pointers.
##### Limitations
*  The decoy-frequency maxima are empirical references. Three receivers share hardware and clock. Injection rates are controlled examples and do not rule out weak or phase-only frame recurrence or unmapped spectral occupancy. The 302 Hz origin is unresolved.
#### [0.0.198] - 2026-11-22
##### Purpose
*  Establish which MCS 71, 75, 78 and 81 system bytes can be recovered with the frozen shared checks, and test whether known families extend to their unconstrained low parity.
##### Changes
*  Add E191 with verified soft-symbol replay, explicit boundary-symbol erasures, grouped parity transfers and a PN15 record-end audit. Export both system bytes and uncertainty masks.
##### Scientific record
*  Recover 122 of 181 shared cores and the 1,344 system bytes of MCS 71 in official frame 257. Its 430-byte B8 record ends at bit 3440 within the uncoded soft receiver interval 3439 to 3442. 69 of 82 scorable single-word records agree. None of 480 low parity candidates passed calibration.
##### Validation
*  python -m unittest discover -s tests -q passed 442 tests. Three isolated run pairs produced byte-identical JSON and NPZ artifacts with zero canonical mutations. Independently hashed 259 pages, recomputed cohort counts and verified mixed-symbol masks, record range and shifted controls.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 495 Python files. All eight staged numerical artifacts are Git LFS pointers.
##### Limitations
*  The shared decoder always erases the entire unknown low parity and does not identify the additional 512 to 1536 checks. Archive groups share one capture. Record-end scoring uses the same RF evidence, retains 13 differences and four unscored rows, and supplies no application payload semantics.
#### [0.0.197] - 2026-11-22
##### Purpose
*  Resolve the two raw-IQ MCS 66 failures in the final Qin frame and check the phase correction on the other nine frames in the recording.
##### Changes
*  Add E190 with frequency and temporal pilot unwrap, reciprocal pilot selection on the target frame, explicit suffix erasures, and measured hidden-symbol receiver controls. Export system bytes and inferred parity separately.
##### Scientific record
*  The main pilot group changes the cross-band phase by one turn in slots 32, 35 and 36. Both disjoint pilot groups recover 7 of 7 target words versus 5 of 7 on the baseline. All 10,752 target system bytes agree with Qin after raw decoding, and all 376 words in the other frames agree between the baseline and the new path.
##### Validation
*  python -m unittest discover -s tests -q passed 441 tests. Two isolated runs give identical SHA-256 ff90cf2197e10ebaf3db92e1f347fc234f3b9e15ce8c763554e12ec389622c5c and zero evidence mutations. Independent recomputation verifies input hashes, 1,440 inferred parity bits, and full column rank 1,696 after validation masking.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 491 Python files. Both result files are staged as Git LFS pointers to the same bytes.
##### Limitations
*  The capture ends before the remaining 38 MCS 66 words. Only complete OFDM slots contribute soft evidence, and the 1,440-bit suffix is an inference from the frozen code. The paths share the same RF event. Results do not establish general pilot continuity, MCS 71 or application fields.
#### [0.0.196] - 2026-11-22
##### Purpose
*  Trace the project 250 MS/s IQ to the original UT Austin ZIP and establish exactly which parts of its final frame can be decoded.
##### Changes
*  Add E189 with range and sidecar provenance, fixed arrival-time and dual-header frame pairing, complete-resource accounting, and raw and archived decoding paths. Record accepted bytes, negative controls, and unresolved words in JSON.
##### Scientific record
*  The 50,000,000-byte IQ member and local canonical IQ are identical. All eight published frame coordinates pair uniquely. Archive soft symbols recover 75 words across MCS 66, 70 and 85, giving 14 records and one CRC24 directory. Five of six fully observed raw MCS 66 words match the archive in all 7,680 system bytes.
##### Validation
*  python -m unittest discover -s tests -q passed 439 tests. Two isolated final runs produced identical SHA-256 b729c0c8b2a2097e12de64745e353c34bce63a216a0f9036599812d51d4ce64f with zero canonical mutations. Independent checks verified 20 ZIP ranges, 19 MAT pages, byte identity to the original IQ, and the bd7f40 directory CRC24.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier accounted for 183 original files, validated 143 byte-exact evidence files and parsed 489 active Python files. Staged numerical results are Git LFS pointers.
##### Limitations
*  Both paths describe one RF event. The archive contributes 68 words entirely beyond the raw cutoff and one partially observed word. One raw word did not converge. The MCS 71 word retains only a partial model and there are no new validated application semantics. The local TLS trust store did not authenticate the university host, and ZIP unix_time was not used.
#### [0.0.195] - 2026-11-22
##### Purpose
*  Verify the relation between local StarLoc IQ, author FFT coordinates and the processed tone tables without orbit or satellite labels.
##### Changes
*  Add E188 and the pinned author reference receipt. Replay both tables, record physical bins and folded harmonics, and export raw and author complex coefficients, time controls and wrong-spacing controls.
##### Scientific record
*  All 93 covered unique points in 68 FFT windows reproduce on all three receivers. The raw table uses one-based bins. Only 14 main-table points match the direct reported bin; reversing the 43.9 kHz folding uniquely recovers all 93. The 395 nonzero-harmonic wrong-spacing checks give no match.
##### Validation
*  All 437 unit tests passed. Both final JSON artifacts reproduce byte for byte. Independently verified 51 raw window digests, six recorded input hashes, the author blob, 93 raw measurements with NumPy FFT, time and frequency controls and local links. The first run is preserved.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 487 active Python files. Three staged LFS pointers match their artifacts.
##### Limitations
*  This is a retrospective replay of selected obs_0 windows; both tables reuse the same raw observations. The project has not obtained the full raw repository and no unknown-control or application message is confirmed for StarLoc.
#### [0.0.194] - 2026-11-22
##### Purpose
*  Compare separately measured tone drift and repetitive waveform timing to the pure common propagation model, and expand the source and dataset survey.
##### Changes
*  Add E187 raw tone measurement, whole-group timing fits, Ku bounds and detrended controls. Export a branded SVG and PNG. Record primary literature, code file identities and per-source evidence gaps.
##### Scientific record
*  The four free scale estimates are 16.99 to 17.07 GHz. The best permitted Ku scale is 12.7 GHz with 277 to 280 ns held timing error, compared with 28 to 49 ns at the fitted scale; cubic time alone gives 16 to 33 ns. Detrended residual gain varies by path.
##### Validation
*  All 434 unit tests passed. Both numerical and image replays match byte for byte. Independently recomputed the scales and held errors, checked five input hashes, 65 time blocks, both sets of 199 group controls, the actual logo geometry, local links and the LEO source blob.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 485 active Python files. Six staged LFS pointers match their artifacts.
##### Limitations
*  Only one original WAV capture, with unknown absolute tuning and receiver or transmitter clock contributions. Source search is scoped to the queried public literature and code. The result does not decode new fields.
#### [0.0.193] - 2026-11-22
##### Purpose
*  Determine how much of the MCS 85 and 88 word loss is attributable to receiver likelihood modeling on identical measured coordinates.
##### Changes
*  Add E186 with matched max-log and two marginalized receiver branches, held-symbol leakage tests and before-after allocation receipts. Retain the historical E163 receiver defaults.
##### Scientific record
*  Joint gain and variance estimation raises full and masked verification from 105 to 117 of 200 words, with eight added outside the exploratory archive group. Fixed-gain marginalization adds none. E163 closed allocations rise from 36 to 44 and complete outer records from 134 to 143. E185 fragment evidence is byte-exact.
##### Validation
*  All 432 unit tests passed. Both E186 artifact pairs reproduce byte for byte. Checked 188 archive pages, 24 recorded artifact digests, 12 new words and nine new record extents against source bytes, all 105 earlier words, E185 fragment bytes, and report links. E163 compatibility matches its archived artifact byte for byte.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 482 active Python files. Five staged LFS pointers match their artifacts.
##### Limitations
*  All groups come from one Qin capture and the sample is limited to previously attempted allocations. Modeled gain and variance do not identify a physical impairment. Application meaning remains unresolved.
#### [0.0.192] - 2026-11-22
##### Purpose
*  Test whether frozen B8 counter and length criteria reproduce on archive groups absent from E184 eligible pairs, and expand wave-verified word coverage.
##### Changes
*  Add E185 clock- and geometry-only cohort selection, batch decoding with frozen full-code models, channel-verified allocation exports and cross-frame pair receipts. Retain E163 defaults.
##### Scientific record
*  Nine groups and 364 attempted words yield 334 verified words, including 300 new coordinates, 30 closed allocations and 97 complete outer records. Twelve candidate joins arise in seven groups, ten in the historical holdout, including four from two one-period boundaries and the first MCS 88 case. All 240 candidate tail checks are negative.
##### Validation
*  All 430 unit tests passed. Both final outputs are byte-identical. Verified 143 archive pages, 22 artifact hashes, 34 overlapping historical words, the bytes and clocks of 12 joins and report links. E163 compatibility output is byte-identical. Retained the initial failed import run before any data was read.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 479 active Python files. Three staged LFS pointers match their artifacts.
##### Limitations
*  Groups are from one capture session; selection depends on cached pages, measured clock, available geometry and supported channel codes. Fragment integrity and application meaning remain unresolved.
#### [0.0.191] - 2026-11-22
##### Purpose
*  Test whether B8 outer and inner counters locate matching air-interface fragments across nonconsecutive observed frames.
##### Changes
*  Add E184 with measured timing, exact inner identity, counter-step and length controls, full candidate bytes with observation masks, and tail checksum probes. Read outer byte one only when fully observed.
##### Scientific record
*  Of 676 timing-qualified pairs, six close by length and advance both counters by one within the same inner header identity. One is in a Qin held group and five are in the 250 MS/s raw reference. Measured separations are two to five frame periods. None of the 120 tail checks matches.
##### Validation
*  All 429 unit tests passed. Both E184 outputs are byte-identical. Recomputed 27 input digests and independently reread both source spans, counters, time and mask for all six candidate joins. E183 compatibility replay matches its archived artifact byte for byte.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 477 active Python files. Three staged LFS pointers match their artifacts.
##### Limitations
*  The rule is retrospective and the six candidates arise from three frame transitions. Raw reference and the Qin archive overlap in part and do not count as independent capture sessions. Outer counter semantics, general fragmentation behavior and payload integrity remain unresolved.
#### [0.0.190] - 2026-11-22
##### Purpose
*  Test whether the B8 outer low nibble distinguishes the first child anchor from final child shortening and whether measured adjacent segments close by length.
##### Changes
*  Add E183 with two nominal length references, group-preserving summaries, physical adjacency criteria and same-allocation and neighboring-allocation controls. Preserve the E179 numerical output while exposing outer metadata.
##### Scientific record
*  On 119 channel-validated held Qin B8 records the first anchor is present in 88 of 88 with 0x04 clear and 0 of 31 with it set. For usable calibration references, the final child is shorter in 13 of 13 with 0x08 set and 0 of 24 with it clear. None of the eligible adjacent fragment candidates closes by length.
##### Validation
*  All 427 tests passed. Two final E183 runs produced identical JSON and no canonical mutations. Verified 30 source hashes, the held case counts and candidate lengths, resource geometry and report links. The earlier E183 run differs only by the added coverage diagnostics. The E179 replay matches the archived JSON byte for byte.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 475 active Python files. Four staged LFS pointers match their artifacts.
##### Limitations
*  The references cover selected B8 child header patterns. The Qin symbols and raw 250 MS/s recording overlap. No cross-frame candidate has both adjacent allocations closed. Full flag semantics, fragment reconstruction and payload semantics are unresolved.
#### [0.0.189] - 2026-11-22
##### Purpose
*  Determine whether the WAV twelve-frame echo adds predictive information after a two-frame history and whether a fixed clock residue explains it.
##### Changes
*  Add E182 with monotonic recording-relative frame coordinates, calibration-only probability tables, matched lag controls, fixed modulo comparators, and within-window relocation receipts.
##### Scientific record
*  The timing model aligns 5117 frames from 43 windows. On 380 held targets, adding the twelve-frame donor improves normalized positive-side error by 0.063 to 0.070 percentage points, in all six held groups. No shifted donor control reached the observed mean. The modulo-12 model lies within its shifted controls and the combined predictor still trails constant phase 8.
##### Validation
*  All 426 tests passed. Two isolated runs produced identical JSON and no canonical mutations. Checked ten source hashes and 5117 ordered frame coordinates, independently recomputed the four gains over all 380 matched targets, and verified 398 control receipts and document links.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 473 active Python files. Two staged LFS pointers matched their outputs.
##### Limitations
*  The bins are recording-relative and all groups are from one capture. Each model reuses the frozen E173 measured harmonics and consensual phase set. The recurrence does not establish an air-interface frame number, allocation or message.
#### [0.0.188] - 2026-11-22
##### Purpose
*  Determine whether existing MCS 93 soft observations establish a system boundary and an actual outer record length.
##### Changes
*  Add E181 with held-symbol soft evidence, MCS 92 comparison words, optional first-flag erasures, and disjoint hard-header and soft-onset observations. Preserve the earlier parsing defaults.
##### Scientific record
*  Both soft paths pass the PN stop contrast for all three MCS 93 held words. Frame 93 has a directly observed 68-byte hard header extent and two matching soft PN onset estimates, with 502 of 544 bits visible in the stronger coverage path. The 78-byte calibration candidate fails the same onset comparison.
##### Validation
*  All 425 tests passed. Both final runs produced identical JSON. Verified ten provenance hashes, a direct byte reread, the essential missing soft header bit at position 26, and both independent onset intervals. Replayed E177 and matched both archived artifacts byte for byte.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 471 active Python files. Seven staged LFS pointers matched their artifacts.
##### Limitations
*  The target comprises three held words from two archived groups. All receiver views share one capture. The precise endpoint in frame 66 differs by 40 bits from the frozen boundary. Frame 93 remains body-masked without a validated full channel code or application semantics.
#### [0.0.187] - 2026-11-22
##### Purpose
*  Trace the localized MCS 35 record conflict to the archived symbol representation and retain only supported quadrant labels.
##### Changes
*  Add E180 with held-carrier mixture tests across four, eight and sixteen points, archive modulation and pilot metadata, revised codeword masks, frame 499 replay, and branded constellation SVG and PNG.
##### Scientific record
*  Of 1085 full slots, 16 archive four-corner slots list four points in modEst, yet the held soft symbols prefer the eight-point model. Revised masks add 15820 quadrant bits and erase 16308 unsupported labels. Frame 499 record conflicts fall from 434 to 2 and its unconflicted coverage rises from 72660 to 73084.
##### Validation
*  All 424 tests passed. Two isolated scientific runs matched both result hashes and two final plot runs matched both figure hashes. Verified 13 numerical input hashes, 38 range receipts, all 205 revised codeword masks, directory and PN control scope, and the rendered logo geometry and 900 and 1800 pixel previews.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 470 active Python files. Ten staged LFS pointers matched their results and figures.
##### Limitations
*  Hard and soft symbols share the Qin capture. The revised mask models quadrant evidence and does not certify bit correctness. Affected slots lack independent terminal PN trials, and no hard-path directory CRC passes were added.
#### [0.0.186] - 2026-11-22
##### Purpose
*  Extend structural evidence from outer record extents to child header placement and inner trailer hypotheses.
##### Changes
*  Add E179 with measured headers, matched shift controls, counter sequence pairs, a short-record marker, a seeded Qin group split, and bounded child checksum scoring.
##### Scientific record
*  Audited 1891 children across 11 MCS. The anchor matches at 1640 of 1859 common-mask positions, with zero at the shifted controls. Held within-allocation counters advance by one to four in 284 of 298 pairs. The 0x40 marker identifies 61 of 63 held short children with zero false positives across 552 other lengths. None of 31540 child checksum probes had zero residual, while all 26 directories passed.
##### Validation
*  All 423 unit tests passed. Two isolated runs yielded identical JSON and no canonical mutations. Independently checked 24 source hashes, the common-mask and anchor counts, 1026 counter calculations, and all report links.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 467 active Python files. Both staged LFS pointers matched the numerical outputs.
##### Limitations
*  The short-record marker was nominated retrospectively. Qin and the raw reference share capture history. Only the tested start positions, tail widths, byte orders, and affine residues are covered. Child payload integrity and application semantics remain unresolved.
#### [0.0.185] - 2026-11-22
##### Purpose
*  Make the full measured byte ranges of validated outer record chains available in a standard, traceable JSON export.
##### Changes
*  Add E178 with five modulation formats, original IQ and Qin source coordinates, record and child spans, per-view observed bits, conflict masks, direct CRC24 directories, and a Draft 2020-12 schema.
##### Scientific record
*  Re-read 198 outer records across 283 observed views and 26 CRC24 directories. Four records contain 439 conflicting bits, with 434 occurring in one OFDM slot of MCS 35 frame 499. Four combined views retain 27 additional bits compared with their best single views.
##### Validation
*  All 421 unit tests passed. The final isolated runs produced a byte-identical JSON and zero canonical mutations. Draft202012Validator 4.26.0 validated the output and rejected a missing conflict mask. Verified 22 input hashes, all 198 spans, the merged masks and 26 separately recomputed CRCs.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 465 active Python files. Both staged LFS pointers matched their exports.
##### Limitations
*  Boundary agreement validates record spans. A populated body mask remains sensitive to receiver errors, particularly for the original IQ nearest-point branch. Raw and Qin overlap is marked, no body erasures are filled, and short-shift ambiguities and failed preliminary validation are preserved.
#### [0.0.184] - 2026-11-22
##### Purpose
*  Extend archived soft-symbol evidence beyond MCS 35 and separate directly observed records from inferred bit completions.
##### Changes
*  Add E177 with four receiver views, masked wire records, direct MCS 6 directory CRC, MCS 42 outer headers and independent PN15 endpoints, and MCS 93 coverage and boundary diagnostics.
##### Scientific record
*  Paired 68 words across three formats. MCS 42 reached five unique held allocations with record end in the PN15 onset interval, including three without a short shifted match. MCS 6 recovered twelve fully observed CRC24 directories and confirmed the previously erased bit in frame 1008. MCS 93 held soft coverage reached 85.679 percent without a validated record boundary.
##### Validation
*  All 419 tests passed. Both isolated runs exited 0, changed two artifacts, and left canonical evidence untouched. Verified both output hashes, sixteen input hashes, 237 source ranges, bit-mask counts on 68 words, a separate CRC24 recurrence on all twelve direct prefixes, and the MCS 42 frame 4 header on both soft paths.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 463 active Python files. Four staged LFS pointers matched their artifacts.
##### Limitations
*  All observations share one archive capture. The newly direct MCS 6 directory was in the original calibration split. The MCS 42 record bodies retain erasures and two held ends allow at least one short shift. Complete FEC and payload semantics remain unverified.
#### [0.0.183] - 2026-11-22
##### Purpose
*  Test whether validated parity checks from three formats carry over to MCS 35 after soft observations increase coverage.
##### Changes
*  Add E176 scoring and measured common masks, holdout controls for systematic and parity offsets, a positive MCS 75 replay, and paired hard and soft coverage counts.
##### Scientific record
*  Four alignments for each of twenty source check families produced eighty candidates. None passed on 308 hard words or the matched 181-word hard and soft views. The eight known MCS 75 checks passed. On the paired holdout, the union still lacks 3650 systematic and 2565 parity bits.
##### Validation
*  All 418 unit tests passed. Two isolated executions returned exit 0 with two byte-identical artifacts and no canonical mutations. Rechecked thirteen input digests, all eighty support arrays, documentation links, and 37460 shared observations for the top soft fixed-zero candidate using a separate counter.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 461 active Python files. The four staged LFS pointers matched the numerical artifacts.
##### Limitations
*  The soft observations are from a single archive holdout group with the paired hard decisions derived from the same capture. Only the tested support mappings and fixed or calibrated affine offsets are evaluated. The MCS 35 channel code remains unresolved.
#### [0.0.182] - 2026-11-22
##### Purpose
*  Distinguish hard-symbol erasure from missing payload evidence and check MCS 35 record boundaries.
##### Changes
*  Add E175 with independent Code 5 axis transfer, archive soft-symbol cross-fitting, bit masks, PN15 controls, per-allocation directory observations, and range digests.
##### Scientific record
*  Surveyed 501 hard words and paired 205 with soft symbols. In one held group, 167 words reached 99.721% strong-margin coverage. Seven compact directories pass CRC24, eight comparable record chains close at independent PN15 boundaries, and five allocations satisfy both.
##### Validation
*  All 416 unit tests passed. Two final isolated runs match both output hashes. Rechecked 16 upstream artifact hashes, 35 archive range hashes, all ten passing prefix CRCs, NPZ array coordinates, and report links.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 459 active Python files. All eight staged LFS pointers matched the working artifacts.
##### Limitations
*  Hard and soft observations share the Qin capture. The soft holdout covers one whole group. Each word retains erasures in both codeword regions and the complete channel code and payload semantics are unresolved.
#### [0.0.181] - 2026-11-22
##### Purpose
*  Give the decoded Code 5 control records a standard per-frame export that distinguishes measured field bytes from derived geometry and incomplete observations.
##### Changes
*  Add E174 with independent rereads of Code 5 payload fields, per-bit observation and typed-field masks, three v2 JSON exports, a Draft 2020-12 schema and source provenance.
##### Scientific record
*  Audited 1037 frame records. Complete direct ground coordinates are available in 10 UT, 18 legacy and 907 Qin frames. The joint direct state permits 10, 18 and 903 slant ranges. The 102 partial ground positions retain their masks and null derived values.
##### Validation
*  All 415 unit tests passed. Both isolated outputs matched all five artifact hashes with no canonical changes. Draft202012Validator 4.26.0 validated all three collections and rejected a fabricated vector on an erased field. Rechecked 24 source hashes, all original v1 frame values, lengths and observed masks, coordinate bytes, and 931 slant ranges.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved files and parsed 457 active Python files. All ten staged artifacts and the new documentation links matched.
##### Limitations
*  The observed wire view begins after Code 5 descrambling. A masked byte does not assert unseen bits. The field bitmap covers this export only. H3 and light time are computations, and Qin and UT overlap.
#### [0.0.180] - 2026-11-22
##### Purpose
*  Test whether a short cyclic recurrence of negative-side phase predictions is visible in held positive-side harmonics of the original recording.
##### Changes
*  Add E173 measured positive-frequency projections, ordinal-aware lag controls, group-weighted matched comparisons, numerical receipts and branded plots.
##### Scientific record
*  On 1392 held frames the same-frame prediction improves normalized error by 1.317 to 1.357 percent of held power. The twelve-frame lag beats lags 8, 10, 14 and 16 in all six held groups and all four processing branches. Its direct advantage over fixed phase ranges from minus 0.056 to plus 0.095 percent.
##### Validation
*  All 413 unit tests passed. Two isolated science runs reproduced JSON 64e18130c3426fda9c9fcb7f4482ee5700c4247f7d4f6789cd2be1ffa2bfa795 and NPZ 5d2e64d3e21c8bcee6700e84ed35a1ceed092fcea1b77095ee515a1db863df6e. The figure reruns were byte-identical. Independently recomputed 60 held scores from the arrays and verified all 15 input hashes. Visually checked the 1600-pixel render.
*  git diff --cached --check and python tools/verify_project.py --staged passed. Checked 143 preserved evidence files and parsed 455 active Python files. All eight staged output digests, the SVG logo colors, and relative report links matched.
##### Limitations
*  The lag hypotheses were visible in prior exploration of this recording. The groups and processing arms share an RF capture. The observed recurrence does not identify a fixed schedule, allocation or message.
#### [0.0.179] - 2026-11-22
##### Purpose
*  Determine whether verified long-code checks or low-degree conditional parity shapes transfer to MCS 57.
##### Changes
*  Add E172 coordinate projection with GF(2) cancellation, matched-mask scoring, fixed-seed sparse signature search, measured MCS 66 controls, and candidate supports.
##### Scientific record
*  None of 224 nonempty mappings passed on 105 middle words across 16 held groups. Best nominal accuracy was 51.01 percent. The 3911 conditional nominations produced no repetitions within branches, while the matched method recovered three of four known MCS 66 triples.
##### Validation
*  All 412 tests passed. Isolated results reproduced transfer JSON e40bd833d99efda0bb8f09376081ba5a15adced665dca82ec2eece629a9464fa, support NPZ 4628b3ac071a449a673610c7913a0a724b8fe920669e44cb4c23203ee52dfaf3 and control JSON b4499a55abff7b584b1444fffdaaf18bdc4ea0e85d0fb5cc895f10488b2be6c4. Rechecked 15 and 5 pinned hashes, all 224 support shapes and 36 independently recomputed held scores.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved evidence files and parsed 452 active Python files. The six result pointers matched their run manifests.
##### Limitations
*  The tests cover specified half-lift maps and conditional triples or quadruples with one term per block. Other presentations, active systematic terms, and observation errors can defeat these searches. No MCS 57 FEC is established.
#### [0.0.178] - 2026-11-22
##### Purpose
*  Measure how the decoded H3 ground vector relates to Code 5 clock correction and independent receiver timing.
##### Changes
*  Add E171 group-weighted fixed-range and drift models, raw and archive clock comparison, RF propagation controls, JSON evidence, and a branded SVG and PNG figure.
##### Scientific record
*  Qin held RMS improves from 34371.55 ns to 640.03 ns with one geometric delay and a constant. The 480 MS/s short window yields 1.08 ns with two delays and a constant, but about 2.04 ns for all main multipliers with a free linear drift. Qin RF TOA and Doppler favor the published receiver site.
##### Validation
*  409 unit tests passed. Two isolated science runs reproduced JSON 1f92ececd242928ee984bec2bb455ba49b7db5f3224f3db585aec52765093e0d. Render runs reproduced SVG 027ee9f4ee8a235e510904eb68fcdc4d41f1e575c3f609de284ca0aaf57d9b81 and PNG b98c87f1188d318c5d7b91806105637eb497ea9b5d5756cb4da1730f407a3b4e. Verified 12 pinned input hashes, 1037 delay values, nine independently recomputed RMS scores and eight same-waveform bindings. Inspected the rendered figure at 1600 pixels.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved files and parsed 449 active Python files. Staged result and figure hashes, PNG size, SVG logo palette, and project links matched.
##### Limitations
*  A free clock drift can absorb geometric change and 480 MS/s spans only 22.7 ms. The multiplier does not establish a round-trip protocol. Qin and 250 MS/s overlap and the archive offers one ground point per capture.
#### [0.0.177] - 2026-11-22
##### Purpose
*  Determine the encoding and plausible geometry of the common Code 5 tail field in both independent capture families.
##### Changes
*  Add E170 with masked IEEE 754 extraction, observed record offsets, WGS84 and grid controls, and per-frame JSON. Register the preceding and current experiments in the evidence index.
##### Scientific record
*  Read two distinct 192-bit position vectors. Both lie on the WGS84 ellipsoid and match H3 centers within 3 nanometres in ECEF. The frozen field was fully observed in 374/416 non-overlapping Qin held frames and 18/18 independent 480 MS/s frames.
##### Validation
*  python -m unittest discover -s tests passed all 407 tests. Two isolated runs reproduced SHA-256 b9c89350ba16e6becc561a0a019eb9c1c4e016c218f3defeaa62377c31afca13 and zero canonical evidence mutations. Rechecked 17 input hashes, all 1037 exported byte sequences and masks against archived words, and the WGS84 ellipsoid equation independently.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved evidence files and parsed 446 active Python files. Both staged LFS pointers and all E170 local Markdown links matched.
##### Limitations
*  The two unique coordinate values represent two capture families. Repeated frames are dependent. Grid identifiers are computed from the measured vectors, several resolutions share the same center, and the point operational role remains unknown.
#### [0.0.176] - 2026-11-22
##### Purpose
*  Test whether measured MCS 57 systematic bits describe the same outer records with and without an initial compact prefix.
##### Changes
*  Add E169 full closed-geometry extraction, measured bit masks, positional outer-record controls, complete raw allocation replay, and the tested prefix branch with explicit CRC24 state.
##### Scientific record
*  Re-extracted 14055 words across 476 allocations. Hard held endpoints matched 23/35 from byte zero and 15/30 after the prefix. Four archive prefixes passed CRC24 and compact grammar. Five of six raw nearest-point chains closed against the masked PN15 onset and two also closed with strong margins.
##### Validation
*  405 unit tests passed. Two isolated E169 runs matched JSON SHA-256 ae421a5175ee32337718bb76f23f2b5aebf7a41ec4e8b4c09c4b09a8658c9d61 and NPZ SHA-256 dbdd12ededd74457053292c011b7d206dc1ea3e3a9d75541f3221dad96670e29. E166 reran with identical source-output hashes. Recomputed 197 measured headers and 151 prefixes from the NPZ, checked 18 input hashes and 106 archive receipts, and found zero canonical evidence mutations.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved evidence files and parsed 444 active Python files. All 12 staged LFS pointers match their run manifests.
##### Limitations
*  The six raw allocations informed the prefix hypothesis. All six raw prefixes failed the frozen CRC24 under nearest-point decisions. Archive soft and hard symbols share RF observations. The codeword parity, record footer and unknown payload remain unresolved.
#### [0.0.175] - 2026-11-22
##### Purpose
*  Use the verified MCS 92 partial graph to correct measured headers while testing the missing parity families in a sparse two-puncture representation.
##### Changes
*  Add E168 raw-channel min-sum replay, registered PN boundary checks, modulation-symbol-held header witnesses, three sparse lift candidates, and 1807 previously unassayed interior word coordinates.
##### Scientific record
*  The raw headers map to 313, 68, and 104 bytes, each within its masked independent PN onset. Seven altered head bits repeat under one-symbol withholding. Registered PN errors decrease from 28 to 11. No full sparse candidate reaches zero syndrome and no remaining orbit meets the frozen threshold.
##### Validation
*  python -m unittest discover -s tests passed 402 tests. Isolation matches JSON SHA-256 83e953a49f3dcc51d53655a2712b5c19a8a739df209d71af3de4fac901646d28 and NPZ SHA-256 f2785460f3db360bcadf69999e1c2a76e2453ff4c73dfc41b232c6d129b01e50. Rechecked all 13 input hashes, three exported headers, seven symbol witnesses, and 1807 interior selections.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved evidence files and parsed 442 active Python files. Both staged LFS pointers match the reproduced result hashes.
##### Limitations
*  The three raw words were already inspected during method development. The accepted graph remains rank 2048, and the read lengths are local checked values rather than fully validated words. The algebraic ranks of the sparse candidates do not show that those codes were transmitted.
#### [0.0.174] - 2026-11-22
##### Purpose
*  Transfer verified MCS 70 parity families into MCS 92 and measure their ability to predict held modulation bits.
##### Changes
*  Add E167 punctured-coordinate projection, bounded leading-tap search, archive and raw held controls, binary rank results, and masked-symbol erasure replay.
##### Scientific record
*  Five families verify on held middle words with parity rank 2048. On the raw 250 MS/s samples, 285/302 withheld PN15 values agree and 52/53 naturally missing PN15 proposals agree. The remaining 1280 check ranks are unverified.
##### Validation
*  python -m unittest discover -s tests passed 400 tests. All four isolated output pairs match. Transfer JSON bd4585b5c32e6527054e957c77514b05199ba2e6c0977e329b5827d7b8a0e273 and support NPZ f922db2914c564372db1e1926edd7532e2be026dbdc49471fee37f31f44183a3. Erasure JSON 9bd923cc04b5911dc569a782f0511c8505d44058232d6d35688ebd06e8868622 and NPZ 6ab3e3bb0e6b00d555dab74d031c7f889913cb3d167687686517a15a32b6afb1. Rechecked 8 inputs per stage, independent parity rank and the two PN proposal counts.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved evidence files and parsed 440 active Python files. Both staged numerical support and recovery pointers match the verified output hashes.
##### Limitations
*  Three raw words have a reference for their registered PN window only. Other values are candidates or comparisons to hard observations. Complete MCS 92 re-encoding, unknown protocol fields and physical transmitter code representation remain unverified.
#### [0.0.173] - 2026-11-22
##### Purpose
*  Read directly observable MCS 92 outer records and test their extents without using candidate header symbols in the padding fit.
##### Changes
*  Add E166 with full visible MCS 92 archive extraction, masked byte-grid PN15 onsets, fixed inner anchors, historical footer controls, same-waveform raw checks, JSON and packed observation masks.
##### Scientific record
*  Recovered observable spans in a 237-allocation, 3239-word census. Eleven of 29 scored nonoverlap held record chains agree exactly with masked PN15 onsets. Twelve 68-byte held records have 23/672 fixed inner-anchor mismatches. Raw candidate 2 independently supports 68 bytes, while paired Qin hard output reads 78 bytes.
##### Validation
*  python -m unittest discover -s tests passed 395 tests. Isolated JSON SHA-256 36c91ce746cfbb892f095da0665c5762e8d316aa95ada029b9bdb829f1725481 and NPZ SHA-256 00d80487a7756fdf46aaa6d0bf2a1734bae057f732916895448eed78f8561bc3 are byte-identical. Rechecked 18 input hashes, 62 archive pages, all 29 held masked suffix likelihoods, and serialized short-record values and masks.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved evidence files and parsed 436 active Python files. Both numerical LFS pointers match the verified output hashes.
##### Limitations
*  MCS 92 has no full channel code or verified payload integrity class. Some candidate chains do not close. Same-waveform hard and soft results share source data. The fixed anchor and suffix observations do not assign unknown bit values.
#### [0.0.172] - 2026-11-22
##### Purpose
*  Determine which external LEO upper-edge pilot windows share documented frame epochs and whether one receiver predicts the other within held frames.
##### Changes
*  Add E165 with exact source-coordinate pairing, held two-frame groups, archived ordinary and robust frequency transfer, cross-receiver pilot phase transfer, matched controls, and a reproducible JSON.
##### Scientific record
*  42 pairs are eligible in three visits. Only DS9 visit 3 RX0 to RX1 beats all baseline and group permutations for both frequency fits. Its five-row phase branch gains 0.02958 with one of 74 row controls at or above it. Other settings do not establish bidirectional replication.
##### Validation
*  python -m unittest discover -s tests passed 393 tests. Isolated runs both produce SHA-256 bba52ecc25d1c07680e7191925c6708881c3b927db6dd2bf39acbdbd6bfb0ef8. Rechecked 13 external file hashes, 96 held peer scores, and all 18 common-phase injection directions.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved evidence files and parsed 434 active Python files. The staged numerical LFS pointer matches the verified result hash.
##### Limitations
*  The analysis uses frequency-domain matched-pilot matrices and archived time coordinates. It verifies conditional transfer in a weak receiver direction for one visit and does not provide unknown payload, independent epoch accuracy, or native continuous IQ.
#### [0.0.171] - 2026-11-22
##### Purpose
*  Estimate whether a common receiver frequency axis or measured within-band timing slope explains the moving line and the two periodic sidebands.
##### Changes
*  Add E164 full-passband persistent-line scan, two-reference affine predictions, harmonic half-band projections with cross-side timing tests, JSON and NPZ records, and a branded vector figure.
##### Scientific record
*  Two persistent peaks meet the frozen scan threshold before and after the event. The two-anchor affine predictors do not consistently improve held scores. All three component pairs retain positive cross-split frequency products after measured timing correction in both lags and taper settings.
##### Validation
*  python -m unittest discover -s tests passed 391 tests. Full replay results match JSON SHA-256 0ef83a74fb0d88af3c2169162450b84c7aa9c5ab0357e24d8392c25e83d7e7f9 and NPZ SHA-256 f2733f061c0aebd1a9bcaf584ae4c611d1fa7aba96dcb93f54a5eb1d95c9de34. Rechecked seven input hashes, exact projection recombination to 1e-12, and 138 timing triples. Visually checked the 1600 by 784 PNG and verified the SVG master logo geometry.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved evidence files and parsed 432 active Python files. Both staged numerical LFS pointers match the verified output hashes.
##### Limitations
*  The references may have their own drift and their RF origin and signal-chain locations remain unknown. The experiment conditions on one recording and a restricted timing model. The calibration control modulates saved complex projections rather than raw RF.
#### [0.0.170] - 2026-11-22
##### Purpose
*  Validate the order and coverage of MCS 66 directory spans using independently decoded downstream allocation bytes.
##### Changes
*  Add E163 ordinal feasibility with withheld target onsets, measured hard and soft comparisons, archived MCS 70/85/88 decoding, and byte-level JSON.
##### Scientific record
*  422 of 487 downstream codewords pass masked and ordinary replay. All 59 comparable held directory spans agree with decoded headers. Five fully decoded allocations and two trailing records are outside the corresponding directory. A held MCS 92 header candidate has a 68-byte extent supported by the terminal PN15 onset.
##### Validation
*  python -m unittest discover -s tests passed 389 tests. Both result pairs are byte-identical with SHA-256 0420fabd2e892ff0a8669191b0f2fac17236d2d9ac598f83db25b2a1076853d0 and 9193f7e2ffdc0c4b63893e10ff893307f4442af8dd15557e02ba1e90b6dfb89e. Rechecked 16 and 12 input hashes, 128 soft pages, each withheld ordinal path by enumeration, dimensions and zero tails.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved evidence files and parsed 429 active Python files. Both staged LFS pointers match the verified result hashes.
##### Limitations
*  Coverage is constrained by one published Qin acquisition, unverified words, nonunique ordinal paths, and incomplete directory listings. The MCS 92 result provides a header and extent candidate only.
#### [0.0.169] - 2026-11-22
##### Purpose
*  Transfer the complete MCS 66 receiver from the original wideband captures to the archived Qin predecision constellation data.
##### Changes
*  Add E162 with coupled masked and unmasked waveform replay, independent re-encoding, and JSON for verified systematic bytes, directory CRCs, record extents, and unresolved words.
##### Scientific record
*  Verified 255/257 complete channel words, including 157/159 group-held words and seven words whose hard-decision baseline failed. In group-held allocations, 18 directories pass CRC24 and 109 outer records are fully within the recovered allocation prefix.
##### Validation
*  python -m unittest discover -s tests passed 386 tests. Both isolated runs returned result SHA-256 f28aa30d82e0262aa5dedfb8785340dbce86ffc4b93a55dd1b31c0cb3841b953 and zero canonical mutations. Rechecked 11 input hashes, all 25 directory CRCs from the byte export, and each reported record extent.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 preserved evidence files and parsed 426 active Python files. The staged LFS pointer matches the verified result hash.
##### Limitations
*  Only full independently verified words are exported. The two failed soft words are retained, including one with zero hard-branch syndrome. These are records within one Qin acquisition, with unknown payload semantics and some discontinuous allocations.
#### [0.0.168] - 2026-11-22
##### Purpose
*  Measure what predecision frequency samples add for unresolved MCS 57 and 92 on matched frame and resource coordinates.
##### Changes
*  Add E161, comparing hard decisions and predecision samples over 17 cached Qin groups with disjoint symbol scoring, frozen control checks, linked reports, and retained run evidence.
##### Scientific record
*  In 198 frames and 790 assayed words, two previously unregistered MCS 92 terminal words show PN15 stops. Odd-symbol validation finds 324/329 template matches where the hard decisions are missing. MCS 57 long-fold errors remain and unshifted MCS 66 checks do not transfer to MCS 92.
##### Validation
*  python -m unittest discover -s tests passed 384 tests. Reviewed and confirmation JSON SHA-256 0958ac2fdbc5f1ed31781d01756d1277bc654ea1d4e26d29b6ac2c60e6e3763e and NPZ SHA-256 b568d8afc7b04d4e7a2cf0846f8e6814ada8224c4dc29827bacdd5567560ace4 match. Rechecked 12 input hashes and 286 cached page hashes and independently recounted 329 validation bits with five differences from the NPZ.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 424 active Python files. Both reviewed output pointers match their local LFS hashes.
##### Limitations
*  The archives share one acquisition. The selected data cover available soft pages of the pinned MAT revision. The evidence verifies guarded padding windows and does not resolve the two channel codes or unknown payloads.
#### [0.0.167] - 2026-11-22
##### Purpose
*  Test format continuity and differences between the independent legacy capture and modern Code 5 grouped records.
##### Changes
*  Add E160 with frozen legacy unit reads, groupwise holdout, modern ordinal controls, and real 480-to-25 MS/s waveform replay.
##### Scientific record
*  The nine legacy holdout records contain 42 nonfirst units following the whole-record modulo-four sequence and 21 groups with a repeated shared value. Five held nonfirst units transfer both coarse and fine coordinates through software-limited raw IQ with 55/55 matching bits.
##### Validation
*  python -m unittest discover -s tests passed 381 tests. Reviewed and confirmation artifacts match SHA-256 d13f2479433c0e434e05bff9c544a10612590234d84e85793c99b349559ef21e. Rechecked 19 input hashes and both manifests show no canonical mutations.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 422 active Python files.
##### Limitations
*  The old fine-field location and scale have ordering-equivalent alternatives. Software-limited replay uses the known old record extent and does not create an independent LEO capture.
#### [0.0.166] - 2026-11-22
##### Purpose
*  Check whether the E158 integer coordinates can locate real H2 allocations or the separately measured terminal boundary.
##### Changes
*  Add E159 with CRC-layout geometry, observed terminal receipts, calibrated shifts, whole-cycle matched donors, and preview/target comparisons.
##### Scientific record
*  The valid Qin holdout contains 294 records, with 88 showing coordinates at or after the measured payload end under a minus-eight-symbol shift. The matched 216-record same-frame mean distance is 29.78 symbols against a donor median of 29.94. The last coordinate has 78.96-symbol held MAE against a 53.42-symbol calibrated H1-size baseline.
##### Validation
*  python -m unittest discover -s tests passed 377 tests. Both isolated final runs pass with no canonical mutations and matching JSON SHA-256 90f66d991c05a2031816d4391e88af32e7a2424afa16cbc9331542ffec1ee747. Recomputed all 16 input receipt hashes.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 420 active Python files.
##### Limitations
*  The results constrain a fixed-origin association with the tested allocations, not all possible record functions. Internal same-modulation boundaries use CRC descriptors. The nine complete 250 MS/s frames overlap Qin evidence.
#### [0.0.165] - 2026-11-22
##### Purpose
*  Resolve a four-bit within-group coordinate and test which adjacent-group conditions explain the footer high bit.
##### Changes
*  Add E158 with coarse and fine position checks, shifted-bit controls, direct-observation masks, finite fine-position inference, and whole-period flag transfer.
##### Scientific record
*  Scale four preserves order and the numerical grid in 464/464 Qin held records and 10/10 original 250 MS/s records. All 542 directly observed zero-gap cases clear the preceding high flag. The threshold model has 89.64 percent held balanced accuracy. Ten erased fine-position bits agree with FEC references.
##### Validation
*  python -m unittest discover -s tests passed 374 tests. Two isolated runs with no canonical mutation produced SHA-256 32d09552fb39f512f6fd0ed4f358555d1729de1abecdf0fd48ee60e0caf7a8eb. The 28 input receipt hashes were recomputed and 106 Qin cache pages agreed with prior records.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 418 active Python files.
##### Limitations
*  The 302-position constraint is numerical. It does not align the coordinates to actual RF symbols. The high flag is only partially characterized. Qin and the 250 MS/s recording overlap; the independent 480 MS/s observation has a different format.
#### [0.0.164] - 2026-11-22
##### Purpose
*  Extend validated Code 5 record extents into the packed unit structure and test masked recovery.
##### Changes
*  Add E157 with independent ordinal-to-footer checks, a finite segmentation decoder, per-field inference receipts, and LEO geometric replay.
##### Scientific record
*  All 464 grouped Qin holdout records and ten 250 MS/s records match. The rule recovers 269 actual erased bits across 223 holdout records with zero disagreements. One upper-edge ideal projection recovers five footer bits given its packed start. Lower-edge examples remain ambiguous.
##### Validation
*  python -m unittest discover -s tests passed 371 tests. Two isolated runs match JSON SHA-256 c2a871fe4fd6b72ef80777a803c2d9572a842cec392fa416ef61dfaada90e11c with no canonical mutations. Recomputed 26 input receipts and verified 106 Qin pages against E100 and E141.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 416 active Python files.
##### Limitations
*  The packed format excludes the independent 480 MS/s legacy variant; Qin and 250 MS/s overlap. Field semantics and footer top bits remain unresolved. The geometric replay does not establish a native LEO decode.
#### [0.0.163] - 2026-11-22
##### Purpose
*  Locate the H1 information available from complementary native LEO receivers and test raw-sample parity transfer.
##### Changes
*  Add E156 with pilot-only channel fitting, whole-frame phase calibration, frozen BPSK waveform scoring, paired parity, and conditional Code 5 sign receipts.
##### Scientific record
*  The paired H1 union sees five coded offsets with rank four and parity c14 XOR c15 XOR c16. None of the eight held settings strictly beats both an independent constant and all within-group circular shifts. Common Code 5 candidate signs do not reproduce across the group swap.
##### Validation
*  python -m unittest discover -s tests passed 368 tests. Recomputed eight project and eight external input receipts. The two successful isolated runs yielded identical JSON SHA-256 7108291b5d769d913622dc1a9afca397901a628e5e10a77368ac12150fc1ec81 without canonical mutations.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 414 active Python files.
##### Limitations
*  Channel extrapolation and carrier coordinates are conditional on the frozen model. Even perfect geometry leaves four first-prefix solutions and no fixed source input bit. Code 5 signs do not establish a current native allocation or payload.
#### [0.0.162] - 2026-11-22
##### Purpose
*  Separate shared short-time motion of the moving narrow line and periodic sidebands from a uniform receiver-wide frequency shift.
##### Changes
*  Add E155 disjoint-sample frequency estimates, whole-group holdout, Hann leakage control, fixed-reference model comparisons, and projected-background injections.
##### Scientific record
*  The moving line and periodic sidebands show positive cross-split products at 42.7 and 85.3 ms. The +13 kHz reference remains weakly negative under Hann taper; the -600 kHz direction is unstable. A single additive frequency shift and a single fractional baseband scale fail to explain the two fixed references together.
##### Validation
*  python -m unittest discover -s tests passed 365 tests. Matched formal/confirmation JSON SHA-256 45092f7e111a0b24b7d38a63b36de51d2b84e5b74b086b899d81ac26343f8992 and NPZ SHA-256 5734f3124b47bc1d83ece8f4a404208362e16c02f47446bc0e9ce26a14265436. Recomputed all 11 input hashes.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 412 active Python files.
##### Limitations
*  All windows share one event. The origin of the fixed lines is unverified, and the control models omit unknown mixing and frequency-dependent receiver effects. Injections measure the projection estimator only.
#### [0.0.161] - 2026-11-22
##### Purpose
*  Identify which low bits in the outer length field predict a change in the first child header, and test adjacent fragment size closure.
##### Changes
*  Add E154 with hashed evidence, whole-frame splits, masked Qin transfer, conditional length controls, and a documented null result for adjacent joins.
##### Scientific record
*  For held B8 records, bit 0x04 set versus clear gives 0/21 versus 14/14 first-anchor matches in the 250 MS/s recording and 1/121 versus 105/313 in nonoverlapping Qin groups. Same-allocation forward joins match 0/14, reverse controls 0/13.
##### Validation
*  python -m unittest discover -s tests passed 361 tests. The formal and repeat E154 runs exited zero with no canonical mutations and identical JSON SHA-256 bf891b905ec511cf7f0dd16ae11f43c2680ed495ce1b4b9c25e6e970c0f549ac. Recomputed all 19 input receipt hashes.
*  git diff --cached --check and python tools/verify_project.py --staged passed. The verifier checked 143 byte-exact evidence files and parsed 410 active Python files.
##### Limitations
*  The low-bit association is observational and permits exceptions. Qin uses first-word hard decisions and retains erasures. An adjacent join failure does not establish how segments map across allocations or what the unanchored bytes represent.
#### [0.0.160] - 2026-11-22
##### Purpose
*  Independently test the unresolved first allocation on weak tick 14 with the recovered complete channel code.
##### Changes
*  Add E153 per-symbol joint bit scoring for 7,680 transmitted checks, withheld-symbol full decoding, wrong-offset controls and known-word digital injection.
##### Scientific record
*  All six strong words pass the full decoder and hidden-symbol waveform test. None of the 80 weak branch-word tests pass, including 36 on tick 14. The same soft-score gate passes only 2/8 settings on both tick 14 and known tick 11. Known injected words rank correctly in two of three weak backgrounds at eight times nominal pilot gain and three of three at sixteen times.
##### Validation
*  357 unit tests passed. Both isolated runs produced identical JSON SHA-256 3344ced90a3fb57db275bb307a94fb37a5fe54cd35d567f0456ca9876ee899a6 with zero canonical mutations. Verified 19 pinned source hashes, held-symbol counts, score controls, injection outcomes and staged baseline integrity.
##### Limitations
*  The test branches share a recording. Synthetic injection uses its known amplitude and fixed estimated channel. Weak failure neither validates nor excludes the tick-14 MCS 70 hypothesis.
#### [0.0.159] - 2026-11-22
##### Purpose
*  Use native LEO decisions for whole-visit validation and test whether measured coordinates constrain the Code 5 optional record.
##### Changes
*  Add E152 complete-visit transfer on both receivers and agreement masks, cyclic misalignment and constant-sign controls, and native Code 5 optional hypotheses verified against frozen coordinate inputs.
##### Scientific record
*  Both visit directions fit the public 10-bit prefix under fixed coordinates. Shift three and the constant-sign model give identical predictions. On 17 of 23 DS9-last frames the conditional 24-byte-directory Code 5 structure has at least 64 candidates; DS9-middle supplies a counterexample.
##### Validation
*  All 355 unit tests passed. Two isolated E152 runs yield byte-identical JSON with SHA-256 4d3070b2dfbfe197a66673dda8f946d886a170284c6d2f0f161f06d263a8275a and zero canonical mutations. Independently verified all source hashes, held error counts, exact codebook alias, and staged integrity.
##### Limitations
*  The source is native hard decisions, with no full H1 or CRC coverage. Code 5 uses known resource geometry, assumed record length and cross-symbol phase continuity. No complete optional identifier is read.
#### [0.0.158] - 2026-11-22
##### Purpose
*  Explain the shared identifier structure of the four optional entries and measure erasure and narrowband observability.
##### Changes
*  Add E151 masked recovery, independent old-format and shifted-offset controls, and direct systematic-bit projections into the 12 LEO window geometries.
##### Scientific record
*  All 746 long records agree with a shared 13-bit ID value, tag order, and low-bit rule. The 145 Qin held records with real erasures uniquely recover all 187 missing bits. All 17 held 480 MS/s records match, including five reversed cases. Ideal 25 MS/s lower and upper edge projections recover 245/307 and 177/307 Qin held records.
##### Validation
*  All 352 unit tests passed. Two isolated E151 runs produced byte-identical JSON SHA-256 fa429b09a13804eee556d13ff9ee46785ca113dcb86383e15ac8a8b5263101c0 with zero canonical mutations. Verified all 17 pinned inputs, staged integrity, and independent aggregate checks.
##### Limitations
*  All naturally missing bits are fixed structure positions. The wider LEO projections use known record positions and Qin systematic bits. The optional ID semantics and native 25 MS/s decoding remain unverified.
#### [0.0.157] - 2026-11-22
##### Purpose
*  Compare a common termination with separate sideband and moving-tone edges and measure delay sensitivity against the empirical background.
##### Changes
*  Add E150 profile likelihood improvement tests, simultaneous stratified residual injections, auditable per-draw statistics and a branded sensitivity figure.
##### Scientific record
*  An approximately 1 ms sideband delay meets the conditional threshold in one binning phase only. No setting detects a moving-tone delay. Injected sideband delays of either sign at 5.33 ms are detected at least 95.99 percent of the time. The moving-tone settings remain below 90 percent at 10.67 ms.
##### Validation
*  All 348 unit tests passed. Two isolated scientific runs produce byte-identical JSON and NPZ with zero evidence mutations. Recomputed every empirical threshold, p value, and injection detection fraction directly from the archive. Verified staged evidence and inspected the SVG-based PNG at 1600 px.
##### Limitations
*  There is one measured event. Results and sensitivity depend on the fixed response and paired residual model. Unknown receiver group delays and the lack of simultaneous independent IQ leave hardware attribution unresolved.
#### [0.0.156] - 2026-11-22
##### Purpose
*  Measure the sensitivity of unresolved MCS cyclic-fold checks to receiver decisions.
##### Changes
*  Add E149 raw symbol and soft-distance replay, seven same-waveform Qin pairs, fixed PN and wrong-pair controls, and reproducible JSON and NPZ outputs.
##### Scientific record
*  Replayed 7 MCS 57 and 3 MCS 92 words. In four paired MCS 57 words, 200 of 11,264 shared posterior bits and 38 of 88 visible 128-bit folds disagree. Known PN windows also exhibit large fold error rates. MCS 92 raw PN differences fall from 53 to 28 of 1,536 after frozen gain refinement.
##### Validation
*  All 346 unit tests passed. Two isolated E149 runs produced byte-identical JSON and NPZ with zero canonical mutations. Verified the 21 pinned input hashes, six Qin page receipts, direct NPZ comparison counts, and staged integrity.
##### Limitations
*  The paired processing paths share the received waveform and some error events. Only the fixed PN test windows give a known bit reference. The outputs do not establish a payload encoder.
#### [0.0.155] - 2026-11-22
##### Purpose
*  Prioritize measured recovery experiments for all seven MCS labels without a verified encoder or shortened core.
##### Changes
*  Add E148 three-source H2 and boundary inventory, an erasure-aware exact affine fold test, repeat and wrong-pair controls, and independent run receipts.
##### Scientific record
*  Qin MCS 57 declares 14,330 words; 14,055 close the allocation boundary and both folded layouts conflict in every output block on the assayed last words. MCS 92 predicts 23/43 and 13/23 held folds with conditional padding, without stable advantage over wrong-pair controls.
##### Validation
*  All 343 unit tests passed. Two isolated runs produced identical JSON SHA-256 3dbd3fd994a4bddd743fb0114da1ab0496b9c67dff3d23695ee0674ee89e638e with zero canonical mutations. Verified 25 pinned artifact and manifest hashes, 106 archived page receipts, and the staged evidence check.
##### Limitations
*  This assay tests two fold lengths and exact affine prediction on the retained points. A constellation coordinate can contain a wrong hard decision. The 250 MS/s H2 audit overlaps the Qin capture and does not yet independently score the target payload symbols.
#### [0.0.154] - 2026-11-22
##### Purpose
*  Quantify how two known Code 5 time expressions constrain naturally missing bits and single-bit errors.
##### Changes
*  Add E147, its regression tests, isolated evidence, and a research route spanning waveform, control records, coding and content.
##### Scientific record
*  The joint clock constraints uniquely complete all 260 naturally incomplete Qin time-field combinations, including 88 incomplete GPS tags. All 104,118 injected flips are detected and 1,733 have ambiguous repairs. All 699 distinct same-group wrong-clock pairs are rejected.
##### Validation
*  Python unittest discovery passed all 340 tests. Two isolated E147 runs exited zero with identical result SHA-256 f7b29810adc1695cef18161df2d047330a77cea34f40c96d2fe4bad3bb32a852 and zero canonical mutations.
*  python tools/verify_project.py --staged passed. Verified both staged LFS pointers, all nine E147 artifact input hashes, and the aggregate cohort counts.
##### Limitations
*  The first-record location is reference-assisted. Faults are injected after channel decoding. Qin and 250 MS/s observations overlap, and native narrowband performance is untested.
#### [0.0.153] - 2026-11-22
##### Purpose
*  Apply consistent spacelibre identification throughout the interim paper.
##### Changes
*  Move the existing palette-themed official mark into the shared page-header renderer and regenerate the signed PDF.
##### Scientific record
*  The change concerns page branding. The scientific text, data, figures and tables retain their existing evidence.
##### Validation
*  337 unit tests passed. Verified one identical logo per page at fixed coordinates across five pages, visually inspected the header renderings, and checked byline, links, figure captions and byte-identical regeneration.
##### Limitations
*  The resulting signed PDF is archived locally.
#### [0.0.152] - 2026-11-22
##### Purpose
*  Add the requested author name, correspondence address and public project link to the interim paper.
##### Changes
*  Set the byline and PDF author metadata, link the email and repository, update the Chinese summary and README, and render the signed edition to a separate filename while the previous PDF is open.
##### Scientific record
*  This is an attribution and availability update. The eight figures, five tables, decoded JSON datasets and scientific claims retain their previous evidence.
##### Validation
*  337 unit tests passed. Verified the visible byline and PDF author metadata, mailto and GitHub link targets, all captions and table titles, bounds on five pages and byte-identical rerendering. Reviewed the title and data availability pages visually.
##### Limitations
*  Affiliations, funding statements and venue remain unspecified. The signed edition is archived locally.
#### [0.0.151] - 2026-11-22
##### Purpose
*  Replace progress-oriented prose with a self-contained research article on recorded frames and interpreted control fields.
##### Changes
*  Describe acquired samples, resource and byte intervals, directory grammar, and field bit offsets. Add eight source-linked figures, five data tables, and three JSON cohorts under a Draft 2020-12 schema.
##### Scientific record
*  The supplement preserves 10 UT, 18 legacy and 1,009 Qin records with capture-family overlap, raw header words, checked byte boundaries, CRCs and direct-bit counts. Figures use measured or archived values. No new RF acquisition or decoded field semantics were added.
##### Validation
*  337 unit tests passed. Draft 2020-12 schema and cross-field assertions passed for 1,037 records. Verified 27 source hashes and 20 supplement hashes, all eight figure captions and five tables. Inspected all five PDF pages and verified byte-identical rendering.
##### Limitations
*  The historical corpus has shared RF evidence and erasures. WGS84 height is derived in the UT file. Author details, funding, and publication venue are pending.
#### [0.0.150] - 2026-11-21
##### Purpose
*  Show the measured track with absolute ellipsoidal height labels, including the first point.
##### Changes
*  Plot absolute WGS84 height in metres, distinguish the first point in blue, and draw rising segments and the endpoint height change in red.
##### Scientific record
*  The ten input positions and their derived heights remain byte-identical to v0.0.149. The plotted first and last heights are 445702.235828 m and 445702.550049 m.
##### Validation
*  337 tests passed. Verified all ten labels, nine red segments, figure digests and PNG rendering. Confirmed the regenerated height JSON is byte-identical.
##### Limitations
*  The vertical axis is zoomed to the observed 0.314221 m change. Chart labels retain three decimal places for display; actual absolute accuracy was not independently measured.
#### [0.0.149] - 2026-11-21
##### Purpose
*  Give each decoded ECEF position a traceable height relative to a defined Earth ellipsoid.
##### Changes
*  Add a reproducible WGS84 height conversion, a per-point JSON linked to the original ECEF records, and an SVG and PNG height profile.
##### Scientific record
*  The same ten decoded positions yield 445702.235828 m to 445702.550049 m with a 0.314221 m endpoint change over 49.332615 ms.
##### Validation
*  337 unit tests passed. Independently compared all ten computed heights to Bowring (maximum 0.000688365 m) and verified numerical ECEF round-trips below 1.4e-9 m. Also checked pole and equator cases, source and result hashes, and rendered PNG.
##### Limitations
*  The transformation assumes the decoded Earth-fixed coordinates can be referred to the WGS84 ellipsoid. Displayed digits and numerical cross-checks do not establish absolute height accuracy.
#### [0.0.148] - 2026-11-21
##### Purpose
*  Make the ten decoded ECEF states visible as a short ordered track.
##### Changes
*  Archive a reproducible equal-scale 3D plot and its displacement-time projection in SVG and PNG, and link the plot from E014.
##### Scientific record
*  Ten source positions span 49.332615 ms and 359.576249 m end to end. Connect observed records in timestamp order without adding samples or fitting an orbit.
##### Validation
*  337 tests passed. Independently verified the decoded input hash, the position count, endpoint displacement, time span, and both artifact hashes. Inspected the rendered 1800 by 971 PNG and the themed official SVG logo.
##### Limitations
*  The line describes only the observed short span. Intermediate points and orbital propagation were not computed.
#### [0.0.147] - 2026-11-21
##### Purpose
*  Keep the E014 JSON faithful to the received Code 5 fields and their validation.
##### Changes
*  Remove historical output matching and orbit catalogue enrichment from the exporter. Freeze the validated 15-bit identifier read by offset, retain the previous evidence, and archive the new receiver and export runs.
##### Scientific record
*  Under a child-process file-open audit that rejects orbital inputs and previous decoded runs, the same UT capture yields 10 records, 10 directory CRC24 passes and 38 exact-parity Code 5 words. All measured fields agree with the prior export when compared afterward.
##### Validation
*  337 unit tests passed. The synthetic two-word control returns independently encoded identifiers 42 and 43. Checked the new JSON input hashes and observed both decode process audit markers.
##### Limitations
*  This is a replay of the same 250 MS/s capture using frozen Code 5 and CRC parameters. The complete identifier width and remaining record semantics are unresolved.
#### [0.0.146] - 2026-11-21
##### Purpose
*  Provide a readable JSON example and a two-command offline reproduction from the recorded 250 MS/s IQ.
##### Changes
*  Add the E014 control-record exporter, reproduction instructions, and three immutable run records for the receiver replay and two JSON exports. Store the numeric JSON and IQ-derived NPZ in LFS.
##### Scientific record
*  The same 50 ms capture yields 10 H1/H2 CRC pairs, 38 exact-parity Code 5 words, and 10 directory CRC24 passes. Export measured GPS, ECEF, frame clock and fleet number separately from historical NORAD association.
##### Validation
*  336 unit tests passed. Verified 183 original paths, 143 byte-exact evidence files, 70 dependency snapshots and eight exact WAV slices. Fresh resampling and both E014 artifacts match frozen hashes. All 10 exported records agree with the relevant archived field receipts. Both JSON exports are byte-identical.
##### Limitations
*  Same capture replay, overlapping with the Qin archive. One OFDM frame is clipped. Unresolved fields and both original narrowband identifiers remain unknown. Full reproduction needs the local frozen artifacts.
#### [0.0.145] - 2026-11-21
##### Purpose
*  Consolidate the v0.0.144 evidence into an IEEE-style interim paper and distinguish public findings, replications, and project contributions.
##### Changes
*  Add the five-page English draft, editable source, deterministic PDF renderer, Chinese abstract and attribution table, and reproducibility index.
##### Scientific record
*  Preserve capture overlap, validation units and negative results. Report measured Code 5 fields, additional MCS models, Code 28 cross-capture witnesses, and native narrowband limits with traceable citations.
##### Validation
*  336 unit tests passed. Checked principal numerical claims against archived JSON. Rebuilt PDF byte-identically and reviewed the five rendered pages. Verified the 199-word abstract, 13 reference entries, 15 PDF links and local artifact links.
##### Limitations
*  The paper is an interim draft, uses the IEEE journal article structure, and leaves author details and venue-specific submission formatting pending. No new decoding or RF evidence was added in this release.
#### [0.0.144] - 2026-11-21
##### Purpose
*  Extend the cross-capture Code 28 recovery using native soft constellation information and test the four-corner hard-decision hypothesis.
##### Changes
*  Add E146 soft reliability erasures, quadrant-domain solver, masked parity replay, tests and experimental records.
##### Scientific record
*  Two of six available soft words uniquely decode with the frozen generator after erasing the weakest quarter of core bits. Separate block masks predict 10424 received parity bits exactly and the known PN15 intervals lose 17 errors. The 49 four-corner words remain incompatible under the tested constraints.
##### Validation
*  336 tests passed. Four isolated runs exited 0, paired artifacts were byte-identical, and independent checks verified masks, per-block outcomes, controls and links.
##### Limitations
*  Soft inputs come from the same Qin capture and available cache groups. Witness selection follows the full scan. The 256-bit gap and general decoder performance remain unresolved.
#### [0.0.143] - 2026-11-21
##### Purpose
*  Test the old-capture Code 28 encoder on the Qin archive and give an evidence-based decoding census.
##### Changes
*  Add a 67-frame transfer scan, the separate seven-parity-block witness replay, durable 25-format status and numerical receipts.
##### Scientific record
*  The frozen shortened core uniquely fits one of 1088 Qin words after lattice and carrier 511 erasures. The selected word predicts all 7015 concealed observations. Substituting the unexplained 256 bits for the shortened zeros contradicts 3537 of them. Forty-two terminal words corroborate the systematic boundary.
##### Validation
*  334 tests passed. Four archived executions exited 0 with no canonical mutations and byte-identical paired numerical products. Separate checks verified the CRC populations, format census, erasure mask and held parity outcomes.
##### Limitations
*  The witness was selected after screening and comes from one processed archive word. No raw BER, broad decoder performance, gap generator or application message interpretation is established.
#### [0.0.142] - 2026-11-21
##### Purpose
*  Test which part of the verified wideband header and channel code can be transferred to LEO native dual-receiver decisions.
##### Changes
*  Add E144 projected H1 nearest-codeword experiment, same-size coordinate controls, Code 5 rank audit, unit test, receipts and evidence-map entry.
##### Scientific record
*  DS9 dual-receiver agreement yields 28 of 46 unique 10-bit public prefix matches, 16 ties and two contradictions. Retain the nearly equal residual at the three-coordinate shift and the full row rank of 21 Code 5 projections.
##### Validation
*  334 tests passed. Two archived executions exited 0 with identical JSON and no canonical mutations. Separately verified source digests, frame counts, all 1058 shifted comparisons, and report links.
##### Limitations
*  The input consists of two selected visits of archived hard decisions. The header resource map and phase template are supplied. The measured prefix is public and does not establish CRC, allocation fields or identity.
#### [0.0.141] - 2026-11-21
##### Purpose
*  Test whether the intrinsic Code 5 extent fields can locate record boundaries without prior record offsets and specify the native LEO data needed to verify them.
##### Changes
*  Add E142 archive, raw narrowband replay, native geometry check, tests and two reproducible run receipts. Preserve the failed first geometry receipt.
##### Scientific record
*  The Qin edge projection returns 22 correct boundary candidates and one layout-excluded false candidate. Three software-filtered legacy windows confirm 14 of 18 boundaries. Ten original LEO IQ windows have at most 3 of 27 directly covered packed bits.
##### Validation
*  333 tests passed. Both final runs exited 0 and produced byte-identical JSON without canonical mutations. Independently checked input digests, candidate coordinates against E141, negative control outputs, 205-window coverage and report links.
##### Limitations
*  The archive uses wideband allocation metadata and prior equalized hard decisions. The three legacy tunings were selected using known layouts and share one capture. No native LEO record decode or unknown message verification is claimed.
#### [0.0.140] - 2026-11-21
##### Purpose
*  Integrate the LEO Tracker receiver as a directly reproducible narrowband reference for waveform and protocol work.
##### Changes
*  Add E143, two isolated receipts, and an index of original detector, IQ windows, corpus and native 25 MS/s sources to the decode map.
##### Scientific record
*  The original detector reproduces 7 of 10 historical integer epochs at its default CFO search and 8 of 10 at ±600 kHz. Record both unresolved windows and same-epoch rotated-pilot scores.
##### Validation
*  333 unit tests passed including the in-progress E142 worktree tests. Both E143 runs exited 0, matched byte for byte and preserved canonical evidence. A separate check recomputed summary statistics, hashed external inputs and resolved E143 links.
##### Limitations
*  Ten preselected same-scan windows provide descriptive replay evidence. Raw 25 MS/s and historical corpus payloads were not located in the Windows source snapshot. Pilot evidence provides no unknown message verification.
#### [0.0.139] - 2026-11-21
##### Purpose
*  Recover record boundaries from internal count and length fields and check their observability in the measured narrowband projection.
##### Changes
*  Add E141 for the 60-bit Qin layout and the legacy seven-byte length stride, intrinsic preview conversion, wrong-coordinate controls, and conditional 25 MS/s measured archive replay.
##### Scientific record
*  All 1428 Qin records plus 10 overlapping 250 MS/s and 18 independent 480 MS/s record extents match. All 536 following record starts agree. The intrinsic count reproduces 83 prior preview conversions. Lower and upper LEO masking recover 20 and 2 measured lengths.
##### Validation
*  All 331 tests passed. Two isolated outputs match SHA-256 57cae1d5c7c071df08d3bf1158a05bc72eeb631f6d6e8da71934a7b59f67121a. Independent checks covered all 1456 extents, 536 boundaries, 83 conversions and 22 masked replays. Preserve the earlier unmasked run.
##### Limitations
*  Old-layout checks use one capture. The 25 MS/s experiment masks observed Qin symbols and requires the record start and layout. It does not establish autonomous decoding of existing LEO short clips or meanings of individual 60-bit units.
#### [0.0.138] - 2026-11-21
##### Purpose
*  Connect the future-slot bitmap to the content of the previously identified type-03 and type-01 records.
##### Changes
*  Add E140 with same-axis arrival-time checks, a bit-lane estimator, exact whole-record predictions, directly observed masks, clock-gated bitmap checks, and zero-word layout receipts.
##### Scientific record
*  The type change and repeating 12-bit clears at 161+60j reproduce all 82 same-axis pairs, including 35/35 held pairs and 56774 paired directly observed holdout bits. The 375 clear-slot previews have no matching same-axis archive frames. The 112 zero timing words share one first-allocation layout with one nonzero counterexample.
##### Validation
*  All 328 tests passed. Two isolated results match SHA-256 b42c0c976ae183cf5dfde01698f612e515b1a8bb2209070b0b23d2fb07bb9160. Independently verified pair digests, 562 shifted controls, mask counts, 536 bitmap entries and 113 allocation receipts. Preserve the failed inventory run and earlier successful variant.
##### Limitations
*  Record pairs come from one curated capture. The original IQ captures provide no type-03 pair and the independent type-01 layout differs. The purpose of the cleared subfields and physical transmissions on unmatched slots remain unverified.
#### [0.0.137] - 2026-11-21
##### Purpose
*  Explain the previously unmatched nonzero states in the Code 5 future-slot table.
##### Changes
*  Add E139 to compare the four positions of each nibble, all 24 permutations, deadline controls, and directly recorded neighboring frames.
##### Scientific record
*  Codes 2, 4, and 8 identify offsets +1, +2, and +3 on all 45 within-cycle proposals, corresponding to 43 distinct target frames. Outside the discovery cycle, 40/40 match the mapping and the best alternative matches 38/40. A cross-boundary code-4 case identifies three observed reloads.
##### Validation
*  All 326 tests passed. Two isolated results match SHA-256 afda3948b7bd7e5a26faafcc52d1901b9d2d6097cbd39660dafe7db95da7a13d. Independently verified distinct targets, alternative mappings, boundary clocks, and 18 recorded raw quartet witnesses.
##### Limitations
*  Rare offsets are validated within one curated capture, and code 4 inside the cycle has one source cycle. Zero timing words and out-of-cycle code 8 require separate interpretation. Clear bits can coexist with received frames in the independent 480 MS/s capture.
#### [0.0.136] - 2026-11-21
##### Purpose
*  Determine what the seven bytes following the first-record countdown predict in recorded waveforms.
##### Changes
*  Add E138 with observed-nibble masking, whole-cycle assignments, deduplicated future targets, independent arrival-time checks, raw replay and common-support order and timing controls.
##### Scientific record
*  Seven bytes give low-nibble-first slot coordinates N+4i. In 35 held cycles, 258 of 368 distinct code-1 targets align with an exemplar, compared with zero of 54 code-0 targets. Multiple forecasts agree on every target. Raw replays corroborate 13 and 8 distinct code-1 targets.
##### Validation
*  All 324 unit tests passed. Two isolated outputs match SHA-256 e0d09e0e30c1ea01c8f72e832746972aaff29df4b2b82e00232da8f008e4b38c. Independent aggregation verified disjoint cycles, target alignment, unique counts, and common-opportunity controls. Preserve the failed gate run.
##### Limitations
*  Public exemplars are curated and absent targets cannot establish radio silence. Both raw intervals contain only code-1 test opportunities. Codes 2, 4, and 8 and the final byte remain semantically unresolved.
#### [0.0.135] - 2026-11-21
##### Purpose
*  Explain the LEO-derived layout marker and decode the time-varying field in the first-record tail that follows the optional records.
##### Changes
*  Add E137 to align the 69-byte tails, verify the optional rows and marker, decode the packed countdown, compare periods on grouped holdouts, and test ideal LEO frequency-window coverage.
##### Scientific record
*  A 6-bit countdown and 3-bit group count satisfy J=ceil(K/8) in 1037 directly observed words. The 53-frame Qin model matches 384/384 active holdout frames, including 47 reloads. An independent capture matches 17/17 after one phase anchor. Describe the layout-dependent position of record bit 963.
##### Validation
*  All 321 tests passed. Two isolated outputs match SHA-256 ccd79c8b89ec13bcade5117fbd347f448ec71e89efc27d0ec4d1683b8ddd3265. Independent aggregation checked all packed words, selectors, record markers, group membership and 264 coverage receipts.
##### Limitations
*  The independent capture contains no reload and the 250 MS/s slice overlaps Qin. The 112 zero words and the event counted down to remain unexplained. Existing LEO windows give zero direct and linear rank for these fields.
#### [0.0.134] - 2026-11-21
##### Purpose
*  Identify the data dependence underlying four surviving LEO cross-symbol relations using the full two-word archive.
##### Changes
*  Add E136 with direct observation masks, Code 5 and directory checks, known H1 polarity anchoring, grouped holdouts, and record-conditioned parity comparisons.
##### Scientific record
*  One relation matches all 827 newly examined Qin frames and all 1009 total. The other three have directly observed counterexamples. For 24-byte directories the four relations distinguish 135-byte from 163-byte records in all 192 grouped holdouts, compared with 141 for the length-only baseline.
##### Validation
*  All 318 unit tests passed. Two isolated runs produced identical SHA-256 293bb7002398f806db5b07717a8cb40857b8ff126aac85c4e0a43724fd611236. Independent aggregation checked all traces, disjoint group assignments, layout counts, and held predictions. Preserve three failed-run logs.
##### Limitations
*  Qin data come from one capture, and the 250 MS/s replay overlaps it. Both raw replays contain only the 163-byte record variant. The marker still requires a known directory layout, absolute polarity, and the actual tuned frequency window.
#### [0.0.133] - 2026-11-21
##### Purpose
*  Follow the original LEO Tracker early-symbol investigation through verified wideband resource coordinates.
##### Changes
*  Add E135, binding two nine-bit relations and 70 cross-symbol relations to the original receipts, H1 and Code 5, and link the prior LEO experiments and unresolved source data.
##### Scientific record
*  Map 109 coordinates to five H1 and 104 Code 5 systematic positions. The two nine-bit claims match 104/104 and 103/104 later Qin frames and each match 0/18 independent frames. Five cross-symbol relations match and vary on later Qin frames, with none both exact and varying in the independent capture.
##### Validation
*  All 315 tests passed. Two isolated runs yielded byte-identical SHA-256 7daee45ef544ce4e163fec10c6717810d4713b50fd53b5f6ea0703019db46664. Independently recomputed all trace comparisons, masks, frame memberships and role counts. Retain the two earlier failed runs.
##### Limitations
*  The 104 later Qin frames share the source capture. Four cross-symbol rules matched both test sets but do not vary in the independent capture. LEO raw samples for the candidate rectangles remain unavailable in the reviewed local snapshot.
#### [0.0.132] - 2026-11-21
##### Purpose
*  Recover multi-child framing and link the known compact directory semantics to high-order allocations.
##### Changes
*  Add E134 packed length parsing with erasures, independent archive start controls, CRC24 directory validation, H2-ranked length comparison, and direct LEO visibility checks.
##### Scientific record
*  The parser reproduces 26 known MCS 6 extents and closes all 22 decoded wideband allocations into 69 outer records and 499 child intervals. The two MCS 66 CRC24 directories predict all 27 ordered lengths through subsequent MCS 70, 85, and 88 allocations.
##### Validation
*  All 313 tests passed. Four isolated runs succeeded and both artifact pairs are byte-identical. Independent checks covered all span sums, 461 inner anchors, prior counter pairs, the 27 cross-MCS lengths, and the LEO window receipts.
##### Limitations
*  The main waveform observations share one capture. Qin hard-decision validation covers child starts within the first word. MCS 92, remaining header flags, a subset of child types, and actual LEO directory decoding remain unresolved.
#### [0.0.131] - 2026-11-21
##### Purpose
*  Test the transfer of the observed 20-byte prefix, sequence field, and known outer length rule across decoded high-order payloads.
##### Changes
*  Add E133 masked archive anchor scans, raw counter comparison and carry receipts, outer extent predictions, and bounded direct and affine CRC probes.
##### Scientific record
*  The same seven-byte anchor has 1944 hits across eight Qin holdout formats and none under the shifted PN control. Of 346 same-header raw pairs, 342 advance by one to four in big-endian, including three observed low-byte carries. Nine outer boundaries include two exact or one-bit-close PN15 onsets at 68 bytes.
##### Validation
*  All 310 unit tests and four isolated receipts passed. Both paired artifacts match byte for byte. Independent aggregation reproduced counts, counter carries, terminal extents and all 180 bounded CRC comparisons.
##### Limitations
*  The raw anchor and counters are retrospective on one capture. The non-overlap archive validates anchor observations. The 180 tested CRC windows do not establish an integrity or application protocol, and unrecognized outer header forms remain unresolved.
#### [0.0.130] - 2026-11-21
##### Purpose
*  Test whether the E128 high-parity structure extends to lower system rates with shorter right-aligned payloads.
##### Changes
*  Add E132 right-aligned matrices, matched shift and left-alignment controls, wideband masked-symbol replay, and a bounded low-parity search.
##### Scientific record
*  All four formats retain 4096 linearly independent checks. Two measured MCS 71 receiver-reserved words reproduce the same system and high-parity bits when 51 parity symbols are hidden. All 4339 checked reserved PN15 positions agree.
##### Validation
*  All 306 unit tests passed. Four isolated runs succeeded, four artifact pairs are byte-identical, and independent elimination and syndrome calculations verify the shared matrix and all seven replayed words.
##### Limitations
*  Each complete code still requires 512 to 1536 low-address parity constraints. The parity-only probe found no confirmed row. The one raw MCS 78 example is a receiver-calibration frame, and MCS 75 and 81 have archive evidence only.
#### [0.0.129] - 2026-11-21
##### Purpose
*  Close the MCS 70/88 check space and test its cross-rate relation to the complete MCS 66/85 code.
##### Changes
*  Add E131 grouped first-block fitting, explicit virtual parity elimination, a full transmitted-domain encoder, measured masked decoding, and LEO all-origin certificates.
##### Scientific record
*  Four additional systematic taps and one virtual parity block explain all seven projected families. Full transmitted and parity ranks are 3584. Fifty MCS 70 words and one MCS 88 word re-encode and survive masked-symbol decoding. All 33106 checked PN15 positions agree. The 200-carrier LEO envelope still cannot resolve individual erased bits by code constraints alone.
##### Validation
*  All 304 unit tests passed. Six isolated runs returned zero, six artifact pairs matched byte for byte, and an alternate pivot order verified the projected and extended parity ranks, all 51 received codewords and all 64 LEO bases.
##### Limitations
*  The sparse virtual block is an equivalent receiver construction. Wideband waveform validation uses one capture and only one MCS 88 word. LEO results are an ideal geometry bound without padding or field priors, and the application format remains open.
#### [0.0.128] - 2026-11-21
##### Purpose
*  Determine whether LEO windows permit full-code linear combinations and conditional erasure recovery.
##### Changes
*  Add E130 full-matrix visibility analysis, registered two-basis certificates, a guarded PN15 terminal-word case, and masked measured and ideal replays.
##### Scientific record
*  Across both modulations and 1004 origins each, the 200-carrier union has no visible-only checks or uniquely recoverable individual erased bits without side information. The best guarded terminal case retains dimension 80. An extended PN15 prior gives a unique ideal solution but measured soft replay leaves 2079 failed checks.
##### Validation
*  All 301 unit tests passed. Four isolated runs succeeded, all three artifact pairs matched byte-for-byte, and a separate pivot order verified the rank, disjointness and visibility scope of all 64 stored bases.
##### Limitations
*  The window union assumes a common codeword, known timing, known modulation and ideal passbands. The replay uses existing wideband equalization. The PN15 extension is a single-case condition and the measured word remains unresolved under the tested mask.
#### [0.0.127] - 2026-11-21
##### Purpose
*  Use the original LEO Tracker paired sign exports to test its frozen lower-edge three-sign XOR across captures.
##### Changes
*  Add E129 with explicit FFT/resource coordinates, per-receiver signs, preserved erasures, verified wideband signs, and a direct entry from the decoding map.
##### Scientific record
*  The candidate spans two Code 5 systematic words. Qin frozen hard signs match in 13/13 original-range and 96/104 later frames. The independent 480 MS/s reception has 0/18 under the frozen polarity. No three-way selected consensus occurs in either 23-frame DS9 visit.
##### Validation
*  All 296 unit tests passed. Two isolated E129 runs returned zero and produced the same SHA-256 1912384f690f3a85ef78a74294902e4d765791e96d5580b24286a9ef1b6d2a90 with no evidence mutations. Fresh E099 and E121 result digests match their archived receipts.
##### Limitations
*  DS9 uses hard-decision exports with the historical masks and no local soft-cache replay. Late Qin frames share the acquisition with the discovery range. Odd parity is polarity-sensitive and DS9 allocation remains unresolved.
#### [0.0.126] - 2026-11-21
##### Purpose
*  Recover the two missing quasi-cyclic check families and test full systematic re-encoding on measured signals.
##### Changes
*  Add E128 active-prefix difference search, rank-4096 sparse matrices, GF(2) parity solver, full syndrome decoding, withheld-symbol remodulation, and structured record replay.
##### Scientific record
*  Both full and parity ranks reach 4096. All 196 MCS 66 and 130 MCS 85 held words decode and regenerate. The same bits are recovered with parity symbols hidden, and all 49991 checked PN bits agree. All 115 fixed MCS 85 records are detected.
##### Validation
*  All 294 tests passed. Verified six isolated receipts, five byte-identical artifact pairs, both ranks, every full syndrome, masked-waveform scores and the exact bounded record controls.
##### Limitations
*  This is an equivalent channel code validated on one strong capture cohort. The extra 32QAM lane, underlying transmitter graph and application semantics remain unresolved. No native LEO decode was used.
#### [0.0.125] - 2026-11-21
##### Purpose
*  Test whether a systematic-coordinate relation between frozen QC families transfers additional parity checks across code rates.
##### Changes
*  Add E127 translation controls, measured middle-word extraction, frozen six-family matrix and matched operational soft-decoder comparisons.
##### Scientific record
*  Moving systematic columns by 512 positions preserves a 14-term family and predicts an independent sixth MCS 66/85 family. Full and parity rank are 3072. MCS 85 held PN and record differences improve from 321 to 144 and 50 to 30.
##### Validation
*  All 292 tests passed. Verified four successful run receipts, five byte-identical paired artifacts, actual matrix ranks, holdout scores and fixed counter results.
##### Limitations
*  The wider matrix is partial and the receive cohorts share one capture session. MCS 81 and 92 results have limited coverage. Other observed families do not all transfer, and two recorded targets are missed by the six-family scan.
#### [0.0.124] - 2026-11-21
##### Purpose
*  Test the candidate twenty-byte record prefix without reusing its tail to select held record positions.
##### Changes
*  Add E126 four-byte anchor scan, per-byte held witnesses, frozen successor distances, repeated exact IP and Ethernet controls, and LEO coverage.
##### Scientific record
*  134 raw and 818 Qin held candidate starts reproduce the offset-20 transition. Offsets 8-19 agree on 12298/12864 and 67088/78158 bits; offsets 20-31 are near chance. No bounded IP or FCS check passes.
##### Validation
*  All 291 tests passed. Verified two isolated byte-identical runs, every group direction, reference hashes, 22110 exact FCS trials and both nominal LEO coverage counts.
##### Limitations
*  The records retain partial soft and archival hard decision errors. Held Qin groups exclude waveform overlap but share a capture session. The boundary does not establish payload semantics or a reason for the variable region.
#### [0.0.123] - 2026-11-21
##### Purpose
*  Test whether frozen cross-modulation checks improve actual MCS 85 structured record decisions and distinguish direct IQ reliability from archive hard labels.
##### Changes
*  Add E125 min-sum and sum-product comparison, held PN and frozen template scoring, fixed-pair counter replay and whole-byte LLR ablation.
##### Scientific record
*  MCS 85 raw held PN errors fall from 987 to 321 and record witness disagreements from 192 to 50. Same-tag increments rise from 20/68 to 44/68. Both true-matrix decoders reconstruct 0x41 for the masked high byte in the 0x40ff to 0x4100 candidate. Hard-label archive gains are small, and MCS 88 archive chooses zero iterations.
##### Validation
*  All 289 tests passed. Four isolated run receipts and three byte-identical artifacts verified. Independently checked the held scores, fixed counter pairs, full-byte masked result and wrong-matrix controls.
##### Limitations
*  The matrices remain partial. PN and template scores do not measure unknown payload BER. The single carry case is selected after decoding and the ablation shares the same waveform. No full record integrity or independent LEO field read established.
#### [0.0.122] - 2026-11-21
##### Purpose
*  Extend the frozen MCS 85 byte-level record tests beyond the original exemplar subset and preserve evidence on an additional label and counter carry.
##### Changes
*  Add E124 full archive extraction using frozen template and PN, per-label and fixed-spacing controls, observed-bit masks, exploratory lattice tests, and LEO frequency coverage.
##### Scientific record
*  625 allocations yield 1601 candidates. Disjoint held groups match 44/81, 5/9 and 41/53 for the three old lengths. Tag 03e9 appears at 24 same-lattice starts in three frames from one group. One calibration pair reads c5ff to c600.
##### Validation
*  All 288 tests passed. Checked five successful receipts, two pairs of controlled repeats with three byte-identical final outputs, original controls, lattice counts and carry candidate. The current script hash matches the verified run.
##### Limitations
*  All archive blocks belong to one source session. The new label and its counter hypothesis share their discovery group and the third frame favors a competing counter step. No held carry, complete FEC or application semantics is established.
#### [0.0.121] - 2026-11-21
##### Purpose
*  Test the 16385th cross-32QAM lane and distinguish per-word rounding from joint mapping on observed allocations.
##### Changes
*  Add E123 held-group matching, PN zero reference measurements, paired Qin-waveform demapping for raw exceptions, and LEO last-symbol coverage.
##### Scientific record
*  The extra lane is zero on 691/723 disjoint held Qin decisions and 128/135 held raw decisions. Separate rounding beats joint locations on 63/69 versus 33/69 and 104/110 versus 55/110. The only high-margin raw one is erased by the paired archive processing.
##### Validation
*  All 287 tests passed. Two isolated runs yielded the same byte-exact JSON with zero evidence mutations. Independently checked input hashes, matched comparisons, waveform disagreements, known-PN controls and both nominal 25 MS/s coverage counts.
##### Limitations
*  PN reference comparisons are conditional on previously detected regions. Same-waveform receiver processing is correlated. An invariant zero and the semantic role of the lane remain unproved. LEO frequency coverage is a projection.
#### [0.0.120] - 2026-11-21
##### Purpose
*  Test whether same-systematic-length 16QAM and cross-32QAM format pairs share previously recovered binary check rows.
##### Changes
*  Add E122 measured archive and raw-capture transfers, 512-bit boundary controls, and ideal coverage projection over actual LEO recording specifications.
##### Scientific record
*  Five MCS 66 check families transfer to MCS 85, and two MCS 70 families transfer to MCS 88 on 130 and 78 held nonterminal words. Reserved IQ yields the same selective transfers. Boundary rows favor the first 16384 serial bits. The stated LEO windows observe at most 5 and 6 of 14 terms at 25 MS/s for the two target formats.
##### Validation
*  All 285 tests passed. Verified four successful isolated runs, three byte-identical reproduced artifacts, ranks 2560 and 1024, reserved boundary-row counts and scores, and LEO coverage bounds.
##### Limitations
*  The checks span partial matrices. The archives and the 250 MS/s source partly overlap, and the raw replay has one MCS 88 word. LEO coverage is ideal direct-row observability. The extra label bit and application contents remain unresolved.
#### [0.0.119] - 2026-11-21
##### Purpose
*  Bring previously unused LEO Tracker DS9 dual-receiver word receipts into the project and test transfer of the E025 repeat-word generator.
##### Changes
*  Add E121 read-only receipt audit, two reproducible runs, source entries and the DS9 result in the decoding map.
##### Scientific record
*  The E025 seed matches the LEO seed after a unique 32-bit rotation. Both DS9 visits match all 90 qualifying frames and all 699 accepted windows. Retain 111 rejected windows. None of 999 shuffled dictionaries matches the 28 observed rotation/sign classes.
##### Validation
*  All 283 unit tests passed. Both runs were byte-identical with no canonical mutations. A separate check verified the original file hashes, soft-cache receipt bindings and every accepted output bit and phase.
##### Limitations
*  DS9 bit exports share within-frame calibration and the published dictionary shares UT reference ancestry. DS9 raw samples and soft caches were unavailable. No new DS9 protocol fields are claimed.
#### [0.0.118] - 2026-11-21
##### Purpose
*  Recover real MCS 70 redundancy and test whether it independently supports the weak tick 14 first allocation.
##### Changes
*  Add E120 extraction of all observed MCS 70 terminal padding onsets, distinct-block signature search, systematic tap fitting, actual single-erasure evaluation and weak IQ transfer.
##### Scientific record
*  Two 14-term quasi-cyclic families yield GF(2) rank 1024. Held nonterminal group zero syndromes are 85.41% and 85.28%, raw-IQ group scores are 92.65% and 92.36%, and MCS 66 controls remain near 50%. PN and repeat spot checks match 306/348 and 251/272 erasure proposals.
##### Validation
*  All 283 tests passed. Verified ten run receipts, five byte-identical replay pairs, GF(2) rank, both observed cohorts, all 22222 genuine-erasure proposals and the tick 14 negative transfer.
##### Limitations
*  The matrix is partial. The wideband archive and raw strong IQ partly overlap. New parity does not transfer to tick 14 under the tested soft estimator, and the PN continuation is inconclusive for that frame. No application record was read.
#### [0.0.117] - 2026-11-21
##### Purpose
*  Refine independently measured tail onsets and test whether an endpoint can recover H2 descriptor candidates despite absent blind PN markers.
##### Changes
*  Add E119 complementary resource groups, anchored waveform estimates, restricted H2 replay, two-descriptor enumeration and a separate frozen-candidate body check.
##### Scientific record
*  Eight of 13 weak frames retain an endpoint interval. The joint decoder reads tick 14 as 344462D4 072800EC at endpoint 188053 with the archived CRC8 withheld until after ranking. The fixed MCS 78 PN15 stop at 187080 ranks first in both downlink fits.
##### Validation
*  All 279 tests passed. Four official run pairs are byte-identical. The two injection strengths each cover all 11 retained truth points. No same-residue shifted endpoint control yields a common two-fit valid CRC. Verified terminal sample scores and retained initial schema error receipt.
##### Limitations
*  The two receive fits use one RF capture. Prefix-first disagrees on one flag and fails CRC. Grouped MCS 70 body support is inconsistent, and point consensus alone does not prove endpoint truth.
#### [0.0.116] - 2026-11-21
##### Purpose
*  Test whether raw weak-grid terminal phase can constrain H2 allocation candidates independently of the header.
##### Changes
*  Add E118 reciprocal frequency holdouts, same-IQ strong positive controls, coarse onset evaluation, and CRC-blind H2 ranking with direct and virtual terminal allocations.
##### Scientific record
*  Nineteen of 27 complete weak frames pass terminal phase holdouts. All three old CRC-valid endpoints close modulo 60. Restricting to actual body markers restores all three. Virtual allocation search confirms no new H2, including the unresolved equal-width 66 versus 70 choice.
##### Validation
*  All 277 tests passed. Verified nine receipts, three byte-identical official pairs, the 19 weak phases, the three existing H2 matches, and zero two-fit wrong-phase CRC matches. The initial receipt pathname mismatch is retained.
##### Limitations
*  Both pilot fits share raw IQ. Terminal phase constrains a residue and does not distinguish equal-width formats or recover a unique allocation endpoint. Two admitted phases fail the coarse onset holdout contrast.
#### [0.0.115] - 2026-11-21
##### Purpose
*  Determine what the dominant WAV phases can constrain about PDU allocation ends, using archived wideband labels and held narrowband IQ.
##### Changes
*  Add E117 resource support equivalence, grouped Code 5 clock controls and positive-side onset scoring on frames grouped only by negative-side phase. Preserve exact and coarse measured-background controls.
##### Scientific record
*  The Qin phases 0, 8 and 16 have 7, 8 and 11 distinct endpoints. Grouped clock models do not beat the constant. All 12 real held comparisons favor early tail support. Coarse injection checks pass 35/36 and exact slot checks pass only 7/36.
##### Validation
*  All 272 unit tests passed. Verified the four receipts, both pairs of deterministic artifact hashes, disjoint grouped clock folds and all exact and coarse control counts. Integrity and LFS checks precede the commit.
##### Limitations
*  The WAV phase subsets share a single receiver and capture. The early interval comparison was added after the exact onset control showed bias. Results cannot uniquely identify a resource endpoint, H2 fields or a transmitter state.
#### [0.0.114] - 2026-11-21
##### Purpose
*  Distinguish independent local polarity changes from a changing whole-word cyclic phase on the original WAV and test prediction from the other sideband.
##### Changes
*  Add E116 candidate profiling with constant and linear channel response, reciprocal held harmonic groups, matched raw-background injections, and comparison to previously frozen E114 three-slot signs.
##### Scientific record
*  On 43 windows and 5117 frames, the whole-word family beats the fixed-phase local flip in all reciprocal held branches. The negative side alone predicts 1147 of 1258 previously decided positive-side triplets, with 98 erasures. The strongest shifted-frame consensus control matches 409.
##### Validation
*  All 268 unit tests passed. The four archived runs have exit 0 and zero canonical mutations. Both pairs of numerical artifacts match byte-for-byte. Verified held-window wins, synthetic controls, sign counts and artifact hashes.
##### Limitations
*  One WAV event under the frozen E025 word family and E113 timing. Negative and positive bands share the receiver. Half-strength arbitrary shifts are weakly recoverable in the tested background. No protocol-field or transmitter-state inference.
#### [0.0.113] - 2026-11-21
##### Purpose
*  Replay the original LEO source data and test whether the three WAV repeat positions show a transferable framewise state.
##### Changes
*  Add E115 coverage and raw-sample holdout analysis using the original FrameClock and frozen T-code coordinates. Record lower-edge capture metadata, receive coverage, rank-deficient models and both prediction directions.
##### Scientific record
*  The 76.153 s LEO pair shares three corresponding positions in two of 14 frames on different carriers. Forward prediction has the same score as constant positive polarity. Reverse prediction and all exact-position paths at 36.727 s lose held energy. The two raw windows omit the literal WAV carrier.
##### Validation
*  python -m unittest discover -s tests passed 265 tests. Targeted tests on Python 3.14 passed. Both archived replay pairs have byte-identical artifacts, exit 0 and zero canonical mutations. Verified source digests, frame coverage, static-score ties and both directions.
##### Limitations
*  Detection is conditional on a frozen template and donor phase. The two short paired windows cannot determine whether the WAV sign state persists across receivers or what caused its termination. The first replay retains the rank failure before constant columns were removed.
#### [0.0.112] - 2026-11-21
##### Purpose
*  Resolve the ambiguity between weak framewise energy and sign cancellation at WAV position 34, and record the direct LEO corpus comparison route.
##### Changes
*  Fit per-frame spectra on disjoint harmonics with two channel models, retain relative signs and erasures, and score predictions from positions 50 and 42 on the other harmonic group. Link the original LEO raw IQ and FrameClock leave-out method in the decoding map.
##### Scientific record
*  E114 uses 43 windows and 5117 frames. It retains 2630 relative signs at position 34, with 2487 erasures. All four donor-to-target branches exceed their 63 shifted-frame controls. Seeded eight-frame group splits, block resampling, spectral injections, input hashes, and negative results are archived.
##### Validation
*  python -m unittest discover -s tests passed 261 tests. Paired frame-power artifacts and paired sign-transfer artifacts are each byte-identical. All four run receipts record exit 0 and zero canonical mutations. The two original LEO selected IQ hashes match their archived copies. Staged policy and LFS checks run before commit.
##### Limitations
*  The WAV frequency groups share one receiver and one event. Relative signs depend on the frozen phase and gain convention. Absolute polarity, protocol semantics, the physical origin, and transfer to mapped positions on real LEO IQ are unresolved.
#### [0.0.111] - 2026-11-21
##### Purpose
*  Test whether the persistent class-34 ambiguity favors polarity inversion or a weak coherent contribution after timing is estimated from the other carriers.
##### Changes
*  Add E113 with a three-carrier donor alignment, a sub-sample lag grid, harmonic holdouts with smooth frequency-response models, controls for other classes and three injected amplitudes, and three regression tests.
##### Scientific record
*  Forty-three non-overlapping WAV windows qualify. The zero-coefficient model wins 80, 82, and 82 of 86 branches across carrier-model orders. Group-mean error improves by about 3.2 to 3.3 percentage points against both full-amplitude signs. All 54 model-matched injected branches recover their target coefficient.
##### Validation
*  python -m unittest discover -s tests passed 257 tests. Both evidence-valid runs exit 0 and share SHA-256 d96986041a7de828c9b56bedb1dfd99da337a5d1a7dc23dc46a3ab2a2bce3b32. Verified group bounds, window counts, and injection results. Retained the initial serialization failure and a concurrent documentation edit flagged by the runner before the clean confirmation.
##### Limitations
*  These are coherent averages from one WAV. The fitted suppression does not distinguish low per-frame amplitude, sign changes within the averaging window, or imperfect channel modeling. The over-air class-34 symbol remains erased.
#### [0.0.110] - 2026-11-21
##### Purpose
*  Determine whether the original waterfall event is still followed by the same measured repeat family at a different cyclic phase, residual CFO or frame lag.
##### Changes
*  Add E112, a centered tone grid and full-period least-squares lag search with frozen 60-phase waveform bank, reciprocal harmonic holdouts, separate side scores, and software injections into recorded background.
##### Scientific record
*  Four pre-event windows recover reference phase 8 under both harmonic partitions and reduce held error by 51.17 to 58.62 percent. All ten post-event windows have negative held reductions on both sides. Injections recover phase, lag, and CFO in six of six full- and half-amplitude branches and five of six quarter-amplitude branches.
##### Validation
*  python -m unittest discover -s tests passed 254 tests. Both final runs exited 0 with no canonical evidence mutations and identical SHA-256 a02027d21c235f27e5da7073cef6f128e40763462a5adbdb80b0972a5111a47b. Verified the eight pre-event fits, twenty post-event fits, and all injected controls.
##### Limitations
*  The search uses one recording, the existing frame-rate model, four CFO candidates per branch, and the frozen waveform family. Synthetic injections match this model. There is no physical transmitter versus receiver attribution or decoded unknown payload.
#### [0.0.109] - 2026-11-21
##### Purpose
*  Use the verified weak allocations to identify earlier padding and test whether the existing sparse checks predict held raw parity observations.
##### Changes
*  Add E111, symbol-marginalized PN onset estimation, paired whole-group holdouts, same-symbol XOR moments, and three classes of parity controls.
##### Scientific record
*  Seven of nine final words have earlier padding evidence in both group directions and both timing fits. In five weak MCS 66 words, none of the pooled raw or PN-conditioned parity scores exceeds all 63 circular controls. The 16 stronger MCS 66 controls average 0.920 signed cosine.
##### Validation
*  python -m unittest discover -s tests passed 252 tests. Both isolated runs exit 0 with canonical evidence intact and identical SHA-256 be954f2a425e0a8142252749770ae2c6ec20cd269ed619be39b95163dc90a6ea. Independently verified seven held-onset results, wrong PN controls, five-word parity comparisons and sixteen strong controls.
##### Limitations
*  Both timing fits use the same RF samples. The onset likelihood uses a uniform mixture and a Gaussian residual proxy. Group splits leave large onset uncertainties on some words. The parity matrix remains partial and no weak unknown payload bits are claimed.
#### [0.0.108] - 2026-11-21
##### Purpose
*  Search the original weak-grid payload resources before reading variable H2 bits and use their measured padding stops to widen header recovery.
##### Changes
*  Add E110 with a whole-body PN15 correlation scanner, allocation geometry enumeration, CRC-disjoint header ranking, whole-tick controls, and three estimator tests.
##### Scientific record
*  From 28 ticks, two archived pilot fits share 54 marker candidates. Eleven ticks yield 38 feasible paths and 76 legal header alternatives. Ticks 1, 11, and 27 pass the retained CRC under both fits. Ticks 1 and 27 are new and provide seven verified allocation descriptors. The 254 group-rotation pairings yield 87 selected alternatives and zero CRC passes.
##### Validation
*  python -m unittest discover -s tests passed 250 tests. Both pairs of final isolated runs exit 0 with zero canonical mutations and byte-identical result hashes f78b7254fd771ecdfb2f04c70199d25eabee9e54b0559da02325af4c7b90e806 and 01f22991c4a22250075229c3b1a4b60ae758de691fb29f50d776b83f0064c1c8. Independently verified marker, path and CRC counts and pairwise agreement.
##### Limitations
*  The search covers eight frozen modulation and code layouts with visible PN padding. Detection thresholds were informed by the same capture. Timing fits and group controls are correlated within one recording. Header recovery does not resolve unknown body bits or transmitter identity.
#### [0.0.107] - 2026-11-21
##### Purpose
*  Recover a second header on the offset grid and use previously unused downstream IQ to test its two predicted allocations.
##### Changes
*  Add E109 with a terminated constrained trellis, CRC-free path selection, erasure controls, a separate raw-body test, and primary-paper and author-data citations.
##### Scientific record
*  On the 250 MS/s weak grid, tick 11 produces 34446214 03A80036 under both archived pilot fits and predicts MCS 70 by 40 and MCS 92 by 1. Their PN15 systematic tails peak at 171592 and 175099 in both fits, ahead of all nearby positions and 63 shuffled templates. No rank-one match occurred at those sites in the other 27 ticks.
##### Validation
*  python -m unittest discover -s tests passed 247 tests. Two final runs per stage exited 0 without canonical mutations and have exact SHA-256 values efba4e6910881b2551912015abb665ef37e5a0c51f1f28f2cf7af2f38927c2fb and baa275c45116eb79fa171dca4048888740dab058a38410fc0dfe96217b415615. Verified the 28 weak opportunities, 18 independent strong positive controls, two body coordinates and wrong-position counts.
##### Limitations
*  The weak header reproduces in one of eight triplet erasures and zero of three generator erasures. Conditional shuffled observations can pass CRC8. The two receive fits share one capture, and known padding witnesses do not recover unknown MCS words or application fields.
#### [0.0.106] - 2026-11-21
##### Purpose
*  Use the existing LEO paired raw IQ to improve the blind 60-sign estimate and determine whether a phase selected by one receiver predicts held samples in the other.
##### Changes
*  Add E108, reuse the source FrameClock and E066 apertures, profile calibration gains and phases, preserve tied phase alternatives, and run a separate frozen wideband comparison.
##### Scientific record
*  Fully profiled single-bit search improves three of eight calibration fits. The pairs retain 33 and 43 signs, of which 32 and 40 agree with the separate wideband reference. Both donor directions at 76.153 seconds beat all 99 controls for the two six-frame training arms. The complementary arms retain negative scores in one direction, and the 36.727-second pair has no positive bidirectional arm.
##### Validation
*  python -m unittest discover -s tests passed 243 tests. Two independent software runs for each stage exited 0 and left canonical evidence intact. Final blind SHA-256 is 5195e3993b2b49927c8d67b2e8d1a3b6885fd925ae280217715cdb6e6f5ab2b9 and comparison SHA-256 is 6c73e09b85db4e6f3c33e5da0a2b9f5ac355a61fa4a455ac7d58ebd82250e875. Rechecked source separation, consistency counts and control counts.
##### Limitations
*  The search is local, the folds and guards reuse recorded IQ, and the comparison is modulo four lane signs and cyclic origin. Erasures and unstable donor performance persist. This evidence identifies repetition and a conditional receiver transfer, with no established payload semantics.
#### [0.0.105] - 2026-11-21
##### Purpose
*  Use the original LEO 0181 acquisition and tracking receipts to test the real upper-edge frequency geometry and design a clock-field check under the observed offset.
##### Changes
*  Add E107, the author code and timing-paper records, relative receive ordinals, the visibility audit, the clock candidate enumerator, replay arms, and three synthetic regression tests.
##### Scientific record
*  The acquisition estimate places both +510 and +511 outside nominal Nyquist in 89 of 89 retained windows. Tracking places +511 outside all windows and +510 outside 41. Two erased anchor bits have distinct modulo-15 patterns. Three rectangular replay arms match 18 of 18 clock labels each, the 250 kHz and 1 MHz rolloffs match 17 and 18 after erasure, and reversed polarity matches zero in all arms.
##### Validation
*  python -m unittest discover -s tests passed all 240 tests. The two final isolated runs exited 0 without evidence mutations, share the current script digest, and produce SHA-256 08b6f9fabde6cd2368f350ac2fe88a7c19a997f935bfa0f652fb6cee27d14c2a. Independently asserted the 89-window erasure counts, relative end ordinal, arm scores, and common replay anchor.
##### Limitations
*  The 0181 data are derived receive receipts. Raw high-rate IQ and individual paired low-rate epochs were unavailable. Coverage describes carrier centers, while the software perturbations reuse one external wideband capture and one observed anchor. Four erased anchor bits can be ambiguous.
#### [0.0.104] - 2026-11-21
##### Purpose
*  Use the local LEO Tracker measurements directly to test whether per-row phase learned from one set of pilots improves coherent prediction of another set.
##### Changes
*  Record E106, its source paths and evidence layers, the replay script, two estimator tests, and the cross-check entry for newly inferred fields.
##### Scientific record
*  The three 7.5 MS/s upper-edge archives contribute 168 frames in 12 receiver windows. Held-row phase transfer reduces the mean alignment score in every window. The matched mean is -0.238716 and 177 of 199 session-grouped circular-shift controls meet or exceed it. The fixed seed is 20261121106.
##### Validation
*  python -m unittest discover -s tests passed all 237 tests. Two isolated experiment runs exited 0 without mutations and produced identical SHA-256 bfd9c1def38255db45ddbbc4a2c85239a0d7b60643907fa1eb4f9f2ef83a6ede. Independently checked frame counts, exact output hashes, and consistent shifts within sessions.
##### Limitations
*  This diagnostic uses the archived pilot extraction and even-row frequency estimate. The archives do not carry raw time samples or unknown data carriers. The result applies to the tested unsmoothed estimator, and the native continuous 25 MS/s IQ remains an external input.
#### [0.0.103] - 2026-11-21
##### Purpose
*  Test whether the 210 descriptors after the MCS 6 records constrain the byte boundaries of later H2 allocations.
##### Changes
*  Add E105 with capacity-constrained ordered ranges, archive reception, whole-frame length-order controls, direct record-header checks and archived run receipts.
##### Scientific record
*  Of 64 qualified later allocations, 43 have a prefix-compatible endpoint within one byte and eight have a unique compatible endpoint. Reversed order matches one and 199 within-frame permutations match at most eight. At 35 candidate positions across five formats, directly received header lengths equal the directory value.
##### Validation
*  python -m unittest discover -s tests passed 235 tests. Two isolated runs reproduced SHA-256 97e550dbd8e1c818064f548a50324a654d592ab90a971723a08aa0aac87bfa0c, verified 22 cached page hashes, and changed no canonical evidence. Independent assertions checked the number of descriptors and the fixed and permuted endpoint results.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 282 Python files. git diff --cached --check passed and both LFS pointers match the archived result digest.
##### Limitations
*  The result uses one Qin capture and an assumed contiguous descriptor order with minimally occupied multiword allocations. Five frames do not allow a complete grouping and most matching endpoints are not uniquely determined. Native LEO capture transfer remains unverified.
#### [0.0.102] - 2026-11-21
##### Purpose
*  Test whether CRC-verified MCS 6 descriptors predict actual record boundaries and the padding extent given by the outer allocation.
##### Changes
*  Add E104 to parse five-byte descriptor lengths and leading tag combinations, validate H2 capacity, compare independent record headers and PN onsets, preserve erasures and test LEO frequency coverage.
##### Scientific record
*  The fixed rules locate 26 records in 21 frames, including four spanning seven or eight codewords. All 18 applicable in-body length checks agree. Nineteen endpoints match a byte-rounded PN estimate and all 169,642 directly observed predicted padding bits are zero.
##### Validation
*  python -m unittest discover -s tests passed 233 tests. Two isolated runs with no canonical changes gave SHA-256 78bfa7ad7dc3575c0d9f19e0e7cc0f46958c8cbefc5dec930598b461818d2b58. Independent assertions checked capacity, exact spans, observed prefixes, padding and both LEO geometries.
*  python tools/verify_project.py --staged verified 143 byte-exact files and parsed 280 Python files. git diff --cached --check passed, and both result LFS pointers match the archived digest.
##### Limitations
*  MCS 6 evidence is confined to the Qin capture. Frame 134 has an 18-byte ambiguity between the earliest PN-compatible suffix and the declared end. The remaining descriptors, application semantics, native LEO data and full FEC are unresolved.
#### [0.0.101] - 2026-11-21
##### Purpose
*  Check whether a lower-order MCS carries a recoverable internal directory and whether its integrity convention transfers from Code 5.
##### Changes
*  Add E103 with frozen CRC verification of MCS 6, external edge phase transfer, explicit single erasures, compact entry layout, other-MCS and LEO controls, and a negative MCS 70 rotation check.
##### Scientific record
*  Raw hard decisions pass in 11 of 21 first words. Phase correction yields 18 directly observed valid directories and CRC uniquely completes one declared erasure in each of three more. All 21 support two compact descriptor widths and a terminal field. None of 27 later words or 521 comparison words matches.
##### Validation
*  python -m unittest discover -s tests passed 231 tests. Two isolated runs with no canonical changes gave identical SHA-256 03b6b1ce5e8921f920386c84bcf19306d4e1d7a1654b8ab0b923464c50aca5c4. Independent assertions verified phase coordinate provenance, controls, complete record counts and the three named erasures.
*  python tools/verify_project.py --staged verified 143 byte-exact files and parsed 278 Python files. git diff --cached --check passed and both numerical artifacts are staged with matching LFS digests.
##### Limitations
*  MCS 6 validation is confined to the single Qin archive capture and its known symbol and PN conventions. The three conditional CRC completions are not direct reads. The meaning of the compact fields, the outer MCS 6 decoder and native LEO recomputation remain open.
#### [0.0.100] - 2026-11-21
##### Purpose
*  Test whether later-record frame counters can be acquired from a 25 MS/s waveform without giving the receiver the directory or per-frame record positions.
##### Changes
*  Add E102 with two measured IQ sources, both LEO tuning configurations, narrowband synchronization, direct systematic-bit candidate search, grouped cadence and sign controls, tests and archived runs.
##### Scientific record
*  Ten 480 MS/s lower-edge and ten 250 MS/s upper-edge replay frames match both true byte start and counter. Eight matches are in held groups. Opposite edges retain synchronization but do not give a consistent counter origin; reverse cadence and BPSK polarity controls yield no match.
##### Validation
*  python -m unittest discover -s tests passed 229 tests. Both final waveform reruns reproduced SHA-256 e61be5217e33e88151d9eeb51141f63ccb61f1cb533e9e61dccc7235f7f08d10, and the independent geometry check identified the same ten observable 480 MS/s headers.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 276 active Python files. git diff --cached --check passed, and all three numerical results are staged as LFS pointers.
##### Limitations
*  The receiver starts with known Code 5 resource origin, byte order and PN convention and scans only five-byte headers contained in a single systematic word. The 25 MS/s waveforms are software-limited replay of two wideband captures. Native LEO data and counter rollover remain unverified.
#### [0.0.99] - 2026-11-21
##### Purpose
*  Determine which structures and timing fields recur inside the Code 5 records established by E100.
##### Changes
*  Add E101 with the nested second-record parser, present and future counter observations, shifted pairing controls, whole-record CRC screening, LEO coverage projection, tests and frozen results.
##### Scientific record
*  The 901 readable type-01 records match their first-record counter across the three evidence sets. Qin type 03 leads by one to four frames. All 83 matchable future pairs share length and 19 header bytes, versus zero matching prefixes among 562 shifted checks. The second record contains one or two eight-byte entries.
##### Validation
*  python -m unittest discover -s tests passed all 227 tests. Two isolated runs reproduced SHA-256 c789d5f0e09492abf22bfb05b65800e1a2219991cff41001b97901ff10c85f1c and all 106 pinned page receipts. Independent assertions matched record counts, pair controls, known and negative CRC results and the unresolved record.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 274 active Python files. git diff --cached --check passed and both LFS result hashes match the archived runs.
##### Limitations
*  Type 03 is observed in the Qin capture only. Qin and 250 MS/s overlap. Pairing uses historical frame labels and known record coordinates, and the LEO result is a geometrical projection. Application semantics and different checksum scopes remain open.
#### [0.0.98] - 2026-11-21
##### Purpose
*  Recover all byte spans of the internal Code 5 directory, validate the allocation endpoint by independently decoded H1 and body padding, and measure LEO narrowband observability.
##### Changes
*  Add E100 with a bounded alternating-tag parser, frozen Code 5 receiver replay, per-frame padding and shifted controls, LEO projections, parser tests, and archived runs.
##### Scientific record
*  All 1,009 Qin and 28 wideband replay frames match the H1 byte count and all readable padding is zero. The 536,130 directly observed padding bits include overlapping Qin and 250 MS/s provenance. The second record is 13 bytes in the 480 MS/s recording and 21 bytes in Qin and 250 MS/s.
##### Validation
*  python -m unittest discover -s tests passed all 225 tests. All 106 Qin page digests matched E091. Two final isolated runs changed no canonical evidence and reproduced SHA-256 19be61d58e8b84aff6d177c5f3eb7121bd904bef3c19fe7d25d25391a997e87e.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 272 active Python files. git diff --cached --check passed and the three numerical results are staged as LFS pointers.
##### Limitations
*  Archive frame 511 retains one unresolved word. The 25 exceptions to the candidate third marker remain visible. LEO coverage is a noiseless linear projection using the supplied frame coordinates, decoder, and known pointer. Internal application fields and record-level checks remain unresolved.
#### [0.0.97] - 2026-11-21
##### Purpose
*  Trace which inputs from the original LEO Tracker project have been used and replay the available upper-edge pilot evidence from DS7, DS8 and DS9.
##### Changes
*  Register E099 and link its results and source-material index in the decoding map, current status and experiment catalogue. Keep the source project read-only and record the E002 inventory rerun.
##### Scientific record
*  The header scan read 751 NPZ files and 62,861 arrays. Fixed-frequency held-symbol projection replayed 1,008 scores across 168 frames in 12 receiver windows, with maximum absolute error 1.67e-16. DS7 frequency refinement reduced the equal-window score for both estimators.
##### Validation
*  python -m unittest discover -s tests -v passed all 222 tests. The E002 inventory rerun exited zero and reproduced its canonical outputs. E099 ran twice with zero canonical evidence mutations and identical result SHA-256 f44e3f2ef6fb434ea13213cad6a661a22d3467bb9d8e2ffd1c7a3862f77f9e4f.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 270 active Python files. git diff --cached --check passed and both staged LFS pointers match the result digest.
##### Limitations
*  The LEO matrices contain previously demodulated pilots and replay uses the archived fit frequencies and seeds. The numerical check does not repeat raw acquisition, frequency fitting, or Code 5 payload decoding. The native 25 MS/s capture remains an archive dependency.
#### [0.0.96] - 2026-11-21
##### Purpose
*  Verify the former narrowband bit projection at the waveform receiver layer using the LEO tuning geometry.
##### Changes
*  Add E098 with 25 MS/s extraction, self-acquired PSS and SSS timing, pilot-based phase calibration, band-edge controls, and held cadence recovery.
##### Scientific record
*  The nominal rectangular receiver recovers all 1,296 target bits and 18 time labels. The most affected band gives two of ten held times directly and ten of ten after using a counter origin estimated from separate frame groups.
##### Validation
*  222 unit tests passed. Two final runs were byte-identical at SHA-256 725e4795b93c0bab8c48e5a5be27d9d22a4f15327bffb0b044971945b53c6edc, with zero canonical evidence mutations. Direct-only runs are archived separately.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 269 active Python files. git diff --cached --check passed and all four LFS digests match the archived results.
##### Limitations
*  Software limits one existing wideband capture. Code 5 allocation and L=32 are known beforehand. The result measures label reconstruction, and native LEO hardware and interval-boundary performance remain unverified.
#### [0.0.95] - 2026-11-21
##### Purpose
*  Resolve the seventh changing field and test an alternate time decode path through the original LEO coverage.
##### Changes
*  Add E097 with exact 540 MHz tick arithmetic, fixed-rate controls, held projections, and single-erasure reconstruction of the 15-second interval anchor.
##### Scientific record
*  The record counter, bits 453 through 475 and the 15-second anchor reproduce all 1,037 timestamp observations within 1 ns. Upper-edge bit projection reconstructs absolute time in 169 measured words, including 115 uniquely recovered anchor bits. Lower-edge projection reconstructs interval-relative time in 63 words.
##### Validation
*  220 unit tests passed. Two final computations produced identical SHA-256 0316af48a83e09a93f0930c0c71137b738390910c598495da65825da5b42ec01 and zero canonical mutations. Both pre-erasure-recovery runs are retained.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 267 active Python files. git diff --cached --check passed, and four staged LFS objects match the archived digests.
##### Limitations
*  Projected observations inherit wideband hard decisions and known directory length, code and phase. Actual LEO 25 MS/s IQ is not available in the local source snapshot. The hardware implementation and remaining nearby bit semantics are unresolved.
#### [0.0.94] - 2026-11-21
##### Purpose
*  Locate the actual fleet-number bits, transfer the same decoding rule to an independent wideband recording, and verify against whole historical orbit snapshots.
##### Changes
*  Add E096, freeze the 2022 and 2025 historical catalog ZIPs and source receipts, archive both full and initial runs, and document the ID codeword coordinates and coverage limits.
##### Scientific record
*  Record bit 11 starts the low 15 fleet-number bits. Qin and the 250 MS/s replay give 31848; the independent 480 MS/s recording gives 2472. Each matching catalog object ranks first by position and velocity independently among its historical snapshot records.
##### Validation
*  218 unit tests passed. Two full offline runs have identical SHA-256 f2f71672739fe41aede8efb207ef9b5dbbad9f14c811b7e538a27cc1e992a720 and zero canonical mutations. All original IQ wideband IDs are directly observed; Qin frame 997 retains a code-corrected bit.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 265 active Python files. git diff --cached --check passed. Six staged LFS objects match the archived digests.
##### Limitations
*  Full field width remains unresolved above the validated low 15 bits. Existing LEO windows have zero independent ID dimensions in the tested model. The original WAV upper bound is six bits in one layout, without direct decoding.
#### [0.0.93] - 2026-11-21
##### Purpose
*  Resolve the absolute time representation adjacent to the Code 5 orbit state and test its relation to independent RF timing, Doppler and external orbital elements.
##### Changes
*  Add E095, freeze the two measurement columns and seven exact historical TLE responses, pin h5py and SGP4, and integrate E093 through E095 in the project registry.
##### Scientific record
*  Bits 348 through 409 decode as GPS seconds and nanoseconds across seven carries and two independent acquisitions. The fixed UT light-time model yields 46.89 ns RMS on 381 held frames. STARLINK-31848 matches the decoded states at 546.38 m median separation; the nearest of six same-launch controls is 1,477.211 km away.
##### Validation
*  python -m unittest discover -s tests passed 216 tests. Both offline replays returned SHA-256 1ddd3e13c0bad6ff973cf8611314f983ee2113f2222ffc68f31039ce9ce607a6 with zero canonical evidence mutations. All eight source-matched 250 MS/s and Qin time tags agree exactly.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 263 active Python files. git diff --cached --check and the three Git LFS digest checks passed.
##### Limitations
*  The relative RF residual includes an estimated constant. The 480 MS/s UTC date lacks independent capture metadata and its spacecraft association is pending. Orbit association does not establish the on-air identity field. The 15-second anchor hypothesis covers two independent intervals.
#### [0.0.92] - 2026-11-21
##### Purpose
*  Explain six of the seven time-varying Code 5 regions as physical fields and quantify their visibility in the LEO observations.
##### Changes
*  Add E094 with a packed IEEE 754 extractor, Earth-fixed dynamics controls, complete state receipts and GF(2) coverage for the original WAV and LEO windows.
##### Scientific record
*  Record-relative bits 60 through 347 encode three binary64 position components and three binary32 velocity components. All 22 held archive groups favor the Earth-fixed J2 model, with 0.00216 m/s^2 RMS versus 0.97560 m/s^2 without rotation. Two raw wideband replays support the result, including an independent 480 MS/s acquisition.
##### Validation
*  python -m unittest discover -s tests passed 214 tests. Both archive computations produced identical SHA-256 471f111b9698f49e57f17aa5adb08edbb648e36250d37bed258ce95853dd9283 with zero canonical mutations.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 260 active Python files. git diff --cached --check passed and both numerical results have the expected Git LFS digest.
##### Limitations
*  Qin and the 250 MS/s replay share IQ lineage. Exact Earth-fixed realization, absolute clock epoch, transmitter association, and the seventh changing bit region are unresolved. Existing LEO 2.5 MS/s windows provide at most three independent target bits under ideal reception.
#### [0.0.91] - 2026-11-21
##### Purpose
*  Connect the named LEO Tracker source directly to the wideband Code 5 field program and document local evidence gaps.
##### Changes
*  Add E093, track its two numeric receipts via LFS, archive three rejected runs, and link the LEO crosswalk from the current status and decode map.
##### Scientific record
*  A fixed pair of LEO coordinates maps to Code 5 systematic bits 752 and 758. It matches 78/78 original archive frames, 873/931 additional frames, and 0/18 independent 480 MS/s frames. At directory length 40 it samples two positions of one frame counter.
##### Validation
*  212 unit tests passed. Two successful offline runs produced SHA-256 31852628a999297096682e994602ed9ca9a684a120247eb3432cb6c36f54b625 with no canonical evidence mutations. All 117 direct Qin hard-symbol checks agree with the decoded comparisons.
*  python tools/verify_project.py --staged verified 143 byte-exact evidence files and parsed 258 active Python files. git diff --cached --check passed. Both staged numeric artifacts have the expected Git LFS object digest.
##### Limitations
*  Qin and the 250 MS/s sample share source material. LEO DS8 bit exports and the six reference or soft-symbol caches are absent at their recorded local paths. E093 does not determine local DS7, DS8 or DS9 allocations.
#### [0.0.90] - 2026-11-21
##### Purpose
*  Move from structural Code 5 recovery to measurable record content and test transfer toward narrowband recordings.
##### Changes
*  Register E092 with seven nonoverlapping bit-window families, frozen grouped timing fits, off-grid comparison, record-boundary checks, and exact CRC-constrained observation ranks.
##### Scientific record
*  Six 14-bit windows have held absolute errors below 0.57 units across 422 frames. All seven better fit content time on the 17 off-grid records and frame 956. Directory CRC adds zero measurable rank across 104 ideal receiver configurations.
##### Validation
*  Two runs reproduce the artifact byte for byte. Independent sparse-rank and CRC recurrence calculations confirm all 104 receiver and length pairs. python -m unittest discover -s tests passed 210 tests.
##### Limitations
*  The main fit and held groups share one archive and part of the 250 MS/s recording overlaps it. Field widths, signs, physical units, and identity are unresolved. Narrowband observations use ideal masks.
#### [0.0.89] - 2026-11-21
##### Purpose
*  Identify independent integrity and length fields inside already FEC-verified Code 5 output.
##### Changes
*  Register E091, recover a reflected CRC24 model, verify the first-record pointer across both lengths, and archive 856 new second Code 5 words with observation masks.
##### Scientific record
*  The common calibration GCD gives polynomial 0x11f21c5. CRC bytes match 1009 archive directories and 28 raw-IQ-derived directories, including 429 archive held entries. The first record span predicts 1009 subsequent markers, 718 at 163 bytes and 291 at 135 bytes.
##### Validation
*  Two final runs produce byte-identical JSON and NPZ. Independent streaming CRC verifies all 1037 directories and a frozen sparse matrix verifies all 856 new second words. python -m unittest discover -s tests passed 208 tests.
##### Limitations
*  Two degrees of freedom remain in the CRC affine initialization. Some words are erasure-reconstructed, and the 250 MS/s capture overlaps the archive. Remaining directory semantics and source identity are unresolved.
#### [0.0.88] - 2026-11-21
##### Purpose
*  Resolve which components disappear in the original WAV at the 13.6 second event using prior waveform evidence.
##### Changes
*  Register E090 with four frame-grid placements, independent fixed-frequency controls, archived empirical and four-carrier templates, and pre/post stratified residual tests.
##### Scientific record
*  Empirical coherent sideband projections lose 16.93–17.40 and 18.51–18.89 dB. Both four-carrier model edges agree with their empirical edges at every placement. The moving line loses 4.56–5.47 dB. The fixed center loses about 0.09 dB. Conditional moving-line delay remains broad.
##### Validation
*  Two corrected runs yield byte-identical JSON and NPZ. Independent constrained least squares confirms 20 edge times, and saved bootstrap edges reproduce all interval summaries. python -m unittest discover -s tests passed 207 tests.
##### Limitations
*  Only one event in one recording. The four placements share IQ. The first residual grouping had a center-assignment artifact and is preserved. Receiver timing, true system origin, and transmit identity remain unresolved.
#### [0.0.87] - 2026-11-21
##### Purpose
*  Test the original LEO fractional placement finding on ten raw local IQ windows and assess usefulness for narrowband decoding.
##### Changes
*  Register E089 with matched-sample fractional, rounded, and opposite-rounding controls, cross-fitted common pilot responses, and frozen nonpilot template tests.
##### Scientific record
*  All ten windows improve in held pilot energy explanation under the shared-channel model. The gains are 8.36 to 9.52 percent and 8.32 to 9.50 percent across both guards. Free per-tone gains preserve all selected word phases and yield numerical equivalence. Nonpilot transfer gain does not improve consistently.
##### Validation
*  Two complete Python 3.14 runs produce byte-identical artifacts. Independent recomputation confirms every held split, the result totals, and numerical invariance thresholds. python -m unittest discover -s tests passed 206 tests.
##### Limitations
*  Windows include correlated frames and reused samples across guards. The experiment holds acquisition epoch and frequency fixed and makes no new unknown-bit or navigation claim.
#### [0.0.86] - 2026-11-21
##### Purpose
*  Measure whether the added MCS 66 constraints improve observable bits on held measurements.
##### Changes
*  Register E088 with reliability-calibrated archive inputs, raw 16QAM LLRs, matched matrix ablations, preserved erasures and repeat diagnostics.
##### Scientific record
*  Among 1746524 held observed PN bits, errors fall from 21578 to 13866 with five families, compared with 17643 for four and 29337 for shifted checks. Three raw PN windows improve to zero errors. Mutual disagreement rises from 621 to 872 in four near-repeat comparisons.
##### Validation
*  Two final JSON and NPZ pairs are byte-identical. Independent unpacking verifies held membership, original observation denominators, and error counts. python -m unittest discover -s tests passed 205 tests.
##### Limitations
*  PN bounds originate in an earlier detection pass. Only three matched raw PN windows are available and the capture overlaps the archive. Full FEC and unknown-payload correctness remain unresolved.
#### [0.0.85] - 2026-11-21
##### Purpose
*  Test local cyclic-phase signatures for independent MCS 66 constraints on measured words.
##### Changes
*  Register E085 and preserve the additional 512 expanded rows, calibration trace, held checks, and conservative erasure comparison.
##### Scientific record
*  The only recurrent support in 56 windows yields a weight-14 base check. Total and parity-region rank rise from 2048 to 2560. Refined raw IQ yields 176092 of 192512 zero syndromes, with both negative controls near 50 percent. There are 962 new and 1001 withdrawn erasure proposals.
##### Validation
*  Two runs produced byte-identical JSON and NPZ. Independent packed GF(2) elimination confirms both ranks and verifies that all prior rows were preserved. python -m unittest discover -s tests passed 204 working-tree tests.
##### Limitations
*  Local windows share calibration groups and part of the raw capture overlaps the archive. Erasure correctness only has limited reference support. Complete FEC and unknown payload are unresolved.
#### [0.0.84] - 2026-11-21
##### Purpose
*  Tie the local LEO Tracker early-symbol export to known wideband protocol coordinates.
##### Changes
*  Register E087, compare LEO exports with shared-IQ wideband Code 5 re-encoding, and check the matched coordinates in the Qin archive.
##### Scientific record
*  Resources 2984–3007 correspond to second Code 5 systematic positions 708–731 in UT. Ten words pass re-encoding and reproduce the LEO signs with one inversion. All 1009 archive H2 starts follow the target window and the nearest of 116 determinate DS7 comparisons differs at four positions.
##### Validation
*  Two outputs match byte for byte. An independent sparse-matrix check passes all ten second words and both header CRCs match the selected cohort. python -m unittest discover -s tests passed 204 working-tree tests.
##### Limitations
*  UT front ends share recorded IQ. DS7 timing and allocation are not independently CRC-anchored and its source IQ is unavailable locally. The 24 signs do not establish field semantics.
#### [0.0.83] - 2026-11-21
##### Purpose
*  Bring the original LEO Tracker DS7 two-receiver evidence into the wideband tail analysis.
##### Changes
*  Register E086, retain both sign branches and the initial fixed-sign negative result, and add links in the decode map and experiment index.
##### Scientific record
*  One frozen 60-position template yields 31 classes. All 38 DS7 exports and 20 original prospective frames match, all 30 E049 archive classes are covered, and all 999 seeded weight-preserving controls miss. Even parity follows from the cyclic product.
##### Validation
*  Two final run artifacts are byte-identical with no canonical mutations. Independent NumPy comparison confirms 14 and 24 exact matches in the same polarity branch. python -m unittest discover -s tests passed 204 working-tree tests.
##### Limitations
*  Both DS7 visits share one recording. The four IQ excerpts are absent from the local export paths, so evidence starts from hash-verified decisions. Absolute polarity, identity and payload semantics remain unresolved.
#### [0.0.82] - 2026-11-21
##### Purpose
*  Find MCS 66 checks independent of E083 and verify that the additional constraints help on real erased observations.
##### Changes
*  Register E084 with short-prefix signatures, parity rank screening, exact PN completion aliases, all-observed validation, differential controls, and an erasure comparison.
##### Scientific record
*  Two weight-14 base rows increase rank from 1024 to 2048. Raw IQ replay yields 175824 and 175926 zero syndromes out of 192512. The expanded rank gives 19869 erasure proposals and 410 of 445 known-PN matches on newly proposed coordinates.
##### Validation
*  202 unit tests pass. All four steps replay byte-identically. Independent counting reproduces the two raw syndrome scores, the complete PN alias, and a dimension-2048 identity minor. Staged project and whitespace checks run before commit.
##### Limitations
*  The difference search adds no recurrent independent proposal in its finite family. The matrix remains partial and raw waveform validation shares capture provenance with the archive. Most erasure proposals lack a comparison value.
#### [0.0.81] - 2026-11-21
##### Purpose
*  Recover the systematic terms of the MCS 66 parity projections and test the resulting rows on all-observed codewords.
##### Changes
*  Register E083 with a PN onset sweep, blockwise systematic recovery, a rank-1024 packed matrix, observed-syndrome controls, and single-erasure proposals.
##### Scientific record
*  Two weight-14 base checks recover all 980 frozen PN constants. The raw 250 MS/s replay gives 176239 and 176044 zero syndromes out of 192512 per family. Actual single-erasure proposals match known PN on 352 of 381 positions.
##### Validation
*  198 unit tests pass. All three finalized experiment steps replay byte-identically. A separate index calculation proves an identity minor, reproduces both terminal holdout counts, and checks every reported erasure proposal. Staged project and whitespace checks run before commit.
##### Limitations
*  The matrix is partial. The IQ paths share a capture, hard decisions remain noisy, and most erasure proposals lack a comparable reference.
#### [0.0.80] - 2026-11-21
##### Purpose
*  Use gain-corrected high-order observations to test dense folds and identify transferable sparse parity projections.
##### Changes
*  Register E082 with packed gain-corrected observations, dense and sparse controls, block rotation validation, and transfer to original IQ decisions.
##### Scientific record
*  The corrected near-PN cohort contains 387 words. Dense models fail grouped controls. Two sparse MCS 66 orbits match 6808 of 7065 and 6862 of 7212 unregistered held checks. The second also matches 472 of 487 in the raw replay of candidate 8.
##### Validation
*  194 unit tests pass. Each of the five final experiment steps replays byte-identically. Independent scalar indexing verifies both held orbit counts. Staged project and whitespace checks pass before commit.
##### Limitations
*  The sparse checks remain conditional on padding. The waveform paths share a capture. Matrix and systematic support are unresolved. The uncapped trial is preserved losslessly and the two halted scoring attempts are recorded.
#### [0.0.79] - 2026-11-21
##### Purpose
*  Use parity-verified Code 5 observations to remove archive gain errors and recover high-order evidence for decoding.
##### Changes
*  Register E081 with per-frame complex gain, fixed constellation masks, PN15 boundary controls, and exact Code 5 matching of nearby frame pairs.
##### Scientific record
*  The correction adds 43297971 archived QAM symbol decisions and 532 fixed PN15 stops with conservative amplitude erasures. Same-first-word pairs gain 180 high-order matches. The 30 same-header different-first-word controls do not match.
##### Validation
*  190 unit tests pass. Both independent final replays are byte-identical. A nearest-neighbor implementation verifies 2553082 measured point decisions, and staged project and whitespace checks run before commit.
##### Limitations
*  The group holdout reuses one archive capture and has correlated pairs. Four-corner magnitude lanes remain erased. High-order matches have residual mismatches and unknown FEC.
#### [0.0.78] - 2026-11-21
##### Purpose
*  Recover missing initial Code 5 words without using the frame counter and test the frozen counter against an expanded archive cohort.
##### Changes
*  Register E080 with word-local axis calibration, fixed edge controls, two separately recorded fallback reconstructions, and measured-mask comparisons of repeated content.
##### Scientific record
*  479 new words plus 530 previously verified words give 1009 first words. Main-grid readings match 991 of 992 including 422 of 422 held words. Sixteen off-grid observations link to exact later first words with 32725 jointly observed bit comparisons and zero differences.
##### Validation
*  187 unit tests pass. Two final isolated runs are byte-identical. Independent matrix re-encoding checks 1009 words and an independent mask comparison checks all 16 linked pairs. Staged project and whitespace checks run before commit.
##### Limitations
*  The two fallback reconstructions are post hoc. The archive is a single source, frame 956 is an unresolved exception, and repeat origin and absolute counter rollover remain unknown. LEO 25 MS/s raw IQ remains pending.
#### [0.0.77] - 2026-11-21
##### Purpose
*  Determine the Code 5 counter semantics and test which LEO Tracker recordings can independently observe it.
##### Changes
*  Register E079 with frozen frame-timing and off-grid diagnostics, whole-group results, LEO field rank checks, and provenance.
##### Scientific record
*  The Code 5 reading follows measured 750 Hz increments in two raw wideband captures and 219 of 219 held Qin archive words. Eight of nine off-grid words predict later entries with matching H1 and H2.
*  Four external LEO source files exactly match their snapshots. All 10 unique 2.5 MS/s windows have zero field rank. The nominal 25 MS/s windows resolve 32 bits in two lower-edge and three upper-edge layouts when the layout is supplied.
##### Validation
*  183 unit tests pass. Two isolated runs per result have identical output bytes. A separate five-byte extractor checks 530 archive words, and independent integer elimination checks all 192 LEO rank estimates. Staged project and whitespace checks run before commit.
##### Limitations
*  The position was chosen during exploration, and archive holdout is internal. Absolute origin, rollover and short-record meaning remain unknown. The 25 MS/s archives are represented by catalogue entries pending access to their raw IQ.
#### [0.0.76] - 2026-11-21
##### Purpose
*  从已去扰的实测 Code 5 码字验证能够跨录波定位的系统字节和记录边界。
##### Changes
*  新增 E078 原始与擦除校验、首字节偏移、7 字节记录和缺省变体，归档 683 个 2048 位码字及实收掩码。
##### Scientific record
*  28 个宽带首字与 530 个档案首字均命中偏移标记。档案增加 426 个擦除重建字。档案中有 145 个字支持省略 28 字节，并核验 372 个完整的四记录实例，其中 75 个跨系统字边界。
##### Validation
*  179 项测试通过。最终两次隔离结果的数据与掩码字节一致。独立逐行异或复算 683 个码字并核对 530 个去扰字节哈希、106 个源区段。
##### Limitations
*  档案和 UT 取样有重叠，已逐字指纹核查。跨字范围保留缺口，两个首次追加运行的失败日志仍在，16 位值的业务语义待验证。
#### [0.0.75] - 2026-11-21
##### Purpose
*  利用大量 PN 填充的末字缩小密集线性搜索，检验高阶是否存在可跨来源组复现的折叠校验。
##### Changes
*  新增 E077 随机连通组划分、Walsh-Hadamard 线性搜索、全部折叠结果及两类家族对照，记录已知 PN 的长块灵敏度。
##### Scientific record
*  Code 5 完整复现 24 个模折叠系数。高阶跨组错配家族结果为 38/200，未证实新关系。三重合并的 PN 对照中，128 位整块只有 3/20 可见，512 位全不可见。
##### Validation
*  175 项测试通过。首轮单列位置对照失败日志保留，四次有效隔离运行无封存证据变动，最终两次结果字节一致。另从冻结矩阵逐列复算 24 个系数。
##### Limitations
*  受检的是连续坐标的条件 PN 模型与低阶余数投影，仅覆盖满足共同可见性和分组要求的配置。高阶生成矩阵、位序和完整译码仍待验证。
#### [0.0.74] - 2026-11-21
##### Purpose
*  测量重复观测可保留的高阶软证据和擦除，并用冻结 Code 5 检验合并能否恢复一条完整码字。
##### Changes
*  新增 E076 的前缀注册、轮换留出、幅度擦除、PN 定位窗校验和 Code 5 两折重建，保存已消费档案区段及逐位掩码。
##### Scientific record
*  62 个高阶候选保留 98.58% 位，均有未决擦除。在 1573 个 Code 5 三重组合中有 1316 个擦除重建通过，去重为五个内容，其中一个只在合并后通过，保留 1022 个实收校验位并补全两处。
##### Validation
*  172 项测试通过。六次隔离运行均正常退出，最终两份 JSON 和 NPZ 分别字节一致。逐行异或另行复算所有 Code 5 结果并核对合并前留存的硬判。
##### Limitations
*  高阶三重观察均来自同一档案中的一个帧组，重复 Code 5 组合不可当作独立验证。完整高阶校验矩阵和业务语义未确定。
#### [0.0.73] - 2026-11-21
##### Purpose
*  查明近重复码字内的大段位差是否来自档案量化。
##### Changes
*  新增 E075 的逐槽量化检查、幅度位擦除、同内容软符号拟合和保留载波重判，保存范围指纹。
##### Scientific record
*  13 个极端配对均对应 4QAM/16QAM 判定不同的槽，擦除两幅度通道使总差异从 13621 降到 610。四个软符号槽的留出幅度与配对参考符合 247/256。
##### Validation
*  169 项测试通过。初始及最终隔离运行各两次均成功且各自字节一致。按公示电平中点另算全部 512 个留出幅度判决与硬判汇总。
##### Limitations
*  软符号对照只覆盖四个槽，使用同一捕获中的配对硬判作参考。其余位差和完整码字、业务语义仍待用独立校验关系验证。
#### [0.0.72] - 2026-11-21
##### Purpose
*  用近全 PN 末字约束高阶校验关系，同时核对档案重复观测是否越过保留组。
##### Changes
*  新增 E074 的 11 种格式实收前缀、条件补尾、擦除、近邻供体和 GF(2) 跨组预测，追加同头部近邻扫描。
##### Scientific record
*  322 个候选中原先有两条单供体近重复。排除目标前后 3 帧后 154 个完整条件前缀均不能转移。47 对同头部近邻中找到 13 对、675 个配对命中，其中 115 个跨原划分。
##### Validation
*  167 项单元测试通过。三次隔离运行无封存证据变动，最终两次输出字节一致。从归档掩码另算两条预测差异和跨组计数。
##### Limitations
*  邻接保护只约束所测近邻。近重复使用共同可见的起始段和后段，采集样本有关联，完整码字、真实位值及高阶校验关系仍待验证。
#### [0.0.71] - 2026-11-21
##### Purpose
*  区分 PN15 在纠错编码输入中参与校验，与同一矩阵编码后只覆盖系统位的候选流程。
##### Changes
*  新增 E073 冻结矩阵的局部清零、翻转、PN 移相和整字异或检验，记录两份捕获的逐字残差、精确区间和历史拟合归属。
##### Scientific record
*  453 个受检字有 94 个精确 PN 区间，其中 91 个保留原始校验零差异；该区间置零破坏全部 91 个预测。35 段到达系统区边界，56 段终止于内部。
##### Validation
*  164 项测试通过。两次隔离运行均正常退出且结果字节一致。用逐行异或复算旧宽带全部入选字的清零结果及三种整字 PN 掩码残差。
##### Limitations
*  结论适用于冻结的 Code 5、9、21 与受检的缩短 Code 37。三条 Code 37 基线失败保留，其他高阶编码和填充前数据语义仍待验证。
#### [0.0.70] - 2026-11-21
##### Purpose
*  评估档案标称覆盖能否保留 +511，检验内侧导频能否代替目标信号检查。
##### Changes
*  新增 E072 以 250 MS/s CI16 数字限带和十倍抽取的交叉频偏试验、Code 5 目标位擦除参考、帧内校相和错帧对照。
##### Scientific record
*  零额外频偏时三种滤波的 +511 幅度转移为 0.905、0.501 和 0.069，四根内侧导频保持约 0.997。宽带全局相位仅符合 26/40 位。本帧用两个锚点校相后的宽带留出为 30/30，错帧 17/30。
##### Validation
*  162 项单元测试通过。三次隔离执行均返回 0。两个最终结果字节一致，首轮字段逐项一致。另以标准库从 76 个位置的复系数复算全部留出幅度。
##### Limitations
*  共用同一宽带捕获及其时钟和 Code 5 实测约束。数字滤波为指定模型，仍缺 LEO 的原始上边缘 IQ 与模拟前端响应。
#### [0.0.69] - 2026-11-21
##### Purpose
*  补查独立研究工程的原始录波来源，并纠正 E063 外部频窗对照的 FFT 坐标。
##### Changes
*  新增 E071 调谐清单计算、回归测试及两份复算回执，在解码总表登记原始录波候选。
##### Scientific record
*  原配对清单的 25 条合格录波中 5 条标称覆盖 +511，另有 0181 上边缘记录。下边缘导频中心距目标 235.1953125 MHz，上边缘候选理想通带余量为 117.1875 kHz。
##### Validation
*  160 项单元测试通过。E071 两次隔离运行均退出 0，未改动封存证据，产物 SHA-256 均为 e39ef15641a60c96e9de6ee60b9941365a09a592aac656250dc458a36b04999a。
##### Limitations
*  仅核查本地源码快照及调谐档案。缺少相应原始 CI16，真实边缘响应、频偏、位值和码字未验证。
#### [0.0.68] - 2026-11-21
##### Purpose
*  Determine which codeword positions contain strong PN padding and infer its start granularity with held frames.
##### Changes
*  Add E070 exact-lattice coverage, fixed PN stop tests, normalized onset likelihoods, whole-group validation and a separate raw-soft-symbol transfer.
##### Scientific record
*  The 2487 strong stops all occur in terminal words. None of 45351 covered nonterminal words passes. Ten formats choose and verify an 8-bit zero remainder. Both raw paths favor that grid in 33 terminal words across nine frames.
##### Validation
*  Both pairs of runs have matching output hashes and zero canonical changes. Independent aggregation reproduces 154 summaries. python -m unittest discover -s tests -v passes 158 tests. git diff --cached --check and python tools/verify_project.py --staged pass.
##### Limitations
*  Strict coverage and fixed 512-bit windows limit inference to strong visible padding. The two sources overlap in RF. Per-word starts, unsupported classes, parity coverage and application semantics remain unresolved.
#### [0.0.67] - 2026-11-21
##### Purpose
*  Test H2 ordering independently of total length and constellation changes across the full cached Qin archive.
##### Changes
*  Add E069 per-order PN stop measurements, same-constellation subset scoring, matched negative controls and linked raw-IQ receipts.
##### Scientific record
*  The original order is uniquely best in 1493 of 1536 blocks, including 733 of 760 unit-fit held blocks. All 3365 positive candidate placements are original placements. Two negative controls give zero markers. Fourteen of fifteen matched raw positives survive archived quantization.
##### Validation
*  Two full runs match byte for byte. Direct enumeration verifies 13708 orders, all optima, ties and label positions. python -m unittest discover -s tests -v passes 156 tests, git diff --cached --check and python tools/verify_project.py --staged pass.
##### Limitations
*  Placement hypotheses and widths come from the frozen headers. Published hard decisions have slot-quantization effects, and matched raw checks overlap the same capture. Ambiguous blocks, complete coding and payload meaning remain unresolved.
#### [0.0.66] - 2026-11-21
##### Purpose
*  Disambiguate candidate descriptor widths and field splits using the measured terminal residues, without assuming prior resource units.
##### Changes
*  Add E068 fixed layout comparisons, grouped calibration, modular contradiction certificates, endpoint predictions and grouped shuffle controls.
##### Scientific record
*  Fifteen candidate splits contradict training measurements. The surviving 20-bit split re-estimates all 19 widths, fits all 502 held phases and all 496 observed refined endpoints. The H1 scale equivalence and a zero H2 high position remain.
##### Validation
*  Two final outputs repeat byte for byte. Independently replay all 41 certificates and 502 predictions, and exhaustively check 500 synthetic modular systems. python -m unittest discover -s tests -v passes 154 tests. git diff --cached --check and python tools/verify_project.py --staged pass.
##### Limitations
*  Uses fixed CRC-validated header prefixes, zero packing, additive integer units and one Qin capture. Business meaning, high-position use and other input families remain unresolved.
#### [0.0.65] - 2026-11-21
##### Purpose
*  Test exact-length model residues across the full Qin archive and compare the tail class in an independent 480 MSps capture.
##### Changes
*  Add E067 with header-blind terminal tests, short-tail branch, matched-carrier comparisons, raw terminal observations and immutable run receipts.
##### Scientific record
*  Of 1009 Qin frames, 1004 yield a phase matching the frozen per-word endpoint. All 397 discriminating qualified frames favor per-word rounding. An independent 480 MSps capture has twelve constant and six unclassified tails under matched-carrier validation.
##### Validation
*  Final JSON and NPZ repeat byte for byte. Independent calculation recomputes 1027 archived observations. python -m unittest discover -s tests -v passes 151 tests, git diff --cached --check and python tools/verify_project.py --staged pass.
##### Limitations
*  Five Qin phases remain unclassified and a refined endpoint differs by 60 resources. The Qin frames share one observed session. Capture and receiver differences limit the interpretation of the distinct tail classes.
#### [0.0.64] - 2026-11-21
##### Purpose
*  Test which relative 60-position structure can be derived from archived LEO IQ without reading the broadband word.
##### Changes
*  Add E066 two-fold grouped blind estimation, matched controls, conservative erasures, separate archived-reference comparison and run receipts.
##### Scientific record
*  The 76.153 s pair retains 42 consensus positions, 39 agreeing with the broadband benchmark after alignment. Full blind words differ by 5 to 12 positions. Strict-guard errors on the first receiver do not improve. The 36.727 s pair retains 18 positions, 16 agreeing.
##### Validation
*  The final blind and comparison runs each repeat byte for byte. Explicit measured-IQ checks agree for 64 lane-sign, guard and receiver cases. python -m unittest discover -s tests -v passes 148 tests. git diff --cached --check and python tools/verify_project.py --staged pass.
##### Limitations
*  Results use inherited synchronization, correlated frames from two historical windows, 60-position geometry, a free per-carrier complex gain and four unresolved lane polarities. A scoped reference agreement is not a decoded payload.
#### [0.0.63] - 2026-11-21
##### Purpose
*  Determine whether an independently derived wideband word predicts raw LEO nonpilot IQ, including across two receiver bands.
##### Changes
*  Add E065, complex sample-domain projection, fixed training blocks, 99 matched word controls, two leakage backgrounds, and two receiver-pair receipts.
##### Scientific record
*  Four of ten apertures beat all pooled controls with 0.714 to 2.015 percent held-error reductions. At 76.153 s, phase predicts both directions across disjoint nonpilot carriers and all eight receiver conditions beat all 13 wrong-frame rolls. The other pair fails.
##### Validation
*  Two final runs are byte identical, and additions preserve all first-run fields. Ninety-six direct complex regressions and a separate aggregation of every receiver roll agree. python -m unittest discover -s tests -v passes 145 tests. git diff --cached --check and python tools/verify_project.py --staged pass.
##### Limitations
*  The paired comparison was prompted by first-run alignment on the same IQ. Unknown message bits, carrier sign conventions, and physical source identity remain unresolved.
#### [0.0.62] - 2026-11-21
##### Purpose
*  Test whether per-pilot phase corrections transfer within archived LEO frames after matching the original timing and carrier branch.
##### Changes
*  Register E064, fixed whole-block holdouts, guarded raw-IQ profiling, local and seven-pilot phase references, synthetic controls and four immutable run receipts.
##### Scientific record
*  The real pilot beats the rolled control at both guards in 137/140 frames. Per-pilot estimation reduces held error by 9.96% and 10.55% against the nearest pair but raises it by 18.04% and 17.51% against the seven-pilot smooth reference.
##### Validation
*  The two final measurements are byte identical and the prior fields are unchanged. Independent cosine-law arithmetic matches all 280 frame-guard records. python -m unittest discover -s tests -v passes 144 tests. git diff --cached --check and python tools/verify_project.py --staged pass.
##### Limitations
*  Results use correlated groups from ten retained lower-edge apertures and inherited frame anchors. They cannot assign a physical phase cause or establish unknown payload bits.
#### [0.0.61] - 2026-11-21
##### Purpose
*  Test the concentration of Code 21 errors at +511 using a phase estimate from an earlier coding region.
##### Changes
*  Add E063 with a fixed same-frame phase transfer, matched controls, held-check erasure recovery and separately labeled packed words.
##### Scientific record
*  Archive both deterministic runs and the first run. Phase transfer passes 43/58 retained positions, including all 16 from E062 and 27 additional words. Original decisions pass 11/58 across the two soft front ends, donor-frame phases 4/58, and target erasure independently yields the same 43 positions.
##### Validation
*  Two run_experiment invocations yield matching JSON and NPZ SHA-256 with zero canonical mutations. Dense E016 re-encoding matches all 167 exported records and all E062 overlap. python -m unittest discover -s tests -v passes 142 tests, git diff --cached --check and python tools/verify_project.py --staged pass.
##### Limitations
*  Both front ends and all held words share a capture, model and fixed bit convention. The LEO lower-edge selections do not cover +511. Application semantics and the physical source of the phase error remain unresolved.
#### [0.0.60] - 2026-11-21
##### Purpose
*  Distinguish slotwise quadrant ambiguity from isolated symbol errors in archived Code 21 observations.
##### Changes
*  Add E062 phase syndrome enumeration, stratified held checks, one-symbol training lookup, hard and soft branches, control shifts, and packed accepted words.
##### Scientific record
*  Three previously failing held Code 21 positions re-encode exactly after one systematic-bit change at carrier +511. Deduplicated held coverage improves from 13 to 16 of 58. Whole-word and slotwise rotations add no exact words. All matched processing branches agree bitwise on accepted words.
##### Validation
*  python -m unittest discover -s tests -v passes 140 tests. Two final runs match SHA-256 f6c6fd28145e09935f9517cec5568ec6fc7179d004ae48fcb539133a6a9fe126 for JSON and cbd46cd2cc839164b07ccef191ac06feb013f7cba50b624ce804fe54c8d2ce90 for NPZ. Independent dense GF(2) re-encoding verifies all 38 stored branch words. Run staged integrity and whitespace checks before commit.
##### Limitations
*  One-symbol inference is conditional on the same frozen encoder and recording. A selected point can be far from its received nearest neighbor. Signal error attribution, application fields and uncorrected words remain unresolved.
#### [0.0.59] - 2026-11-21
##### Purpose
*  Distinguish raw mixed modulation from slot-level alphabet restriction in the full Qin hard archive.
##### Changes
*  Add E061 full header coverage census, stable local archive provenance, exact hard rings, matched raw IQ likelihoods, pure-slot controls and truncated-capture handling.
##### Scientific record
*  The 1009 hard frames yield 745 predicted mixed slots with no visible ring-set switch. Five of seven complete matched raw slots recover the switch within four resources. All 85 overlapping snapshot boundary records agree with the full archive run.
##### Validation
*  python -m unittest discover -s tests -v passes 138 tests. Both final full runs match SHA-256 c60ec1a0d47a78ea5d7f4d5574de1119e187d796739f2c1cd3c1d6c054ad3617 with zero canonical mutations. Verify the staged files and whitespace before commit.
##### Limitations
*  The 745 archive entries are header-conditioned coordinates. Raw validation applies to seven matched complete boundary windows from the same recording. Same-alphabet boundaries, full encoding and missing raw samples are unresolved.
#### [0.0.58] - 2026-11-21
##### Purpose
*  Test candidate cyclic-block parity projections using joint 16QAM symbol evidence and measure the loss of information with fold length.
##### Changes
*  Add E060 PN-based distance calibration, blocked sparse affine searches, within-frame holdout controls, magnitude bounds for denser models, and an observed Code 5 positive.
##### Scientific record
*  Real Code 5 training words recover all eight 128-bit-fold rules with zero disagreement in 304 held folds. MCS 66 and 70 show no supported sparse relation across 14 settings. In held known PN, 193 of 291 128-bit folds but only two of 72 512-bit folds reach the soft magnitude threshold.
##### Validation
*  python -m unittest discover -s tests -v passes 136 tests. Expanded repeats have SHA-256 acdec52be2896672852538d214827e49131dba6d4f1457d355f6717081d82c74 with zero canonical evidence mutations. Run staged integrity and whitespace checks before commit.
##### Limitations
*  This is an x=1 projection with a serial bit-order hypothesis, fitted distance scale and inter-symbol independence approximation. Longer or denser relations and full payload decoding remain unresolved.
#### [0.0.57] - 2026-11-21
##### Purpose
*  Test whether measured primary-grid redundancy can be canceled while retaining the offset downlink pilot component in shared slots.
##### Changes
*  Add E059 raw IQ prefix and tail sampling, matched and two wrong lags, held twelve-slot blocks, short-prefix and full-FFT pilot calibration, and archived partial-capture handling.
##### Scientific record
*  Correct spacing wins every split in 13 overlap windows with median normalized real cross term 12.34%, versus 0.12% in offset-only detections. Offset pilot prediction after subtraction has a median 0.081% improvement and is not stable against the wrong-lag control.
##### Validation
*  python -m unittest discover -s tests -v passes 134 tests with OPENBLAS_NUM_THREADS=1. Both final runs match SHA-256 2d32a593d7d6cd8b5527c137d51d5b346383c259c98560d99218d7f912539728 with no evidence mutation. Run staged integrity and whitespace checks before commit.
##### Limitations
*  Detection groups can contain missed detections, and one truncated strong frame cannot furnish the fixed ranges. The CP samples do not cover a complete H2 or measure full-band interference suppression.
#### [0.0.56] - 2026-11-21
##### Purpose
*  Remove dependence on the expected prefix for polarity selection and test the observed rate-1/3 convolutional structure at unused coded coordinates.
##### Changes
*  Add E058 terminated Viterbi scoring on two outputs, held third-output validation, CRC as a postcheck, six offset controls, and narrowband H1 rank bounds.
##### Scientific record
*  All 1009 Qin H1/H2 pairs match the preserved headers in every fold. The offset 250 MS/s stream has no complete H2 pass, and a shifted control yields one isolated CRC coincidence. LEO windows observe two or three H1 outputs with rank zero outside the fixed prefix.
##### Validation
*  python -m unittest discover -s tests -v passes 131 tests. The two E058 outputs match SHA-256 eeb09ea4fde85528d7b146fdfaf1f5326552bee6202005e80fed6f55538ea3a6 with no canonical evidence mutation. Verify staged integrity and whitespace before the commit.
##### Limitations
*  Archive symbols were previously equalized and hard decoded. H2 locations and H1 block length are inherited. No independent RF capture, new payload fields, or complete weak H2 is claimed.
#### [0.0.55] - 2026-11-21
##### Purpose
*  Measure same-frame cross-receiver support at shared nonpilot resources using the original paired IQ and carrier branches.
##### Changes
*  Add E057 raw sample projection, block-held lag-15 differences, pilot spill conditioning, mismatched controls, and archived tests across all common pilots. Reuse the existing E008 fitter with an optional withheld pilot.
##### Scientific record
*  The 36.727 s window has only carrier 527 common and all four tests fail. Its known pilot controls also fail. The 76.153 s window has no common nonpilot and seven of 28 known-pilot configurations pass, with no pilot passing every path.
##### Validation
*  python -m unittest discover -s tests -v passes 129 tests. Eight sampled E008 default real-frame results exactly equal the preceding commit. Two expanded E057 runs match SHA-256 16c42d3cd5ad59a8f369356c1a277f61bbecb7d8c2af1c32a31698e599e30c5c with zero canonical evidence mutations. Verify staged integrity and whitespace before commit.
##### Limitations
*  Historical pilot-selected frame epochs and an ideal passband bind the comparison. The controls expose limited per-slot sensitivity rather than disproving a common waveform. No new unknown payload bits or identities are verified.
#### [0.0.54] - 2026-11-21
##### Purpose
*  Use the original LEO Tracker IQ and model to test whether OFDM symbol-rate aliases survive out-of-sample pilot prediction.
##### Changes
*  Add E056 with direct read-only FrameClock reuse, input identity checks, six whole-frame group splits, within-symbol prediction, seven matched controls, and two archived runs.
##### Scientific record
*  All ten unique IQ windows retain the archived CFO branch in every split. The held error improvement is 3.34% to 16.99%, and all 420 alternative split scores fall below zero. Both pilot frequency differences are within 112 Hz of the same-window cross-IQ estimates.
##### Validation
*  python -m unittest discover -s tests -v passes 126 tests. Two Python 3.14 E056 runs return zero with no evidence mutation and identical SHA-256 3fe244bd9d418cd27df0f49bf5a13a00b6543946404f330cc35a8fdd0b36e0fe. Verify the staged project and whitespace before commit.
##### Limitations
*  The original frame timing and coarse carrier estimates condition the result. Frame splits overlap, and the paired cross-IQ estimates reuse the same recordings. No unknown payload, CRC, or spacecraft identity is verified.
#### [0.0.53] - 2026-11-21
##### Purpose
*  Close the gap between using the LEO IQ extracts and verifying the original engineering and scientific evidence.
##### Changes
*  Add E055 read-only source binding, external IQ hash checks, exhaustive whole-block paired-IQ transfer, evidence classification and archived failure and replay outputs.
##### Scientific record
*  The direct NPZ inventory reproduces 751 files and 62,861 arrays with zero schema errors. Four archived source IQ and selection files match. Both saved dual-RX windows favor the original signed relative drift in all six conditional partitions. The 76.153 s held explained fractions are 0.922 to 1.551 percent and different-time controls stay below 0.067 percent.
##### Validation
*  python -m unittest discover -s tests -v passes 124 tests. Two E055 runs return zero and match SHA-256 ee1b27d1b9d5049f1203156ae2c310e8bf4ec95a16a6cff5ff491cfc1fb8a162. The E002 inventory replay produces no changed artifacts. Run python tools/verify_project.py --staged and git diff --cached --check before commit.
##### Limitations
*  Only two paired windows are locally available. The archived chirp anchor uses the full time window and its partitions are correlated. Complete /srv/bulk/leo captures and authenticated field or emitter identity are unavailable in this comparison.
#### [0.0.52] - 2026-11-21
##### Purpose
*  Use an independent 2 MS/s three-receiver dataset to test whether the published nine-tone comb and narrowband OFDM cadence imply each other.
##### Changes
*  Archive 51 exact StarLoc IQ ranges and their provenance through Git LFS, add E054 drift and spacing transfer controls, and compare the existing WAV and LEO windows.
##### Scientific record
*  Twelve of seventeen synchronized windows transfer the 43.9455 kHz grid from RX0 to RX1 and RX2. All 24 accepted receiver views favor the fitted slope over zero or reversed compensation. None of the 36 outer-band views with a verified comb pass the frame recurrence gate. The same gate passes 16 WAV event windows and 10 unique LEO edge windows.
##### Validation
*  python -m unittest discover -s tests -v passes 123 tests. Four API re-fetches match the source range digests. Both E054 runs have no canonical mutations and SHA-256 0868f1de509c1d522d66727c4021b2181da3bdd0999ed7e41f168066036b51d2. Run python tools/verify_project.py --staged and git diff --cached --check before commit.
##### Limitations
*  Partial ZIP range hashes cannot verify complete member CRCs. The synchronous receivers share events. Coarse drift, frequency coverage, sensitivity and short durations limit inference about all beacon components and identity.
#### [0.0.51] - 2026-11-21
##### Purpose
*  Test whether two mutable bytes in MCS 85 records increment in their own tag stream and bound common encapsulation hypotheses.
##### Changes
*  Add E053 grouped record paths, constellation-marginalized counter scoring, byte-order and carry controls, structured IPv4/IPv6 and Ethernet FCS checks, and archived runs.
##### Scientific record
*  Forward steps 1 through 4 beat reverse steps in 67 of 68 raw-IQ reserved pairs and 38 of 39 Qin non-overlap pairs at both scales. Same-tag +1 beats global ordinal +1 in 38 of 49 interleaved reserved pairs. Preserve null framing checks and the initial point-tie replay failure.
##### Validation
*  python -m unittest discover -s tests -v passes 122 tests. Both valid runs yield SHA-256 212d6413720eff949475435b3488da1c763c9674e178b0158d46e95fc86e8b19 with zero canonical evidence mutations. Independent result audit confirms 139 pairs, 169 views, and 55,770 CRC hypotheses. Run python tools/verify_project.py --staged and git diff --cached --check before committing.
##### Limitations
*  The sample contains correlated pairs and overlapping captures. Distances are likelihood scales, not calibrated error rates. Carry, field width, record integrity, and plain-network encapsulation are unconfirmed.
#### [0.0.50] - 2026-11-21
##### Purpose
*  Determine whether stable bytes in the descrambled high-order systematic stream can predict later record positions.
##### Changes
*  Add E052 disjoint-bit record detection, exact byte-distance controls and a frozen transfer to Qin archived symbols, with grouped raw-IQ comparisons.
##### Scientific record
*  Recover 160 MCS 85 record candidates from raw-derived observations. Three exact byte pairs predict 67 of 71 reserved-frame successor positions; the best wrong mapping gets 36. Non-overlapping Qin groups reproduce 41 exact positions at the 1524-byte separation.
##### Validation
*  python -m unittest discover -s tests -v passes 116 tests. Both experiment replays return zero, report zero evidence mutations and reproduce their respective artifact SHA-256 values. Independent byte-mask and position recomputation agrees. Run python tools/verify_project.py --staged and git diff --cached --check before committing.
##### Limitations
*  The holdout was explored before this audit. The Qin samples share the public measurement session. Only one of the three distances has a positive transfer outside the overlapping Qin group. Complete FEC and record semantics remain unresolved.
#### [0.0.49] - 2026-11-21
##### Purpose
*  Find internal payload allocation boundaries even when adjacent regions share a constellation.
##### Changes
*  Add E051 whole-grid PN15 scanning, a local-stop diagnostic, typed H2 comparisons, swapped-order controls, and three immutable run records.
##### Scientific record
*  Nine complete measured 250 MS/s frames yield 33 exact allocation-end matches, including 19 of 25 same-alphabet boundaries. The seeded block-shuffled template yields zero candidates, and the original order beats 34 of 35 same-alphabet-schedule swaps with one tie. Keep both early MCS 88 aliases and the failed initial H2 comparison.
##### Validation
*  python -m unittest discover -s tests -v passes 114 tests. Corrected and replay runs return zero with zero canonical mutations and identical result SHA-256 b48688d94ab1009daa13660e2f1accab11e6921473e711fdc489353f8566755f. python tools/verify_project.py --staged and git diff --cached --check are required before commit.
##### Limitations
*  The short-window diagnostic was selected on the same capture, and the inferred endpoints assume frozen systematic lengths, word lengths, labels and PN15. Six 66-to-70 boundaries lack usable stops. No complete high-order FEC or payload semantics are established.
#### [0.0.48] - 2026-11-21
##### Purpose
*  Test whether H2 predicts internal modulation transitions rather than only the total payload length.
##### Changes
*  Register E050, archive header-free constellation scans, compare endpoint-preserving descriptor swaps, and measure ideal narrowband comparisons.
##### Scientific record
*  Both wideband recordings yield 21 of 22 blind internal cross-alphabet matches. All 70 distinguishable endpoint-preserving swaps fit worse, while 38 swaps preserve the alphabet timeline.
##### Validation
*  Final isolated run exited 0 with one artifact and zero canonical mutations. Verified 13 input hashes, output and code hashes, 54 unique blind matches, 70 controls, local boundaries from both raw recordings, and a separate synthetic smoke case. All 110 unit tests passed.
*  python tools/verify_project.py --staged and git diff --cached --check passed.
##### Limitations
*  Same two measurements with calibrated front ends. The blind detector retains unmatched candidates. Same-alphabet boundaries and application semantics remain unresolved; oracle narrowband masks do not decode headers.
#### [0.0.47] - 2026-11-21
##### Purpose
*  Separate physical tail words from the diversity induced by the empirical reference, then test the interpretation on WAV and NPZ.
##### Changes
*  Register E049, fit analytic families on wideband calibration groups, archive held-reference transforms, and add separate WAV band and NPZ held-carrier transfers.
##### Scientific record
*  The 117-frame subset yields 8,068 qualifying slots in 100 frames. They occupy one analytic cyclic family and 30 empirical-reference families. Held tones have three sign differences. WAV bands both choose phase 8. DSX01-S05/iq_7 passes four held-carrier transfers.
##### Validation
*  Final isolated run exited 0 with one artifact and no canonical mutations. Checked 24 input hashes and script/output hashes, 8,068 slot relations, 24 independent scalar NPZ comparisons and both WAV phase ranks. All 110 unit tests passed.
*  python tools/verify_project.py --staged and git diff --cached --check passed.
##### Limitations
*  The qualifying slots are measured binary tails. No census of all 1,009 frames or all T-codes. Narrowband estimates depend on the receive and reference model; no new application fields or identity decoded.
#### [0.0.46] - 2026-11-21
##### Purpose
*  Follow the original WAV, both NPZ snapshots and wideband reference as separate decoding branches.
##### Changes
*  Register E048 and archive held cross-band WAV projections, deduplicated frame-dependent NPZ tests, and measured wideband phase controls.
##### Scientific record
*  WAV held residual transfer scores are 0.755 and 0.872. DSX01-S05/iq_7 reproduces 12 of 14 reference phase candidates across both guards, split designs and separate cycle groups. The nine wideband controls preserve zero held sign disagreements.
##### Validation
*  Final isolated run exited 0 with two artifacts and zero canonical mutations. Verified 16 inputs, script and artifact hashes, 112 scalar phase searches, two WAV scores, and nine wideband controls. All 110 unit tests passed.
*  python tools/verify_project.py --staged and git diff --cached --check passed.
##### Limitations
*  Phase candidates require a frozen reference and receive conventions. Day, origin, absolute phase, complete unknown T-code and payload are unresolved. Shared sample subsets are not independent captures.
#### [0.0.45] - 2026-11-21
##### Purpose
*  Rebalance decoding across the original WAV, both NPZ sets, wideband recordings, and external reference frames.
##### Changes
*  Register E047 and a cross-capture evidence map. Recompute timing correlations on original samples and matched narrow views. Recalculate H1, H2 and Code 5 observability at 28 CRC-verified wideband witnesses.
##### Scientific record
*  One-frame lag peaks reproduce in 33/33 held WAV blocks and 10/10 unique NPZ windows. Wideband projections have different lag profiles. Ideal narrow masks yield zero H1 descriptor rank; the first Code 5 rank is 12 for WAV and 4–6 for individual NPZ windows.
##### Validation
*  Isolated v045-cross-capture-decoding exited 0 with one artifact and no canonical mutations. Verified 17 inputs, script and result hashes, 12 direct lag calculations, 14 projections, and 28 wideband anchors. All 110 unit tests passed.
*  python tools/verify_project.py --staged and git diff --cached --check passed.
##### Limitations
*  The lag search is conditional on candidate clock rates and bandpass choices. Capture fragments share RF provenance. Ideal rank measures model visibility and does not decode unknown messages.
#### [0.0.44] - 2026-11-21
##### Purpose
*  Test whether the frozen Code 5 relationship predicts unseen parity observations and record the limit of full-word decoding.
##### Changes
*  Register E046 and archive masked parity predictions, systematic priors, column-shift controls, and separate synthetic outcomes.
##### Scientific record
*  Three groups exceed 127 rotations with trained priors. Adjacent offsets share 990 check rows. Zero of 448 actual word attempts converge.
##### Validation
*  Run v044-ut-offset-code5-parity exited 0 with three artifacts and no canonical mutations. Verified hashes, all 1024 generator/check identities, exact masked-target invariance, and all 110 unit tests.
*  python tools/verify_project.py --staged and git diff --cached --check passed.
##### Limitations
*  Same 50 ms RF; ensemble prediction supports Code 5 geometry, while one-resource offset, individual words and unaided LLR calibration remain unresolved.
#### [0.0.43] - 2026-11-21
##### Purpose
*  Test the offset-grid H1 allocation against the downstream convolutional header and repeated systematic structure.
##### Changes
*  Register E045, archive the H2 byte and coordinate search, record the split-suffix tests, and test the E029 PN15 across whole-frame groups and all LFSR phases.
##### Scientific record
*  Two complementary frame groups recover byte 0x34 at resource 8420 and transfer its peak location. The first, second and fourth systematic halves independently select phase 21465 in both groups. The third retains cross-group repetition after PN projection but gives different PN phases.
##### Validation
*  Ran python tools/run_experiment.py audit_ut_offset_h2_systematics --run-id v043-ut-offset-h2-final with exit 0, two artifacts and zero canonical mutations. Checked five input/receipt hashes, script hash and both output hashes. Recomputed byte scores and exhaustive PN scans by direct dot products. All 110 unit tests passed.
*  python tools/verify_project.py --staged passed with 143 byte-exact evidence files, 70 dependency snapshots and eight exact WAV slices. git diff --cached --check passed.
##### Limitations
*  The two groups share one measured capture. The H2 scan is conditional on the prior H1 coordinate and transferred byte. Suffix candidates have conflicting tests; all H2 CRC attempts fail. PN15 evidence is at group level and does not certify individual Code 5 words.
#### [0.0.42] - 2026-11-21
##### Purpose
*  Resolve the E043 offset-grid pilot failure and extract a held-group header from the same measured 250 MS/s IQ.
##### Changes
*  Register E044. Fit independent dual-band pilot slopes, apply complementary whole-frame transfers, and archive the fixed-phase and known-prefix header branches with their soft inputs.
##### Scientific record
*  Fifteen held frames show known pilot gains with approximately +14.575 and +14.416 ppm correction. Both groups decode H1 3048A020 000000AD with CRC after known-prefix rotation. Fixed-phase nonprefix predictions match 169/180 and 168/180; one fixed-phase decode is rejected.
##### Validation
*  Ran v042-ut-offset-grid-header through tools/run_experiment.py (0 exit, two artifacts, zero canonical mutations). Verified input and output hashes, recomputed pilot gates and decoded the archived soft vectors. python -m unittest discover -s tests -v passed all 110 tests.
*  python tools/verify_project.py --staged passed with 143 byte-exact evidence files, 70 dependency snapshots, and eight exact WAV slices. git diff --cached --check passed.
##### Limitations
*  One RF recording underlies both groups. The known-prefix branch estimates a phase within each group. No valid H2 or single-frame Code 5 codeword is recovered; close parity-offset alternatives remain unresolved.
#### [0.0.41] - 2026-11-21
##### Purpose
*  Use the exact author-release CI16 with held timing searches to recover frames missed by the original repetition detector.
##### Changes
*  Register E043 and archive the initial search, the dual-grid audit, raw-capture hash checks, and complex header soft observations. Record the canonical data path and ignore the byte-identical local drop.
##### Scientific record
*  First grid adds 13 weak events with independent CP and two interleaved pilot checks. Three off-grid controls anchor a second timing grid, yielding 25 additional held sync detections. Fifteen B-only slots show CP correlation 0.079–0.139 with wrong-lag maximum 0.032. A tick 18 passes both header CRCs and both grouped-erasure redecodes.
##### Validation
*  Ran python tools/run_experiment.py audit_ut_weak_frames --run-id v041-ut-dual-grid (exit 0, two artifacts, zero canonical mutations), independently checked source/artifact hashes and detection counts, and ran python -m unittest discover -s tests -v (110 passed). python tools/verify_project.py --staged passed with 143 byte-exact evidence files, 70 dependency snapshots, and eight exact WAV slices.
##### Limitations
*  Single 50 ms recording already used by E014. Weak header evidence shares samples. Second-grid sample-scale fit meets the scan boundary, and its pilot and header tests do not validate. No transmitter identification or additional narrowband decode.
#### [0.0.40] - 2026-11-21
##### Purpose
*  Identify the repeat structure within the phase-aligned narrowband signal and test it against independent width and phase controls.
##### Changes
*  Add E042 with a calibrated phase increment, Fourier-series forward prediction, erasure-preserving relative bits, and fixed-reference remodulation with 60 one-bit alternatives.
##### Scientific record
*  The four-carrier model predicts held time-frequency observations with coherence 0.8997. Fifty reserved decidable positions agree with the wideband reference at phase 8. One flipped reference position slightly improves the constrained fit and remains erased.
##### Validation
*  110 unit tests, staged checks, separate synthetic 60-coefficient control, and independent full-frame FFT re-creation with scalar PN. The 1602 reliable repeated decisions contain one disagreement.
##### Limitations
*  Four carrier polarities and ten averaged decisions remain unresolved. A reference-supported repetitive waveform is not a validated payload or satellite identity.
#### [0.0.39] - 2026-11-21
##### Purpose
*  Test whether the repeated narrowband components share a time base, then compare the corrected waveform to published references.
##### Changes
*  Add E041 with split-band polynomial delay, whole-block phase permutations, matched-search controls for five public templates, and the folded complex evidence.
##### Scientific record
*  Single-band quadratic calibration yields held cross-band phase scores 0.9949 and 0.9964. The delay derivative predicts part of the independent frequency discrepancy. None of the five public templates exceeds its randomized 95th percentile under the tested channel model.
##### Validation
*  110 unit tests, staged verification, independent eigensolver and Vandermonde cross-phase replay, 399 permutation and circular-power verification. Synthetic Qin reference is recovered exactly.
##### Limitations
*  One narrowband recording, relative timing only, fixed per-band gain in template testing, and no verified synchronization fields or payload bits.
#### [0.0.38] - 2026-11-21
##### Purpose
*  Test the waveform relationship between the moving line and the variable complex spectrum in the original 2.4 MS/s recording.
##### Changes
*  Add E040 with independent opposite-band frequency transfer, whole-block permutation and time-shift controls, a finite 44 kHz comparison, and a rendered figure.
##### Scientific record
*  The two separate offset estimates agree to 1.15 Hz RMS in 33 reserved blocks. Opposite-band compensation gives held complex profile matches 0.798 and 0.796. Post-event scores are 0.038 and 0.019. The tested 44 kHz companion model does not repeat.
##### Validation
*  110 unit tests, staged validation, independent raw FFT and Gram eigensolver replay, synthetic spacing and polarity controls, and visual and SVG logo verification.
##### Limitations
*  Uses frozen clock and drift from the same WAV, allows blockwise phase nuisance, and establishes no absolute source attribution, synchronization bits, or payload.
#### [0.0.37] - 2026-11-21
##### Purpose
*  Check whether erasure-aware block parities predict reserved MCS 6 observations and measure record structure before the recurring anchor.
##### Changes
*  Add GF(2) polynomial projection and whole-group permutation controls, a separate synthetic cyclic benchmark, and a frozen anchor-prefix and cross-format audit.
##### Scientific record
*  Reference-assisted 1024-bit degree-zero projections agree 26 of 30 times, and degree one agrees 16 of 32. Two raw reserved anchor pairs and one reference-assisted pair give the finite five-bit increment with identical seven-byte prefixes.
##### Validation
*  110 unit tests and staging checks. Independent scalar folds reproduce all 48 group permutation scores in each reference-assisted path. Synthetic projections recover all known coefficient masks. Independent byte reads reproduce the three reserved increments.
##### Limitations
*  One processed archive. Low-dimensional reference-assisted projections do not establish block length, exact code, field semantics, or transfer to the narrowband recording.
#### [0.0.36] - 2026-11-21
##### Purpose
*  Test an independent same-frame edge reference and extend MCS 6 source structure beyond its opening records.
##### Changes
*  Add E038 with exact erasure and min-sum reference branches, an anchor and E-record audit, and a fully masked edge-bit test.
##### Scientific record
*  68 of 79 leading Code 5 words have unique exact erasure completions. Eight reserved frames give 59 matching MCS 6 fill decisions with 7 erasures. A separate 95-bit match locates an additional anchor and verifies one nonfill edge decision. All 37 reserved E records precede C, and all eight reserved words contain the 12-byte anchor.
##### Validation
*  110 unit tests and staged verification. An independent scalar GF(2) check reproduced all 79 completion counts and separately reproduced the 59 matches, 7 erasures, 12 exact reserved anchors, and masked edge witness.
##### Limitations
*  One processed archive session, cached ranges with inherited TLS trust limitation, and one retrospective off-fill witness. Unknown bits, FEC, integrity mechanisms, and record semantics remain unverified.
#### [0.0.35] - 2026-11-21
##### Purpose
*  Test whether frozen PN15 dewhitening reveals a stable MCS 6 record boundary and measure the dominant receive discrepancy.
##### Changes
*  Add E037 with offline grammar, wrong-phase and byte-offset controls, cross-format Code 5 transfer checks, and alternating-slot edge carrier validation.
##### Scientific record
*  The fixed prefix matched 8 of 8 reserved words and record segmentation matched 7 of 8. All 89 reserved C records have three zero low bits. Edge bin +511 accounts for 56 of 59 reserved disagreements. Cross-fit rotations agree at all 55 decided positions with 7 erasures and 4 untested.
##### Validation
*  110 unit tests. Independent scalar PN15, byte parser, carrier geometry and quadrature checks reproduced the principal counts. No alternate tested record width pair reached the threshold on reserved words.
##### Limitations
*  One processed archive session with inherited source TLS limitation. Receiver-relative records have unknown semantics and no MCS 6 FEC validation. Carrier rotations are fitted on known fill in the same frames.
#### [0.0.34] - 2026-11-21
##### Purpose
*  Expand the frozen header decoder to the full author archive, find further Code 68 material, and test new MCS information-region edges.
##### Changes
*  Archive all source header slices, measure target allocation endpoints, and add four-format PN15 tests and finite legacy encoder controls.
##### Scientific record
*  Both headers pass CRC in all 1009 frames. Code 68 is absent from this corpus. MCS 93 holds 3277 resources per word. Candidate edges at 10240, 9472, 8704 and 13568 are supported by 51 reserved last words.
##### Validation
*  110 unit tests pass. Independent checks reproduce 2018 CRCs, all 112 re-encoded header hard differences, and all 51 reserved PN interval counts.
##### Limitations
*  One processed archive capture with an unverified source TLS chain. Candidate information edges and examined legacy matrices do not identify new FEC models, and MCS 93 has one reserved PN hit.
#### [0.0.33] - 2026-11-21
##### Purpose
*  Measure archive payload endpoints independently of header quantities and test new MCS formats under frozen PN15.
##### Changes
*  Add a two-window terminal-template detector, whole-group width fitting, rounding controls and cross-32QAM PN replays.
##### Scientific record
*  All 78 reserved frame endpoints match the per-word model. New units are 16384, 5462, 4096, 3277 and 3277. MCS 75 and 81 candidate information edges are 11008 and 11776 bits.
##### Validation
*  110 unit tests pass. Independent symbol replay confirms 117 endpoint phases, five short-window reserved periods, and all 25 reserved PN intervals.
##### Limitations
*  Archive segments share one acquisition session. MCS 35 has no reserved group, the short-window detector is retrospective, and the candidate information edges do not verify any new FEC matrix.
#### [0.0.32] - 2026-11-21
##### Purpose
*  Audit a broader public frequency-domain corpus and verify a fixed legacy payload encoder outside its original IQ recording.
##### Changes
*  Add bounded HDF5 sampling, local snapshots, header and clock deduplication, frozen Code 21 transfer and exact negative controls.
##### Scientific record
*  117 archived frames pass both header CRCs and eight match the existing raw IQ by both headers and timing. Five direct and six pilot-branch held words independently match the frozen Code 21 parity.
##### Validation
*  108 unit tests pass. Independent CRC computation verifies 234 headers, packed polynomial arithmetic reproduces all held parity counts, and staged artifacts match both run manifests.
##### Limitations
*  Nine windows from one archive session, with eight raw overlap frames. The archive endpoint TLS chain was not verified on this machine. Orientation calibration is retrospective and Code 68 was absent in the inspected subset.
#### [0.0.31] - 2026-11-21
##### Purpose
*  Test systematic QC and affine candidates at the measured 6144-bit Code 68 boundary without fitting reserved frames.
##### Changes
*  Add exact local-ring rank, contradiction and prediction calculations, a calibration-only single-symbol screen, synthetic controls and a reproducible report.
##### Scientific record
*  Seven assisted words leave 4352 or 2560 coefficient degrees of freedom per output block at lifts 256 and 512. The full affine lift-2048 held prediction has 3100 differences out of 6144 parity bits.
##### Validation
*  106 unit tests pass. Exhaustive independent enumeration matched 1026 small-ring cases. The existing x-domain solver reproduced the affine held differences, and three run receipts preserve the numerical evidence.
##### Limitations
*  All seven measured words come from one capture. Exact inconsistency can arise from receiver errors or candidate assumptions. No complete Code 68 encoder was established.
#### [0.0.30] - 2026-11-21
##### Purpose
*  Test the frozen 250 MS/s PN15 model against the other wideband recording, and constrain the Code 68 information-region boundary.
##### Changes
*  Add a six-format full-word audit, wrong-phase and byte-order controls, Code 68 complex likelihood and remodulation, and whole-frame transfer of two periodic templates.
##### Scientific record
*  Four Code 68 allocation-ending words match 16535 of 16541 bits. All 1024 bits immediately before candidate boundary 6144 match and 522 of 1024 immediately after disagree. Held-out Code 21 and 28 templates match 386 and 955 bits without disagreement.
##### Validation
*  103 unit tests pass. Independently regenerated PN15 and sliced Code 68 complex symbols to reproduce all accepted counts and MSE. Hard and soft results are identical across the two archived runs.
##### Limitations
*  The Code 68 boundary is retrospective and within four bits of each complex-symbol estimate. A 3/4 rate is conditional, and no Code 68 FEC or protocol meaning was recovered.
#### [0.0.29] - 2026-11-21
##### Purpose
*  Test the frozen word-relative PN15 against recurring nonzero contents outside the allocation final words.
##### Changes
*  Add a whole-frame period fit, word-wide template searches, shifted PN controls, same-coordinate 16QAM remodulation, and an evidence report with three run receipts.
##### Scientific record
*  Nine MCS 66 words across nine frames match the 12-bit pattern at the strict gate. Five reserved words match 1153 of 1159 bits and 289 full symbols give MSE 0.03145. No raw or shifted phase control passes.
##### Validation
*  101 unit tests pass. An independent PN recurrence and direct 16QAM replay reproduce the retained interval counts and waveform distance. The full hard scan is identical before and after adding remodulation.
##### Limitations
*  Exploratory split within one public capture. The MCS 85 hit only passes a relaxed gate. The repetition does not establish semantics or an FEC model.
#### [0.0.28] - 2026-11-21
##### Purpose
*  Test whether the frozen PN15 sequence identifies cross-32QAM labels and transfers across allocations in the public 250 MS/s capture.
##### Changes
*  Add raw IQ extraction, pooled gain estimation for short regions, one-to-one PN label assignment, whole-frame transfer checks, and extra bit diagnostics. Preserve the failed extraction receipt.
##### Scientific record
*  Four MCS 85 calibration frames recover the same 32-point map. Ten reserved cross-32QAM tail regions match 73726 of 75750 predicted bits. All 25 accepted PN regions are allocation final words.
##### Validation
*  98 unit tests passed. A direct PN recurrence and nearest-point recomputation from complex samples reproduced all ten reserved cross-32QAM interval counts. The final diagnostic rerun retained the same mapping and interval results.
##### Limitations
*  All transfer samples share one public capture. Candidate boundaries do not establish the FEC matrix, payload fields, or measured BER.
#### [0.0.27] - 2026-11-21
##### Purpose
*  Identify the repeated structure in received MCS 66 and 70 final words and validate a predictive sequence.
##### Changes
*  Add cross-frame word comparison, contiguous match detection, within-unit PN15 phase fitting, waveform checks, boundary hypotheses and legacy gap transfer controls.
##### Scientific record
*  Byte-reversed PN15 phase 21465 matches all 6404 fitting-consensus positions and 37374 of 37556 reserved positions. Eight final words match, with no accepted nonfinal word or adjacent-phase control. Endpoints cluster near 12288 and 12800. The older gaps do not transfer.
##### Validation
*  97 unit tests passed. Independent PN and IQ recalculation matches archived counts. Common outputs agree across successful runs. Verified staged artifacts, historical hashes and LFS.
##### Limitations
*  Retrospective whole-frame split in a single capture. The repeated sequence constrains candidate boundaries but does not determine FEC, scrambler layer, air-link BER or application semantics.
#### [0.0.26] - 2026-11-21
##### Purpose
*  Build measured candidate words for MCS 66 and 70 and test whether published older encoders transfer.
##### Changes
*  Archive matched baseline and geometrically refined IQ. Add finite lane and offset search, high-margin syndrome scores, fixed Code 21 re-encoding, hard block projections, and known-code synthetic controls.
##### Scientific record
*  376 and 91 candidate words, with 196 and 50 reserved. Code 39 and paired Code 3 retain about half failed checks even after margin screening. The noise-matched scale controls preserve a strong syndrome bias. Code 21 fixed Gray and the selected coarse rank projections do not supply a verified relation.
##### Validation
*  95 tests passed. Independent extraction replay produced byte-identical JSON and NPZ. Checked training and reserve counts, repeated aggregate results, manifest hashes, staged project integrity and LFS.
##### Limitations
*  Fixed candidate word width and Gray-lane family. Gaussian controls cannot represent all receiver errors. No new FEC, application fields or narrowband data proven.
#### [0.0.25] - 2026-11-21
##### Purpose
*  Test the user WAV directly for the previously measured 60 bit template with receiver and noise controls.
##### Changes
*  Add native complex sample multi-tone estimation, grouped fixed-phase checks, PN and event selectivity, timing and guard controls, and in-memory waveform injections.
##### Scientific record
*  1184 candidate frames from 74 blocks. Short phase 52 appears with the low guard but also with wrong PN and timing delay. Joint PN and event selectivity weakens at the higher guard. Injected short phase recovers only at the strongest tested amplitude.
##### Validation
*  92 tests passed. Verified native int16 synthetic phase restoration, matrix-derived real held scores, common results across runs and artifact hashes. Staged verifier and LFS checked.
##### Limitations
*  Clock and carrier grid inherited from WAV fits. Same-capture groups and finite shared-phase hypothesis. Short ambiguous match and no validated fields or new RF bits.
#### [0.0.24] - 2026-11-21
##### Purpose
*  Determine whether the measured wideband 60 bit tail is related to a public rotation reference and whether original narrowband records identify it.
##### Changes
*  Add exact reference comparisons, band projection ambiguity counts, group-held short and extended tests, lane-preserving controls, and receiver-boundary sensitivity.
##### Scientific record
*  The Qin-to-analytic ratio equals the complement of the E025 cycle on all 294172 nonpilot resources in slots 9 to 301. No short-tail match passes in ten unique NPZ windows. After reference projection only one extended match persists across both guards and its held-group phase is unstable.
##### Validation
*  90 unit tests passed. Independently checked the modulus-four rotation difference. Shared final results match across runs. Staged project integrity, evidence hashes and Git LFS checked.
##### Limitations
*  The wideband and template comparison is not an independent capture. The narrowband estimator uses prior receiver fits, finite candidate geometry and phase, and conditional controls. WAV uses ideal geometry only. No additional measured bits or fields validated.
#### [0.0.23] - 2026-11-21
##### Purpose
*  Measure the terminal binary transition and test a repeatable bit pattern in the 250 MSps wideband recording.
##### Changes
*  Add IQ-only modulation-edge scoring, Code 5 assisted carrier calibration, complementary whole-frame template checks, and separate versus joint allocation rounding tests.
##### Scientific record
*  Nine complete frames show a binary tail. Both training groups recover the same minimum period of 60. The reserved portions give 16413 matching signs. Modulation gives eight exact allocation endpoints and one plus-one difference. Template refinement gives nine exact endpoints.
##### Validation
*  86 unit tests passed. Shared science results match across successful runs. Final arrays match the sequence run byte for byte. Recounted all reserved signs from archived complex symbols and checked staged artifacts and Git LFS.
##### Limitations
*  A single public capture and retrospective frame splits. Receiver and fixed constellation bank are conditional. Exact generation, tail function, payload FEC and user narrowband transfer remain unverified.
#### [0.0.22] - 2026-11-21
##### Purpose
*  Classify the user-supplied 250 MSps capture and test whether narrowband second-header observations uniquely determine resource assignments.
##### Changes
*  Record the matching intake SHA-256, replay the archived 250 MSps CI16, project both verified wideband header sets into the original receiver bands, and retain finite-field ambiguity witnesses.
##### Scientific record
*  The replay reproduces 20 header CRCs and 38 exact Code 5 words. All 28 reference H2s retain six WAV coordinates; the NPZ union adds none on these geometries. 26 of 31 distinct paired references collide. All 28 admit CRC-compatible witnesses even with known MCS.
##### Validation
*  82 unit tests passed. Both replay artifacts are byte-identical to the earlier receiver run, E024 results match across runs, and 840 synthetic witnesses were re-encoded and CRC-checked. Staged integrity, run digests and Git LFS checked.
##### Limitations
*  Ideal in-band hard bits and known H2 geometry, prefix and padding. Same-frame band union is hypothetical. No new bits estimated from the original WAV or NPZ.
#### [0.0.21] - 2026-11-21
##### Purpose
*  Verify Code 68 boundaries and distinguish hard-decision algebraic failures from transmitter-code attribution.
##### Changes
*  Record the supplied v2 PDF digest and check its allocation rules. Add Code 28 assisted geometric calibration, local transition checks, exact symbolic label equations, systematic QC candidates and erasure controls.
##### Scientific record
*  All four allocation endpoints match. Code 3 and Code 21 hard-symbol equations have ranks 63 and 64 in both frame groups and force all 120 point pairs to collide. Erasing 5 percent of the lowest-margin symbols gives zero retained checks in disagreement for the original mapping in the low-variance synthetic control. The measured Code 3 equations still force all collisions after 20 percent erasure.
##### Validation
*  79 unit tests passed. Two run receipts have exit 0 and byte-identical observation NPZs; shared JSON fields agree. Staged project integrity, manifest artifact hashes and Git LFS checked.
##### Limitations
*  Seven candidate words from one published capture. The grouping, width and labels are conditional. Failure on hard decisions does not determine the transmitter code. No native Code 68 coding rule or payload fields recovered.
#### [0.0.20] - 2026-11-20
##### Purpose
*  Test whether the unresolved Code 28 and Code 37 received coordinates reuse a published PN sequence or a common short feedback rule.
##### Changes
*  Add shared-template tests, five fixed PN coordinate models, per-word phase transfer, exhaustive 16-bit parity fitting, waveform distance checks and synthetic controls.
##### Scientific record
*  All 51072 examined gap bits remain unchanged. Actual per-word PN transfer is 12211/24192 and 682/1344. Synthetic transfer at 5 percent flips exceeds 94 percent. All affine fits fall within matched controls.
##### Validation
*  77 tests passed. Common outputs of the two runs agree exactly. Archived artifact digests, staged project integrity and Git LFS checked.
##### Limitations
*  One legacy capture and overlapping frame splits. The tested models are finite. Other generators and field semantics remain unidentified.
#### [0.0.19] - 2026-11-20
##### Purpose
*  Resolve the Code 28 full-matrix reproduction discrepancy by testing receive calibration and exact training consensus.
##### Changes
*  Add per-frame sample-grid refinement, crossed geometric equalization, two grouped finite consensus fits, bounded symbol correction, and independent FFT re-encoding.
##### Scientific record
*  Both groups recover identical 9 by 7 QC1024 coefficients. Initially 145 words pass, and after 55 core-bit changes across 44 words all 189 re-encode. All 1354752 parity coordinates match independent convolution. E020 quotient coefficients match exactly.
##### Validation
*  75 unit tests passed. Main and repeat run hashes match. Verified the high-margin published split independently, all final parity, unchanged unknown coordinates, staged evidence digests and Git LFS.
##### Limitations
*  The receiver variant was explored on one known capture, with overlapping calibration splits. The result reproduces a published core without a sparse check graph or independent transmit truth. The extra received 256 bits and two label positions remain unresolved.
#### [0.0.18] - 2026-11-20
##### Purpose
*  Reproduce the known-paper Code 28 relation incrementally after full hard-bit fitting failed.
##### Changes
*  Add repeated-root coefficient transform, hard and soft sequential estimation, whole-word controls, known Code 21 validation, and an audit of the supplied paper.
##### Scientific record
*  The hard fit reproduces the constant term and agrees in five of seven first-order columns. All twelve reliability weights yield the same first-order term across both splits, with held-out matches 500/623 and 563/686. At the next term the full matrices disagree.
##### Validation
*  72 tests passed. Hard-run output hashes exactly match the replay. Independently verified identical two-term arrays across 24 weighted fits, checked staged artifacts and Git LFS.
##### Limitations
*  Variance scales and weighting alternatives were explored after hard-bit results. The two splits overlap in one capture. The supplied paper reports a full matrix relation, while the local reproduction remains a two-term projection.
#### [0.0.17] - 2026-11-20
##### Purpose
*  Audit individual Code 28 word packing and test recoverable coding structure after full hard-decision inversion fails.
##### Changes
*  Add full IQ extraction, frozen point-pair boundary tests, exact random-subset screening, and exhaustive block-parity transfer with within-frame permutation controls.
##### Scientific record
*  Both holdouts match the last-symbol point pair at 5462 resources. The continuous packing control fails. Full QC1024 fits are inconsistent. Both block-parity fits select the same seven columns with 482/623 and 527/686 held-out matches, beyond all 199 controls per split.
##### Validation
*  68 unit tests passed. The two audit runs reproduce all shared values. Project integrity, staged manifests and Git LFS verified.
##### Limitations
*  Two overlapping splits of one published capture. The block projections do not identify cyclic shifts or a complete mother code. Unknown coordinates, transmitted bit polarity and source semantics remain unresolved.
#### [0.0.16] - 2026-11-20
##### Purpose
*  Reproduce five measured coding formats from published QC shift tables and test Code 10 identifiability.
##### Changes
*  Add traceable Figure 12 transcription, parity-side inversion, fixed-mapping soft decoding, negative controls and a cyclic input span audit.
##### Scientific record
*  14 words pass directly and two converge in one iteration. All 16 re-encode. Code 10 input rank is 8191 and adding Code 39 stays at 8191. Code 5 zero-embedded and scaled shift controls both fail all words.
##### Validation
*  65 unit tests passed. Two successful runs have identical observation NPZ hashes. Direct binary elimination over 10240 rotated rows corroborates the ring input-rank computation. Staged artifacts and LFS verified.
##### Limitations
*  The matrices and observations are from published data. The single Code 27 and Code 39 words do not constitute replication across captures. Polarity, the missing input direction and application data remain unresolved.
#### [0.0.15] - 2026-11-20
##### Purpose
*  Validate the published Code 37 shortening relation using a frozen mother generator and expose unsupported observed coordinates.
##### Changes
*  Add bounded symbol-syndrome search, grouped constellation mapping, exact completion checks and a validity mask for the 7808-bit core.
##### Scientific record
*  The initial two-symbol limit fails. A follow-up search gives one mapping on four calibration words and validates all three reserved words. All 21504 core parity bits re-encode after 17 hard changes. A raw valid word uniquely implies the 384 zero mother bits. The received middle segment remains unresolved.
##### Validation
*  62 unit tests passed. The extended runs produce identical NPZ hashes. Independent parity, unchanged unknown-bit mask and completion checks passed. Staged integrity and Git LFS verified.
##### Limitations
*  Initial constellation exploration used one known capture. The extended bound follows observed failures. Correction uniqueness applies only to the stated search domain. Application meaning and the middle 384 observed bits remain unknown.
#### [0.0.14] - 2026-11-20
##### Purpose
*  Recover the measured Code 21 systematic relation on separated whole-frame groups and test direct transfers from frozen Code 9.
##### Changes
*  Add packed GF(2) quotient-ring elimination, a training-only QPSK convention bank, frozen parity and transfer controls, and bounded single-bit syndrome matching.
##### Scientific record
*  Both assignments recover identical matrices. 283 of 284 observed words have zero initial syndrome. A unique one-bit change resolves the remaining syndrome and has the smallest symbol-distance penalty among single-bit candidates. Both direct Code 9 transfers fail all 284 words.
##### Validation
*  59 unit tests passed. Main and replay JSON and NPZ hashes agree exactly. Independent dense GF(2) re-encoding checked all 284 corrected-array words. Staged archive receipts and Git LFS verified.
##### Limitations
*  The convention bank follows a recorded failed fit. Both groups come from the same capture. Single-bit uniqueness is bounded to one changed hard decision and does not certify transmitted truth. Sparse checks, wider generalization and source fields remain open.
#### [0.0.13] - 2026-11-20
##### Purpose
*  Test the published rate-5/8 Code 9 relation with fixed resource positions and two whole-frame assignments.
##### Changes
*  Add E015 Code 9 extraction, time-continuous cross-edge pilot phase correction, GF(2) parity recovery, a dense equivalent check basis and same-length Code 5 controls.
##### Scientific record
*  Initial wrapped-slope fits failed with 1024 and 1664 inconsistent equations. Unwrapping along time yields identical generators and zero differences in 9984 and 6144 held-out parity bits. Both cross-code directions, both shifts and whole-word complement fail every word.
##### Validation
*  55 unit tests passed. The unwrapped run exited 0 and the wrapped control reproduced the original exit 2, failed fits and arrays. Recomputed the systematic syndrome and parity checks on all 31 words. Verified preserved evidence, staged receipts and LFS.
##### Limitations
*  Both splits share one published-model capture and some frames. The phase remedy followed the baseline failure. Sparse check recovery, Code 9 cross-capture transfer, true BER and application fields remain open.
#### [0.0.12] - 2026-11-20
##### Purpose
*  Check whether the Code 5 relation fitted from the legacy capture holds on a different measured downlink capture.
##### Changes
*  Import the hash-pinned 50 MB CI16 asset with Git LFS and add E014 acquisition, pilot calibration, variable PDU decoding and complete-resource gates.
##### Scientific record
*  Nine full frames and one partial frame each passed both header CRCs. All 38 observed Code 5 words passed frozen P/H, with zero disagreement over 38,912 parity bits. All 114 shifted or no-PN control words disagreed. The 38 words are distinct under global complement and disjoint from the old capture.
##### Validation
*  52 unittest cases passed. Two isolated validate_ut_capture runs exited 0, left canonical evidence unchanged and produced byte-identical JSON and NPZ. Direct array parity and syndrome recomputation agreed. Project verification checked 143 preserved files, 70 snapshot files, 8 WAV slices and 81 Python files.
##### Limitations
*  The complete-frame result was already reported by the release author. The terminal frame has data only through slot 36 and lacks the residual timing fit. No new RF acquisition, application-field semantics or true BER measurement.
#### [0.0.11] - 2026-11-20
##### Purpose
*  补齐稠密生成矩阵尚不足以证明LDPC的缺口，搜索完整稀疏对偶、证明等价码空间，并用真实观测与人工/合成真值分开检验软纠错。
##### Changes
*  新增E013精确全维低重量搜索、独立稀疏选行、GF2秩/正交/逆重构和同步归一化min-sum；保存H、8种子、全部逐例译码、强噪声失败及报告，补充5张公式卡和Gallager/归一化BP/作者C++来源阅读等级。
##### Scientific record
*  冻结P上搜索3337744规范化支持，8个重量6轨道产生1024x2048的H，rankH=rankHp=1024、GHT=0并逆重构同一P；列重量2/3/4。原93字初始综合为零且0迭代，不冒称真实空口纠错。人工每字1/4/16LLR翻转93字全部恢复；合成AWGN sigma0.4/0.6/0.8各16字恢复，sigma1.0为0/16、残余4563位，失败完整保留。未恢复源语义或新捕获泛化。
##### Validation
*  47项unittest通过，含已知小型循环码稀疏满秩/前向对账、弱错纠正、LLR缩放齐次及合法但错误码字反例。隔离运行v011-sparse-code5返回0、原封存证据改动0，运行产物和代码哈希核验一致；143项原证据、69项来源快照、8个WAV切片及77个活动Python文件通过，提交前检查暂存哈希和LFS。
##### Limitations
*  同捕获继承生成关系及QC128/重量6有限先验，等价稀疏表示不识别唯一发送实现、girth、最小距离或容量。人工错误/64个模拟字不是新RF或通用BER证据，零综合只证明码成员关系；无裁剪min-sum正LLR缩放齐次，不将多尺度当独立验证。独立宽带验证、其他码号、源字节语义和原窄带有效消息仍待后续，长期目标继续。
#### [0.0.10] - 2026-11-20
##### Purpose
*  从头部和近似分配端点推进到真实载荷内部，用固定接收标号和预定训练码字恢复并检验二元生成关系，为稀疏校验和实际纠错建立数值基础。
##### Changes
*  新增E012分数采样/CFO/SSS/半导频校准、GF2消元和QC128矩阵恢复；保存两次隔离运行、逐字观测/硬比特/P/控制/报告，恢复4项旧载荷来源并纠正H2误标签的继承边界，补充6张公式卡和作者有限域实现来源。
##### Scientific record
*  14训练字QC扩展1792方程，秩1024且零矛盾；77保留首段字78848校验位及2个后续码字全部零差异，共93/93字一致。43200保留导频和4104已知H1编码位标号零差异。±1资源错位和199次校验排列均失败，无CFO为0/93；整字取反93字仍通过，证明奇偶关系不能单独定极性。单位尺度重调制NMSE0.607，已知前缀复数尺度跟进降至0.0278，固定翻位控制0.276；原符号/比特/P逐点不变。
##### Validation
*  44项unittest通过，含分数插值、独立保留导频扰动、GF2秩亏/矛盾和QC前向模型；两次运行返回0、封存证据改动0，产物哈希和矩阵一致。143项原证据、69项来源快照、8个WAV切片和74个活动Python文件核验通过；提交前检查4项外部原件/索引哈希与LFS。
##### Limitations
*  同捕获继承接收/结构模型，77字只排除于本次P拟合，不称全程未见数据；原91字输入秩91，识别依赖QC。仅得到稠密生成矩阵，尚无稀疏满秩H或完整LDPC纠错证明；零差异是对接收位而非发送真值/BER，系统位未恢复应用语义。前缀尺度为首轮触发的明确跟进，独立捕获及用户窄带消息仍未解决，全球文献收集继续。
#### [0.0.9] - 2026-11-20
##### Purpose
*  将已解头部推进到可证伪的资源长度预测，用不读取头部的信号诊断核查端点、短尾盲区和字段宽度歧义，为逐码字检验提供边界依据。
##### Changes
*  新增E011完整FFT/PN网格、固定相干量尾部检测、单变点SSE、3582次窗排列、正单位可行性线性规划及逐帧端点证据；追加5张公式卡和原论文/作者GitHub代码/专利来源边界，保持原公式库与旧工程只读。
##### Scientific record
*  同捕获18帧主方法16个局部对比上升沿，相对冻结预测RMSE11.93资源、最大35；370/938资源短尾未过门。0.60阈值原始候选跳动267232资源且局部门拒绝；无PN/错PN均0候选，3582排列有3个局部门假候选。19/20位模型均有正单位解、最小最大残差6.55资源；19位单位零空间3维，近似端点不能唯一排除。未增加应用明文或用户窄带有效消息。
##### Validation
*  39项unittest通过，含FFT/PN逐点对账、合成边界、短尾拒绝及负最小范数但正解存在的反例；两次隔离运行均返回0、原证据改动0，跟进未改变主信号诊断。143项原证据、65项来源快照、8个WAV切片及70个活动Python文件通过；提交前核验运行产物哈希、暂存差异和LFS。
##### Limitations
*  全部来自同一历史捕获和继承单位模型，非独立采集；相干度/单变点只是候选统计，不能认证填充或编码。正单位拟合是同数据拟合，19位解的弱物理约束不证明其真实；近似端点无法决定逐码字取整，需固定间隔和奇偶关系及独立捕获。来源收集持续，Page仅书目核实，未冒称全球穷尽或公式全复现。
#### [0.0.8] - 2026-11-20
##### Purpose
*  继承已恢复宽带后端，用字段预测位置和块数，恢复完整可用头部并明确格式歧义，为后续载荷资源检验建立证据。
##### Changes
*  新增E010资源几何、窗口完整性检查、第二头部软译码和对照；只读快照9项旧源码存档并扩展完整性核验；保存两次隔离运行及带日期报告、更新文献字段依据。
##### Scientific record
*  同一480MS/s捕获恢复18组36头部，CRC和硬重编码全部通过，原17个H2全部匹配存档；补回PSS起点在文件前18样点的一组。H2位置由H1预测、N由前缀决定，CRC不参与搜索。72错位和512排列全部未通过前置格式门，非584次CRC检验；19/20位布局均满足填充，仍未消歧。用户窄带有效消息仍为0。
##### Validation
*  33项unittest通过，含合法编码但错误CRC仍失败的反例；主隔离运行v008-complete-header-layout-02返回0、原封存改动0，两次数值JSON一致；143项原证据、65项来源快照、8个WAV切片和67个活动Python文件核验通过。提交前核查9项外部原件未变、索引哈希和LFS完整性。
##### Limitations
*  继承相同捕获历史参数，新增边界内容和程序复跑不构成独立采集或独立协议发现；已知前缀消歧，trellis尾零为约束。字段宽度及码号语义仍有条件性，未验证载荷明文、独立捕获泛化或卫星身份；全球文献与代码收集持续进行。
#### [0.0.7] - 2026-11-20
##### Purpose
*  先继承用户指定的两套旧研究，把已有宽带协议成果恢复为当前项目可复现的实测正对照，避免在窄带信息缺口上重复造轮子。
##### Changes
*  新增 E009 来源导入、软 Viterbi/盲 BPSK 头部后端和资源排列控制；定向封存47项材料、索引17份PDF和10个代码包，记录主论文、作者代码与数据版本的研究登记表。增加导入快照完整性核验。
##### Scientific record
*  历史CSV哈希一致，11520180个complex64样点与NPY逐样点一致；旧PN与当前PN在306000资源上仅差全局负号。新实现从旧480MS/s实测IQ重解17/17第一头部，完全匹配旧存档且硬重编码零差异；极性由已知前16位决定，CRC不参与参数选择。512个资源排列控制有1次CRC偶合但伴随58个重编码差异，联合精确重编码为0/512。用户窄带消息仍为0。
##### Validation
*  28项unittest通过；隔离运行v007-legacy-wideband-replay-02返回0、封存改动0；63个活动Python文件语法、143项原证据、56项依赖/新来源快照和8个WAV切片核验通过。提交前检查新增47项快照的Git/LFS索引哈希及全部差异。
##### Limitations
*  历史参数曾在同一捕获上选择，当前4/13随机帧分组仅是条件性回归，不是独立未打开验证；已知16位前缀用于极性。17个PDF是来源索引，不声称全文结论均已复现；代码包数量不等于解码器数量，全球收集工作继续。当前上游已切换为不同50ms数据，旧载荷否定和身份推断不自动继承；第二头部和独立捕获泛化留待后续。
#### [0.0.6] - 2026-11-20
##### Purpose
*  检验未知重复成分能否通过前端边缘敏感性、跨接收机预测和单事件重采样设置变化，收紧信息解码的证据边界。
##### Changes
*  增加可配置符号边缘舍弃、已知 CFO 下白噪声方差传播、跨接收机同码位预测与敏感性汇总；分别保存所有运行和失败日志。
##### Scientific record
*  去重28案例在0.6/1.5/2.5样点边缘舍弃下分别11/6/0个通过条件筛查，模型噪声方差中位指标增大约5.6倍；不能直接判定滤波伪迹。三个跨接收机检验校正p为0.359、1.000、0.999，未合并码字。保持999次重采样后，细线延迟条件区间对20/40/80ms噪声组敏感，不支持微秒级同步。未知认证比特与消息仍为0。
##### Validation
*  25 项 unittest 通过，含无噪声/有噪声跨接收机已知图样、公共参考空假设、严格边缘模型恢复与噪声方差单调性。三个边缘完整审计、三个999次沿敏感性、跨接收机检验和可执行汇总均返回0。143项封存证据与9项快照哈希、8个WAV切片、59个活动Python文件及暂存区检查通过。
##### Limitations
*  跟进检验使用相同数据，非独立确认。白噪声方差模型忽略有色滤波与CFO估计误差；码位排列依赖交换性。单事件条件分位区间部分不含点估计，提示重采样偏差或模型失配，不作为普遍物理时延置信区间。首次跨接收机输出的NumPy整数序列化失败记录保留。本版没有完整消息译码。
#### [0.0.5] - 2026-11-20
##### Purpose
*  按现有架构开展首轮全面离线实验，验证接收预测、未知重复成分和编码资源是否足以支持消息译码。
##### Changes
*  新增 E008 数值方法、两份 NPZ 交叉周期拟合、WAV 正交 PSS/SSS 相位检验、卷积码/CRC 擦除秩界与可执行汇总脚本；记录 18 项基线复跑、相同参数终止沿复现及失败运行。
##### Scientific record
*  12 个 NPZ 窗口只有 10 个样点唯一窗口；28 个去重载波案例中解析 PN 对比筛查 14 个通过条件性 family p<0.01，剔除第一秩公共模式后 11 个。WAV 错误 SSS 对照秩比例 0.015；公开第一头部即使加 CRC 和已知前16位仍有40个自由维度。没有认证未知位或 CRC 消息。
##### Validation
*  23 项 unittest 通过，含独立合成正/负对照、保留周期频偏预测与实际编码矩阵校验；18 项基线和新审计成功运行。历史相同参数终止沿产物字节一致；基线差异逐项记录浮点、元数据和不同重采样设置。143 项封存哈希、9 项依赖快照、8 个原始切片及暂存区核验通过。
##### Limitations
*  统计推断依赖整周期/整块相位旋转空假设，继承既有采集锚点；第一秩剔除为看到初步结果后的诊断，不算独立确认。接收滤波和已知信号泄漏仍可能解释部分重复成分。首次合成参考夹具假设及首次头部输入键名错误的失败记录均保留；本轮没有穷尽未知协议。
#### [0.0.4] - 2026-11-20
##### Purpose
*  全面实验前修复发现的路径迁移回归，恢复已知导频负对照的可执行性。
##### Changes
*  恢复 audit_nonpilot_leakage.synth 的复数零数组；迁移器只替换含 Path 构造的输出目录赋值，不再依据变量名误改数值数组。
##### Scientific record
*  回归测试先复现 WindowsPath 不可下标错误；修复后原导频泄漏负对照返回 0，产物与整理前封存结果字节一致，未改变原始录波和已有科学结论。
##### Validation
*  16 项 unittest、完整性核验通过；runs/v004-restored-pilot-null 记录代码与输入哈希、退出码 0、封存改动 0。检查全部 experiment_output 赋值，未发现其他局部数值数组误替换。
##### Limitations
*  此前三个快速对照未覆盖该合成函数，不能据此宣称全部旧脚本已验证。本版只修复执行回归，全面实测复跑和新的未知结构实验继续独立记录。
#### [0.0.3] - 2026-11-20
##### Purpose
*  将逐次补丁版本与科学实验日志要求落实为本地 Git 提交守卫，防止遗漏和跳号。
##### Changes
*  新增暂存区 VERSION/CHANGELOG 检查、提交主题检查、历史日志保全检查，以及版本准备与钩子安装工具。
*  保留 Git LFS 的 pre-push/post-checkout/post-merge/post-commit 钩子；更新仓库规则与使用说明。
*  运行记录禁用文本换行转换，使日志与产物哈希在 Git 检出后仍对应实际记录字节。
##### Scientific record
*  本版只调整实验治理和检查，不改变原始 IQ、参考、数值证据或科学结论；合成教学与未知空口消息仍明确分开。
##### Validation
*  14 项 unittest 通过，含真实临时 Git 仓库的错误提交拒绝、合法提交接受和重复准备版本拒绝。首次整套测试暴露 Windows 环境变量恢复问题，改用模块依赖替身后通过。
*  tools/verify_project.py 核验 183 项迁移、143 项字节一致证据、9 项依赖快照、49 个活动 Python 文件和 8 个原 WAV 切片；暂存区字节核验、Git LFS 完整性与文本差异检查在提交前记录。
*  首次治理检查记录器误选 PATH 中缺少 NumPy 的另一套 Python，完整性步骤失败；改用 sys.executable 的绝对路径重新核验，失败日志与后续结果均保留在 runs/v003-governance-validation*。
##### Limitations
*  钩子是本地防误操作机制，新克隆须安装；它不能证明自然语言日志真实，也不代替科学对照或服务端保护。本版未重跑全部历史信号分析。
#### [0.0.2] - 2026-11-20
##### Purpose
*  将平铺研究目录整理为可追溯的科学实验项目，保留原始证据并避免复跑覆盖封存产物。
##### Changes
*  按 E001–E007 分类脚本、数值结果、图表和报告；分离原始数据、CI16/候选片段、参考与教学材料。
*  新增项目入口、七组实验记录、当前证据边界、复现说明、环境版本和迁移清单。
*  将常用外部选段/常量复制为有哈希的只读小快照；修正脚本和 Notebook 的工作区绝对路径。
*  引入独立运行入口：缓存证据副本，版本化命令/代码/输入哈希、日志及改变的输出；失败运行同样保留。
##### Scientific record
*  183 个原文件全部有新位置；143 个封存数据/参考/报告保持原始字节，39 个脚本及 1 个 Notebook 只调整路径和执行组织。
*  原始 WAV 未改变，8 个候选 NPZ 切片逐样点对应原录波；外部依赖与来源许可缺口明确记录。
*  三项合成对照通过：中心载波模型、循环估计器、投影译码闭环；未增加任何本地未知比特或有效 CRC 消息。
##### Validation
*  python -m unittest discover -s tests -v：6 项布局与路径隔离检查通过。
*  python tools/verify_project.py：迁移覆盖、143 项证据哈希、9 项依赖快照、活动代码/Notebook、跨组引用和 8 个原始切片核验。
*  runs/v002-central-model-control、runs/v002-cyclic-control、runs/v002-projection-control：均返回 0，封存证据改动为 0，数值产物与原对照一致；运行时 HEAD 为 0.0.1，待提交代码由清单哈希记录。
*  提交前再次核验暂存区/LFS 的封存证据字节。
##### Limitations
*  未重跑全部历史分析；部分旧产物来自交互执行，没有完整独立生成脚本。
*  E002 全库清点/轨道审计仍需外部仓库；小快照不是完整数据集。缺失的外部 LICENSE 未补造。
*  隔离入口是防误覆盖路径管理，不是安全沙箱。历史报告的绝对路径和阶段判断原样保留；当前结论以 docs/CURRENT_STATUS.md 为准。
*  自动版本/changelog 提交守卫在下一版引入。
#### [0.0.1] - 2026-11-20
##### Purpose
*  在整理目录前建立可回溯的原始工作区基线，避免移动文件或修正路径后丢失证据。
##### Changes
*  初始化项目版本、Git/LFS 文件规则和项目级科学实验约束。
*  封存当前脚本、参考材料、原始录波、数值结果、图表和报告。
##### Scientific record
*  provenance/baseline_manifest.json 逐文件记录导入前的路径、字节数和 SHA-256。
*  本版本仅记录现有状态，不重算实验，不增加采集，不改变解码结论。
##### Validation
*  清点工作区文件，排除可再生的 Python 字节码缓存。
*  核对原始 WAV SHA-256 为 af03914ea773bf2eaa2698dd674afa6ac6a5ecc9cb6a69f81350777ab5789041。
*  确认 Git 2.56.1、Git LFS 3.8.1 和本机已有提交身份可用。
##### Limitations
*  这是整理前快照，目录分类、可迁移路径和自动提交检查将在后续版本独立引入。
*  历史报告含当时的绝对路径与阶段性结论，保留其原始内容以供溯源；没有新增有效载荷解码。
