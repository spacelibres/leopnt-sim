# Public orbit ephemerides (CCSDS OCM)

This document covers the `ephemeris` module and the `starlink-ephemeris`
binary.  It is separate from the Ku-band downlink decoder and does not feed any
default decode, Doppler, or localization result.

## Source

* Manifest: <https://starlink.com/public-files/ephemerides/MANIFEST.txt>
* Per-satellite OCM: `https://starlink.com/public-files/ephemerides/STARLINK-NNNNN.txt`

The source is external data requested explicitly for this task.  No TLE, SPICE
kernel, or other catalogue is used.  The fetcher is opt-in; nothing is
downloaded during a normal build or test.

`MANIFEST.txt` currently lists 11,188 unique entries.  Each line is a long
archive name; only the `STARLINK-NNNNN` token is extracted.  The rest of the
name is retained as provenance but is **not** interpreted as a NORAD ID,
epoch, or orbit.

## Commands

```text
starlink-ephemeris fetch-manifest [--url URL] [--out FILE] [--timeout SECS]

starlink-ephemeris manifest [--manifest FILE] [--out FILE]
                            [--limit N] [--satellite ID]

starlink-ephemeris fetch [--manifest FILE] [--out DIR] [--jobs N] [--limit N]
                         [--satellite ID] [--retries N] [--timeout SECS]
                         [--overwrite] [--quiet] [--dry-run] [--all]

starlink-ephemeris parse FILE [--json] [--include-states] [--include-covariance]
```

Defaults: manifest `data/ephemerides/MANIFEST.txt`, output
`data/ephemerides/`, 16 concurrent workers, 120 s per request, 3 retries.

`fetch` without `--satellite`, `--limit`, or `--all` fetches **one** manifest
entry by default.  Use `--all` only when you intend to download the complete
manifest; `--all` cannot be combined with `--satellite` or `--limit`.

The fetcher writes each response to `*.txt.part`, verifies that it begins with
`CCSDS_OCM_VERS`, and only then renames it to `STARLINK-NNNNN.txt`.  An existing
file is skipped only if it already carries that header.  Partial or error
responses are never kept.

Size warning: one current OCM is about 5.03 MB (7 days, 60 s step).  Fetching
all 11,188 entries is roughly **56 GB** of plaintext.  The cache directory is
git-ignored; do not commit it.  Use `--limit`, `--satellite`, or `--dry-run`
when testing; `fetch` now defaults to one entry and requires `--all` for the
full manifest.

Full-constellation **display** should not be built by loading all OCM files at a
common time: each satellite's 60 s grid starts at a different epoch, and
time-aligning them would require interpolation, which this project forbids.
The viewer therefore uses a runtime-supplied TLE/SGP4 layer for display only;
the selected satellite switches back to its OCM epochs.  See
[`SIMULATION.md`](SIMULATION.md).

## Parsed sections

| Section | Stored | Typed interpretation |
| --- | --- | --- |
| Header | version, comments, `KEY = VALUE` | none beyond the raw text |
| `META` | all fields | accessors for object, time system, validity |
| `TRAJ` | epochs and all components | `CARTPV` only: position/velocity in km, km/s |
| `COV` | epochs and all elements | `CARTPV` only: symmetric 6x6 from LTM/UTM/FULL |
| `MAN` | fields and records | time field only when the composition declares it |
| `USER` | raw lines | none |

Unknown keys are retained.  Unknown section types are rejected; they are not
silently discarded.  Multiple `TRAJ`, `COV`, and `MAN` sections are supported.

## Provenance

| Field | Category | Notes |
| --- | --- | --- |
| OCM text fields | `decoded` | verbatim from the published message |
| `Epoch::raw` | `decoded` | time tag as written |
| `Epoch::unix_ns` | `derived` | integer Gregorian arithmetic; no leap-second insertion |
| `Epoch::et_seconds` | `derived` | `stkcraft-time` + bundled `naif0012.tls`; `null` if unavailable |
| `CovarianceEpoch::matrix` | `derived` | symmetric expansion of the declared ordering |
| Position/velocity | `decoded` | only for `CARTPV`; otherwise `null` with a reason |

`TIME_LAST_OBSERVATION_GPS_NS` is a comment field.  It is reported verbatim as
`decoded` but is not converted to UTC here and is not used for any time
correction.

## Limits

* Only `TIME_SYSTEM = UTC` is accepted.  A TAI, TDB, or GPS message is rejected
  rather than silently reinterpreted.
* Epochs must end in `Z` and carry at most nine fractional digits.
* Only `CARTPV` state and covariance records receive a typed interpretation.
  Other trajectory types keep their numeric values and report positions as
  `unavailable`.
* `LTM`, `UTM`, and `FULL` covariance orderings are supported for a 6x6
  `CARTPV` matrix.  A `FULL` matrix that is not exactly symmetric is
  rejected.  Any other type or ordering leaves `matrix = null`.
* No interpolation, propagation, frame rotation, or clock correction is
  performed.
* An OCM is an orbit message, not a receiver position, beam assignment, or
  measured carrier.  Any later geometry must state its frame, time scale, and
  uncertainty.  The JSON output therefore carries
  `"claim": "decoded_ocm_message"` and a `localization` block with
  `status = unavailable`, `rank = 0`, `identifiable_2d = false`, and a reason;
  no receiver coordinate is emitted.
* The parser does not validate that the orbit is physically plausible; it
  reports the published numbers and rejects malformed syntax or component
  counts.

## Tests

`tests/ephemeris.rs` exercises the manifest extraction, token de-duplication,
required version, UTC-only rule, exact fractional nanoseconds, LTM expansion,
FULL symmetry, the `CARTPV` component-count check, and the missing-`META` path.
Its OCM fixtures are synthetic grammar inputs, not measurements.
