# Changelog

This is the agent-facing history of `franken_doppler_finder` (`fdop`). It is synthesized from the evidence
listed below.

**Scope window:** from project inception on 2026-11-03 to the initial public import on 2026-11-03.

**Evidence and method.** The repository has no git history before its first commit. The whole tree was written
in one day by one Claude Code session and two of its subagents, then imported in three commits: the code, one
5-line evidence-calibration change, and the docs and CI. This history is reconstructed from four sources:
- the per-file write timestamps in that session's transcript;
- the session's own progress notes;
- the `result.json` of every reference-case run (`ny1`–`ny9`, `nassau1`–`nassau3`, `md1`, `md2`);
- the code at import.

All times are UTC on 2026-11-03. Version `0.1.0` is the workspace version in `Cargo.toml`. There is no git tag
and no GitHub Release yet. Because the code arrived in one import commit, each section below links its key files
at that commit, not per-change commits.

## Unreleased

### Recover aircraft through two competing flight assignments

After the existing one-pass swaps reach their fixed point, confirmation can recover an
unmatched event through a chain that moves at most two optional owners and ends at an
unused physical pass. Every moved match must independently pass the existing physical
and clock gates. Locating matches, observer, recording clock and confirmation admission
stay fixed, and the complete proposal must preserve both fit score and calibrated evidence,
including unheard-pass costs. Rejected proposals leave the candidate unchanged.

Qualified occupied choices and each owner's best unused exit are reused within a fixed
candidate state, avoiding a full catalogue scan per chain. A successful chain adds one
already measured event, then ordinary recovery resumes. This is bounded assignment
recovery; it does not claim a globally optimal match or measured field improvement.

Three physical regressions cover complete confirmation integration, independently qualified
chain assignments, relative and Unix clocks, catalogue order, fixed points and refined-assignment
bookkeeping. Admission, locating-owner, occupied-exit, wrong-clock and separate fit/evidence
controls preserve the original candidate. A periodic-track regression checks newly assigned
visits for physical overlap even when their old owners were distinct.

Independent source review, exact baseline reconstruction, added-whitespace checks and
supplementary retarded-time arithmetic checks completed. Native Rust parsing, formatting,
compilation, tests, Clippy, release selftest and reference/field replays remain unrun: the
required RCH runner was absent and the executor disconnected before this change was applied.

### Recover aircraft ridges obscured by a louder tracing seed

Model-free measurement previously merged its first, strongest and last observed seed
traces by per-frame SNR before fitting. A stronger unrelated tone could overwrite a
usable aircraft ridge in that union. For an initial guide too short to fit, an accepted
merged recovery still keeps priority; otherwise the same deduplicated seeds are tried
separately, in their original order,
at most three times. The spectrum is shared, all fitting and quality gates remain in
force, and a failed fallback preserves the original result. The existing partial or
one-sided admission, free-reseed switch and continuous CPA support requirements remain.
Fitted one-sided guides retain their established reseeding path without individual retries.

Two regressions use an independent retarded-time spectral scene and the actual Rust
tracer and fitter. They cover recovery, complete accepted-result preservation, hum,
noise, missing central support and the bounded fit count. An independent Python scalar
tracing and SciPy fitting probe demonstrated the lost-ridge mechanism before the executor
disconnected. Source review found no blocker. Native Rust tests, Clippy, release selftest
and reference/field replays remain unrun: RCH was unavailable and the workspace then went
offline. This is spectral recovery work, with no new PCM, field-accuracy or timing claim.

### Recover an unused primary after a sibling supplies its family's event

If survey refinement loses a primary's ridge and an accepted sibling supplies the family
measurement, the primary can now participate in the existing independent-event recovery.
Its original detected curve retains the normal retry and measurement gates. The accepted
sibling and original observations remain unchanged, and observed-motion grouping still
counts harmonics of one aircraft once. Score ordering, expanded-measurement provenance,
recovery triggers and independent-event limits are unchanged.

### Reuse aircraft passes freed by an invalid recording clock

Clock pruning can remove an optional match after that match kept another event from using
its aircraft pass. Previously selected confirmers still retry first. Originally unmatched
events can then use only the freed physical visits, and only for candidates already admitted
to confirmation. Existing geometry, trace, coverage, independent-clock and pass-exclusion
rules remain in force; retained matches, observer and the final shared clock stay unchanged.
A successful addition marks a refined candidate's fine-grid assignment as changed.

Three physical regressions cover the blocked event, real confirmation-phase integration,
relative/Unix clocks, optional replacement priority, fixed points, refined score bookkeeping,
admission/locating/clock controls and another return by the same aircraft. Independent source
review, Rust syntax parsing and diff checks pass. Native Rust execution, full workspace gates,
release selftest and reference/field replays remain pending because the toolchain is unavailable.

### Recover weak aircraft hidden by another weak curve

When the primary detector has no strong candidate but accepts a weak curve, one final
primary-bank pass re-ranks the evidence left by every established detection stage. This
can recover a second independent weak curve hidden by the first template winner. Earlier
candidates keep priority; live ownership, coverage normalization and the remaining proposal
budget and detection cap stay in force. New candidates must remain below the strong line,
preserving the existing weak-event grading rule through refinement.

Three analytic-image regressions cover recovery, budgets, caps, repeated masks, individual
sources, silence, weak provenance and preservation of the complete established stage sequence.
Earlier stage-isolation tests retain their original assertions with this final retry disabled
on both sides. Independent scalar scoring/masking controls, Rust syntax
parsing and diff checks pass. Native Rust tests, full workspace checks, release selftest and
reference/field replays remain pending; no measured field-accuracy or speedup claim is made.

### Keep alternative confirming flights eligible after a failed reassignment

An unmatched independent event can now try the next qualifying occupied flight when its
best match belongs to an event that cannot move. Recovery qualifies occupied passes once,
tries them in fit order, and accepts only a complete reassignment that adds an event while
preserving both fit score and calibrated evidence. The locating pair, observer, clock,
physical gates and confirmation admission remain fixed. The ordinary best-match scan
retains its previous selection and tie behavior.

### Recover complete replacement aircraft feeds offline

An offline search can now repair an incomplete processed ADS-B day from already completed
replacement raw archives for the same UTC day and feed. Complete original releases keep
priority, every required feed must parse fully, and local identities never authorize a
download. Failed or incompatible repairs preserve the usable old catalogue and its warning.
The repaired day records the release identities actually used.

### Recover days whose MLAT archive appears before the main feed

An online fetch now retries main-feed discovery when an earlier lookup recorded only MLAT. This also covers listings written after the expected publication window. Offline reads preserve the available MLAT release and can combine it with a separately cached main feed.

### Cover burned-in details throughout a video export

`fdop mute --mask-video X,Y,WIDTH,HEIGHT` applies repeatable opaque rectangles in display coordinates and writes a lossless RGB H.264 MP4. It flattens transparency on black, checks every masked pixel, and verifies the complete sequence of decoded pictures and relative timestamps before publication. Masking works with silent video, replacement soundtracks, and retained or edited original audio.

### Verify a downloaded archive’s identity before caching its data

Downloaded and locally imported release archives now share the same in-stream README checks. A missing, ambiguous or mismatched identity prevents the download from certifying a raw feed or processed day. A subsequent fetch can use corrected bytes at the same URL and size.

### Find December 31 ADS-B archives across the repository rollover

Release discovery now checks the following year’s adsb.lol repository for December 31 and falls back to the calendar-year repository. Day tags, feed selection and UTC cache keys retain the recording date. Offline readers accept either repository for that date. Online discovery refreshes older year-end listings that reported missing feeds after checking only one repository.

### Withhold locate results when the input recording changes

`locate` now checks that the selected audio, recovery decodes and clock comparisons belong to the same local recording. It rechecks the source when publishing reports and withholds a completed result if the recording changed during analysis.

### Scrub Motion JPEG frames during MP4 export

`fdop mute --strip-video-metadata` strips APP1, APP13 and comments throughout a Motion JPEG video. The exporter checks for surviving markers and verifies decoded picture checksums and relative timestamps before publishing the file. It rejects repeated or regressing verification timestamps, which FFmpeg can produce when the frame size changes during a recording. The option also supports the existing H.264 and HEVC SEI removal and accepts the original `--strip-video-sei` spelling.

### Inspect metadata in Motion JPEG video frames

Whole-file audits now check the original JPEG packets in every Motion JPEG video track for APP1, APP13 and comment segments. Markers on later frames and incomplete inspections both trigger `--fail-on-findings`. The JSON report gives a status for each stream and omits packet contents.

### Detect GPS metadata in linked cover-image directories

Whole-file audits now inspect the original JPEG cover packet for GPS information in linked EXIF image directories. A GPS directory triggers review without revealing its values. An unreadable directory also requires review.

### Redact local AES-encrypted HLS recordings

The exporter accepts local encrypted segments for the recording and replacement soundtrack using the same offline input protocols as the publication audit. SEI removal now reads the selected codec from the top-level stream list when a program container also lists the stream under its program. A synthetic regression exercises interval muting, silent video export, replacement audio and a missing decryption key.

### Preserve confidence and its supporting gates across report formats

Markdown and HTML keep the archive-completeness gate with the adopted curve answer, including when a legacy saved result mixes answer and trace gates. Both static maps include the final confidence grade alongside the place estimate.

### Check embedded XMP before publication

Whole-file audits now flag opaque XMP packets, including MOV and MP4 metadata normally hidden by FFprobe. Both text and JSON report their presence without exposing their contents. The verified exporter rejects staged output that still carries an XMP packet. A synthetic silent-video regression checks the publication exit code before and after export.

### Recover additional aircraft hidden by greedy flight assignments

Confirmation can now reassign one optional match to another qualifying flight when doing so
frees the only valid pass for an unmatched independent event. The observer, shared clock and
locating pair stay fixed during each complete swap. Both new matches must satisfy the existing
geometry, trace coverage, residual and independent-clock gates, with the original exclusion of
already used physical passes. Adoption requires an additional event and finite, nondecreasing
fit score and calibrated evidence, including recalculated unheard-pass costs.

Every eligible candidate in the original confirmation-admitted batch gets this recovery before
ranking, including candidates below the later twenty-leader clock-check frontier. A private
admission flag preserves the existing budget; JSON output and thresholds are unchanged. Each
successful swap adds an existing event, so recovery terminates without a new assignment budget.
This is a bounded one-swap search, not a guarantee of globally optimal matching. The extra
independent-clock checks can add work; there is no end-to-end performance or field-accuracy claim.

All four new native core regressions and seven existing pass-identity, pruning, refinement and
incomplete-margin controls pass. The physical case improves from three matched events to four,
with both recovered matches below chi 2, at least 99% trace coverage and independent clock offsets
within 0.5 s. The public search regression recovers the synthetic observer within 50 m and 0.1 s,
and verifies the zero-confirmation budget. Other controls cover local/Unix clocks, ordering,
failed swaps, objective preservation, repeat calls and equal treatment of every admitted slot.
The full core unit-test target compiles; independent review and focused format/diff checks pass.
The unchanged production `selftest::run` also passes in a native component with actual core/types
and pinned dependencies: synthetic observer error 1.240341 m, radius 75 m, clock error +0.010417 s,
and exactly the two expected flights. This runs synthesis, ffmpeg decoding, detection, measurement,
search and refinement; it excludes CLI/ledger/HTTP integration. Full workspace gates, release CLI
selftest and reference/field recordings remain unverified. Workspace formatting still reports
existing differences in 29 files; the full data build was killed in upstream `asupersync 0.6.2`.

### Recover complementary weather hours across cache refreshes

Open-Meteo refreshes can restore local weather from complementary cached observations,
including cases where neither reply alone covers the recording window. Recovery copies
whole independently usable hourly profiles, keeps usable fresh rows, and requires matching
cell geometry, units and hourly phase. The original parser validates the union, which must
improve coverage over both replies before publication. Complete refreshes remain unchanged;
failed combinations preserve the existing cache policy. Reused hours retain their warning
through serialization and offline reuse, without combining fields from different profiles.

Four native component tests pass with the exact production merge/parsing helpers and actual
shared atmosphere types: two new physical/preservation regressions and two existing grid/time
controls. They check pressure and surface data, sparse and null rows, independently calculated
sound speed and winds, strict coverage improvement, fresh-row precedence, incompatible inputs
and retained warnings. The full data unit-test build was killed in upstream `asupersync 0.6.2`
before reaching `fdop-data`; the public offline-fetch regression, full workspace gates and
reference recordings remain unverified. Independent source review and focused format/diff
checks pass.

### Resume unattempted acoustic surveys after an empty catalogue comparison

Two accepted acoustic fits can stop ordinary short-window recovery even when one aircraft
has no catalogue support. After ordinary clock attempts and unused-sibling measurement
both finish with a complete empty comparison, `locate` can now resume the unattempted
short-window stages on the same selected audio source. It preserves stage order, original
event IDs and observations, accepted-ridge ownership, remaining detector proposals and
the existing detection and independent-event caps. New observations retain expanded-search
provenance and refresh detection/event artifacts, weather, catalogue and terrain preparation.

Comparison work is retained for each exact clock window across recovery and publication
rechecks. The additive JSON field `funnel.confirmed` records actual full-confirmation work,
including candidates later discarded by clock checks; retries cannot replenish that budget.
Earlier truncation remains reported when a clock is revisited. Existing answers, incomplete
catalogues/comparisons and decoy attempts retain their guarded paths, and decoys share the
final observed evidence.

The unchanged three-source regression also exposed a frequency-calibration gap: row
normalization displaced part of the fast receding ridge while its raw spectral peak stayed
on the injected curve. The first raw-only fit recovered the correct motion but retained
only six seconds of continuous receding support, below the existing eight-second gate.
An already accepted steep pass at the 0.5 s main-window floor can now retry that coverage-only
calibration failure once with a 1 s main window. It keeps the same PCM, context, band,
short-window companion, local three-bin raw correction and every original gate. Successful
ordinary calibrations return unchanged; failed retries preserve their original measurement.
Adopted results retain their own spectrum/window and a fit warning. No waveform, fixture
geometry, search threshold or assertion was relaxed.

The strict native physical regression now passes, including per-flight chi below 1,
complete coverage, location within 30 m and clock within 0.1 s. The same final component
also passes the existing sibling and ordinary short-recovery controls: three passed.
Four actual core unit tests pass for deferred/eager equivalence, failed-round retention,
calibrated continuation provenance and unchanged successful/failed main-window recoveries.
The complete core unit-test target compiles. The broader confirmation-cap test was
interrupted without a verdict; the new physical component verifies confirmation-budget
exhaustion and recurring-clock accounting. Full application orchestration, workspace gates,
release selftest and reference/field replays remain unverified after the full build reached
the host's memory limit in upstream `asupersync 0.5.0`. No field-accuracy claim is made.

### Restore missing aircraft through advertised replacement releases

A partially parsed processed day can now use a different advertised release identity
for the same original feed and UTC day. Previously an unavailable original tag could
leave missing aircraft unrecoverable even when discovery supplied a usable alternative.
Complete original raw feeds retain priority, every required feed remains present, and
the repaired day records the identities actually used. A replacement must parse fully
before it can overwrite an older raw checkpoint. Failed or incomplete replacements
preserve usable old bytes; completed individual repairs survive another feed's failure
and can be reused during a later online metadata outage without authorizing downloads.
Healthy processed caches and offline reuse retain their existing behavior.

The identical replacement regression fails with the previous helper in a native
component. All five current component tests pass with exact production repair, ingest,
raw-cache, build and publication helpers, actual `fdop-types`, and pinned compiler and
dependencies. They cover real gzip/tar decoding, restored aircraft, both suffix
directions, failed and partial replacements, unaffected feeds and durable progress.
Production, test and exact-excerpt review plus diff checks pass. HTTP discovery, full
fetch coordination, full workspace checks and reference/field replays remain unverified.

### Measure unused detected siblings after an empty catalogue search

After every ordinary clock attempt finishes without a trace candidate, `locate` can
measure unused detected harmonic siblings once. Two accepted acoustic events may not
both have catalogue support; a separate source grouped into a detected family can
supply the missing flight. The retry preserves original events and IDs, applies the
existing quality/independence gates and 24-event limit, and marks appended observations
as expanded search. It rechecks weather and catalogue coverage, charges earlier work
at the same clock against the original comparison limits, and shares finalized
observations with decoys. Existing standing answers and incomplete searches or
catalogues retain their original path.

The physical native regression first requires the ordinary 200/650 Hz observations to
complete an empty catalogue search, then recovers the two catalogued aircraft after
measuring the unused 400 Hz sibling, within 30 m and 0.1 s. It verifies exact preservation
of the original event prefix, added-event provenance, complete trace coverage, cumulative
comparison limits, exhausted-budget refusal and a wrong-clock refusal. The component
uses exact production helpers and the actual core/types libraries with pinned dependencies.
The authored public offline WAV test remains unrun; audio re-decode, weather/catalogue
refresh, curve checkpoints, decoy dispatch and report integration are outside this
component's runtime coverage. No field-accuracy or runtime improvement is claimed.

Independent review, complete-file syntax parsing and diff checks pass. Two one-job
full library checks, including a reduced-optimization retry, were killed while compiling
the upstream `asupersync 0.5.0` dependency, before reaching the pipeline. Full workspace
checks, release selftest and reference/field replays remain unverified.

### Repair partially parsed aircraft catalogues online

An online `locate` or `fetch` can now restore aircraft omitted by unreadable trace
members in a cached day. Recovery retries only the exact original feeds that are missing
or still partially parsed, reuses complete feeds, and warns before a possible archive
download. Failed, truncated or still-incomplete replacements retain the previous usable
raw reports and processed catalogue. The day is replaced only after all original feeds
parse completely; completed individual raw repairs remain available for the next request.
Healthy caches and offline reuse keep their existing behavior.

The identical raw-recovery assertion fails with the previous cache helper and passes
with this repair. Three native component tests pass with the pinned compiler and
dependencies, real gzip/tar ingestion, raw checkpoints and day-store publication.
They cover recovered aircraft, failed and incomplete replacements, original release
identity, unchanged unaffected feeds and durable progress between requests. The component
excludes HTTP, release discovery and the full fetch coordinator; the two added coordinator
regressions and full workspace/reference checks remain unverified. Source review,
complete-file syntax parsing and diff checks pass. No field-accuracy claim is made.

### Recover low flyovers hidden by nonempty coarse hypotheses

After all ordinary and empty-cloud recovery comparisons finish without a fine survivor,
the trace search can retry its already admitted nonempty coarse clouds against fine
terrain. Previously a plausible coarse-ground alternative could fill both clouds and
then fail the actual-ground fit, preventing the physical low-altitude pair from reaching
the search. The retry reuses existing driver slots and replaces each cloud's reservation
and null only when fine-ground hypotheses exist. All earlier comparison work remains
charged against the same quick/fine limits; incomplete comparisons remain explicit.
An existing fine survivor disables this additional retry. Confidence thresholds and
successful ordinary search paths retain their existing behavior.

The physical regression covers the lost pair at local and Unix epochs, mixed early-terrain
recovery, fine-ground calibration, occupied driver slots, hypothesis capacity, exhausted
comparison allowances and wrong clocks. It fails on the previous search and passes with
recovery within 10 m and 0.1 s in a native component using the pinned compiler/dependencies,
actual search/track/physics code and real shared types. Four existing terrain regressions
also pass. A fifth existing control now derives the original coarse calibration and work
allowances directly, because its former fully failed reference search intentionally takes
the new retry. Its exact assertions remain; the corrected control compiles and passes
independent review, but the final rerun lost its executor before that control completed.

The component omits unused measured-event adapters and unrelated audio/fitting modules.
Full workspace checks, release selftest, UBS and reference/wrong-date/field replays remain
outstanding after dependency compiler kills and executor failures. Baseline workspace
formatting already reported extensive differences. No field-accuracy or runtime improvement
is claimed.

### Recover observed radiosonde winds when their heights are missing

The weather fallback now retries pressure-positioned wind observations only after every
returned radiosonde profile fails the original measured-height qualification. Previously
usable aliases and their atmospheric values remain unchanged. Missing wind heights are
interpolated in log pressure between measured pressure/height anchors, requiring a monotone
unambiguous column and retaining the original thermal support. Measured wind vectors take
precedence, including overlapping sub-metre knot neighborhoods. No missing-height thermal
values are used, and recovered heights are never extrapolated. The existing later wind
interpolation and endpoint extension remain in place. Progressive and final warnings count
only admitted recovered wind observations.

Three regressions cover known-height physical `Column` averages and the public offline
weather path, both launch brackets and warnings, existing alias selection, measured-vector
priority, invalid fields, duplicate/conflicting anchors, calm and support boundaries.
The identical computational regression rejects the sounding with the previous parser;
all three current native component tests pass with the pinned compiler, exact production
parser/helper bodies and the real `fdop-types` atmosphere. The component excludes HTTP
and public weather assembly, so the authored offline cache, bracket and warning assertions
remain unverified. Independent source review, complete-file Rust syntax parsing and diff
checks pass. Full workspace checks, release selftest, UBS and recording replays remain
outstanding after dependency compiler kills and executor failures. No field-accuracy or
performance improvement is claimed.

### Compare fine-terrain pairs even when an ordinary candidate survives

The deferred fine-terrain pass now revisits empty coarse-ground event clouds after all ordinary
comparisons, including searches with an existing fine survivor. A plausible catalogue alternative
no longer prevents a supported low flyover pair from entering the comparison. Earlier candidates,
ordinary calibration and comparison priority are retained. Recovered events receive the existing
fine-ground calibration and use only remaining driver, hypothesis, quick and fine capacity;
unfinished comparisons are still reported. No scoring gate, confidence threshold or budget changed.

The physical regression has two low flyovers above 200 m of terrain absent from the coarse model,
plus a surviving catalogue pair about 1.4 km away. The preceding search discards the low pair despite
the all-fine control supporting it. The repaired search retains that pair within 10 m and 0.1 s of
the synthetic observer and clock at local and Unix epochs, preserves the ordinary candidate exactly,
matches the appropriate calibrations, respects driver limits and reports exhausted comparison allowances. This
scene intentionally has two physical explanations: it proves candidate recovery and rival comparison,
not that the synthetic truth becomes the winner.

All five fine-terrain regressions pass in the actual native `fdop-core` test binary with the pinned
compiler and dependencies. Changed-function formatting and diff checks pass. Full workspace checks,
release selftest and reference, wrong-date and field recording replays remain unverified; no field
accuracy or performance improvement is claimed.

### Preserve complementary turn observations before raw feed reconciliation

Early regional ingestion now retains a short-turn candidate when one endpoint has a complete
fresh observed velocity and the other is missing speed or heading. Previously two feeds could
each discard their partial interval before the existing duplicate merger could assemble the
complete observed turn. The extra candidate reach comes only from the available endpoint's
Bezier control distance. No missing telemetry is invented, and final store cropping, complete
reported-turn envelopes, freshness, flight-break and geometry rules retain their existing checks.
Private raw checkpoints advance to version 3 so older crop-dependent checkpoints cannot hide
the recovery. Processed regional stores that already discarded the observations still need
rebuilding from a source that retains them.

The physical archive regression compares direct narrow tar ingestion with covering ingestion,
duplicate reconstruction and final narrow cropping. The previous implementation loses the raw
aircraft; the repair retains the same original points and donated motion for both staging and
MLAT feeds, either endpoint and each missing horizontal component. Missing fields remain NaN
before donation. Validation also checks absent, stale, position/altitude-mismatched and invalid
donors against the unchanged final crop. All 90 native offline ingest/build/archive/checkpoint
tests and all 51 shared-type tests pass with the pinned compiler and dependencies. The offline
component uses the production source directly and omits HTTP setup; the full data build was
killed in the HTTP runtime dependency. Workspace formatting still reports existing differences.
Full workspace, release selftest and recording replays remain unverified; no field-accuracy or
performance claim is made.

### Carry windy source tones through the coarse curve search

The direct curve match now carries each admitted pass's constant wind-dependent tone
offset into its coarse lookup. The old bank mapped wind into speed, distance and heard
centre but searched the unshifted source-tone rows; valid physical tones near either
frequency limit could disappear before exact scoring. A pass now uses its own quantized
offset with the original source-tone row count and a separately calibrated coarse null.
Only shape/offset pairs used by real or decoy passes are retained. Additional frequency
rows are swept once per shape and shared through sliding interval maxima. The pass remains
eight bytes; exact nulls, physical source rows, type priors and confidence gates are unchanged.
Stamping uses the supplied image's frequency resolution.

Two regressions cover direct sweep equivalence through clipped bands and empty frames,
unchanged original calibration, and physical PCM from two opposite-heading flyovers with
source tones near both supported boundaries. The PCM test checks recovery from absent
coarse votes into the same two-pass exact score, calm-air controls and an image-resolution
mismatch. Both strict regressions passed natively with the actual curve matcher, trajectory,
physics and spectrogram modules, real pinned dependencies and only unrelated tests disabled.
The physical scene uses the default time resolution and a fixed moderate signal level;
original votes are zero, both flyovers are recovered, and exact evidence and pass details
remain identical. This establishes candidate recovery at a known observer, not independent
spatial accuracy. Independent source reviews and changed-hunk formatting passed. Full
workspace checks, release selftest and recording replays remain outstanding after resource
failures in the full test harness. No field or performance result is claimed.

### Combine received weather before the fallback deadline

Progressive radiosonde updates now retain accepted hourly surface observations and publish
their existing boundary-layer temperature adjustment as soon as both ingredients arrive.
Previously the pipeline preferred an upper-air snapshot over a later surface-only result,
so a stalled subsequent sounding request could leave the search using unadjusted weather
despite having already received both sources. One coordinator orders publications and keeps
the surface adjustment through later sounding updates. Final source preference, warnings,
the 1,500 m adjustment depth and certified physical bounds retain their existing models.

The deterministic regression holds final sounding completion behind a channel, exercises
both arrival orders and another sounding update, and compares each combination with the
existing physical atmosphere. It checks a greater-than-1 m/s recovered sound-speed change,
certified bounds and source warnings. All nine related native coordinator tests passed,
using unchanged production/test bodies and the real pinned atmosphere dependency. These
include preferred-source, arrival-order, failed-publication, final-composition and warning
controls. Independent source review, changed-hunk formatting and diff checks passed.
Full data/HTTP integration and recording replays remain unverified. No field-accuracy claim is made.

### Retain turns restored by overlapping cached telemetry

Deferred aircraft selection now accounts for duplicate reconciliation inside overlapping
catalogue legs. A fresh duplicate can restore an interior missing speed/heading or replace
a stale report, producing a supported short turn outside both original summaries. The
selector keeps that aircraft using actual leg-span overlap, fresh complete observed speeds
and the existing sub-30-second Bezier-control bound. Geographic padding is outward-rounded
and query-local, so regional composition cannot compound it. Final merge/crop rules, source
files and cache-completeness metadata are unchanged.

The physical cache regression compares publication, selective reads, reverse ordering and
the public offline path with the full merged track. Controls cover stale donors, distant
regions, polar/dateline bounds, nested summaries and duplicate proximity between real visits.
Independent source review and changed-hunk formatting passed; native execution remains
pending after compiler kills and executor failures. No field or timing result is claimed.

### Recover unresolved place/clock cells after the same flights succeed elsewhere

Fine recovery now retains the source join cell of each exact success. A successful
event/flight assignment no longer suppresses a failed cell at another place or recording
clock for those same flights. Failed cells are recorded only after a fine attempt, bounded
by the existing fine limit. Assignments with no success retain their original retry priority;
the added cell recovery spends the remaining comparison budgets and reports cuts normally.
Physical scoring, confidence thresholds and existing candidates are unchanged.

The physical raw-join regression adds a second supported intersection for the same two
tracks, with a clock ten seconds later, and checks recovery of the original location.
It covers reflected geometry, local/Unix epochs, reversed join order and exhausted budgets.
Independent source review, changed-hunk formatting and diff checks passed. The regression
subsequently passed in a pinned native harness retaining every production module and
fixture while disabling unrelated test entry points. Earlier full harness builds were
killed by the shared host's resource limit. Workspace formatting reports existing
differences. Clippy, the full workspace suite, release selftest and recording replays
remain outstanding. The new test is component coverage, not a field result.

### Recover supported shared clocks missed by the quick search's proposals

A dense observed ridge can retain enough ADS-B support for a full fit while its sparse
quick sample has fewer than five supported points. If the existing quick scan and full
CPA/endpoint/midpoint proposals all fail, the search now tries the existing bounded full
clock profiler inside the same permitted interval. A lazy coverage-hull screen and exact
finite-prediction counts prevent additional full fits at clocks that cannot meet the
existing five-point and 60% coverage gates. Original successful paths retain their exact
evaluation sequence; geometry, fit, confidence and comparison-budget rules are unchanged.

The physical two-flight regression adds broader-prior cases at local and Unix epochs.
Helper regressions cover preserved successes, unsupported clocks, invalid intervals and
returned-winner restoration. Independent source review and eleven translated JavaScript
control-flow checks passed; they do not establish native integration. The pinned native
core build was killed in unchanged `cc 1.11.0` before reaching this crate, then the executor
became unavailable. Native regressions, formatting, Clippy, workspace tests, release selftest
and recording replays remain outstanding. No field-accuracy or runtime claim is made.

### Retain turning aircraft across cached-day boundaries

Deferred cache selection now keeps the first and last report of every original flight leg
and includes eligible short-turn envelopes between separate source summaries. A turn split
across UTC midnight can otherwise leave both day boxes and be discarded before the normal
track merge sees its complete reports. Padded extra visits and virtual regional unions retain
their boundary summaries. Selection still loads whole aircraft; original cache bytes, merge
rules, final cropping, track scoring and confidence gates are unchanged.

Cross-summary candidates defer original boundary hints to the merger's existing short-gap
policy. Independent review caught that those hints are recomputed during merging; using the
original markers as a prefilter veto would lose a valid candidate. Stale reports, invalid
motion and the existing sub-30-second reported-turn limits remain enforced.

The added physical Rust regression compares published/scanned selective reads and public
offline fetching against full merge/crop, including reverse day order, regional composition,
additional visits, short marked seams, invalid-motion controls and unchanged input files.
It has not run: the executor became unavailable before edits or native compilation. Executed
JavaScript checks establish the geometric miss (about 346 m beyond the separate summaries)
and boundary-pair enumeration equivalence across 2,000 cases, not a native or field result.
The baseline formatting attempt reported existing differences before the outage. Workspace
clippy/tests, release selftest, UBS and reference/wrong-date/field replays remain outstanding.
This repairs boundary joins, not every possible adjacency created by overlapping catalogues.

### Retain observed ridges when full-trace sampling leaves gaps

The measured-event handoff now fills unused full-trace sampling slots with actual
observations. Uniform time targets can repeatedly select the same endpoint beside a
long gap, leaving a dense central ridge underrepresented relative to sparse distant
tails. The sampler preserves every original selection and paired frequency, then splits
the widest gaps in observed timestamp ranks until the existing 360-point allowance is
filled or no unique observations remain. It never invents observations inside a gap.

The 40-point quick sample and its established full-trace fallback remain unchanged.
An initial broader implementation changed that fallback's behavior; the existing native
regression caught it, and filling was confined to an explicit full-trace helper before
publication. Original complete samples, invalid inputs, repeated-timestamp representatives,
endpoints and effective-information limits retain their previous behavior. Fit, coverage,
clock and confidence thresholds do not change.

The physical regression uses 391 noisy observations from a retarded flight model, with a
continuous 36-second central ridge and sparse tails inside the actual 600-second measurement
window. The former sampler keeps only 54 points and fails the valid partial track at about
44% coverage and 13.89 chi. Filling 360 real observations restores about 92% coverage and
2.08 chi under the same scorer. Wrong clocks and absent track support remain refused.

A two-flight search regression establishes the positive handoff: original full samples
produce no candidate; recovered samples match both flights within 50 m and 0.1 s of the
synthetic observer and clock, at local and Unix epochs, with identical quick traces and
effective counts. All three new tests and the three existing quick/harmonic sampling
regressions passed in the pinned native component build. Together with the terrain batch,
ten focused search tests passed; the temporary build excludes measured-event entrypoints
requiring the full fitting dependency. Full workspace checks, release selftest and reference,
wrong-date and field replays remain outstanding. No general accuracy or runtime claim is made.

### Recover low flyovers after unrelated coarse candidates fail

Two nonempty coarse-terrain hypothesis clouds no longer block recovery of a different,
supported low-altitude pair when the complete ordinary fine search finds no candidate.
The search then retries still-empty clouds against fine terrain, using only remaining
driver and hypothesis capacity. Newly possible pairs use the existing exact quick/fine
scorers, including their first raw seed, and spend only the remaining comparison budgets.
Recovered events receive fine-ground chance calibration; original clouds and nulls remain
unchanged. Existing cuts prevent this late pass, and new cuts remain explicit in the
funnel and warnings. An ordinary fine survivor preserves the previous search path.

The native physical regression reproduces two true flyovers lost over 200 m of local
relief while two unrelated ordinary candidates fail their trace checks. The original
search returns no location; recovery matches both true flights within 10 m and 0.1 s
of the synthetic observer and clock at local and Unix epochs. Controls cover the first
and only raw pair, unchanged original nulls, partial hypothesis capacity, driver limits,
exactly spent quick/fine budgets, unusable terrain and identical serialized output for
an ordinary successful search. The existing early-terrain recovery and preservation
regressions also pass in the native search-component build. The raw-join regression
preserves the earlier recovery and checks first-representative budget accounting.

This build uses the pinned compiler and actual search, track, physics and spectrogram
code; measured-event adapters requiring the full fitting dependency are excluded from
the temporary harness. Workspace checks, release selftest and recording replays remain
outstanding. The recovery does not revisit nonempty clouds or a fine survivor later
rejected during confirmation. Workspace formatting reports pre-existing differences;
UBS stops with an incomplete Rust-callable analysis rather than completing its scan.
No field-accuracy or runtime improvement is claimed.

### Preserve observed turning flights before trajectory matching

Archive ingestion, stored-window cropping and deferred cached-aircraft selection now retain
short reported turns that can enter the requested area outside the endpoints' coordinate
rectangle. A shared conservative envelope uses the endpoint Hermite controls' possible
reach for fresh, finite, subsonic motion with changing headings and intervals below 30 s.
It retains original reports and interpolation context. Ground/restart boundaries, stale
reports, incomplete motion and unsupported gaps cannot use this added recovery; the normal
track builder and exact scoring remain authoritative. Longitude wrapping is preserved.

Raw checkpoint version 2 prevents older spatially cropped checkpoints from certifying the
new retention policy. Completed processed stores are preserved; an older narrow store
cannot recover reports already absent from it and needs fresh ingestion to restore them.

Native validation passed all 50 actual fdop-types tests, 106 enabled track-component tests
(one existing ignored), four spectrogram tests, and 90 data-component tests. The new physical
model regression preserves the accepted trajectory bit for bit through borrowed and consuming
crops, rotations, reflections, narrow time windows and dateline cases. The data regression
covers six real tar/gzip/store scenarios and 48 stale/missing-motion/gap/boundary controls,
including exact deferred cache selection and unchanged source-store bytes. Its temporary
component harness calls the real scan/select/load/merge/crop code in place of the public
HTTP-linked fetch_window wrapper; that wrapper's complete integration test remains unrun.
Only the track test importing the full search optimizer was omitted from the core harness.
Pinned parsing/formatting of changed ranges, git diff --check and independent review passed.
Full Cargo builds were resource-killed; workspace clippy/tests, release selftest and reference,
wrong-date and field replays remain outstanding. No field-accuracy improvement is claimed.

### Avoid transforming digitally empty audio windows

Spectrogram construction now writes the exact existing -200 dB power floor directly for
windows whose PCM samples are all zero. Delayed tracks, timestamp gaps and silent channels
retain every frame and its recording time without spending an FFT on each empty window.
Partly observed windows, nonfinite samples, subnormal samples and nonzero samples at the
Hann window's zero endpoint still take the full transform path. Scratch and output buffers
retain their existing bounded allocation and are completely overwritten on reuse.

The direct-frame bitwise regression now includes a physical aircraft signal between long
silent intervals, signed zeros, nonfinite input, the smallest positive f32 and a Hann-edge
sample, alongside its existing block-boundary and frequency-grid cases. All nine cases
passed the native direct-frame regression with actual pinned FFT, Rayon and serialization
dependencies in 0.41 s. This component build compiles the production modules unchanged;
only an unrelated track test requiring the full search optimizer is omitted from its
test module. Independent source review, pinned rustfmt parsing and git diff --check passed.
Full core builds were interrupted in unchanged numerical dependencies by resource failures
and two executor outages. Workspace checks, release selftest and recording replays remain
outstanding. No end-to-end timing or field-accuracy improvement is claimed.

### Prefer complete raw coverage over partially parsed cache hits

An exact or smaller covering raw checkpoint with unreadable trace members no longer hides
fully parsed local coverage. The loader keeps a complete exact hit, then searches complete
covering copies and certified complete regional unions before accepting its original partial
fallback. Ordinary aircraft-policy preference is preserved within each completeness tier;
expanded-aircraft copies still remove known jets before normal reconciliation. Every release,
asset, time, context, coverage and unknown-aircraft identity check remains in force.

This lets offline processed-day repair restore aircraft from a wider checkpoint or a complete
union even when a damaged exact raw copy is present. Gaps or partial union components cannot
claim complete recovery. If no complete alternative exists, the old usable partial copy or
partial-union path remains available. Inputs are unchanged, only one decoded union is retained
at a time, and the second union pass runs only when the first skipped partial components.

The public offline-fetch regression grows from 38 to 62 scenarios across prod/staging and
optional MLAT, adding complete covering, complete regional-union and expanded-aircraft repairs,
partial covering hits, gapped unions, and incomplete unions. Successful outputs must match a
fresh complete build; failed repairs retain the original catalogue and raw inputs remain
byte-identical. The exact changed files passed pinned rustfmt parsing and git diff --check;
independent review found no blocking issue. Both the ordinary native test build and the later
metadata-only `cargo check -p fdop-data --tests` attempt terminated inside unchanged
`asupersync 0.6.2` with SIGKILL, without a source diagnostic. Neither reached this crate,
so the 62 scenarios remain unrun. Full workspace checks and recording replays remain
outstanding. No field accuracy or runtime claim is made.

### Recover aircraft lost during survey refinement

A brighter interrupted neighbor can pull survey refinement away from an otherwise measurable
aircraft ridge. Family measurement now retains the original detected seeds as a bounded fallback.
It first preserves the established refined primary and sibling attempts, then retries eligible
original seeds in the same order only when free reseeding is enabled, refinement changed the
physical seed, and the refined measurement lost its ridge. A recovered event must pass every
existing aircraft measurement gate. The independent-sibling path retains its distinct-motion
check. Successful refinements, complete physical refusals and the original refusal after failed
recovery keep their existing behavior. Detection identity and harmonic links are preserved;
accepted original-seed recovery records the existing reseeded flag and an explicit fit warning.

The deterministic physical PCM regression covers a 300 Hz, 90 m/s, 900 m pass beside a louder
interrupted neighbor, a preserved accepted refinement, an absent-aircraft control, established
harmonic priority, both measurement entry points and disabled reseeding. Native reproduction
measured 805 original-seed points with 0.006533 Hz fit RMS while the refined seed failed the
unchanged eight-second side-coverage gate. After the executor recovered, the final merged
measurement source introduced in `b34bf48` compiled with the pinned toolchain and passed the
four-case physical regression in 246.82 s. The existing accepted-primary and refused-family
preservation controls also passed, in 146.97 s combined. These runs include the final sibling-
priority correction and the later fitted-faint-ridge recovery. The working test binary also
contained an unpublished curve-matching experiment, excluded from the commits; only the
three named measurement tests are reported as passed. Pinned rustfmt parsed the merged source.
Full workspace checks, release selftest and recording replays remain outstanding.

Separately, the pinned core test binary at `bf43aac` passed the extended competing-assignment
regression, both join-recovery controls, the exhausted-pair-budget control and the existing
two-flyover search. That full-search control reported about 0.2 m synthetic position error,
a 75 m radius and no truncation. Those passes precede the later fine-terrain changes and
do not establish field accuracy.

### Recover fitted faint ridges that fall short of the event minimum

The final main-window observation retry now includes fitted traces with fewer than the existing
minimum number of points. Previously it admitted an unfitted trace below 20 points or a fit
missing side/drop coverage, but a fitted 20–79-point trace's additional count refusal blocked
the retry even when the main spectrum retained the missing ridge. Eligibility still requires
only count, side or drop failures. Solver, RMS, speed, distance and CPA-drift refusals retain
their original path. The 80-point minimum, peak/SNR tests, fit and geometry gates, continuous
support on both sides and optional calibration acceptance remain unchanged.

The new physical-PCM regression uses a faint 600 Hz, 200 m/s pass at 8 km CPA in 24 seconds
of audio. It keeps the existing free reseeding and continuation enabled, requires the old
measurement path to remain fitted but short, and requires recovery to produce a qualified
independent event whose original search intervals contain the known pass. The existing
pass/noise/hum/dark-drop fixture defaults remain bitwise identical.

Seven focused native checks passed using the exact retry predicates and production quality,
drop and continuous-support code with supplied fit data; they do not execute the native
optimizer. An independent numerical reproduction using production tracing/peak selection,
NumPy STFT and a SciPy reproduction of the fitting stages retained 79 observations on the
old path versus 162 after the retry and optional calibration. Its physical-ridge RMS was
0.37248 Hz with more than ten seconds of continuous support on each side. The fitted speed
and range remained uncertain (about 5.8% and 10.6% below truth); the existing conservative
search intervals contained truth. These are component and numerical checks, not a native
end-to-end pass or a field accuracy claim. Independent source review found no blocking issue.

The full native PCM regression remains unrun: the core build was killed while compiling
fsci-linalg, and the later check ran out of disk space. Final workspace clippy/test and release
selftest attempts could not start offline because advisory-lock 0.3.0 was not cached. Pinned
rustfmt accepts the changed ranges and git diff --check passes; whole-workspace formatting
still reports pre-existing differences outside these changes. Reference and field replays
remain unrun, and real-recording runtime has not been measured.

### Recover low flyovers lost to coarse terrain before a pair can form

When ordinary hypothesis allocation leaves fewer than two nonempty driver clouds, the search
now retries originally empty clouds using the available fine terrain. Coarse elevation can
otherwise put a valid low pass outside its fitted range before the fine scorer sees it.
Ordinary clouds keep allocation priority, and recovery uses only remaining driver and memory
capacity. Counting-only retries at zero storage capacity preserve honest budget cuts.

Recovered clouds use fine-ground chance calibration. Both flights in a recovered or mixed pair
use one common fine-ground observer for quick scoring, and deferred raw joins regenerate each
cloud with its original terrain. Geometry, trace, clock, coverage, confidence and budget thresholds
are unchanged. Existing searches with two ordinary drivers retain their path. Terrain losses
inside nonempty clouds, or after two ordinary drivers already exist, remain outside this recovery.

The two physical regressions cover perpendicular 70/85 m/s flyovers over 200 m of missed local
relief, relative and Unix clocks, both-missing and mixed original/recovered clouds, driver/memory/
quick/fine budgets, invalid terrain, wrong clocks and exact preservation of an existing pair.
The prior search produced no hypotheses for either low pass. Native production-component runs
now recover the synthetic observer within 0.170 m, with zero clock error and no comparison cut.
They use actual fdop-types, search, track and physics code, with sequential dispatch and uncalled
measured-event conversions omitted; this is a search-component result, not an audio-to-location run.

The full native fdop-types suite also passed all 48 tests, including the earlier turning-flight
store regressions. Nine unchanged native analytic tracer controls passed, closing their previously
blocked check. Pinned formatting of changed search ranges, git diff --check and independent review
passed. Complete core/workspace checks, CLI selftest and field replays remain unverified: the core
build was killed compiling pinned fsci-linalg, and the lighter check later exhausted disk space.

### Preserve current soundings when nearby stations have different coverage

Preferred radiosonde stations can supply complementary or overlapping launch times. The
atmosphere now combines their actual observations at each launch before interpolating sound
slowness and wind. Previously this temporal model was used only after a farther station
recovered a launch; incomplete preferred coverage could clamp a stale sounding into the
current blend, even turning two opposing measured winds into artificial calm at both launches.
Matching preferred launch axes retain their previous interpolation and rounding exactly.
Station selection, request counts, the four-station budget and missing-launch policy are unchanged.
Progressive weather results use the same corrected model and report differing station coverage.

The physical profile regression covers complementary and overlapping preferred coverage,
station order, observed launches, intermediate times, endpoint extension and certified bounds.
Complete and identically incomplete preferred axes retain bit-exact output. Three additional
cached cases exercise the existing public fallback/progress regression. Twenty focused native
tests passed with the actual atmospheric interpolation, provider selection and geodesy code;
only serialization imports/derives were omitted from the standalone extraction. Restoring
only the previous provider selector makes the new physical regression fail at an observed
launch. The changed ranges were formatted with pinned rustfmt and git diff --check passed.
The full fdop-data integration regression, workspace checks, selftest and field replays remain
unrun for this change. Pinned dependencies are now available, but the attempted core native
build was killed with SIGKILL while compiling fsci-linalg before reaching this project's tests.

### Recover competing aircraft assignments beside an existing fine solution

Raw-join recovery now considers each aircraft assignment that passed quick scoring but produced
no fine solution. Previously any fine candidate anywhere suppressed this recovery, including
a wrong-flight explanation for the very same two measured events. Canonical event-to-track
mappings keep failed assignments eligible while successful assignments skip recovery before
budget accounting. Existing candidates remain available for ordinary confirmation, refinement
and margin comparison. Original pair order, remaining quick/fine budgets and the at-most-two
regenerated-cloud lifetime are retained. Unique assignment metadata is released before
confirmation and is not collected when a prior cut already rules out recovery.

The physical regression extends `fine_search_recovers_a_raw_join_hidden_by_a_quick_success`
with a parallel-flight mirror candidate for the same two curves and recovery of the crossing
assignment, preserving the rival unchanged. It covers reversed event/track orientation,
relative and Unix clocks, reflected geometry, actual excluded raw alternatives with zero
budgets, and the existing incompatible-curve control. Independent source review found no
blocking code issue; a numerical join-cell check caught and corrected the reflected control's
cell boundary before publication. These are component checks, not a new end-to-end result.

Native execution of the extension, workspace checks, selftest and right-date/wrong-date field
replays remain unrun because the execution environment is unavailable. Earlier native passes
at `66bff30` apply only to the preceding version. This recovery can add comparison work and
assignment-set memory within the existing budgets; no speedup or field accuracy claim is made.
It still does not exhaust other locations or CPA visits of an assignment already solved by
the ordinary fine stage.

### Recover missing aircraft from completed local raw repairs

A processed ADS-B day that recorded unreadable trace members no longer permanently hides
aircraft already recovered in complete local raw checkpoints. Before reusing that catalogue,
the fetcher can rebuild every exact original release through the normal decoder, feed/altitude
reconciliation and atomic publication. This works offline and adds no discovery calls or
downloads. Complete processed stores keep their existing path. Missing or incompatible raw
coverage preserves the prior usable catalogue and its parse warning; optional publication
failure also preserves it and adds an explicit report warning.

The offline regression `completed_raw_repairs_restore_aircraft_hidden_by_a_partially_parsed_day`
contains 38 scenarios across prod/staging and optional MLAT: four successful recoveries,
26 completeness/compatibility exclusions, four unchanged complete caches and four failed
publications preserving the original cache bytes and aircraft. It uses actual synthetic tar
ingestion and the public fetch path, comparing restored tracks against a fresh complete build.
Independent source review found no blocking issue. Native regression execution, workspace
checks and recording replays remain unrun because the execution environment became unavailable;
no new accuracy or timing result is claimed.

### Recover a physical ridge after an incomplete seed startup

A free-trace seed can now retry the existing independently corroborated recovery when neither
tracing direction establishes the existing eight-entry slope history. Previously even one
isolated observation could suppress that retry while leaving too little history for ordinary
continuation recovery. Histories remain separate by direction; an established one-sided trace
keeps its original path. All ordinary seeds run first, and recovery preserves their exact
frequencies and SNR. Peak, band, motion, endpoint, SNR, robust-z and downstream fit gates are
unchanged.

The new physical PCM regression covers a nonempty stalled startup, at least 95% pass coverage,
preserved observations, ridge accuracy, ordinary prepared-fit geometry and the one-sided
exclusion. A standalone native replay of the actual tracer over the independently generated
PCM spectrogram recovered 596 of 596 frames from four original points. Added observations had
0.932259 Hz RMS error and at most 5.486115 Hz error, within the unchanged 6 Hz band. The separate
established-history seed remained at its original seven points.

An independent SciPy reconstruction of the existing multistart robust fit, trim and linear
refit retained 464 points and recovered 200.110494 m/s, 2016.420204 m and heard CPA 30.046274 s
against 200 m/s, 2000 m and 30 s truth, with 0.136946 Hz fit RMS. It used the production-derived
initial guess rather than the physical truth. This is numerical corroboration, not execution
of the native fsci fitter or an end-to-end location result.

Independent source review and git diff --check passed. Pinned rustfmt parsed the source and
formatted the new regression; the whole-file check had pre-existing formatting drift. The nine
extracted negative-control tests started compilation without a completed result before the
execution environment became unavailable. Those controls, the new complete Rust regression,
full workspace checks, release selftest and recording replays remain unverified for this change.

### Recover two-flight solutions suppressed by a coarse join

A quick-passing representative could suppress every other raw join in its 600 m / 20 s cell,
even when its exact fine grid missed the supported location. After an otherwise complete
fine search yields no candidate, the search now regenerates only event pairs with prior quick
survivors and tests their later raw joins through the existing quick and exact fine scorers.
Only exact success closes a retried cell. Two regenerated hypothesis clouds are live at most;
the remaining quick/fine budgets, cut warnings and rival comparisons still apply. Existing
positive fine results retain their prior path.

The pinned nightly built the complete fdop-core library test binary. Five focused native tests
passed: the new physical raw-join recovery, the two join-recovery controls, the exhausted-pair
budget control and the existing full two-synthetic-flyover location test. The last reported
about 0.2 m of synthetic position error, radius 75 m, with no truncation. Validation used one Cargo
job, disabled debug/incremental output and opt-level 0 for the test profile and dependencies.
The changed Rust ranges were formatted with the pinned rustfmt, and git diff --check passed.
Workspace-wide tests/Clippy, fdop selftest and reference/wrong-date field replays have not run;
there is no new real-recording accuracy or performance claim.

### Recover missing radiosonde launches from additional stations

A partially usable nearby station no longer prevents recovery of missing 00Z/12Z launches.
Farther candidates are asked only for missing times, within the existing four-station and
700 km limits. Recovered observations are blended at their actual launch times before temporal
interpolation in sound slowness and wind, so an older nearer profile cannot dilute a newly
recovered launch. Complete preferred coverage keeps its original blend and request count.
Progressive results use the same recovered atmosphere, and warnings expose remaining time gaps.

The offline regression `radiosondes_recover_missing_launches_without_stale_spatial_dilution`
covers six coverage patterns, sequential station recovery, the station budget, physical sound
speed and wind, certified bounds, progressive results and the public weather fallback path.
Independent source review and numerical checks verify request counts and the stale-profile
counterexample. The native weather regression remains unrun: both the fdop-data test build
and its lighter tests-only compile check were killed with SIGKILL while compiling the pinned
asupersync 0.6.2 dependency, even with one build job and opt-level 0. The changed source parsed
with pinned rustfmt. This is not a new real-recording accuracy result.

- `fdop mute` now checks the FFmpeg process that reads the source and produces the staged export for explicitly skipped HLS segments as well as decoder errors. A structurally valid MP4 or M4A produced from a damaged input is withheld when FFmpeg reports the loss.

- `locate` now caps confidence at low if archive publication or offline availability removes otherwise permitted recording starts. Results identify the requested and searched clocks and distinguish missing start times from shortened catalogue padding.

- `fdop mute --keep-range START..END` can retain multiple reviewed excerpts on the recording clock. The exporter verifies silence across every retained channel outside those intervals through EOF before publishing the MP4 or M4A.

- ADS-B release discovery now records whether GitHub was queried after the publication window closed. A copied early listing can no longer hide a later feed because its file modification time changed. Existing listings remain readable offline and refresh on their next online lookup.

### Preserve turning-flight support in narrow time windows

The shared archive and processed-store crop now checks time overlap separately from the full
endpoint coordinate rectangle. Clipping that rectangle along a straight chord could discard a
supported turn during a narrow request, even though its actual path entered the requested region.
The exact timed-chord predicate remains unchanged. Additional candidates keep their original
observations and still pass through the existing motion, flight-boundary, acoustic and clock checks.
For a time-ordered leg, only intervals crossing the requested time boundaries gain extra anchors.

A physical regression covers full-span, one-second and point-in-time windows through wider-cache
reuse, the final crop, accepted reported tangents, interior closest approach and retarded emission.
Adjacent ingestion/store tests check exact anchor retention, consuming-buffer reuse, disjoint times,
dateline handling and separate flight legs. Older prefilter assertions now distinguish possible
curved motion from an exact straight-chord crossing.

Validation: all eight focused native BBox/geodesy tests passed using the actual production code,
with serialization derives omitted in a standalone harness. The new physical regression fails
when only the old selector is restored. An independent numerical reconstruction, including f32
velocity reports, puts the accepted Hermite path about 126.715 m inside both region edges and
recovers its interior CPA and emission time. Independent JavaScript geometry checks passed 15,021
assertions over boundary controls and 5,000 generated segments, preserving prior candidates and
full-interval behavior. These are component checks, not a new end-to-end location or field result.

The baseline workspace formatting check found pre-existing drift; the modified BBox file passes
its focused formatting check, and git diff --check passes. Clippy, workspace tests and release
selftest were attempted through RCH but stopped before compilation on an unavailable fsci-fft
dependency. Native ingestion/cache integration tests and real right-date, wrong-date and field
replays remain unrun. Previously discarded cache observations are not restored, and arbitrary
Hermite excursions beyond the endpoint rectangle remain outside this selection bound.

### Retain turning-flight candidates that miss a straight archive crop

Raw archive ingestion and processed-store cropping now retain the original endpoints of a candidate
whose time-clipped coordinate rectangle overlaps the requested region. A physically supported turn
can enter around a region corner while both recorded endpoints and their straight chord remain
outside. Existing timed-chord successes keep their prior behavior; this additional selection does
not change positions, aircraft motion, flight boundaries or search gates. It does not bound arbitrary
Hermite excursions outside the endpoint rectangle.

Regressions cover actual gzipped JSON/tar ingestion, exact observation retention, dateline handling,
time/space exclusions, ground/restart markers, separate flight legs and consuming-store buffer reuse.
A pipeline regression exercises wider processed-cache reuse, the final requested crop, accepted
reported motion, an interior closest approach and the retarded emission solve. Independent ECEF/f32
reconstruction places the retained quarter-turn about 126.715 m inside both region edges. This proves
candidate-selection and cache-to-model recovery; it is not a new end-to-end location result. Source
review, the independent geometry checks and `git diff --check` passed. Native Rust tests, workspace
checks, selftest and field replays remain unrun under the current toolchain/build-space limitation.

### Preserve distinct flyovers across gaps in harmonic observations

The measured-ridge family comparison no longer interpolates across long unobserved stretches.
Previously those invented points contributed to the fitted frequency ratio and diluted disagreement
between the actual observed ridges, so two aircraft could collapse into one event before search.
Exact observed endpoints remain eligible. The existing three-second continuity rule includes a
derived allowance for nearest-point thinning onto the 360-point search grid; it does not turn
subsampling alone into missing physical evidence. The original noise, capped residual, eight-point
and two-sided-overlap requirements remain in force.

Physical distinct-pass regressions and same-aircraft controls cover gaps, harmonic families, unequal
sampling, time translation and endpoint-only support. Independent numerical reproduction establishes
the lost two-aircraft case, and a separate irregular-cadence check validates the thinning allowance.
These numerical checks are not native Rust execution or field validation. Native tests, workspace
checks, selftest and reference/wrong-date replays remain unrun because this environment has no Rust
toolchain and insufficient space for another build.

### Recover faint passes with a qualified final measurement retry

Guided measurement can now make one final bounded attempt when the existing routes still lack
observed ridge coverage. The retry starts from the same detection and original main spectrum. At
steep frames where the short window has no qualified peak, an independently qualified raw main-window
vertex can restore the missing observation under its original tighter position band and spectral
gates. Successful short-window readings keep their exact values.

The candidate replaces the original only after the full fit, aircraft and continuous-coverage gates
pass. Accepted originals and failed retries retain their original fit, trace and quality, including
the weak fast-pass sensitivity control. Solver errors and complete ridges refused for fit or geometry
do not trigger the retry. This selection matters: applying the added observations to every ordinary
fit biased that sensitivity control's parameters, so the general fallback was not published.

Physical PCM and equality regressions cover the new observation mode and final selection. In an
independent numerical replay of the 300 Hz, 150 m/s, 1000 m scene, the old path including free reseeding
retained only 2.049 s of approach support. The final retry retained 28.453 s and fitted 150.026 m/s,
998.230 m and 0.145 Hz RMS. A recorded late-pass wrong-shape seed stayed below 1.4 s of approach
support at all five tested attenuations. These are numerical reproductions, not native Rust test
results or a complete detector replay. Source review and `git diff --check` passed; native tests,
selftest and real right-date/wrong-date replays remain unrun because the environment lost its toolchain.

### Recover weather from complementary omitted hourly rows

Hourly weather recovery now retains valid sparse rows and single-hour contributors when neighboring
cells jointly supply every required hour. Previously each cell had to contain at least two consecutive
hourly rows before its observations could contribute, even though the same weather already worked
when absent rows were represented by null values. Complete-column interpolation retains its strict
contiguous axis; per-hour recovery still rejects missing combined brackets, duplicate or reversed rows,
nonintegral timestamps and incompatible hourly phases.

Pressure and surface regressions compare the physical profiles and certified envelopes of equivalent
dense and sparse payloads. The public offline-cache regression now covers both encodings and retains
its independent known-wind checks. Source review, an independent row-selection reproduction and
`git diff --check` passed; native Rust execution remains unavailable in this environment.

### Preserve physical flight support after hourly weather recovery

Weather reconstructed from complementary partial grid cells now certifies its complete sound-speed
and wind envelope. The certificate covers every retained hourly slice and the extra slowness/vector
interpolation, with outward rounding. Previously this provider returned unknown bounds even when all
contributing profiles were bounded, so warm-weather archive selection could omit the real aircraft's
distant emission positions. Invalid or uncertified inputs still disable bounds; supported weather
hours, interpolation values, evidence thresholds and confidence gates are unchanged.

Regressions cover pressure and surface recovery, hourly interpolation and spatial/height queries. An
offline pipeline regression loads a partially missing pressure cache and verifies that the recovered
certificate retains physical source points lost by the fitted-coordinate crop. Independent arithmetic
checks confirm the envelope and that geometric counterexample. Native Rust execution remains unverified
in this session because the toolchain disappeared during execution-environment resets.

### Recover through staging when an archive contains no aircraft traces

A structurally valid tar with no recognized trace members no longer certifies an empty ADS-B feed.
The shared ingest validator now rejects it before checkpoint publication and when loading known-zero
raw or processed caches. This lets the existing prod-to-staging recovery run. A parsed empty trace
or an archive with no aircraft selected for the requested region remains valid; legacy caches without
source counters retain their existing handling.

The existing staging-recovery regression now includes README-only prod archives for ordinary and
jet-inclusive catalogues, checking restored geometry, no invalid prod checkpoint, offline reuse and
a successful later prod retry. Ingest and cache regressions cover zero-member sources and valid empty
selections. Independent source review and `git diff --check` passed; native execution remains unverified
because the execution environment repeatedly disconnected.

### Recover a flight crossing overlapping regional caches

A wider offline search can now reconnect a flight that left and returned to one cached region
when another original cached leg supplies the whole missing span. Previously the generic
same-store separation rule retained overlapping models and aborted the fetch despite complete
observations. Regional unions now require explicit clipping markers, fresh matching endpoint
positions and one original uninterrupted donor; conflicting identities and eligible flight
boundaries remain protected. Ordinary cross-day merging is unchanged, and unresolved overlaps
still fail rather than supplying duplicate aircraft evidence.

An offline tar-to-cache-to-fetch regression compares all 15 recovered observations with a
full-region ingest and preserves distinct flights. Additional cases cover three visits, source
order, incomplete donor spans, stale or conflicting endpoints, identities and flight boundaries.
Independent source review and `git diff --check` passed. Native tests, Clippy and release selftest
remain unverified after the build environment disconnected; no real-recording accuracy or
end-to-end timing improvement is claimed.

### Recover broadened aircraft tones within the original slope scan

A longer measurement window can spread an ordinary chirp into the tracer's noise reference,
preventing it from producing even its first observation. Seed recovery now uses the existing
spectral-width and independent-observation checks for those slopes too. The initial scan,
accepted observations, full-window evidence, endpoint checks and measurement gates stay intact.

The adjacent physical PCM regression covers a 400 Hz source at 200 m/s and 4 km range through
a two-second Hann window, alongside unchanged noise and stationary-tone controls. Another
regression rejects resetting tones and short bursts with the same longer window and slopes
inside the original scan. An independent numerical reproduction recovers 581 of 581 frames
at 0.457 Hz RMS against the physical received curve; restoring the old guard rejects the seed.
This is signal-recovery evidence, not a measured real-recording location improvement.

Native Rust execution remains unverified: the pinned local build was killed in `proc-macro2`
when the execution environment disconnected. The initial workspace formatting check found
existing formatting drift. Clippy, workspace tests, release selftest and reference, wrong-date
and field replays remain incomplete. Independent source review and `git diff --check` passed.

### Finish an acoustically determined refusal without loading flight archives

When no trace pair can form and the independent curve search cannot run at any clock in the region, the pipeline skips flight catalogue loading, the geoid lookup and terrain prefetch. It preserves the observations, standard search dump, report files and refusal exit code. A regression exercises an empty cache for trace-only and statewide requests, and retains the full-date retry when a local curve search could still supply evidence.

### Repair an incomplete ADS-B import from corrected local archives

`fdop fetch --archive` retries raw inputs with recorded parse failures and reuses fully parsed inputs. A replacement must pass the release-identity, tar integrity and member parsing checks. A damaged replacement leaves the previously published day usable.

### Withhold a publication verdict after an incomplete audio decode

A media decoder can return samples and exit successfully after skipping part of a recording. Whole-file publication audits and the finished-audio check now inspect decoder diagnostics on every channel. A terminal skipped HLS segment or a reported decoding error prevents a clean verdict.

### Exclude known-incomplete aircraft catalogues from confidence checks

A missing competitor can make the leading candidate look stronger, especially when a shifted-clock control appears empty. The trace assessment now limits a candidate to low confidence when its catalogue records lost trace members and skips incomplete shifted-clock controls. The independent curve comparison retains its diagnostic scores and records the number of unreadable members.

### Prefer complete cached flight coverage

A narrow day cache with lost aircraft traces could hide a fully parsed catalogue covering the same request. Fetch and locate now check wider caches and compatible regional unions before falling back to the partial data.

### Apply a minimum confidence grade to live or saved results

`fdop locate` and `fdop report` accept `--min-confidence low|medium|high`. Exit 1 signals a refusal or a final answer below the requested grade. The command still produces its normal report so callers can inspect the evidence. An unavailable location or an unrecognized saved grade cannot satisfy the requirement.


### Skip expired flight prefixes during confirmation

The time index now retains cumulative maximum flight endpoints. Short query
windows skip prefixes whose tracks all ended before the requested interval,
even when a much longer later track expands the existing start-time cutoff.
The original bounds, endpoint filter, returned order, exact geometry and scoring
remain intact. Full-window queries still inspect the full relevant catalogue.

Two adjacent regressions compare exact ordered results across tied starts,
closed endpoints, mixed spans, local/Unix/negative epochs and nonfinite inputs.
A long-future-track fixture inspects 11 rows instead of 5,007 and returns the
same 11 tracks. This measures index work, not elapsed runtime.

Independent source review and numerical equivalence checks completed, including
116,597 randomized/extreme queries whose original slices were valid. Native
Rust formatting, compilation, Clippy, workspace tests, release selftest and
real-recording replays remain unrun because the execution environment repeatedly
disconnected and the pinned toolchain installation exhausted shared disk space.
No end-to-end performance or real-recording accuracy improvement is claimed.

### Retain one microphone channel when preparing a recording for publication

`fdop mute --audio-channel N` can export an isolated narration channel as mono. It works with `--keep-audio`, manual cuts and detected cuts, and supports the finished-audio check. Channel selection precedes editing on the recording clock.


### Start steep ridges whose spectral lobe blocks the initial seed

The free tracer can now recover a seed that produced no observations before an
established history existed. Every original seed runs first. Recovery requires
three observed neighboring peaks, full integrated evidence and independent peaks
at both integration endpoints. Broader noise exclusion is limited to that
supported seed window until the existing eight-point history forms. Recovered
seeds fill missing frames without replacing original frequencies or SNR, and a
complete trace skips further recovery work. Existing fit and quality gates apply.

Two adjacent regressions cover a physical steep PCM pass, original observations
with either seed ordering, steady tones, jumps, resets, bursts, blank spectra,
out-of-band shoulders and recording boundaries. An independent numerical
reproduction of the physical fixture recovered 596 of 596 frames from a seed
that previously produced zero, at 0.941 Hz RMS against the received curve.
This is trace recovery, not a measured aircraft-event or location result.

Independent source review completed. Native Rust compilation, formatting,
Clippy, workspace tests, release selftest and reference/wrong-date/field replays
remain unrun: repeated environment resets removed the toolchain, and the pinned
toolchain installation failed when the shared workspace filled. No native-test,
real-recording accuracy or end-to-end timing claim is made.

### Check Photoshop metadata in attached JPEG artwork

A recording can retain its location in the IPTC metadata of an attached cover after its audio and container tags have been cleaned. Whole-file audits flag the cover for review when an APP13 Photoshop block contains IPTC, EXIF or XMP, or its resource list cannot be inspected. The report omits metadata values.


### Distinguish the reported answer from ranked trace candidates

Candidate CSV rows now carry `answer_source`, `answer_confidence` and `trace_comparison`. A reader can identify a curve-only answer whose discarded trace candidate still ranks first in the CSV. HTML and Markdown label matches at a low-confidence trace candidate as unconfirmed.


### Continue observed steep aircraft ridges through spectral broadening

A free trace with enough observations for its existing local slope fit can now
recover when the ordinary continuation loses a steep tone. Only after all five
original local slopes fail, it retries those same slopes while excluding the Hann
main lobe and within-window chirp from the noise estimate. The reference expands
by whole frequency bins, is bounded by the recorded spectrum, and rejects invalid
metadata. This prevents the signal's own lobe from inflating its noise estimate.

The original slope scan and complete seed-discovery path remain unchanged. The
same peak band, local-maximum, valley-clearance, SNR, robust-z and integration
requirements apply. Isolated seed/noise fragments cannot activate recovery.
The downstream free-reseed fit and full measurement quality gates still decide
whether the resulting trace becomes a usable aircraft event.

An independent numerical PCM/STFT/trace reproduction used a 60 s, 4 kHz synthetic
400 Hz aircraft tone at 200 m/s and 2 km range, with seeded noise and every received
frequency inside the survey band. Recovery extended 193 observed points to 596,
with 0.744 Hz RMS error against the independently solved received curve; all 193
original frequencies and SNR values were preserved in this fixture. This is a
numerical reproduction, not execution of the Rust regression or a location result.
Noise and steady-hum outputs remained identical with both the caller's 1.5 s and
the default 3 s integration. Moving out-of-band shoulders and short bursts still
failed the original local-peak or integrated-evidence requirements.

Four adjacent Rust regressions cover the physical PCM recovery, noise/hum and
unsupported seeds, out-of-band/burst rejection, and reference bounds/bin alignment:
`free_continuation_recovers_a_steep_pcm_pass_without_replacing_original_points`,
`continuation_recovery_preserves_noise_hum_and_unsupported_seed_controls`,
`recovered_continuations_still_require_a_local_peak_and_full_support`, and
`continuation_noise_reference_keeps_the_original_bin_lattice_and_bounds`.

Independent source review completed. Native Rust tests, formatting, Clippy,
release selftest and reference/wrong-date/field replays remain unverified: the
single-job RCH core build was killed in nalgebra and the execution environment
became unavailable. No real-recording accuracy or runtime improvement is claimed.

### Search the uncovered edges of overlapping fine grids

A successful fine grid no longer discards every alternative whose centre lies
inside it. After all established representative, failed-cell and uncovered-centre
work finishes, the remaining fine-stage budget can evaluate an alternative's
unsearched periphery. Coverage uses the actual tangent-plane footprint and checks
both closest-approach assignments at each proposed point. Exact and relaxed-geometry
polishing obey the same exclusion and all original acceptance gates.

Original candidates and recovery priorities remain intact. Grids with no uncovered
nodes inside the requested region cost no scoring budget. A real unchecked
alternative at exhaustion still records truncation and fails the existing margin
gate. Partial periphery successes do not certify their unsearched interiors for
later alternatives; some peripheral work can therefore repeat under the same cap.
Exhausted seed iterators release their backing allocations before deferred work.

The adjacent regression
`fine_success_recovers_the_two_flyovers_in_an_overlapping_grids_periphery`
extends the physical two-aircraft fixture: a successful leading grid misses the
observer, while a seed only 400 m away has a covered centre and an uncovered route
to the true location. It checks both coordinate signs and local/Unix epochs, the
original candidate's exact preservation, the recovered clock and both flight fits.
`fine_periphery_preserves_every_earlier_recovery_and_spends_only_remaining_budget`
checks queue priority and exact budget exhaustion. The physical fixture also checks
free duplicate/same-visit inspections and exclusion outside the requested region.

Independent source review and a separate WGS84 geometry calculation completed.
The new Rust regressions remain unexecuted: this session's single-job RCH core build
was killed by SIGKILL while compiling the existing nalgebra dependency, before this
crate, and the execution environment then became unavailable. Formatting, Clippy,
release selftest and reference/wrong-date/field replays remain unverified for this
change. No real-recording accuracy or runtime improvement is claimed.

### Recover corroborated turning motion inside a flight track

Interior observations missing speed or heading can now use the circular tangents
already checked by four fresh positions. The observation must lie inside that
support, and the existing independent fourth-position, telemetry, cadence, stale-data,
subsonic and velocity-consistency checks still apply. Accepted reports, knot positions,
timestamps, vertical motion and reported-velocity credit retain their treatment.

Independent review found that a parabolic acceleration can also pass the circular
model's positional tolerance. Interior recovery therefore preserves the original
central derivative whenever the same observations independently support constant
acceleration. Endpoint recovery keeps its existing acceleration-first behavior.

Three regressions cover analytic position and received Doppler through 48 turning
cases, an exact-acceleration counterexample, and rejection of stale, inconsistent,
unresolved or insufficient observations. The tests are
`missing_interior_motion_recovers_corroborated_turning_tangents`,
`interior_turn_recovery_preserves_independently_supported_acceleration` and
`interior_turn_recovery_requires_independent_fresh_motion_support`.

Independent source review, pinned rustfmt parsing and diff checks completed. The
workspace build was killed with exit 137 before any tests ran. A reduced single-job
core build also ended in SIGKILL while compiling the existing fsci-special dependency,
before reaching this crate. The new Rust tests, Clippy, release selftest and reference/
field replays remain unverified. No accuracy or performance improvement is claimed.

### Recover a healthy audio channel after a failed downmix

`locate --auto-channel` now records a failed initial mono mix and tries the
selected stream's individual channels. Recovery discovery also tolerates diagnostics
from unrelated streams, while publication audits retain their strict path. A corrupt
channel can no longer abort a search before its healthy partner is assessed.

The chosen source keeps its exact samples, selected interval, stream metadata and
recording clock through both searches and all decoys. Valid silence records zero
independent events; failed sources record no count and keep their errors. Existing
source order, ties and the first-two-aircraft stopping rule remain intact. If every
source fails, the command still returns an error.

New regressions cover physical two-aircraft recordings with either channel corrupted,
a fractional selected window, valid silence, all-source failure and EOF. An additional
offline location fixture checks the recovered location, original recording clock,
source reporting and reuse by every decoy.

A real FFmpeg reproduction confirmed nonfinite mixed PCM alongside a finite healthy
channel, and the integration fixture's corrupt-channel construction was checked with
FFmpeg. Independent source review and diff checks passed. The native workspace build
was killed with exit 137 before tests ran; subsequent execution-environment outages
prevented completion of Rust validation. No real-recording accuracy claim is made.

### Retain observed surface weather across incomplete grid cells

Complementary ERA5 surface hours now use the same supported-hour recovery as
pressure-level weather. A missing hour in one cell no longer discards its other
observations or forces the constant fallback when other cells cover the gap.
Complete grids retain their existing behavior. Every required hourly bracket must
be observed; gaps, incompatible phases and unsupported extrapolation remain refused.

The recovered surface profile keeps the standard lapse and surface-wind policy,
reports its partial coverage, and remains eligible for offline reuse and cache repair.
When radiosondes are available, its observed hourly temperatures supply the existing
boundary-layer adjustment while the sounding retains its upper-air winds.

Regressions `complementary_surface_hours_keep_measured_weather_and_require_full_support`
and `complementary_surface_cache_replaces_default_and_adjusts_soundings` cover the
physical interpolation, missing-hour controls, offline fallback and sounding adjustment.
Independent source review, touched-range formatting and diff checks passed. Native
validation did not complete: workspace compilation was killed before tests ran, and
execution-environment outages interrupted the reduced retry. No real-recording accuracy
improvement is claimed.

### Recover corroborated steady-turn tangents at flight-track endpoints

A missing endpoint speed or heading can leave the Hermite model with a one-sided
position secant even when four fresh positions independently establish a steady turn.
Expose the tangents already checked by the circular-motion validator and use one only
after the existing acceleration recovery declines. The original acceleration body and
chain-coverage results are unchanged.

Require resolved turning in the first three positions, independent fourth-position
support, and all existing timing, altitude, report and finite-difference gates. The
actual transformed endpoint tangent must remain subsonic and consistent with the
old secant and any available endpoint report. Accepted complete velocities, interior
derivatives, local vertical motion and reported-velocity credit are preserved.

The physical regression covers 48 combinations of missing speed/heading, equal or
unequal sample spacing, turn direction, closest approach near either edge, local or
Unix clocks, and climbing/descending motion. It checks analytic position and received
Doppler, explicitly verifies that the old acceleration recovery declines, and preserves
interior reports and vertical motion. Negative controls reject stale or insufficient
support, long cadence, conflicting telemetry, straight motion and an independently
inconsistent fourth position.

Independent source review completed and existing regressions remain intact. Rust
compilation, the added tests, formatting, Clippy, workspace tests, release selftest and
reference/field replays have not run because the restored environment lacks the Rust
toolchain and RCH. No native-test, performance or real-recording accuracy improvement
is claimed.

### Observe original audio layouts without changing the decoded waveform

Decoder checks of selected-window recovery exposed an existing layout-observation
problem: FFmpeg could negotiate mono ahead of the shared split and report one channel
for stereo input. Channel recovery and whole-file audits could then miss real source
channels. Give layout inspection and audio analysis independent input pads on the same
decoded source, retaining the existing normalization and clock-resampling path. Do not
force a converter into that path: doing so changes fractional-seek resampling phase.

Extend the real-media core regression to inspect unknown widths for whole-file and
partial decodes. Add an asymmetric stereo MP3/AAC regression comparing audited and
ordinary PCM exactly at full duration and a fractional offset, while requiring the
actual two-channel layout.

Direct FFmpeg command checks passed for all four delayed/gapped stereo windows, exact
260,000-sample fractional windows in padded and delayed antiphase sources, empty-source
and all-source EOF controls, and a 56,000-sample whole-file stereo decode. Asymmetric
44.1 kHz MP3 and 48 kHz AAC decodes to 4 kHz matched the unchanged ordinary PCM exactly,
including fractional clips; full decodes also matched an independent priming reference.
Dynamic mono-to-stereo and sample-rate-change recordings retained exact PCM, gap/overlap
timing and observed layouts. These executed checks exercise the production FFmpeg graph,
not the Rust application or its test harness. Native Rust tests, workspace checks,
selftest and reference/field replays remain unrun because the Rust toolchain and RCH
are unavailable. Independent source review and diff checks completed.

### Recover audio tracks and channels inside a selected analysis interval

Allow `locate --offset/--duration` with `--auto-channel` and `--auto-audio`. Pass the
same analysis window through every source trial before acoustic measurement, so a
usable aircraft outside the requested interval cannot select the wrong source.
Empty partial decodes remain failed trials, including individual channels, and
automatic recovery can continue to a later track. Partial downmix decoding now
observes real channel layouts before channel selection. Existing whole-file defaults,
source order, tie behavior and whole-file publication-audit restrictions are retained.

The selected waveform, measurements and source metadata still travel together through
both searches, metadata retries and decoy controls. Recording-start clocks retain their
original-file meaning; acoustic event seconds remain relative to the selected interval.

Physical regressions cover fractional windows in antiphase stereo, a delayed second
track behind otherwise usable aircraft outside the window, exact selected PCM,
source-specific timestamps and all-source EOF rejection. Core decoding controls cover
unknown channel widths, packet gaps and invalid channel selection. CLI coverage accepts
both recovery modes with each interval form while retaining full-audit conflicts; an
offline location regression checks the original recording clock and all decoy reuse.

Independent source review and `git diff --check` completed. The new Rust regressions,
formatting, Clippy, workspace tests and release selftest have not run: after repeated
execution-environment outages, the restored host lacks the Rust toolchain and RCH.
Reference and field recordings have not been replayed, so no accuracy claim is made.

### Import requested offline archives beside unfinished unrelated downloads

Select the requested UTC days and enabled feeds before validating local archive
families. A complete requested main-feed archive can now be imported from a directory
that also contains incomplete downloads for other days, a disabled MLAT-only feed,
or conflicting revisions of an unrequested day. Canonical filename parsing still
precedes selection, and all selected families retain their strict completeness,
copy, size and revision checks. Cache formats and normal offline coverage rules
are unchanged.

The synthetic tar-to-cache regression compares exact aircraft legs from the ordinary
offline fetch path with direct ingestion, verifies that unrelated days are not
cached, and restores strict failures before cache publication when those days or
feeds become selected. A malformed-name control and the existing strict family
tests cover rejection behavior. Independent source review completed; native tests,
formatting, Clippy and workspace checks could not run after the execution environment
became unavailable again. No live archive or location-accuracy result is claimed.

### Adopt richer partial weather responses during cache repair

Online repair previously kept a cached partial response whenever the fresh response
had the same number of complete grid cells, even if it restored missing hourly
observations. Rank partial responses by complete cells first and retained cell-hours
second. A richer response now reaches the current run and subsequent offline runs;
equal or poorer responses preserve the previous bytes. Complete-source preference,
failure recovery, retry cooldowns and cache formats are unchanged.

`partial_model_cache_prefers_more_observed_hours_after_complete_cell_count` exercises
the real cache/loopback-HTTP path with synthetic responses. It covers a four-to-five
cell-hour improvement, equal and reduced support preserving the cache, complete-cell
priority in both directions, and reuse of the selected weather offline. Independent
source review completed; the test and native workspace checks have not run because
the execution environment remains unavailable. No live-service or location-accuracy
claim is made.

### Recover supported ridges when fitted clocks miss a tight recording prior

A dense measured ridge can have enough archived flight support while its time-uniform
quick subset has too few usable observations to fit a tone. The existing full-trace
retry used only exact closest-approach clock estimates. Those estimates can lie
outside a tighter recording prior even when their admitted uncertainty includes a
valid clock inside it.

After the quick scan and exact-seed recovery both fail, check the existing clock
interval's endpoints and midpoint on the full observations. Preserve every previous
success, skip duplicate clocks, and retain the same fine-fit and coverage gates.
This adds at most three distinct clock checks plus restoration of the winner, without
a broad rescan or a wider prior.

Extend the physical two-aircraft regression at local and Unix epochs with biased
fitted centres, unchanged observed samples, fine-stage acceptance and an insufficient
coverage control. Helper regressions cover priority, bounded work, duplicates,
invalid seeds and intervals, and zero-width windows. Independent source review is
complete; native formatting, Clippy, workspace tests, release selftest and all
real-recording replays could not run after the execution environment disconnected.
No measured runtime or field-accuracy improvement is claimed.

### Retain local weather observations beside complete grid cells

A pressure-level weather cell with one missing required hour previously lost every
other valid hour whenever another cell covered the whole request. Recover those
observations through the existing hourly spatial interpolation, including beside
complete cells, so distant complete cells do not erase supported local temperature
and wind. Keep complete regular grids unchanged; retain the original complete-column
provider when partial cells add no observations or their hourly phases cannot align.
Warnings count the retained observations and complete cells, and cache repair keeps
its existing complete-cell priority.

Focused synthetic regressions cover missing middle hours, independent wind/slowness
weights, timestamp-phase fallback, complete-grid preservation and wind-recovery
warning counts. They have not run: the execution environment disconnected before
validation. Formatting, Clippy, workspace tests, release selftest and real-recording
replays remain unrun for this change. No location-accuracy or timing improvement is
claimed.

### Analyze a selected interval without losing the original recording clock

Add `--offset SECONDS` and `--duration SECONDS` to `locate` and single-source `detect`.
Long recordings can now focus decoding and acoustic analysis on a useful interval
before the detector and measurement limits are applied. Location search, archive
coverage, metadata fallback, curve-image rebuilding and recursive decoy controls all
use the selected audio. Input dates and `--start`, candidate recording-start fields
and the answer's clock retain their original-file meaning. Event, trace and plot
seconds are window-local; output metadata and a sidecar state both time conventions.
Automatic audio-source selection and whole-file publication audit modes reject partial
analysis. Default full-recording calls retain their prior behavior.

Validate decode intervals before opening media and preserve fractional seek/duration
arguments instead of rounding to milliseconds. Native checks of the actual production
audio, subtitle and cover-art modules pass all 35 tests, including FFmpeg packet gaps, delayed
tracks, nonzero origins, fractional windows and EOF clipping. Three native tests of
the actual analysis-window module and eight tests of the extracted production CLI
declarations and parsers pass. The four endpoint controls also pass after integrating
concurrent main changes: 50 focused native tests, with no failures or ignored tests.
Root regressions cover CLI conflicts, metadata
and midnight clocks, decoy offset handling, and recovery of the same synthetic aircraft
from a padded recording, including original-file answer clocks and all four decoys.
The complete application check was killed by the execution environment. A narrower
library check also stopped before project code when the compiler was SIGKILLed in
the pinned `zerocopy` dependency. Root integration tests, selftest and real recording
replays have not run for this feature.

- Verify the selected track's declared speaker layout when exporting original audio.
  Withhold the output if ALAC remaps speakers, including a 6.1 track encoded as 6.1(back).

- Withhold a whole-file publication verdict when a local input changes between
  the opening inventory and the final inspection.

- Flag standard and extended Adobe XMP in JPEG covers that expose no GPS frame tags.
  The publication audit withholds a clear result when it cannot inspect the cover
  within its size limit.

### Recover supported acceleration at the ends of flight tracks

Missing speed or heading reports formerly left first-order endpoint secants in the
Hermite trajectory, distorting the position and Doppler prediction in the first or
last interval of an accelerating flight. Recover a horizontal endpoint tangent only
when four fresh positions pass the existing independent acceleration checks. Keep
the correction within the existing velocity-consistency limit and check the actual
tangent against every available endpoint speed or heading. Accepted complete reports,
interior derivatives and independently supported vertical motion keep their behavior.

Analytic regressions cover acceleration and deceleration, both directions and edges,
regular and irregular sampling, local and Unix clocks, and missing speed, heading or
both. Controls cover stale, sparse, contradictory and unresolved motion, including a
fourth position whose tolerated deviation would otherwise contradict the endpoint's
available scalar speed or heading. Four native checks of the actual production
track/physics modules and `fdop-types` pass. Across 96 analytic cases, the maximum
position/frequency errors are 0.000030 m and 0.0000025 Hz. The same fixture fails on
parent `0484ec9` at 29.4 m and 3.74 Hz. These are synthetic interpolation results;
the complete track/workspace suites, CLI selftest and reference/field replays remain
unrun for this change.

- Add `mute --keep-audio` to export a whole selected audio track to M4A or MP4
  while removing cover art, alternate tracks, subtitles, chapters and copied metadata.
  Combine it with `--check-audio` to check the finished soundtrack before publishing.

- Inspect JPEG cover art for embedded GPS tags during whole-file publication audits.
  Report a status for each attached image and require review when the image cannot be
  inspected. This covers geotags that the stream and container tag inventories miss.

- Recognize camera GPS tuples and NMEA positions in subtitle tracks during the
  publication audit. A position with an unverified fix or checksum requires review.

- Clean HEVC decoder-configuration SEI during `mute --strip-video-sei`, including
  metadata retained by FFmpeg's packet filter. Check the staged header and packets
  before publication. The HEVC export regression compares decoded pictures and packet
  timestamps and checks that the encoder marker is absent from the complete file.

- Add `fdop report` to render Markdown from a saved `result.json` or run directory without decoding media, contacting services or running a new search. Preserve unscored heatmap cells, missing fit errors and absent calibration quantiles on report readback.

- Recheck the active recording clock against the physically required catalogue area when weather or measurements widen it. Handle metadata fallback, curve matching and decoys after clipping the enlarged request. Reject malformed geographic cache keys.

- Include recognized route and geospatial attachments in whole-file publication audits and strict exit status. Exercise a real silent Matroska with embedded GPX and verify late subtitle timestamps in both MP4 and Matroska fixtures.

- Record the qualifying evidence for each core match in JSON, HTML, Markdown and CSV, including strict-fit fallbacks with insufficient or absent chance calibration. Report the scoring rule from the scorer's thresholds.

- Scope recent-day archive preflight to the search footprint and jet policy in `locate` and `fetch`. Eligible neighboring tiles can establish coverage together and an unrelated local file no longer masks a trailing unpublished day.

- Validate processed-cache release identity before selecting a day or combining regional files. Prefer verified raw, processed or online data over filename-only coverage and report legacy fallback.

### Skip independent clock fits without enough observed flight support

Reuse the calibration's conservative support bound when checking a matched event's independent
recording clock. Offsets that cannot supply five predictions and 60% trace coverage no longer run
the full fit. The clock grid, fit arithmetic, scoring, thresholds and first-wins tie order stay unchanged.
The physical regression compares eligible fits and selected offsets bit for bit with the exhaustive
scan across local and Unix timestamps, complete, partial, gapped and absent tracks, and constant or
changing engine tones. Source review and changed-span formatting passed. Native project compilation,
the new regression, release selftest and reference/field replays remain unrun: the execution environment
became unavailable during dependency compilation. No end-to-end timing or accuracy improvement is claimed.

### Check other supported positions before reporting a resolved trace radius

The trace assessment compares retained candidates explaining the same events with the same flights.
A local competitor outside a closed contour, with equal or better evidence at the same scoring stage,
makes the overall extent unresolved. The reported point and local contour measurement remain available.
Regression cases cover changed assignments during refinement, coincident refined positions, candidates
below the display cutoff, and the grade for a second site outside the local contour.

### Audit GPS captions even on a silent video

Whole-file publication checks scan alternate text subtitle streams through the final cue using bounded line
buffers. They report recognized coordinate pairs or incomplete inspection without printing private content.
The FFmpeg regression fixtures include MP4 and Matroska recordings with a late cue on the second subtitle track.

### Reuse completed regional day stores for wider searches

- Combine compatible processed `.fdtrk` regions when no single cache covers the requested
  area, including ordinary offline fetching without raw checkpoints or release metadata.
- Require complete spatial coverage, a common whole-request time interval, matching
  releases and aircraft policy, verified retained boundaries and usable geoid references.
  Preserve single-cache precedence and source files; refuse residual overlapping models
  of the same aircraft.
- Add five synthetic archive/cache regressions covering adjacent and overlapping regions,
  duplicate observations and geoid shifts, smaller time requests, spatial/time gaps,
  incompatible or corrupt donors, single-cache precedence, and split regional visits
  versus real flight boundaries.
- These five tests remain unrun. A pinned native test build stopped in `rustls` with
  compiler SIGKILL; a metadata-only check also stopped in `rustix` with compiler SIGKILL,
  both before `fdop-data` source compilation. Changed-span formatting, whitespace checks
  and independent source review passed; no native type-check, workspace, release-CLI,
  reference or field-validation result is claimed for this feature.

### Retain corrected-height flight segments when their speed reports return

- Corroborate retained corrected-height position triplets and available speed/heading
  reports before using the preferred segment's already supported motion envelope.
  One accurate returned report no longer removes the separate approach and departure.
- Reuse the builder's finite-position, sort and duplicate rules for support lookup.
  Preserve preferred models, isolated corrected models, physical gap/vertical limits,
  and refusal for contradictory, stale or invalid retained reports.
- The native baseline regression fails with one model instead of three. The fixed source
  passes eleven corrected-height tests, including physical 215/245/270 m/s passes,
  local/Unix clocks, report positions and analytic arrival/frequency checks. These use
  the actual track/physics modules and `fdop-types`; full-core/workspace, release-CLI
  selftest and reference/field replays remain unrun. Core Cargo compilation was killed
  in the `nalgebra` dependency before reaching project code.

### Complete strict recording-clock validation before archive selection

- Reject missing clocks and nondecimal clock fields instead of silently treating them as
  midnight or accepting scientific notation in seconds. Retain the existing complete-offset,
  finite Unix timestamp and exact-midnight checks. Invalid container clocks cannot hide
  a usable selected-stream clock.
- Preserve valid offset forms, fractional seconds, UTC defaults, the existing leap-second
  convention and exact `24:00` rollover across archive days.
- All eight native time-module tests pass with the pinned compiler after preserving
  concurrent upstream clock fixes. The new rejection regression still fails on that
  parent because `2026-09-08T` is silently accepted as midnight. Focused formatting and
  `git diff --check` pass; full-workspace checks and real-recording replays remain unrun.

### Catch a disabled search before probing or downloading

`locate --no-curve-match` now requires `--max-events` of at least 2. A smaller cap disables the only
remaining search and gives an input error before opening media or requesting archive data. With the curve
match enabled, the smaller cap is allowed. If that run finds no location, its report explains that the trace
pair search was disabled. Added a preflight regression for both modes at caps 0, 1 and 2.

### Show the evidence for the published observer

Both curve-only answer paths now report the curve's own gate, flights, and clock. When a trace candidate
was displaced, its gates and position remain in `extra.discarded_trace`. Markdown and HTML label its
matches, candidates, funnel and margin. The static answer map omits its markers and the interactive map
puts them on an optional trace layer. Regression cases cover both the new fields and rendering older
reports that stored trace gates alongside the curve gate.

### Preserve the geographic area specified by the operator

An explicit Census place or town descriptor now participates in the lookup. `New York, NY` reports a missing
offline gazetteer rather than silently searching the state, and state lists beginning with `IN` retain Indiana.
Native region and gazetteer fixtures cover distinct town and CDP centers, official names ending in `City`,
boroughs, and state lists.

### Use a whole-file publication audit in scripts

`detect --fail-on-findings` checks every mix and channel and returns status 1 for measured flyovers,
recognized location metadata, possible GPS tracks, or detector coverage limits. A completed audit still
emits its report. Whole-file JSON adds `review_required`. Extended the tagged and untagged silent-video
and multichannel media regressions to check the command's exit status.

### Apply the requested tolerance at the boundaries of the recording dates

A creation-time hint just outside the date window can still identify a valid start inside it. The search now
intersects the full start/end-tag uncertainty interval with the requested dates. Explicit times reject
malformed offsets, nonfinite epoch values and non-midnight hour-24 times. Regression cases cover each
window edge, fractional and compact offsets, leap-day rollover, and a valid leap second.

### Grade the synthetic fixture against its known answer

An inflated radius can no longer excuse a position error over 100 m in `fdop selftest`. A pass also requires
a resolved refinement, the correct clock, and both audible flights with no silent decoy. Two native regression
tests exercise the verdict for inaccurate positions, decoys, clock errors, and missing or invalid refinements.

### Keep sensitive run records under the operator's control

Use `locate --no-history` to skip the ledger for a successful search, a search with no location, or a failed attempt.
New run directories are created with owner-only permissions on Unix. Added regressions for existing directories,
concurrent reservations, and a failed CLI attempt with fresh and populated ledgers.

### Withhold automatic cuts after an incomplete flyover audit

`mute --silence-detected` now identifies the incomplete mix or channel and stops before exporting,
even when another view measured a flyover. The regression covers an incomplete channel with and
without its own measurements, alongside a completed mix. Manual cuts remain available.

### Preserve direct curve matching through digital silence

- Keep wholly zero PCM windows out of the curve image's running background floor and
  robust row statistics, with zero evidence in those columns. Retain every original
  time, partial window, curve sample, coverage weight and scoring denominator.
- Carry exact PCM support into the curve bank. Empty arrival centres supply neither
  empirical-null samples nor chance-tone counts; long silent tails cannot add artificial
  zero-score and first-row observations. The null formula, hearing threshold, curve
  templates, exact scorer, candidate searches and decoy rules remain unchanged.
- Reproduce the functional failure on an unchanged 900-second physical two-aircraft
  recording: 900 seconds of silence on each side previously reduced two heard flights
  to zero, at 6.15/5.98 nats below the existing 6.9 line. Fixing image whitening alone
  restored the flights but inflated their evidence, so both background stages are fixed.
- Add native regressions for the physical passes, tones and recording times; original
  whitening arithmetic; partial and empty windows; padded noise and steady tones; and
  the complete curve-location path. Padding of 180 and 900 seconds must leave every
  bank null and chance-tone prior bitwise equal once both contain every path's support.
  Shorter pads, analysis-phase changes and internal gaps need not be exactly invariant.
- All three new native tests pass. The full curve search recovers both expected flights
  35.43 m from the synthetic observer while retaining the supplied shifted clock.
  Entirely silent PCM now has a locally explicit empty mask, so interpolation roundoff
  cannot supply curve evidence or empirical samples; its exact-score control hears no
  aircraft. The shared detector support helper remains unchanged.
- Three existing comb/bank/coverage tests pass. The unchanged actual-source selftest also
  passes on a fresh normal development core containing both this and the track fix:
  1,300 seconds of synthesized/decoded audio, +/-6-hour clock search, both expected flights,
  1.52067 m position error within the 75 m radius and +0.014271 s clock error. This is
  production-module integration rather than a release-CLI run. An optional long legacy
  noise/decoy test was interrupted, not passed. Full-workspace/release-CLI and reference,
  wrong-date and field validation remain incomplete. No changed Rust span introduces
  formatting drift; pre-existing repository differences remain untouched.

### Preserve corrected-height flight segments beside accurate speed reports

- Keep separately supported approach and departure models when accurate speed telemetry
  returns on a preferred GNSS segment. Previously one accurate retained report disabled
  missing-speed recovery, allowing discarded slow reports to remove both physical flanks.
- Require every consecutive preferred position triplet and available horizontal report to
  agree under the existing motion checks before using the existing subsonic envelope.
  Preserve missing-speed corrected-source eligibility, original preferred models, gap and
  vertical limits, and refusal for contradictory, stale, invalid, unknown or two-point support.
- The new native regression fails on the preceding code with one model instead of three,
  then passes at 215/245/270 m/s, three report positions and local/Unix timestamps. Restored
  flank models remain identical and predict analytic received sound within 1 ms and
  0.0001 Hz. All three existing corrected-recovery controls and the discarded-speed
  regression pass. Release-CLI and reference/field replays remain unrun for this change.

### Require physical correctness in short-pass compatibility controls

- Keep the unchanged early 215 m/s, 3 dB recording and require its known frequency,
  speed, distance and arrival time as well as complete continuation-off/on equality.
- Move the unchanged late 245 m/s recordings at 3 and 6 dB into the refusal controls.
  Their measured tail fits are about 61-71 Hz and 80-149 m/s against an 83 Hz, 245 m/s
  source, with only 0.93-1.27 seconds of continuous approach. The old accepted-count
  expectation explicitly preserved incorrect geometry. Require the short-side refusal
  and retain all existing 0/9/12 dB controls and physical tolerances. Both updated native
  regression tests pass.
- The four existing 0/6/9/12 dB positive fast-pass recoveries pass, as do all six
  automatic audio-track and three automatic channel FFmpeg integration controls.
  The unchanged selftest module also passes using the normal optimized development
  core library: 1,300 seconds of synthesized/decoded audio, both expected flights,
  1.52067 m position error inside the 75 m radius and +0.014271 s clock error.
- Full-workspace Clippy stops in the pinned `asupersync 0.5.0` metadata compiler with
  SIGKILL before reaching workspace crates. Workspace tests and the release CLI remain
  incomplete; the source-module selftest is separate validation. The formatter's
  differences are pre-existing, with none on the newly changed Rust spans.
  A separate core-only Clippy attempt stops on the existing `manual_range_contains`
  lint in `fdop-types/src/atmo.rs` before checking `fdop-core`.

### Recover physical aircraft through digital silence

- Exclude wholly zero PCM windows from survey row medians, row spreads and global image
  scale. Keep their times and template denominators, with zero evidence in both detector
  images. Main, cached short and renewed measurement spectra use the same supported
  background rule and retain raw peak-calibration offsets. Fully supported and wholly
  empty recordings keep the previous normalization arithmetic.
- Isolate the original delayed fast/weak-pair failure: a five-second zero prefix previously
  lowered the fast template's score from 4.689313 to 3.684540 despite complete two-sided
  support. The corrected score is 4.689313 in both recordings, and the shifted original
  seed passes measurement. No numeric detection, measurement
  or confidence threshold, recovery budget or provenance rule changes.
- Stop a detached retained point from supplying a false fit's approach or recede span.
  Ordinary measurement now uses the existing continuous-support rule through the fitted
  closest approach. The observed false 64 Hz fit had only about 1.2 seconds of continuous
  approach; one noise point across a 14.5-second gap had made it appear to have 15.7 seconds.
- Keep the bounded fast-ridge continuation available when both existing coverage checks
  expose the same incomplete ridge. Other quality failures still exclude it, and a missing
  central drop keeps the original spectrum and narrowed band. The existing long-tail
  physical regression passes with continuous support on both sides and unchanged bounds.
- Add three detector regressions for PCM support, aligned gaps under both normalization
  orders and null controls, a measurement regression for the actual false partial tail,
  an actual-solver regression for isolated points on either side, and a pipeline regression
  requiring both physical aircraft and correct container-relative times from the unchanged
  compact waveform. These new tests pass in normal core Cargo tests and a native source
  harness for the pipeline. The existing pipeline noise/steady/reversed controls pass too.
- The actual measurement/search/refinement path on the padded pair retains both known
  core matches, with 1.82585 m position error and -0.006578 s recording-start error, without
  audit or search truncation. These are focused native checks; full-workspace and release-CLI
  validation remain incomplete, and reference, wrong-date and field replays remain unrun.

### Check encoded audio for remaining measured flyovers before publication

- Add `mute --check-audio` for MP4 and M4A exports. The staged audio must
  finish its offline mix and channel checks with no measured flyovers. A
  residual observation reports its output view and recording times.
- Expose `audit_limited` in audio audit JSON so callers can distinguish a
  completed measurement from one constrained by work budgets or scan errors.

### Recover healthy audio beside damaged track metadata

- Use recovery-specific whole-file discovery for `locate --auto-audio`, allowing errors
  from ancillary tracks and unknown channel counts to remain individual source failures.
  Each accepted source must still complete decoding and measurement. Publication audits
  retain their strict inventory, layout and decode checks.
- Retain validated channel layouts observed before a downmix fails, so a later healthy
  channel can still be tried. Partial failed decoding cannot shrink the known channel
  count, and invalid PCM or decoder status still fails its trial.
- Add a real FFmpeg regression for damaged codec declarations on the first or later
  track, plus controls for unknown metadata, failed PCM/status and missing/invalid layouts.
  Use NUT for the two per-track-clock fixtures because the tested FFmpeg muxers omit
  those stream creation tags from Matroska and MOV.
- The final production core library builds. Focused native harnesses compile the actual
  decoder and source-selection modules, verbatim measurement/rendering functions, and
  the Locate argument definitions. Three new decoder tests, the existing streamed-FFmpeg
  control, the new CLI conflict test and five source-recovery tests pass with FFmpeg 7.1.5.
  These are source-level checks, not a completed root/workspace test run.
- At this stage, the original short fast/weak pair lost one measured pass after a five-second
  zero prefix despite exact PCM and recording time. The detector and disconnected-support
  causes are isolated and repaired in the digital-silence follow-up above, using the unchanged
  compact waveform. The separate delayed-source positive test retains two clear interior
  ordinary-speed passes and the same strict source, sample, clock and two-aircraft assertions.
  That revised fixture subsequently passed natively with FFmpeg 7.1.5.
- Existing channel-control reruns, Clippy, workspace tests, the release CLI selftest and
  field replays remain incomplete. The repository-wide formatting check reports differences
  in 21 files; no broad formatting cleanup was mixed into the feature.

### Keep measured harmonic tails inside automatic audio edits

- The audit and `mute --silence-detected` include the observed span of every
  eligible fit. A grouped harmonic can extend a cut even when it contributes
  no additional independent aircraft. Per-view JSON identifies these traces
  in `additional_measured_spans`.

### Recover aircraft from another recorded audio track

- Add opt-in `locate --auto-audio`: assess each audio track's mix and, when needed,
  individual channels in container order. Keep the first source with two independent
  measured aircraft, or the earliest source with the best count when none reaches two.
- Keep the selected source's recording clock, metadata and measurements together through
  both searches, metadata retries and decoy clocks. Never combine observations across
  sources. Record attempted sources and failed trials in `extra.audio_source_selection`.
- Preserve explicit source selection and existing `--auto-channel` behavior. Add synthetic
  multitrack regressions for delayed canceled aircraft, usable first tracks, duplicate
  passes, an invalid PCM source and a healthy channel beside a corrupt channel. Native CLI
  and FFmpeg validation results are recorded in the recovery follow-up; field
  validation remains unrun.
  Recovery-specific discovery also permits healthy tracks beside damaged ancillary metadata.

### Strip embedded captions and other SEI from H.264 and HEVC video exports

- `mute --strip-video-sei` removes SEI during MP4 packet copy, then checks the
  staged pictures and decoder configuration. Unsupported video and retained SEI
  stop publication. The option can also remove HDR and timing metadata.

### Retain a clock-consistent alternative for a pruned confirmer

- After ordinary clock pruning, retry a removed confirmer only when two distinct matched
  events still support the candidate. Select the best qualifying alternative with the
  existing independent-clock, geometry, coverage and trace gates.
- Keep the retained position, shared clock and locating matches fixed. Preserve successful
  original assignments, same-pass exclusions and confirmation-budget scope; do not
  revive a candidate reduced to one event.
- Add three physical/control regressions covering competing flights, local and Unix
  timestamps, unchanged successful paths and rejected alternatives. All three new native
  tests and eight existing confirmer controls pass. Release selftest and field validation
  remain unrun.

### Skip Doppler prediction solves outside certified arrival-time support

- Enclose interpolated flight positions and bound their maximum travel time using
  the same calm/windy wavefront arithmetic with outward rounding. Skip grid solves
  before the first possible arrival and beyond that upper bound, including the
  existing emission-residual allowance; keep the full solver when uncertifiable.
- Preserve original grid nodes, missing samples, interpolation, scoring, candidate
  limits and confidence thresholds. Avoid the upper-bound traversal when the grid
  already ends within the flight's emission interval.
- Add bound regressions and exact comparisons against the previous unscreened loop
  across calm/windy media, Unix epochs, bowed tracks, gaps and invalid media.
  Native tests, release selftest, field replays and timing remain unrun because
  RCH is unavailable and the execution host disconnected.

### Import downloaded ADS-B archives into the offline search cache

- Add repeatable `fetch --archive PATH` for whole tar archives, split-part families
  and directories, with `--offline` support and the ordinary date/region/jet policy.
  Stream parts without extracting or concatenating them; validate canonical names,
  sizes, complete tar termination and the embedded release/day/feed provenance.
- Preserve completed raw feeds and build the normal padded UTC day stores, including
  main/MLAT reconciliation and later offline reuse without release metadata. Reuse
  complete cache hits and retain missing-day errors and missing-feed warnings.
- Add regressions for split/full ingestion, provenance and incomplete input,
  ordinary offline cache reuse, wider time requests, MLAT upgrades and separate jet
  catalogues. Native workspace tests, Clippy and release selftest remain unrun:
  the execution host has restarted repeatedly and RCH is unavailable.

### Recover measured weather across complementary missing cell-hours

- When no Open-Meteo pressure-level grid cell covers the full request, combine valid
  observations into hourly spatial slices and interpolate sound slowness and wind
  between adjacent supported hours. Keep complete-column paths unchanged.
- Require every requested hourly bracket, retain observed-wind validation and report
  missing coverage. Reuse the existing offline cache and prefer complete cells when
  refreshing; do not advertise sampled atmospheric bounds as certified limits.
- Add regressions for independent spatial/time arithmetic, missing edge/interior
  hours, incompatible phases, fallback selection and offline cache reuse. Pinned
  formatting and source review passed; native tests and real-recording replays remain
  unrun because of the execution-host and dependency limitations.

### Recover aircraft canceled by an audio track's mono mix

- Add opt-in `locate --auto-channel`, scoped to the selected audio stream. Keep an
  already usable downmix; otherwise select one original channel using independent
  acoustic measurements before searching flights. Reuse that source for the curve
  match, metadata retries and decoy clocks, with the existing evidence gates and caps.
- Report source trials and failures, preserve the recording clock, and never combine
  duplicate observations from different channels into extra aircraft.
- Add CLI coverage and synthetic float-PCM media regressions for two canceled aircraft,
  one duplicated aircraft and an already usable downmix. Native tests, release selftest
  and reference/field replays remain unrun while the build environment is unavailable.

### Recover supported flight segments beside discarded speed reports

- Decide missing-speed eligibility from all retained preferred track samples, so a speed
  attached to a rejected GNSS position cannot suppress independently supported approach
  and departure segments. Retained speed reports, including zero and invalid non-NaN
  values, preserve the original guard; interpolation and reachability checks are unchanged.
- Add synthetic regression cases at 215, 245 and 270 m/s, two epochs, and one or many
  rejected reports. Check unchanged models, analytic Doppler on restored segments and
  retained-report controls, including a later two-knot model and unmatched source samples.
  Both new native regressions and both existing `corrected_fast_*` controls pass;
  the release selftest and field replays remain unrun.

### Skip unsupported calibration clocks without changing their evidence

- Avoid full trace fitting when the finite prediction envelope cannot cover the existing
  five-point/60% minimum. Keep every original quarter-second clock, sampled hypothesis,
  admissible score and confidence threshold; interior gaps still receive exact scoring.
- Add boundary/fallback checks and a physical old-loop comparison for complete, partial
  and gapped tracks. Independent floating-point arithmetic found no lost eligible clocks.
  All three native regressions pass; the partial-track fixture reduces full trace evaluations
  from 17,304 to 2,018 with identical eligible scores. End-to-end timing, release selftest
  and field replays remain unrun.

### Mute measured passes directly on a retained audio track

- `fdop mute --silence-detected PADDING_SECONDS` audits the selected track's mix
  and channels offline, combines the padded measurements, and exports a verified MP4
  or M4A. An empty or incomplete measurement stops the export. No intermediate
  event files are needed. A measured trace may cover only part of the audible pass.
- Padding can cover the actual final native sample when the 4 kHz audit duration
  falls between samples. Manually specified end times keep their strict bounds.

### Verify redactions at their playback times in the finished export

- The silence check decodes the staged file on its own container clock. A late audio
  start or a gap can shift the samples a viewer hears relative to their position in
  a raw PCM stream. An interval extending past the audio still fails verification.

### Review measured flyover intervals across every channel of one track

- `detect --all-audio` now reports merged, unpadded intervals for each audio track in
  text and in the JSON `tracks[].measured_ranges` field. Per-view event IDs and
  measurements remain available to inspect the evidence behind each interval.

### Keep validated weather after a cache publication failure

- Use a validated live weather response even when its atomic cache write fails. Preserve
  validated pressure-level and surface weather, radiosonde station discovery and individual
  soundings, and carry the persistence warning through provisional and final profiles.
- Add loopback regressions for valid and invalid responses, unwritable cache paths, unchanged
  existing bytes, uncached offline requests and atmospheric values across times and heights.
  Cache publication failures do not relax validation or create an offline cache.

### Retain flight pairs when quick samples miss a dense observed ridge

- When every quick clock is unscorable, check the distinct physical CPA-implied clocks against
  the full retained traces. Require the existing fine trace and 60% coverage gates; preserve
  every scorable quick result and bound pair recovery to at most three full-trace evaluations.
- Add synthetic trajectory regressions at local and Unix epochs where the full trace retains
  81 supported central observations but the quick sample retains only four. Check recovery
  through exact scoring and a two-aircraft fine candidate, insufficient-coverage refusal and
  unchanged successful scans. Reference, wrong-date and field-recording replays remain unrun.

### Audit channels that appear during a recording

- `fdop detect --all-audio` now uses decoded channel counts as well as the stream inventory. It audits individual channels that appear only after a format change, including when opposite-polarity sound cancels in the mono mix. Each channel's timeline stays aligned with the original recording.

### Redact the audio track selected in a recording audit

- `fdop mute --audio-stream N --silence-range` retains the selected original track in either an MP4 or an audio-only M4A. It uses the same zero-based stream numbering and recording clock as `fdop detect`, including for an audio track introduced late in the recording.

### Keep previous recording audits intact

- Single-source `fdop detect` now reserves a fresh output directory just as `--all-audio` does. Repeated default runs get separate directories, and an occupied explicit destination is refused before any output is written.

### Check each ADS-B archive part before caching a day

- Streamed ingestion now compares each part's delivered bytes with the size published in the release listing. A partial response or an oversized part invalidates the download even if the combined stream contains a complete tar. A retry can build the cache from the corrected source.

### Redact selected passages in audio-only recordings

- `fdop mute --silence-range` accepts an `.m4a` destination for voice memos, field recordings, or the audio from a video. The export contains one ALAC track. Verification checks its stream layout, channels, sample rate and digital silence before publishing the file.

### Keep original audio outside selected mute intervals

- Add repeatable `fdop mute --silence-range START..END` in recording seconds. Mute every channel of the first original audio track, remove alternate tracks and retain the copied primary video. The verification pass decodes the staged ALAC audio and checks the chosen intervals before publishing.
- Add regressions for overlapping cuts, sample boundaries, delayed primary audio, packet gaps, opposite-polarity stereo, alternate tracks and refusal when an interval exceeds the audio duration.

### Compare shifted-clock evidence at equal refinement

- Compare the primary and each nonempty decoy at the same scoring stage. The smallest pairwise lead decides the gate. `margin.top_score_before_refinement` records the winner's fine-grid evidence when it was refined.
- `shifted_clocks_compete_at_their_shared_score_basis` covers mixed stages, equally refined winners and a winner without a rival. Independent arithmetic puts the mixed-stage example at a one-nat lead. Field grades on this change remain unmeasured.

### Recover ADS-B feeds after incomplete release uploads

- Release discovery distinguishes missing tags from published tags with unusable archives. It can use a complete later suffix without recording a broken upload as proof that the feed was absent.
- Online discovery rechecks an older release listing when a missing feed matters to the request. The cache still supports offline reads and earlier readers. Regression cases cover a missing middle part, a repaired release under the next tag and an old negative lookup.

### Show measured flyover times in a recording audit

- Single-source and whole-file JSON audits now include `measured_pass_spans` alongside independent event IDs. Whole-file text output lists the recording-time span under the corresponding track and channel. The endpoints come from the measured trace for that pass.
- Extend the synthetic multi-track command regression to cover spans on individual channels and an empty list for the cancelling downmix.

### Retain fast curve matches supported by the observer's weather

- Apply the curve bank's upper speed allowance after atmospheric conversion for ground
  tracks the old upper gate rejected. Coarse voting and exact rescoring can now retain a
  fast pass whose equivalent still-air curve is inside the existing template allowance.
  Keep the physical minimum speed, range gate, bounded CPA retry and evidence thresholds.
- Add coarse controls for warm calm air, tailwind, unsupported or invalid media, range and
  original accepted passes, plus a synthetic PCM regression through votes and exact scoring.
  A 290 m/s track with a 50 m/s tailwind at 343 m/s sound speed maps to 263.158 m/s, within
  the unchanged 287.098 m/s bank allowance.
- Independent source review and Doppler-asymptote arithmetic confirm the admission defect.
  Native regressions, full workspace checks, release selftest and reference/field replays
  remain unrun because the execution host is unavailable. No field-accuracy claim is made.

### Preserve Census containment across online and offline replays

- Cache a usable Census result under the exact reverse-geocoding query, including its six-decimal coordinates, endpoint, benchmark and vintage. Use the saved reply on subsequent online or offline runs and record its reuse in the report. The ZIP and jurisdiction keep their Census containment provenance.
- Write completed entries atomically, verify the full query on read and retain the Gazetteer fallback for a miss or an unusable response. Add loopback regressions for replay, corrupt entries, mismatched queries and failed lookups.

### Enforce offline media input in the probe and decoder

- `fdop locate --offline` restricts both FFprobe passes and the FFmpeg decode to local file, crypto and embedded-data protocols. Local playlists can use local segments. Remote media dependencies are disallowed.
- Add `fdop detect --offline` for single-source and whole-file audits. Cover the protocol arguments for both tools and exercise local-only decoding in the multi-track integration fixtures.

### Share media discovery across every audio audit view

- `fdop detect --all-audio` now performs one complete FFprobe pass per file and one ordinary probe on the first decode. Each track and channel still gets its own decode and measurements. A video with no audio needs only the complete inventory.
- Single-source detection also reuses the complete probe for decoding. Extend the real-media regressions to compare PCM for different tracks on a shared probe and to seek in a late transport-stream track on the same probe.

### Export video with a separate narration or music track

- Add `fdop mute VIDEO --soundtrack FILE --out share.mp4`. Copy the first non-cover video, drop all original audio and use only the first audio track from the separate local file. Short replacement audio is padded and long audio is trimmed to the video.
- Check the staged MP4 for the requested video/audio layout, zero chapters and recognized location tags before publishing. Existing destinations are protected by a no-clobber install.

### Compare trace evidence against all completed decoy searches

- Include a completed control with no candidate at zero nats when other controls return negative scores. The existing three-nat lead now compares against the strongest of all completed controls.
- Skip and report nonfinite control scores, try another covered control if available, and decline a decoy grade for nonfinite primary evidence.

### Require measured evidence for an independent recording clock

- A trace match now needs a finite independent clock fit over at least 60% of the measured trace to pass the clock-lock check. Missing coverage and unusable fits report an unavailable clock. A measured zero-second offset still passes.
- Add regression cases for a true zero, shifted clocks, sparse traces and a third match whose independent clock is unavailable.

### Preserve the audio clock across source format changes

- Normalize sample-rate and channel-layout changes in a separate linked filtergraph so
  timestamp repair keeps its state. A source format change no longer inserts elapsed
  recording time as silence again. Preserve true gaps, overlap trimming, channel selection,
  seek offsets and compressed decoder priming.
- Require FFmpeg 7.1 or newer and report an upgrade hint when linked filtergraphs are
  unsupported. No Rust dependencies or toolchain pins changed.
- Add real-media synthetic regressions for rate/layout changes with continuous timestamps,
  40 ms gaps and overlaps, a nonzero epoch, downmix and selected channels: 12 whole decodes
  and 12 seeks. The preceding decoder fails, returning 7.67675 seconds for a 5.022367-second
  source span. Updated whole decodes stay within two output samples of the source clock.
- Exact production audio/time modules pass 18 ordinary and all 10 opt-in FFmpeg tests
  natively on the pinned compiler. Changed-line formatting and whitespace checks pass.
  Full workspace tests, Clippy, release selftest and reference/field replays remain unrun;
  no field-accuracy or performance improvement is claimed.

### Keep recovered clocks through weighted refinement

- Retry the existing scan-cell neighborhood of a physical timing seed whose weighted
  trace loss is positive infinity, after the original scan and finite-seed recoveries
  fail to improve. A nearby supported clock can now survive the fine-to-refinement
  handoff. Existing finite-seed improvements, weights, bounds and gates retain priority.
- Add focused clock-profile regressions for relative and Unix time, finite and unsupported
  coarse scans, invalid objectives, bounded work and final callback state. Add a synthetic
  two-flight handoff regression with complete observed ridges and shorter archive coverage.
  Its deliberately broad clock interval exercises the public search API; it does not
  establish recovery for an ordinary fitted recording or a field case.
- The exact four production clock helpers and 17 focused tests pass natively on the
  pinned compiler. The preceding helpers fail the new recovery test and the expanded
  unsupported-objective control. Independent review and changed-line formatting/whitespace
  checks pass. Physical integration, full workspace, release selftest and reference/field
  replays remain unrun; no field-accuracy improvement is claimed.

### Flag possible camera telemetry in silent recordings

- Whole-file audits now list data streams with the `gpmd` or `camm` format in `possible_location_telemetry`, separately from recognized location tags. The audit reads the stream index and format without inspecting sample payloads.
- Before publishing a muted MP4, verify there is exactly one non-cover video stream, no other streams, zero chapters and no recognized location tags.
- Synthetic MP4s carrying each stream identifier triggered the warning, while a timecode track did not. The silent exports passed the stricter inventory check.

### Qualify the radius shown with a location

- Add `answer.radius_status` to distinguish a sampled estimate, a lower bound at the search boundary, an unresolved width, a nominal fallback and an unavailable radius. Older answer objects without the field read as unspecified.
- Show the qualifier beside the number in the CLI, Markdown and HTML reports and map legends. The run history retains its existing schema and refers to the original report for the radius basis.
- The new report and assessment tests exercise clipped and unsampled contours, the 300 m fallback, and legacy answer objects.

### Report missing rival comparisons when flight hypotheses exceed memory

- Record a comparison cut when a memory limit drops the hypotheses for an event
  that could have seeded a pair. The trace margin then stays provisional, even
  when a second reading supports the same candidate. A cut decoy run cannot
  count as a complete negative control.
- Keep intentional driver limits and genuinely empty hypothesis sets distinct from
  budget cuts. A no-location result identifies an incomplete comparison in its verdict.
- The archived three-day reference run demoted two events. Applying this rule to
  that record would change its grade from high to low. A contemporary replay is
  still needed to measure the result on current code.

### Export a verified silent copy of a video

- Add `fdop mute <media> --out <new.mp4>`. The command copies the first non-cover-art
  video stream, drops the soundtrack and secondary streams, and disables chapter and
  metadata copying. It checks the staged MP4 for audio and recognized location tags
  before publishing it at an unused destination.
- A synthetic multi-track export passed the FFmpeg integration test, including identical
  decoded primary-video hashes. Audio-only input and occupied destinations were refused.
  Visual information and metadata embedded inside the video bitstream still require review.

### Detect location metadata retained in silent exports

- Inspect FFprobe's chapter and program tags alongside the existing container and stream tags.
  A recording-place field or a single GPS latitude or longitude field now triggers the
  publication warning. The audit reports presence and omits the private tag value.
- A native regression reproduced the missed warning on a synthetic silent Matroska video
  with a chapter GPS tag. A second regression checked all four metadata scopes and blank
  values. Both passed on the pinned nightly with the production audio module.

### Recover the requested archive day from misplaced release listings

- Validate cached full and main release listings against the requested UTC day, archive
  repository year and feed. Treat mismatches as cache misses before selecting an archive
  or certifying availability, so wrong-day data cannot create a false-empty catalogue.
- Preserve invalid listing files until successful discovery replaces them. Offline requests
  can still use a valid separate main listing or rebuild from completed raw feeds.
- Add day/year/feed and mixed-list regressions, plus synthetic tar-to-checkpoint-to-store
  recovery that compares rebuilt flight observations with fresh ingestion and subsequent
  processed-cache reuse.
- Source review, pinned formatting of changed spans and whitespace checks completed. The
  native data test build was killed in the unchanged `proc-macro2` dependency before project
  compilation; workspace tests, Clippy, release selftest and reference/field replays did not run.

### Enforce the quick-check budget within a single flight pair

- Stop primary joined-seed scoring at the remaining global allowance instead of finishing
  an arbitrarily large event pair first. Retain the original deterministic candidate prefix,
  including rejected comparisons, and run alternative recovery only after complete primary joins.
- Record any partially checked pair in the funnel and warnings, including the final pair, so
  an incomplete comparison fails the margin gate. Exact exhaustion without another distinct
  seed remains complete. Batch preparation and hash-index memory are not bounded by this limit.
- Add ordered-prefix/worker-count regressions at zero, batch boundaries and exact exhaustion;
  strengthen integration assertions for rejected seeds, later pairs and partial final pairs.
- Independent source review and added-line whitespace checks completed. Native tests, formatting,
  Clippy, release selftest and reference/field replays could not run after the build-host outage.
  No end-to-end timing or field-accuracy improvement is claimed.

### Recover flight data when nonempty traces lack their timestamp

- Treat absent or malformed timestamps on nonempty ADS-B traces as parse failures instead
  of silently placing their observations at Unix epoch zero. An entirely untimed feed now
  reaches the existing staging recovery; mixed feeds retain their usable aircraft and report
  skipped members. Explicit empty traces and finite zero or fractional epochs remain valid.
- Add parser regressions and extend the synthetic archive recovery case through staging,
  preserved MLAT, offline reuse and a later healthy prod upgrade. Previously cached false-empty
  catalogues without parse-error provenance cannot be identified by this change.
- Source review completed. The native regression run was blocked before test execution by
  build-host storage pressure and disconnection. Formatting, Clippy, workspace tests, release
  selftest and reference/field replays remain unverified for this change.

### Preserve short audio gaps and overlapping packet timing

- Set timestamp correction from the selected stream's time base and input/output sample
  periods, rounded upward to FFmpeg's float precision. Short missing packets no longer
  collapse elapsed time; overlapping packets are trimmed without stretching the tone.
  Invalid or coarse timing metadata retains the existing decoder tolerance.
- Add timing-precision and real-media regressions; expand continuous compressed-audio
  controls to 44.1/48 kHz input and the production 4 kHz output.
- Direct FFmpeg checks pass for 2–90 ms gaps, a nonzero epoch, all 14 seek/gap-only slices,
  a 40 ms overlap and eight byte-identical compressed/rate controls. Whitespace checks
  pass; pinned formatting, native Rust, full workspace, release selftest and
  reference/field validation remain incomplete
  after repeated build-host disconnections.

### Recover shared clocks beside unsupported CPA timing seeds

- When every existing clock recovery fails, search the original scan-cell neighborhood
  of a finite physical timing seed whose joint trace loss is positive infinity.
  Preserve earlier accepted clocks, finite-loss recovery priority and all acceptance gates.
- Add direct-profile regressions for supported neighboring clocks, earlier-path preservation,
  invalid objectives and bounded failed retries with restored trace state.
- All 16 selected native clock-profiler tests pass on the pinned nightly; the new recovery
  regression fails against the preceding profiler. Changed-line formatting and whitespace
  checks pass. This is component evidence only; full search/workspace tests, release selftest and reference/field replays
  remain incomplete after the execution host filled and disconnected.

### Rebuild wider searches from completed regional raw checkpoints

- Combine at least two compatible completed regional views when no existing exact
  or single covering checkpoint can satisfy the request. Prove full coverage from
  the embedded rectangle union, preserving release/time/context/policy checks and
  existing cache priority. Even a one-ULP uncovered strip remains a miss.
- Retain raw observations through ordinary flight-boundary, duplicate and altitude
  reconciliation. Remove known jets from certified expanded views when appropriate
  and count same-release archive parse diagnostics once.
- All 76 native raw-cache, ingestion and build tests pass, including a real synthetic
  tar/checkpoint/rebuild regression that recovers the same 15-point calibrated flight
  as full-region ingestion. Existing rounded-filename identity assertions remain
  intact. Changed-line formatting and whitespace checks pass; full workspace,
  HTTP/fetch, CLI selftest and reference/field validation remain incomplete.

### Retain the earlier flight positions required by long received traces

- Expand the archive's source-time window when the measured trace's propagation envelope extends
  before the existing 1200 s padding. The bound includes admitted subsonic wind and retains track
  interpolation context. Initial loads, late-weather reloads and metadata-clock fallback use it.
  Weather retrieval expands with the required source times.
- Add a synthetic cached-day regression that demonstrates loss under the old crop, requires the
  additional UTC day and retains the earlier source sample. Extend unreadable-archive recovery
  coverage through staging fallback, preserved MLAT, offline reuse and a later prod upgrade.
- Two native component tests pass on the pinned toolchain: 900 production propagation cases and
  actual TrackStore save/load/consuming-crop recovery. All 39 fdop-types tests also pass. The full
  cache-flow regressions, workspace build and field replays remain unexecuted after dependency
  compilation was killed and the host disconnected.

### Discover late audio tracks and preserve their recording clocks

- Permit complete stream discovery for containers that introduce audio after the initial probe window.
  Discard probe packets and rewind before decoding when a selected track needs this longer scan.
  Ordinary compressed decoding preserves its original samples and decoder priming.
- Normalize selected audio against the container timestamp instead of FFmpeg's selected-stream start.
  A late audio track retains its delay relative to video, including when seeking into the recording.
- All 22 exact-source native audio/time tests passed on the pinned Rust toolchain, including the new
  real FFmpeg transport-stream regression with audio only in its middle, selected channels, exact PCM
  slices, MP3/AAC sample comparisons and timestamp gaps. This component run does not establish
  full-CLI or field accuracy.

### Recover valid aircraft pairs between narrow clock samples

- After a failed shared-clock scan, permit the existing physical closest-approach
  seeds in narrow positive-width windows too. Partly covered aircraft can have a
  valid common clock between nominal 0.25 s samples. Preserve every original
  success, the zero-width failure path, all acceptance gates and the unconstrained
  contour's behavior.
- Add a physical two-flight regression in relative and Unix time and extend the
  bounded-retry, duplicate/nonfinite-seed and callback-state controls. All 20 tests
  in the pinned native clock/point-evaluation component pass with genuine
  dependencies. Changed-line formatting and whitespace checks pass; full
  workspace, CLI selftest and reference/field validation remain incomplete.

### Recover fast ridges that leave neighboring seed bands

- After the existing seed scan and observed-motion recovery fail, retry neighboring
  profiles along the scan's two endpoint directions. Keep the original frequency
  bands, peak gates, full integration and independent endpoint checks, and preserve
  every earlier successful direction.
- Add a physical fast-pass regression within the ordinary survey band and mirrored
  burst/reset controls. The recovery supplies observed points to the existing
  free-reseed fit; it does not itself establish a measured aircraft or a location.
- All 19 production trace tests pass in the pinned native component with exact
  spectrogram sampling and genuine dependencies. Changed-line formatting and
  whitespace checks pass; full workspace, CLI selftest and reference/field
  validation remain incomplete.

### Recover from unreadable ADS-B trace archives

- Reject feeds whose trace members all failed to parse, including files missing the trace array. Reuse other available feeds and covering catalogues through the existing recovery path. Report the count of skipped members when a partially readable archive still supplies a usable day.
- Check saved parse counts before reusing a raw checkpoint or a processed day. Empty archives and valid traces outside the requested coverage remain usable.

### Count complete comparisons in the decoy-clock gate

- Controls that lose part of their start window to archive publication or hit a recorded trace-search comparison cut are skipped. The gate reports the skipped shifts and tries the remaining eligible clocks. A completed search without a candidate still counts. Explicit and metadata clocks use the width actually searched, including fractional-second starts. The four-control requirement and 3-nat lead are unchanged.
- Added regression cases for replacement shifts, empty controls, truncated searches with and without a candidate, and failure when too few comparisons finish. Field effects have not been measured.

### Crop merged flight archives without duplicating intact tracks

- The ADS-B fetch path now consumes the merged track store when selecting the final region and time window. Wholly retained flight legs transfer their point buffers to the result, and rejected legs release their memory during the crop. Borrowed track stores and disjoint flight fragments retain the existing interpolation and clipping rules.

- Whole-file publication audits now check recognized location metadata on video-only files. Removed audio produces an empty source list and a file-level tag result. Failed or incomplete probing returns an error.

### Avoid detector scoring where temporal coverage cannot qualify

- Compute conservative time-only coverage bounds once per template and intersect
  each scoring window with them. Skip unused evidence sums for edge-coverage guards.
  Preserve actual counts, floating-point sample order, residual-mask handling,
  earliest-template ties, thresholds and detection budgets.
- Extend the existing scalar-oracle tests for short/long clips, full row coverage
  and overlapping/clamped windows. Both pass in the exact-source native component
  runner with real Rayon, including the existing one-/three-thread checks; all
  eight native old/new kernel comparisons retain bitwise scores and template indices.
- A single-thread synthetic kernel benchmark on a shared Intel Xeon Platinum 8573C,
  median of three alternating runs, measured the 3,600-frame primary bank at
  6.168426 s before and 4.539564 s after (1.359x). The 120-/300-frame primary and
  four edge-bank cases also improved. This is not an end-to-end or field result.
  Changed lines pass pinned formatting and whitespace checks; full core/workspace
  tests, release selftest and reference/field replays remain unverified.

### Recover staging during a prod release lookup outage

- Permit a validated staging release when prod metadata cannot be retrieved, after
  compatible processed and completed raw main-feed data have had their existing priority.
  Preserve the original error and actual feed provenance. Cache the alternative separately
  so an outage never certifies prod absence or prevents a later preferred-feed upgrade.
- Preserve local MLAT recovery when both metadata lookups fail, including joining a
  completed optional checkpoint with a newly ingested staging archive. Failed staging
  streams retain both the archive error and the original prod lookup cause.
- Add discovery/cache and real synthetic archive regressions for invalid alternatives,
  interrupted ingestion, retry, offline reuse and later prod upgrades. Extend local-cache
  and fresh-main MLAT coverage for simultaneous outages and both aircraft policies.
  Source review, pinned changed-line formatting and whitespace checks pass. The native
  test build was killed by SIGKILL in unchanged `zerocopy` before reaching this crate;
  native tests, Clippy, release selftest and reference/field validation remain unverified.

### Audit every audio source in a recording

- `fdop detect --all-audio` now measures all audio tracks, including both the downmix and individual channels of multichannel tracks. Each source has separate events and artifacts. Text and JSON report per-source counts after all measurements complete. The single-source CLI and JSON fields retain their existing meanings.

### Retain resolved turning tracks when speed telemetry disappears

- Add a final local recovery for coherent turning arcs with missing groundspeeds,
  including wholly position-only fast turns. Three fresh positions predict a fourth;
  available speed and heading reports and the existing motion/gap limits still apply.
- Require the existing 25 m/s consistency allowance at endpoint secants as well as
  central derivatives. Preserve earlier winning reports and supported separate parts,
  and retain the original interpolation and reported-velocity accounting.
- Add three synthetic regressions covering mixed telemetry, time reversal, clock
  epochs, sampling density, Doppler support and invalid/under-resolved turns.
  All three pass in the native exact-module track/physics runner with genuine
  dependencies: 95 tests passed, none failed, one existing timing benchmark ignored.
  Only the existing search integration test is excluded from that external runner.
  Changed-line formatting and whitespace checks pass. The full core build was
  killed twice by SIGKILL in unchanged `fsci-stats`; full core/workspace tests,
  Clippy, release selftest and reference/field checks remain unverified. These
  synthetic component results establish no real-recording accuracy improvement.

### Keep each location answer with the artifacts from its own run

- Claim a new or empty run directory exclusively. Concurrent default runs choose
  distinct directories. The error ledger links a partial run only after that attempt
  has claimed its directory.
- Treat Markdown, candidate CSV and HTML output failures as run errors. Publish
  `result.json` by rename after all three writes succeed. Print the map path when
  the report records a successfully generated map.
- Added regression cases for concurrent claims, preservation of a previous answer,
  mandatory report write failures and successful publication.

### Warn about place names as well as coordinates in recording metadata

- `detect` and `locate` recognize nonblank location tags on the container and every
  stream, including localized MOV tags and QuickTime place names. A text tag can no
  longer hide a later ISO 6709 coordinate. The `detect --json` audit sets
  `location_tag_detected` for either kind and omits the values from its output.

### Retain weather-expanded physical flight positions before search

- Select each attempt's atmosphere before choosing its ADS-B footprint. Expand fitted
  CPA and received-trace support by the provider's certified upper sound speed divided
  by the event's fit sound speed; preserve the previous footprint in cold or unknown
  weather and warn when no certified bound is available. Terrain follows physical CPA
  support, and the separate curve catalogue receives the same expanded box.
- Poll unfinished weather once after archive loading. Adopt a late profile with the
  existing catalogue when it covers the new footprint, otherwise after a successful
  expanded fetch. Failed expansion keeps the earlier usable atmosphere and catalogue
  with a warning. Metadata retries recalculate coverage from their own weather.
- Add physical wavefront, actual store-crop, cold/unknown compatibility and late-weather
  regressions. Independent Python calculations checked the geometry, including source
  positions lost by the old footprint. Source review and whitespace checks passed;
  native Rust checks, the release selftest and reference/field replays could not run
  because this environment has no Rust toolchain, RCH or dsr. The enclosure covers the
  existing homogeneous constant-velocity model, not arbitrary curved tracks or global
  geodesic coverage. No field-accuracy or runtime improvement is claimed.

### Recording audits, long recordings, cache integrity and private report viewing

- [Structured audits](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/7398306c8f7f807569a12d16c6134d2662fed18f) add `fdop detect --json` and identify the independent aircraft passes on the selected audio. The audit retains individual fits, selection, duration and warnings, including the presence of a recognized location tag.
- [Audio decoding](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/e3d20dbf102a20728acbc0c52de1520d3db96200) rejects decoder-reported corruption and nonfinite samples. In a synthetic WAV check, removing 200 whole samples let FFmpeg emit a 15,800-sample prefix with success under its previous settings. The strict decoder option reported the corrupt packet and failed.
- [Survey normalization](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/0dfe8a5f092531beb96c99ca6865110bbaa93127) updates the frequency median incrementally and shares scratch storage between the ordinary and contrast paths. [Curve-image construction](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/fbc201a654ddbb75ceb4e59f4a55b11999b6e4fb) reuses the original row buffer for the final harmonic image and computes each visible harmonic weight norm once per frequency row. The isolated median regression passed on the pinned compiler.
- The [day-store reader and writer](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/676f8adf05b3f5e487b10d791ce37091d5d91a72) handle at most 4,096 packed points per batch. The reader parses the declared metadata span and grows a leg from completed reads. The `FDOPTRK1` format is compatible with existing caches.
- Opening a generated HTML report displays local content. The interactive map contacts its providers only after activation and runs in a sandboxed frame. HTML and Markdown refusals show the reason without coordinates, radius or map links. The location-tag warning in a locate report omits the input tag's coordinates.
- Regressions cover noise and a recovered pass in the JSON audit, corrupt audio, truncated store records, the visible-harmonic sum and refusal rendering. Workspace tests, the release selftest and field replays were unavailable after the build host disconnected.

### Join cached MLAT with a freshly ingested main archive

- When optional MLAT metadata is unavailable and no local main feed can complete the day,
  let a verified completed MLAT checkpoint join the newly ingested main feed before the
  ordinary joint altitude/type reconciliation. Only the advertised main archive is downloaded.
- Publish the actual combined feedset and provenance. Defer the missing-MLAT warning until
  assembly; missing, corrupt or incompatible optional data retains the main-only fallback.
  Existing main-feed failures and final cache-publication errors retain their behavior.
- Add two regressions for prod/staging and ordinary/jet-inclusive requests, exact fresh-joint
  equivalence, one authorized main download, checkpoint preservation and offline reuse,
  plus missing/corrupt/no-outage controls. Independent source reviews found no blocker.
  Native formatting, Clippy, tests, release selftest and reference/field replays remain
  unrun because no build computer is attached; no native or field pass is claimed.

### Recover cached MLAT aircraft when its release lookup is unavailable

- Treat an optional MLAT metadata outage as an opportunity for verified local recovery.
  A main-only processed fallback can now be rebuilt from completed main and MLAT raw feeds,
  and a complete staging-plus-MLAT catalogue remains usable when staging is the selected main.
- Keep the successful live main identity authoritative. Cached staging cannot displace
  advertised prod; if local reconstruction cannot supply a day, the existing live main
  ingestion path remains available. Preserve the lookup error and report actual missing feeds.
- Add two source-reviewed regressions covering prod/staging, ordinary/jet-inclusive policy,
  exact joint-build equivalence, durable offline reuse, preserved source caches and fresh-main
  fallback. An eight-case control-flow model passes; native Rust tests, formatting, Clippy,
  release selftest and reference/field runs were unavailable because no build computer was
  attached. No native test pass, field-accuracy change or timing improvement is claimed.

### Recover steep ridge seeds from observed spectral motion

- When the original ±25 Hz/s seed scan has no qualified direction, let qualified
  neighboring spectral peaks propose a steeper direction. Preserve every qualified
  original winner and retain its fallback when recovery fails. The selected direction
  must pass the existing full integration, in-band, SNR, robust-z and valley gates,
  with observed support at the integration window's endpoints. Repeating short
  descents cannot supply the new direction in the reset-control fixture.
- The independent 700 Hz, 200 m/s, 3,500 m spectral regression previously returned
  zero points from its −43.497433 Hz/s seed. It now traces 1,201 points across 120 s
  with 0.293742 Hz RMS error, below its 0.5 Hz spectral bin. This enables the existing
  free-reseeding path to follow that ridge without changing detector banks or grades.
- All 17 native trace tests pass with genuine serde and exact production sampling
  code through RCH and the pinned compiler. Controls include old direction priority,
  stationary tones, jumps, resets, short/isolated bursts, empty input and seed bounds.
  Changed-line formatting and whitespace checks pass. PCM/FFT extraction, fitting,
  full workspace/CLI selftest and reference/field gates remain unverified; no broader
  false-positive, field-accuracy or timing improvement is claimed.

### Reuse cached fine terrain when the coarse search lacks its tile

- Let a missing requested tile with no usable cached parent use the queried position's
  cached finer tiles through z13, finest first. Existing requested and parent results
  retain precedence. Each child supplies only its own footprint; another child of the
  same absent parent cannot inherit its elevations. Recovery performs no extra downloads.
- Keep separate counts and pipeline warnings for parent resolution loss, distinct finer
  tiles actually used and requested tiles containing a queried fallback position. A
  prefetch-only miss no longer claims that an observer was assigned sea-level terrain.
- Nine native offline terrain tests pass with genuine locked PNG/Rayon/shared-type
  dependencies and the pinned compiler through RCH. The preceding implementation passes
  seven original tests and fails both new regressions. Coverage includes two independent
  child planes, interpolation and exact boundaries, uncovered siblings, corruption,
  precedence, the z13 limit and concurrent accounting. HTTP setup/downloads are excluded
  from this component build; full workspace, CLI selftest and field/reference gates
  remain unverified. No location-accuracy or runtime improvement is claimed.

### Carry uncertain clock recovery into weighted position refinement

- Profile each finite physical timing seed's original scan-cell neighborhood even
  when its centre scores worse than the initial clock minimum. The fine search can
  already recover such intervals; weighted refinement must not discard them because
  the fitted closest-approach centre is uncertain.
- Retain the original clock bounds, seed deduplication, nonfinite handling, strict
  improvement and tie rules, fixed-weight objective and final trace-state restoration.
  Narrow scans and quick screening keep their evaluation sequence. The added bounded
  work can increase refinement cost; no timing improvement is claimed.
- All 14 native exact-source clock-helper tests pass through genuine RCH and the pinned
  compiler. The baseline passes 13 and fails the new bounded-neighborhood regression,
  returning clock 0 and loss 0.5 instead of reaching the lower minimum near 100.1.
  The exact-source physical weighted-clock regression also passes all four relative/
  Unix-time and equal/unequal-weight combinations within 0.05 s; the preceding helper
  misses the first fixture's clock by 551.2477538483614 s. The expanded spatial-
  refinement regression, full workspace gates, release selftest and field/reference
  replays remain pending after shared-host resource failures.

### Preserve sound speed when radiosondes add wind-only layers

- Interpolate relative humidity alongside temperature when retaining a wind-only
  radiosonde level inside observed thermal support. Keep measured thermal rows, the
  existing missing-dewpoint fallback, wind qualification and outside-support refusal.
  Adding a wind observation no longer inserts a 30% humidity layer that changes sound speed.
- The native regression demonstrates a 0.5246055005031 m/s artificial reduction over
  a synthetic 100–1,300 m path before the repair. It now preserves sound speed within
  1e-10 m/s over six paths and two thermal profiles, while retaining measured shear
  and calm layers and rejecting unsupported extra levels.
- All 22 exact-source parser/atmosphere/geodesy tests pass on the pinned compiler
  through genuine RCH; the unchanged baseline passes 21 and fails the new invariant.
  Focused formatting and whitespace checks pass. The additional cached-fetch assertion,
  full workspace gates, release selftest and reference/field replays remain unrun or
  incomplete after shared-host resource failures. No field-accuracy change is claimed.

### Recover shared clocks around rejected closest-approach estimates

- Preserve successful original clock scans and exact-CPA-seed recoveries. If both fail,
  search each finite rejected seed's original scan-cell neighborhood; a fitted timing
  center need not itself explain every aircraft before nearby shared clocks are tried.
- Retain the original joint window, trace and coverage gates, seed deduplication and
  nonfinite handling. Failed retries restore the original rejected fit for spatial
  recovery. Quick screening, narrow clocks and ungated position refinement are unchanged.
- The physical regression fails on `3606b7d`: two unchanged tracks and their received
  frequency traces lose their valid shared clock after fitted timing centers move by
  -3 and +6 seconds within their 1,200-second uncertainties. The repair recovers both
  relative/Unix cases with clock error below 0.05 seconds, full coverage and trace loss
  below 0.1 at the known observer.
- All 109 selected native tests pass, with no failures and one ignored timing benchmark,
  using the pinned compiler through genuine RCH and locked dependencies. Controls cover
  bounded recovery, retained original successes, invalid/duplicate seeds and final-fit
  restoration. Complete production track/physics code and exact search/refinement helpers
  are exercised; this does not establish full-core, full-pipeline or field accuracy.
- Workspace formatting still reports existing drift. The one changed-range formatting
  issue was corrected; the execution host disconnected before its final recheck.
  Full-workspace gates, release selftest and reference/field replays remain incomplete.

### Keep local checkpoint metadata from authorizing archive retries

- Remember whether prod was advertised before adding release identities recovered from
  local raw checkpoints. A complete but policy-incompatible prod checkpoint must not
  cause a failed, already selected staging archive to be discovered or downloaded again.
- Extend the staging regression with a jet-inclusive request and an ordinary-only prod
  checkpoint. It verifies that metadata recovery finds the checkpoint but actual loading
  rejects its policy, then requires zero extra lookups and one staging archive attempt.
  The preceding implementation makes one extra lookup and fails that assertion.
  After the repair all five focused staging tests pass; the selected-module suite
  retains 133 passes and the same independently confirmed pre-existing cache assertion.
- The full-workspace Clippy attempt ended with the pinned compiler killed by SIGKILL
  while checking unchanged `asupersync 0.5.0` metadata. No repository lint diagnostics
  appeared before termination; the gate remains incomplete.

### Fetch staging when an advertised prod archive cannot supply a day

- After a prod archive fails and processed/raw local recovery cannot supply the day,
  lazily discover and ingest staging through the existing complete-stream parser,
  raw checkpoints and day-store publisher. Reuse requested completed MLAT feeds without
  downloading them again; retain the original failures and actual missing-feed warnings.
- Validate staging's day, repository, feed, tag and archive layout. Keep alternative
  metadata in `releases-staging.json`, preserve preferred release metadata, and publish
  the actual staging feed identity so later online runs still retry prod. Successful
  main feeds, usable local recovery and offline requests do not make this extra lookup.
  Incomplete alternatives cannot become completed days; publication errors remain fatal.
- The real truncated-tar regression fails with the preceding fetch and passes after
  the repair, comparing full legs/provenance with fresh staging-plus-MLAT ingestion,
  offline reuse and a later prod upgrade for both ordinary and jet-inclusive policies.
  All four new discovery/fetch regressions pass. The exact-module offline component
  suite passes 133 tests with one cache-priority assertion failure reproduced identically
  on the unchanged fetch source. No assertions or tolerances were weakened.
- Both native data builds were killed in unchanged `asupersync 0.6.2`, including an
  optimization-level-zero retry. The component harness uses actual production parsing,
  build/cache code and locked dependencies, with HTTP operations unavailable; it does
  not establish production HTTP or live-service behavior. See README Testing for scope.
- Broader validation of the preceding core repairs passes all 149 search tests (three
  ignored) and 48 measurement tests, with one pre-existing measurement fixture failure
  confirmed on the original source. The unchanged repository selftest passes against
  the complete current core: both intended aircraft, 1.520666 m position error, 75 m
  radius and +0.014271 s clock error. This synthetic development-profile run does not
  establish the full release CLI/workspace gates or reference/field accuracy.
  Changed sections pass formatting and whitespace checks; remaining workspace formatter
  replacements match the baseline and do not intersect these changes.

### Recover steep-pass ridge points before applying the final frequency bound

- Let both short-window guided tracing paths qualify normalized peaks across the full
  spectral lobe before restoring their local three-bin raw vertices. Apply the original
  narrower timing/frequency bound afterward, matching the ordinary-window path.
- Recover qualified peaks whose raw correction moves inside that bound; reject or replace
  peaks whose correction moves outside it. Preserve previously accepted raw-calibrated
  vertices and retain the original SNR, robust-z, valley-clearance and position thresholds.
  Uncorrected discovery peaks can now be rejected when their raw vertex is out of bounds.
- The preceding code loses all 41 admissible points in the first analytic regression case
  and a valid vertex in the physical PCM regression. Both pass after the repair. The PCM
  fixture independently solves emission time, includes geometric spreading and fixed-seed
  noise, and exercises the production STFT and tracing with both clock-offset directions.
  Recovered vertices stay within one spectral bin of the known physical curve.
- All 17 focused native measurement/trace tests pass in the complete core test executable
  built through RCH with the pinned compiler and locked dependencies. The analytic controls
  cover both frequency directions, outward corrections and insufficient signal. No field
  accuracy or end-to-end performance improvement is established; reference/field replays
  and the full-workspace/release-selftest gates remain separate validation requirements.

### Retain valid locations beside rejected fine-grid range intersections

- Let the existing quick-geometry spatial recovery run after both the ordinary fine
  grid and exact-gated polishing fail. A finite rejected fit in a separate range
  intersection must not suppress recovery from the original joined location.
- Preserve every successful original grid or exact-polish result. The retry retains
  the same grid extent, region, physical intervals, common clock, coverage and trace
  gates, and consumes the same fine-seed allowance. Previously failed grids may incur
  one additional bounded polish; no runtime improvement is claimed.
- The physical `rejected_range_island_cannot_hide_a_valid_subcell_pair` regression
  fails on the preceding code after proving that the same seed works in a smaller
  region and that the true observer still passes every gate. The repair recovers both
  intended aircraft with 0.001077 m synthetic position error in relative-clock and
  reflected Unix-clock cases. This checks search coverage, not field accuracy.
- All 17 focused native search tests pass in the complete core test executable built
  through RCH with the pinned compiler and locked production dependencies, including unchanged-success, physical-limit, terrain,
  fine-budget and complete compact-pair search controls. Full-workspace checks,
  release selftest and reference/field replays are not established by these tests.

### Carry broad-clock recovery through weighted position refinement

- Let nonquick, ungated clock profiles consider finite, distinct closest-approach timing
  seeds inside the original joint window when its 400-cell cap widened sampling. Only
  seeds whose weighted loss improves the original minimum receive local polishing.
  Compare every promising seed against that original minimum, retaining the exact seed
  if local sampling misses it; keep original results on ties or worse fits.
- Preserve the unconstrained contour objective and fixed event weights. Synchronize the
  selected clock, returned per-event fits and weighted total; restore the original last
  evaluation if all retries lose. Narrow clocks and quick screening are unchanged. Work
  scales with the number of distinct improving seeds, without another full-window scan.
- The preceding ungated implementation reproduced a +551.217775 s clock error on the
  compact physical fixture at 1,200 s tolerance and phase 0.17, at both relative and Unix
  epochs. Add weighted/unweighted physical cases, reflected flight geometry, controls
  for ties and rejected-state restoration, and exact-seed retention coverage.
- Native validation passes 107 repository tests plus one authored spatial diagnostic,
  with no failures and one ignored timing benchmark. This includes 48 weighted/unweighted
  physical timing cases and actual parallel `refine_on` checks that every contour cell
  agrees with the returned center's weighted objective, including the unscorable mask.
  The two spatial fixtures retain 0.157 m location error and the existing 75 m radius
  floor; they already localized before this change, so these are consistency checks,
  not evidence of improved spatial accuracy or calibrated confidence coverage.
- Validation uses exact selected production sources, actual Rayon, complete production
  track/physics code and genuine locked dependencies through RCH. Scoped formatting and
  whitespace checks pass. Full-workspace gates and reference/field replay remain unrun;
  the selected harness does not establish full-pipeline or field performance.

### Recover compact flyover pairs between broad clock samples

- After a broad fine-grid clock scan finds no eligible pair, try the recording starts
  implied by its two exact aircraft closest approaches. Keep the original successful
  result and every existing geometry, clock, trace-fit and coverage gate. A seed must
  already explain both aircraft before bounded local polishing; preserve the exact
  seed when the local samples miss its valid interval.
- Reuse the original clock-cell width and filter duplicate, nonfinite and out-of-window
  seeds. If recovery also fails, restore the original rejected point and trace fits so
  spatial recovery receives the same objective. Narrow scans and quick screening retain
  their original evaluation sequence. Ungated refinement is unchanged in this increment.
- The native `broad_clock_profiles_retain_compact_physical_passes` regression fails on
  the preceding production code: two physical short flyovers disappear with a 1,200 s
  fitted-time tolerance at sampling phase 0.17. The repair passes all 24 combinations of
  tolerance, sampling phase and relative/Unix clock in that test. These are synthesized
  traces with deliberately widened uncertainty, not evidence of field prevalence.
- Native validation uses exact production search helpers, complete track/physics modules
  and genuine locked type/serialization dependencies on the pinned compiler through RCH.
  The selected suite passes 101 tests, with no failures and one ignored timing benchmark,
  including controls for preserved successes, rejected-fit restoration and missed seeds.
  It includes the latest track-recovery change; its new full-search integration test is
  outside this selected-source harness. Scoped Rust formatting and whitespace checks pass.
  The full core/workspace build was killed in unchanged dependencies before project code;
  full-workspace tests, Clippy, release selftest and reference/field replays remain unrun.

### Recover accelerating flight positions during velocity-report outages

- Extend locally supported acceleration recovery to missing groundspeed reports after
  every existing chain-recovery path has had priority. Fit the first three fresh positions
  and independently check the fourth, keeping the existing subsonic, vertical-motion,
  sampling-gap and 25 m/s velocity-agreement limits.
- A missing speed requires the inferred instantaneous velocity to agree with both
  adjacent observed chord vectors. Available reports retain their consistency checks;
  mixed-report tracks need independently supported fresh reported motion in the preceding
  winner. Entirely missing-speed tracks can establish support from the four positions.
- Retain earlier winning reports and separate supported parts. The allowance belongs
  only to adjacent missing-velocity edges; interpolation and reported-velocity credit
  remain unchanged.
- Add physical regressions covering acceleration/deceleration, opposite directions,
  relative/Unix clocks, continuous/intermittent velocity outages and available headings.
  Compare exact supported splines and 2,880 received Doppler samples, preserve reported
  velocity credit, exercise wholly missing-speed motion beyond the old 200 m/s default,
  and refuse absent/wrong/stale mixed-leg anchors and unresolved or contradictory support.
  A held-out 400 m position perturbation specifically checks both adjacent chord vectors.
- Native pre-change reproduction on `7a1a7ce`: a physical accelerating trajectory retains
  27 reports with speed telemetry, but only 24 when speed and heading reports disappear.
  The identical outage ramp alone retains all six positions. With the long slow prefix,
  the truncated track cannot predict any of 60 tested later received-time Doppler samples.
- The updated public track API retains all 27 positions and restores all 60 samples with
  exactly matching Doppler. The permanent
  `missing_speed_acceleration_restores_two_aircraft_location` regression exercises the
  actual two-aircraft search: the preceding code produces no pair or candidate, while
  the updated code matches both intended flights and locates the synthetic observer with about 0.21 m error
  in a fixed-clock, 200 m region, with no budget truncation.
- The updated complete track and physics modules pass 93 native tests, with one existing
  timing benchmark ignored, using the pinned compiler through genuine RCH and locked
  dependencies. All five new regressions pass. The actual end-to-end selftest function
  passes on the updated core: 1.5207 m position error, 75 m radius, 0.01427 s clock error
  and both intended flights. This uses a non-release native build and establishes synthetic
  coverage, not field accuracy. Changed-range formatting and whitespace checks pass;
  the full formatter reports pre-existing differences. Full-workspace gates, the release
  CLI selftest and reference/field replays remain incomplete.

### Retain resolved acceleration when aircraft headings are missing

- Recover locally supported accelerating and decelerating flight segments after a slow
  portion lowers the leg-wide speed envelope. Fit the first three fresh positions and
  require a fourth independent position, corroborating speed reports, and agreement with
  every available heading. Existing steady-turn recovery retains priority.
- Keep the existing subsonic, vertical-motion, sampling-gap and 25 m/s velocity limits.
  Check scalar reports against adjacent chords and check endpoint and interior derivative
  fidelity. Grant only adjacent missing-heading edges; preserve earlier winners, separate
  supported parts, interpolation and reported-velocity credit.
- Add physical trajectory regressions for acceleration/deceleration, opposite directions,
  relative/Unix clocks, all/alternating missing headings, identical supported splines and
  received Doppler. Add irregular-sampling and malformed/stale/contradictory telemetry,
  held-out-position, height-jump and unresolved-acceleration controls.
- Native before/after proof: the positive regression on the preceding `09bcb7a` source
  retains only 24 of 27 reports and fails; the new path retains all 27 in every tested
  acceleration/deceleration, direction, clock and heading-availability combination.
  The complete production track and physics modules pass 88 native tests, with one
  existing timing benchmark ignored, using the pinned compiler through RCH and genuine
  locked dependencies. Independent source review, changed-range formatting, whitespace
  checks and a static UBS scan found no new defect. The full workspace formatter reports
  pre-existing differences; full-workspace Clippy/tests, release selftest and reference/field
  replays remain incomplete. This is synthetic coverage evidence, not measured field accuracy.

### Reuse exact flight geometry across additional-event confirmation

- Cache full-track closest approaches for one candidate observer and its immutable
  trajectories. Subsequent confirming events reuse only those geometric results;
  each event retains its own atmosphere, physical gates, pass exclusions and trace
  scoring. Ordinary calm-air time windows keep their original sampling phase.
- Bound storage to 4,096 track entries and 16,384 retained CPAs per active candidate.
  A track exceeding the remaining capacity yields its collected prefix and continues
  the same original iterator. No scan is repeated or comparison cut by that overflow.
- Add exact-bit regression comparisons for every CPA, clipped windows after cache
  warming, returning aircraft, excluded visits, shifted clocks, complete match output
  and internal emission-time identity. Exercise zero, tiny and sufficient capacities,
  repeated queries, calm air and wind.
- Independent source review and added-text whitespace checks completed. The execution
  host disconnected before native testing, so typechecking, formatting, Clippy, unit
  tests, release selftest and reference/field replays remain unrun. Removing repeated
  geometry work has not yet been measured as an end-to-end performance improvement.

### Preserve narrow-region flight crossings through speed-gate boundaries

- Keep a neighboring coarse sample's geometric CPA plane when its speed is outside
  the event's allowed interval. The existing bounded crossing probe can then reach
  an intervening valid pass instead of losing its bracket. The recovered point still
  satisfies every original speed, distance, terrain, clock and track-gap gate.
- Add a physical two-aircraft regression with resolved acceleration through 80 m/s,
  relative and Unix clocks, both flight directions, correct event/flight identities,
  and an incompatible-speed refusal control. Original accepted samples retain their
  arithmetic and ordering; search budgets and confidence thresholds are unchanged.
- Independent source review and whitespace checks on the added text completed. The
  pinned compiler became available, but the execution host disconnected before the
  native regression process could start. Native tests, Clippy, release selftest and
  reference/field replays remain unrun; no field-accuracy improvement is claimed.

### Recover interrupted raw downloads after a preferred archive fails

- Rebuild a missing processed catalogue from completed raw feeds after an advertised main
  archive fails, including staging downloads completed before prod became available. Keep
  successful new archives and verified processed catalogues ahead of this recovery.
- Preserve the current discovered identity for every advertised feed. Only unadvertised
  feeds may recover identities from completed checkpoints; those identities never initiate
  downloads. The existing joint builder enforces coverage, aircraft policy, geoid conversion,
  midnight context, altitude reconciliation and a usable main feed.
- Recover requested cached MLAT after an optional lookup outage without losing its aircraft
  types or corrected heights. Keep the lookup and archive errors in the report, remove only
  a proven-obsolete missing-MLAT note, and retry the preferred archive on a later online run.
- Add real compressed-archive regressions for interrupted staging publication, ordinary and
  jet-inclusive requests, changed geoid, exact track/provenance equivalence to fresh ingestion,
  unchanged checkpoints and successful prod retries. Cover MLAT-only data, incomplete raw
  payloads, changed advertised asset identity and fatal publication errors.
- Independent source review, scoped formatting with the pinned toolchain and whitespace checks
  passed. Native data-test compilation was killed in unchanged `asupersync 0.6.2`, despite
  single compiler workers and reduced build settings, before the fetch tests ran. A separate
  metadata-only `cargo check -p fdop-data --tests --locked` was also killed in that dependency,
  before reaching project source. The new tests and the preceding processed-cache regressions
  remain unrun; no successful data typecheck, live-service or full-workspace pass is claimed.

### Require a common place and recording time before accepting curve corroboration

- Score the trace answer's actual refined observer and recording start against the curve
  matcher's existing bank and catalogue. Corroboration requires two independently heard
  flyovers, a lead over the same best decoy, and the existing 3-nat evidence tie, alongside
  the existing spatial agreement rule. Nearby best locations alone no longer confirm
  incompatible recording clocks.
- Keep physically supported position/time trades eligible without adding a raw clock-distance
  cutoff. The report and predicted trace overlays use the same refined recording start as
  the shared-point check, and unsupported common points get an explanation in the report.
- Preserve the full-date retry after an unconfirmed metadata attempt, including when the two
  searches found nearby places at incompatible clocks. Explicit starts remain binding, and
  a curve match standing alone remains low confidence.
- Add assessment controls for valid place/time trades, missing or mismatched checks, insufficient
  heard passes, decoy ties, nonfinite evidence, refinement coherence and reopening the full dates.
- Eight native assessment checks passed using the exact pipeline helpers with the actual
  `fdop-core` and `fdop-types` crates. Two actual-core checkpoint tests also passed, including
  a supported 2400 m / 40 s place/clock trade and unchanged ordinary search output. Source
  review, scoped pinned formatting and static checks completed. The full CLI and fetch/retry
  orchestration were not executed; no reference or field replay pass is claimed.

### Check reflected flight locations and exact place/clock evidence

- Include the opposite-side observer implied by each heard flight's plane of motion in the
  curve matcher's ambiguity checks. Two collinear passes can support this mirror at the same
  recording clock, including aircraft flying in opposite directions. Existing along-track
  proposals remain available.
- Re-evaluate every reflected proposal with actual terrain, atmosphere, all candidate flights
  and the existing exact scorer. Tied alternatives widen the radius under the existing rules;
  winner evidence, decoys and numerical confidence thresholds are unchanged.
- Add an optional exact observer/clock checkpoint that reuses the search's bank and catalogue,
  fixes the shared clock, and retains normal penalized per-pass timing slack. It neither seeds
  nor modifies the search. The ordinary `run` API and serialized match-result shape remain intact.
- Add synthetic mirror and crossing-flight controls, plus exact-checkpoint tests for valid
  place/clock trades, incompatible combinations, fractional starts and unchanged search results.
- Five focused checks passed in the actual Cargo-built core crate: the two checkpoint controls,
  the 6 km mirror, exact shared-clock preservation, and the existing tied-radius control.
  Replacing only the alias function with its original implementation makes the same physical
  6 km fixture fail specifically because the reflection is missing, after both observers pass
  the two-heard and tied-evidence prerequisites.
- The crossing control passed with the complete production curve, spectrogram, physics and
  track modules and real pinned dependencies. Its final fixture rotates a supported trajectory
  about the microphone, preserving the generated audio and empirical null. Both reflected
  proposals fall outside the unchanged 3-nat tie; the explicit reflection trails by 3.69 nats.
  Initial crossing fixtures failed their audibility prerequisites. A weaker distant crossing
  remains legitimately ambiguous, so crossing paths alone are not treated as proof of uniqueness.
- Source review, scoped pinned formatting and static checks completed. Storage and compiler
  memory limits prevented a final full test rebuild; only unrelated test registrations were
  disabled in temporary copies for the last crossing check. Full-workspace tests, full CLI,
  Clippy, release selftest and reference/field replays remain incomplete. No field-accuracy
  improvement is claimed.

### Keep usable flight catalogues when an online archive upgrade fails

- Reuse a verified processed main-feed catalogue when discovery advertises a fuller or preferred
  feedset but its main archive cannot be fetched or ingested. A successful new archive still
  takes priority, and the next online run can retry the upgrade.
- Retain the existing region, time, jet-policy and midnight-context checks. Cache-publication
  failures remain fatal. Recovery warnings include the failed archive details and any missing
  feeds, so a recovered partial catalogue does not imply full archive coverage.
- Add generated-tar regressions through actual ingestion for prod-only and jet-inclusive staging caches. Compare
  fallback results with ordinary offline fetches, including tracks, provenance, geoid adjustment
  and coverage notes; compare successful retries with fresh ingestion and retain original cache
  bytes. Cover legacy midnight context and failed final publication with refusal controls.
- Independent source review, scoped pinned formatting and diff checks completed. Native fetch
  tests remain unrun after execution-environment interruptions; no live archive-service or
  full-workspace validation pass is claimed.

### Recover complete flyovers from short observed ridge fragments

- Retain a qualified initial ridge fragment when a mismatched detection guide finds fewer
  than 20 points, then let the existing free tracer attempt to follow the full pass.
- Recovery uses only observed ridge seeds within the existing analysis window. It must pass
  the normal guided fit, two-sided support, frequency-drop and aircraft-geometry checks.
  Accepted recoveries retain their detected identity and the existing reseeded provenance.
- Require a continuous retained ridge through the fitted closest approach when recovering
  from a short pre-fit trace, with the existing eight-second sides and three-second gap limit.
  Apply the same requirement to optional raw-frequency calibration, keeping the supported
  recovery if calibration loses a side. Existing fitted recovery paths retain their behavior.
- Disabling free reseeding keeps the refusal and preserves the observed fragment for inspection.
  Empty traces and ordinary fit failures with 20 or more points do not enter this new path.
- Add a physical-PCM regression requiring a short initial trace, a recovered fit with the
  established parameter tolerances, and a usable independent search event. Cover silence,
  noise, a steady tone, an isolated real ridge fragment and a solver failure with enough points.
- Native execution found that the first two positive fixtures qualified zero and 68 points,
  respectively, so neither exercised the required short pre-fit branch. Replace them with
  an observed 165 Hz physical pass: the pre-fix API probe retained 16 points and no fit with
  recovery disabled, then recovered 767 points and one usable independent event when enabled.
  Keep the original 367 Hz no-seed crossing and all physical tolerances.
- A native incomplete-pass control exposed a real false recovery: the approach fragment ended
  at 109.75 s, but three noise points near 155 s supplied apparent receding support for a fitted
  CPA at 112.955 s. The old path accepted 157 points as a 71.1 m/s aircraft at 797 m with no
  observed ridge across its CPA. The new continuity requirement addresses this specific defect;
  the regression retains the original refusal, short observed trace and no-fit assertions.
- Four targeted native core tests passed on the repair: the complete physical recovery and
  false-pass regression, successful-trace/solver-failure preservation, the existing one-sided
  clean/scintillating/null matrix, and the two-sided slow-source refusal. Scoped pinned
  formatting, independent source review and whitespace checks passed.
- The refreshed production library confirms that the repaired path still recovers 767 points
  at 164.999705 Hz, 135.000472 m/s, 1758.076865 m and CPA 120.000122 s. Actual survey refinement
  and family measurement both retain the pass with 813 points; no additional coarse fallback
  was justified by this case.
- The unchanged production `src/selftest.rs`, linked to the actual current core/types/rayon
  libraries and run with real FFmpeg, passed its synthetic decode/detect/measure/search/refine
  chain: 1.520666 m position error within a 75 m radius, 0.014271 s clock error, four measured
  events and the correct ACE391/A1DFEB matches. This was a standalone caller with dev-profile
  libraries, not the full release CLI. Full workspace checks, the release CLI selftest and
  reference/field replays remain incomplete; no field-accuracy improvement is claimed.

### Retain corroborated faster turns when headings are missing

- Recover a supported faster turning portion after a longer slow portion when valid speed
  reports remain but headings are missing. Fit the first three fresh positions and require
  the fourth to match their prediction, with independent scalar-speed and available-heading
  checks under the existing physical limits.
- Require the existing two-sided finite-difference velocity tolerance to resolve the turn.
  Malformed, stale, contradictory and coarsely sampled arcs remain ineligible. Only adjacent
  missing-heading edges gain permission; earlier winners, separate supported parts, spline
  interpolation and reported-velocity credit keep their existing behavior.
- Add synthetic regressions covering both turn directions, reversed trajectories, relative
  and Unix clocks, and all or alternating heading gaps. Verify identical spline and received
  Doppler predictions to the same turning geometry already accepted without the slow prefix,
  plus held-out-position, irregular-sampling and invalid-report refusal controls.

### Recover virtual radiosonde stations and usable alias profiles

- Accept IEM's virtual station identifiers while retaining the existing US metadata,
  coordinate, archive-lifetime and cache-key rules. These IDs thread historical aliases
  in the provider's station catalogue.
- Retain the first usable sounding through 5 km when a response contains multiple profiles.
  Incomplete earlier aliases no longer hide a complete later profile. Keep profiles separate
  and report the number of recovered soundings in provisional and final weather warnings.
- Cover virtual requests through the public cached-weather path with independently spelled
  provider URLs, temperature/wind checks and recovery warnings. Add country, geometry,
  lifetime, malformed-ID and first-usable-profile controls, including measured calm.
- Extend calm-wind coverage with calm-to-windy time interpolation, a wind-only calm layer,
  and malformed nonzero rows recovered only from observed vectors.

### Preserve supported fast flights with negative groundspeed telemetry

- Treat finite negative groundspeeds as unavailable in the track builder's local copies,
  consistently with velocity interpolation. Apply the same normalization before separated
  corrected-height recovery so its final reachability check sees the same inputs.
- Reuse the existing position-supported chain recovery and physical limits. Preserve stored
  reports, zero (including negative zero), infinities and positive-speed semantics; do not
  change detection, scoring, confidence or aircraft-selection thresholds.
- Add three regressions for fast/slow and mixed-speed trajectories, relative/Unix clocks,
  available/missing headings, unchanged report bits and corrected-height segments, with
  analytic position/Doppler checks and unsupported-motion controls. Replace two obsolete
  negative-speed refusal expectations with negative-zero controls; the negative cases now
  have positive recovery assertions.
- Independent source review and exact change-scope verification completed. Native formatting,
  compilation, Clippy, tests, release selftest and reference/field replays remain unrun after
  the execution environment became unavailable. No native pass or field improvement is claimed.

### Require observed flight support for unheard-pass penalties

- Apply the positive-match interior-CPA and maximum-gap requirements before a close
  aircraft can supply negative evidence. Track building can retain 180 s intervals,
  but an interpolated passage across more than the search's 90 s support limit no
  longer penalizes a valid location or fails its unheard-pass gate.
- Keep the existing closest-approach enumeration, distance and hearing thresholds,
  supported-pass penalty and heard-detection exemption.
- Add a regression that fits two synthetic locating flyovers and builds an additional
  aircraft from archive points. It checks a 120 s gap, the inclusive 90 s boundary,
  repaired 60 s and dense 5 s coverage, an endpoint minimum and the evidence effect.
- Both the new regression and the existing returning-aircraft unheard-pass regression
  passed in a native exact-source component build with real search, track and physics
  implementations. Independent source review, pinned changed-range formatting and
  whitespace checks completed. Full-workspace, release-selftest and reference/field
  validation remain incomplete; no field grade or accuracy improvement is claimed.

### Keep better nearby locations behind an already successful fine grid

- Preserve each original successful fine candidate while retaining same-cell seed
  centres outside its actual local grid extent and distinct physical CPA visits.
  Previously, any first success discarded all remaining seeds in that grouping cell.
- Finish original representatives and established failed-cell recoveries before new
  alternatives use the remaining fine-grid budget. Count every extra grid and report
  genuine untested work through the existing truncation and margin-gate rules.
- Add a two-aircraft synthetic trace regression with a weaker successful first grid
  and a better true-location seed, mirrored geometry and relative/epoch clocks. Add
  local-grid, distinct-visit, priority and exact-budget controls; preserve the old
  successful candidate exactly. Covered-centre grid phases and partly overlapping
  corners remain outside this bounded recovery.
- Fifteen native exact-source fine-grid component tests passed, including the new
  recovery, CPA-visit and budget regressions plus the established physical controls.
  Independent source review, pinned formatting of changed ranges and whitespace
  checks completed. The full core build attempt was killed in unchanged `simba`
  before project code; full-workspace, release-selftest and reference/field validation
  remain incomplete. No field-accuracy or performance improvement is claimed.

### Recover pressure-level winds without coincident temperatures

- Retain valid observed winds on missing-temperature pressure levels when existing
  surface/aloft thermal observations bracket them. Interpolate their heights in log
  pressure and retain the original temperature/humidity profile; require the same
  two observed aloft temperatures and never extend unsupported thermal coverage.
- Restore pressure-level weather when those are the only measured winds aloft, and
  recover otherwise lost wind shear. Report recovered levels separately, counting
  only retained grid cells and hours; keep malformed and unbracketed winds ineligible.
- Add public offline cached-weather regressions for independently known height,
  time-interpolated vectors and wind-shear means, measured calm, unchanged sound-speed
  profiles, thermal-support controls and partial-grid warning propagation.
- Independent source review, pinned formatting of changed ranges and whitespace
  checks completed. Ten exact-source offline weather component tests passed, including
  all three new pressure-recovery regressions and the incoming radiosonde compatibility
  checks. They used real types and rejected every HTTP/cache-write path. Full
  fdop-data/workspace, live-weather and field-accuracy validation remain incomplete.

### Retain measured calm winds in radiosonde profiles

- Reuse the existing observed-wind parser for IEM radiosondes: measured zero-speed
  calm survives an absent direction, while nonzero vectors still require valid
  direction and nonnegative finite speed. Preserve the existing level/height checks
  and rejection of profiles with no observed winds aloft.
- Restore usable all-calm soundings and calm layers that otherwise became interpolated
  wind. Add a public offline cached-weather regression with two sounding times and
  analytic path means, plus missing/malformed, surface-only and wind-only controls.
- Independent source review and exact change-scope checks completed. Native formatting,
  compilation, Clippy, Rust tests, release selftest and reference/field replays remain
  unrun after the execution environment became unavailable. No native pass or
  field-accuracy improvement is claimed.

### Recover fine-grid locations across changes in terrain

- When a joined centre has no objective inside the existing relaxed geometry envelope,
  inspect the fine grid's already-defined nodes for a supported refinement seed. Keep
  the lowest finite objective in traversal order and reuse the existing bounded polisher.
- Preserve successful centre refinement, exact speed/range acceptance, shared-clock and
  trace/coverage gates, region bounds and fine-seed budgets. This adds at most one scan
  of the existing grid and one bounded polish; it can increase work on failed cells.
- Add a mirrored two-aircraft hillside regression at relative and Unix-epoch clocks,
  using the ordinary generous distance intervals. It checks coarse-seed eligibility,
  failure of the fine centre and every exact node, neighbor support, recovered position,
  clock and flight identities, plus unsupported-terrain, excluded-region and forbidden-clock
  controls. Existing success-preservation tests remain in place.
- Native execution on `b17843c` with the pinned nightly passes all 13 `fine_` controls
  (0 failed; 7.67 s execution). The new hillside case recovers both mirrored observers
  within 2 m and their relative/Unix clocks within 0.05 s, with the correct aircraft;
  unsupported terrain, an excluded region and a forbidden clock still refuse. Existing
  success preservation, geometry, coverage, priority and budget controls also pass.
- Independent source review, changed-hunk formatting and inverse-patch verification
  completed. A separate native before-fix run was not executed. The workspace formatter
  still reports differences in the same 14 pre-existing files; the new blocks are not
  flagged. Full workspace tests, Clippy, release selftest and reference/field replays
  were not run. These are synthetic capability checks, not field-accuracy or performance
  measurements.

### Recover missing surface winds from observed pressure levels

- Keep unavailable surface winds missing until height interpolation can recover them
  from observed aloft winds. Previously these observations became an artificial calm
  surface layer, changing the path-averaged propagation medium.
- Preserve measured zero-speed calm even without a direction. Reject malformed
  pressure-profile wind vectors, retain the refusal when all aloft winds are missing,
  and keep the surface-only source's behavior. Report surface extrapolation and aloft
  interpolation separately, counting only retained cells, hours and levels.
- Add a public offline cached-weather regression with independently known winds across
  time and height, six malformed surface pairs, a missing lowest aloft observation,
  genuine-calm and surface-only controls, and partial-grid warning propagation.
- Independent source review, pinned formatting of changed hunks and whitespace checks
  completed. Native weather tests and a subsequent metadata-only test-code check were
  attempted with the pinned nightly, one build job, debug information disabled and reduced
  optimization for heavy dependencies. Both stopped in unchanged `asupersync 0.6.2`:
  rustc was terminated by `SIGKILL`, including the attempt that emitted metadata only.
  Neither reached `fdop-http` or `fdop-data`; the weather implementation and its tests
  therefore have no compilation or execution pass from this session. Full workspace
  checks, release selftest and reference/field replays remain unperformed. No weather-test
  or field-accuracy claim is made.

### Preserve nearby location matches behind an eligible clock alias

- Carry the existing positive clock peaks through every coarse centre already
  awarded a spatial-refinement slot. Previously, a successful centre chose one
  clock before searching nearby observers, so its plausible alias could hide the
  correct recording time elsewhere in the retained disc.
- Refine the original exact-winning clock first and compare alternatives after
  physical fitting. Share the same loop with rejected-centre recovery and every
  decoy window; retain spatial slots and all score/gate rules. Keep sweep coalescing
  for rejected centres only: an eligible centre can recenter its disc's clock search,
  so requested seed clocks do not prove that a later disc sweep was covered.
  Additional clock refinements can add work within the same selected cells.
- Add a three-aircraft PCM regression with an eligible hillside clock alias,
  disabled-refinement control and translated-decoy comparison. It passes in the
  actual `fdop-core` crate on `d423b65`; the exact previous matcher with the same
  regression fails the true-clock assertion after passing the eligible-centre
  setup, choosing a clock 600 seconds early. The existing rejected-centre
  alternative-clock regression passes on `d423b65` too. Exact candidate source
  received independent review.
- These focused native checks use the pinned toolchain, dev opt level 1, dependency
  opt level 0 and two Rayon threads. Reference/field replays, workspace tests,
  Clippy and release selftest remain incomplete. No field, grade or timing claim.

### Recover completed flight downloads without release sidecars

- Reconstruct missing release identities from completed raw checkpoints during
  offline searches and release-lookup outages, including the recent-day availability
  check that runs before fetch. Recovered identities never initiate network downloads.
- Preserve valid listed assets and selected main feeds, processed-cache priority,
  complete payload/coverage/policy/context checks, and the normal altitude/type
  reconciliation. Warn when reconstructed metadata contributes to the result; retain
  all source files unchanged and keep failed publication fatal.
- Add a 56-case integration matrix across prod/staging, aircraft policy, absent or
  incomplete metadata and offline/outage recovery, plus listed-authority and
  malformed/incomplete-checkpoint controls. Expected results come from the ordinary
  fresh builder, with subsequent processed-cache reuse checked separately.
- Independently source-reviewed; the pinned formatter parses the final sources.
  A focused native `cargo test -p fdop-data --lib --locked release_metadata` attempt
  through RCH used one build job, disabled debug information and dependency opt
  level 0, but the compiler was killed by SIGKILL while building the pinned
  `asupersync 0.6.2` dependency, before any data test ran. The new matrix and
  integrity controls remain unexecuted. No native test pass or live-download claim.

### Recover recording clocks from the selected audio track

- When the container's `creation_time` is unusable, try the selected audio track's
  finite timestamp. A valid container still takes precedence, unrelated tracks
  remain excluded, and original tags stay available for diagnostics.
- Add real-parser regressions for malformed, empty, impossible-date and nonfinite
  hints, explicit track selection, timezone conversion and unchanged precedence.
  This restores an available narrow clock hint without changing search or grading
  thresholds.
- Pinned formatting and whitespace checks pass for the audio change. An isolated
  component build includes the exact production `audio.rs` and `fdop-types/time.rs`
  with the pinned serde dependencies: all 15 tests pass, including both new parser
  regressions and all four ffmpeg/ffprobe integration tests (12.46 s test execution).
  This is component validation, not a workspace, release-selftest or field replay.
  No field-accuracy improvement is claimed.

### Recover locations that need both a different clock and a nearby observer

- Let rejected-centre disc recovery try the existing alternative coarse clock peaks,
  with the original seed first and redundant successful sweeps coalesced. Keep the
  same selected discs and otherwise-unused spatial refinement slots for real and
  decoy windows.
- Compare recovered candidates after physical fitting, so a new clock must improve
  the final evidence before replacing the original recovered result.
- Add a three-aircraft synthetic recording with both a louder coarse clock alias
  and fine terrain that rejects every coarse centre. The native regression recovers
  the place, clock and flight identities, checks disabled recovery, and reproduces
  the result in an equivalent decoy window. It runs complete production curve-match,
  track, physics and spectrogram modules with the real pinned dependencies.
- The new native regression and four existing clock-sweep, clock-alias, spatial-disc
  and physical-fit controls pass. Full workspace compilation, Clippy, workspace tests,
  release selftest and reference/field replays remain incomplete. The synthetic case
  establishes recovery, not a calibrated confidence grade or field accuracy.

### Retain cached terrain when fine elevation tiles are unavailable

- Reuse the finest cached parent tile down to z10, the existing coarse-search
  resolution, when a requested tile is missing, corrupt or cannot be downloaded.
  Sample the parent at its own geographic pixel coordinates and preserve exact-tile
  priority, bilinear interpolation and the existing ground-pixel filter.
- Share decoded parents across missing children and keep parent lookup offline.
  Report lower-resolution recovery separately from the remaining sea-level fallbacks.
- All seven terrain tests pass in a native run of the complete production module
  with pinned dependencies and a panic-on-use HTTP facade. The full data-package
  build was interrupted during `asupersync` compilation before tests; transport,
  workspace, release selftest and real-recording validation remain incomplete.

### Retain accepted radiosondes while later weather requests are pending

- Publish an immutable upper-air snapshot after each accepted sounding instead of
  withholding all radiosonde data until the remaining station/time requests finish.
  The existing weather deadline can now retain already received winds aloft.
- Mark provisional profiles as incomplete, reject invalid responses, and preserve
  the existing final station selection, interpolation and surface-adjustment behavior.
  The pipeline still prefers received winds aloft over a later surface-only update.
- Add deterministic offline regressions using the real cache/parser and public weather
  path. The first callback creates the next sounding, earlier snapshots must remain
  unchanged, final interpolation must match both soundings, and invalid profiles must
  not emit updates.
- Independent source review completed. Native formatting, compilation, Clippy, Rust
  tests, release selftest and reference/field replays remain unrun after the execution
  environment disconnected. No native test pass or field-accuracy claim is made.

### Reuse completed jet-inclusive raw downloads for ordinary searches

- Let ordinary requests reuse certified covering jet-inclusive raw checkpoints after
  exact and covering ordinary checkpoints. Keep the release, asset, time, unknown-aircraft,
  coverage and midnight-context checks; only the one-way jet-policy fallback is new.
- Remove known jets before cross-feed/type reconciliation and regional altitude
  correction, then recompute retained-aircraft/point counts. Ordinary checkpoints still
  cannot satisfy jet-inclusive requests, and processed jet-inclusive day stores cannot
  substitute for an ordinary ingest.
- Add raw-cache refusal/priority controls and offline prod/staging-plus-MLAT regressions
  requiring the recovered ordinary store to match fresh ingestion, including geoid
  conversion, type reconciliation, altitude correction and preservation of source bytes.
- Independent source review and a local whitespace check completed. Native formatting,
  compilation, Clippy, Rust tests, release selftest and reference/field replays remain
  unrun after the execution environment disconnected; no native or field pass is claimed.

### Fetch online data through an explicitly configured proxy

- Add `FDOP_PROXY` for HTTP, HTTPS and SOCKS5 endpoints using the pinned asupersync
  0.6.2 client. Apply it to buffered requests and streamed downloads, including
  cross-origin redirects and ETag-protected archive resumption. Unset or blank
  configuration retains direct connections; no dependency or pin changes.
- Validate endpoints before opening a runtime or socket, keep invalid-setting
  diagnostics free of credentials, and redact configured URLs and userinfo before
  truncating response errors. Preserve CONNECT refusal status and immediately return
  nontransient errors such as 407 instead of retrying away the useful diagnosis.
- Add five configuration/loopback regressions for invalid settings, redirects,
  interrupted archive resumption, HTTPS CONNECT refusal, SOCKS5 delivery and redaction
  across the existing message-length boundary. Existing loopback tests explicitly
  select direct clients so inherited proxy settings cannot redirect their traffic.
- Independent source review checked the exact pinned API and protocol fixtures.
  Native formatting, compilation, Clippy, Rust tests, release selftest and online or
  reference/field replays remain unrun after the execution environment disconnected.
  This is implementation and source-review evidence, not a native or end-to-end pass.

### Preserve supported faster tracks through combined telemetry gaps

- Let the existing anchored mixed-speed retry use a valid speed without a heading by
  checking its magnitude against independently agreeing position chords. Include the
  finite-speed, missing-heading edge within a mixed triplet.
- Carry these validated local edge permissions into the final headingless retry even
  when a connecting bridge has not yet been recovered. Final selection still preserves
  the preceding winner and separately supported portions; thresholds and interpolation
  are unchanged.
- Extend the existing physical trajectory regression from 24 to 64 configurations and
  its refusal controls for combined missing telemetry, stale anchors and lone chords.
  New mixed edges retain the existing fresh-triplet and reported-anchor requirements.
- Independent source review and numerical chain-selection exploration support the fix.
  Native formatting, compilation, Clippy, tests, release CLI selftest and reference/field
  replays did not run after the environment disconnected. No native or field-accuracy claim.


### Recover sparse aircraft motion when ground-speed telemetry is negative

- Require nonnegative ground speed before accepting a complete reported velocity,
  including the sparse-sample exemption. Negative speed is a magnitude error, not
  evidence that the aircraft flew backwards.
- Keep the observed positions and use the existing component recovery: horizontal
  motion comes from positions while a supported climb/descent report survives.
  Valid sparse reports, including the existing vertical-rate contract, are unchanged.
- Add a 48-case analytic regression spanning level/climbing/descending flight,
  isolated/repeated bad reports and both sides of the 30 s sampling boundary.
- Source review only: the execution environment disconnected before native checks.
  The new regression, formatting, Clippy, workspace tests, release CLI selftest and
  reference/field replays did not run. No accuracy or performance claim.

### Preserve known recording clocks throughout location refinement

- Keep the ungated joint-clock fallback inside the requested recording-start prior,
  with the existing one-second allowance. Center the fallback inside the prior before
  intersecting it, so contour points retain finite objective support even when their
  event-implied intervals disagree. Geometry, trace gates and confidence thresholds
  are unchanged; overlapping clock intervals keep their original evaluation path.
- Reject NaN, reversed and impossible infinite priors without panicking. Genuinely
  open clock windows remain supported.
- Add physical parallel-flight regressions for both along-track directions, exact and
  narrow priors, quick and full scoring, finite ungated contour support and the
  ordinary clock-gate refusals. Controls compare unchanged overlapping profiles and
  cover invalid priors.
- An independent analytic Doppler check reproduced the false position/time tie: a
  750 m observer displacement along two 75 m/s flights was compensated by an excluded
  ten-second clock shift. Bounding that fallback removes the tie. This arithmetic
  check is not execution of the Rust search.
- Native regression execution, Clippy, release selftest and reference/wrong-date/field
  replays remain unrun: dependency compilation was killed by SIGKILL, and the execution
  environment then became unavailable. Baseline workspace formatting also already
  differed in eleven files. No real-recording accuracy or radius improvement is claimed.

### Recover raw-frequency calibration past an unusable nearest peak

- Try the other already-qualified normalized peaks when the original in-band peak
  cannot supply a local raw vertex. Retain every existing qualification, prominence,
  frequency and three-bin interpolation bound, and the exact eligible-original path.
- Add a moving physical-spectrum regression with both frequency-direction mirrors,
  absent/below-SNR alternatives and exact eligible-winner preservation. This addresses
  discarded calibration points; unsuccessful calibration still keeps the accepted trace.
- Independently source-reviewed with numerical fixture exploration. Native formatting,
  compilation, Clippy, tests, release CLI selftest and reference/field replays did not run
  after the execution environment disconnected. No native pass or field-accuracy claim.

### Restore legacy midnight flight coverage from completed raw feeds

- Before accepting an offline multi-day processed cache without verified boundary support,
  try compatible completed raw feeds and cached release metadata. Two individually omitted
  day fragments can then recover the aircraft crossing the requested region at midnight.
- Keep the selected main feed and all already-retained MLAT coverage. Main-only stores may
  gain boundary support while retaining a requested-but-missing MLAT warning. Complete
  caches with required context and single-day reuse remain unchanged. No network
  connection or archive stream opens.
- Missing, damaged or incompatible raw evidence preserves the selected legacy fallback and
  its midnight-coverage warning. Final atomic publication errors remain errors.
- Add a 68-case offline integration matrix: 16 recovery cases compare the six-point
  joined flight with a fresh boundary-aware build; 52 controls require warned fallback.
  Cases cover prod/staging, jet policy, existing/requested MLAT, raw integrity and context,
  selected-feed preservation and subsequent processed-cache reuse.
- All 68 cases pass in a native runner compiling the complete production data crate with
  real locked dependencies and the original atomic-write implementation. Only HTTP
  transport is replaced by panic-on-use calls; none is reached. The identical regression
  on the preceding fetch code fails with zero legs instead of one.
- The existing processed-cache MLAT recovery regression and both repeated-timestamp merge
  regressions also pass in that runner, for four targeted test functions in total.
- Full-package compilation and workspace Clippy were killed in unchanged dependencies.
  Full workspace tests, release CLI selftest and reference/field replays remain incomplete;
  this bounded offline result makes no live-HTTP or field-accuracy claim.

### Retain qualified aircraft ridges after frequency calibration

- When the nearest normalized peak's local raw-frequency correction falls outside the
  guide's existing positional tolerance, consider the other already-qualified peaks.
  Raw-only calibration requires a valid local raw vertex during fallback selection.
  Eligible original winners retain their exact arithmetic; significance, prominence,
  frequency tolerances and the three-bin-only correction policy are unchanged.
- Native counterfactuals lose all 3 static-profile points and all 401 independently
  generated retarded-curve points. The fix retains every point in mirrored discovery
  and calibration cases. Outside-only refusals, bit-identical eligible originals and
  a three-peak raw-vertex fallback control pass.
- All 24 native signal-component tests pass with real locked dependencies, complete
  production physics/spectrogram/trace modules and verbatim guided-measurement code.
  Full core/workspace, release CLI selftest and reference/field checks remain separate
  and incomplete. No real-recording improvement is claimed.

### Recover a coherent faster cruise without ground-speed telemetry

- Let an entirely missing-speed track use the existing local three-position recovery
  when a long slow section makes its global motion envelope too small. Only independently
  supported adjacent edges gain an allowance; fresh positions, available headings,
  subsonic motion, vertical/gap bounds and the preceding winning chain remain required.
- Add 12 physical trajectory configurations and controls for stale or inconsistent
  motion, invalid reports and a lone fast chord. All positive cases retain 51 of 51
  reports without fabricating reported-velocity credit; maximum sampled errors stay
  below 0.000061 m, 0.0000026 m/s and 0.0000021 Hz.
- The same native positive regression fails on the preceding complete track module:
  only 39 of 51 reports survive, stopping at 780 s before the fast cruise finishes.
- All 80 active tests in the complete native track and physics modules pass using
  the pinned toolchain and real dependencies; one timing benchmark is ignored.
  Full-core LLVM compilation was killed in unchanged `fsci-stats`. Workspace checks,
  release CLI selftest and reference/field replays remain incomplete; no field-accuracy
  improvement is claimed.

### Retain admissible aircraft beyond the last geometric uncertainty probe

- Evaluate speed and distance profiles at their existing relative or physical limit
  when a geometric step would overshoot it. Retain an accepted endpoint or bisect from
  a rejected one, preserving the earlier probes, warm starts, point estimate and
  likelihood cutoff. Nonfinite profile costs are rejected explicitly.
- Extend the established physical short-arc regression to prescribed 28, 32, 36 and
  40 m/s alternatives; add a constrained long-arc likelihood-boundary control.
- A newly resolved closed crossing can remove a false open-range warning and its
  generic generous-floor multiplier. No physical or statistical threshold changes.
- Independent source review and numerical exploration support the mechanism. Native
  formatting, compilation, Clippy, tests, release CLI selftest and reference/field
  replays remain unexecuted after the execution environment disconnected. No native
  regression pass, field-accuracy improvement or performance claim.

### Keep repeated ADS-B timestamps from cycling during catalogue merges

- Resolve discarded processed-store timestamps directly to their final duplicate winner,
  after the existing freshness, non-MLAT and feed-preference selection completes. A stale
  report followed by a better report at the same timestamp can no longer create a cycle
  that hangs new-leg boundary remapping.
- Preserve position selection, duplicate intervals, motion donation and flight-leg rules.
  Add direct remapping and three-store integration regressions covering chained winner
  changes, repeated timestamps, both input orders, relative/Unix times and leg metadata.
- Source review and the local whitespace check passed. Native tests, formatting, Clippy,
  workspace checks, release CLI selftest and reference/field replays did not run because
  the execution environment disconnected. No native pass or field-accuracy claim.

### Recover completed MLAT feeds before accepting a partial offline catalogue

- Upgrade a main-only processed fallback when completed, compatible raw checkpoints contain
  that same main feed and MLAT. The local recovery also applies after an online main-release
  lookup failure, without another network request. Complete processed caches retain priority.
- Reuse the ordinary joint raw-day builder so recovered MLAT-only aircraft, aircraft types and
  altitude calibration reach the catalogue together. Missing, corrupt or incompatible raw
  evidence leaves the existing partial fallback available; main-feed preference, MLAT-disabled
  behavior and fatal final-publication errors retain their existing policies.
- All 66 native production builder, ingest and raw-cache component tests pass. Four positive
  prod/staging and ordinary/jet cases recover a second aircraft absent from the selected
  main-only store and reproduce the fresh joint build's serialized output, with only creation
  time normalized. Nine incompatible/incomplete controls and main-only policy controls pass.
- All four serialized before/after pairs also pass the complete current native track module:
  one old model becomes two, and the recovered MLAT flight retains at least 75 seconds of
  usable support through ordinary track cleaning.
- Full fetch integration regressions are authored and source-reviewed but unexecuted.
  No full data-package/workspace, release CLI selftest or reference/field validation claim.

### Keep observed climb rates when a preferred duplicate omits them

- Recover a missing vertical rate from a fresh, finite, geometrically agreeing duplicate
  during raw-day construction and overlapping processed-store merges. Vertical motion is
  independent of horizontal speed/heading availability. Existing rates, preferred positions,
  feed priority, duplicate intervals, altitude provenance and leg boundaries stay unchanged.
- Four new regressions include 192 compressed-ingest/store-roundtrip cases for climbs,
  descents, uneven spacing, both donor feeds and input orders, with and without horizontal
  telemetry. All 63 native production builder, ingest and raw-cache component tests pass.
- Eight synthetic serialized-data-to-core cases reduce maximum trajectory error from
  38.25-47.87 m to less than 0.036 m and received-tone error from 1.036-2.233 Hz to
  less than 0.0054 Hz. Both recovery paths exactly match the complete-observation model;
  inconsistent finite donated rates still fall back under the existing nearby-motion checks.
- The original raw builder and processed merger fail their positive recovery regressions.
  The complete current track module, with real pinned types, confirms their serialized
  output retains the missing-rate errors under the same current interpolation model.
- Validation uses real production modules and pinned dependencies, not the network fetcher
  or full data package. No complete workspace, CLI selftest or reference/field accuracy claim.

### Retain flight context needed by long Doppler traces

- Expand `locate`'s archive footprint when the retained received trace needs emission
  positions beyond the upper CPA distance plus 15 km. Use the generous time/distance
  intervals and maximum existing speed allowance, with a stable constant-velocity range
  calculation that includes both distance endpoints and outward rounding.
- Preserve the former footprint whenever it already covers the fitted trace, preserve
  terrain's CPA footprint, and share the existing 10 m/s maximum speed allowance between
  catalogue preparation and the no-wind-data search. Matching and confidence gates stay unchanged.
- Three new native core regressions pass. Real fitted 200 and 250 m/s passes at 15 km CPA
  lose coverage to 57.22% under the old 33.75 km crop and fail the existing 60% gate. The
  new 165.64 km and 277.05 km footprints restore full coverage and the full-catalogue
  score. Independent emission geometry, near-sonic, epoch, short-trace and invalid-input
  controls pass in the full core executable with the pinned official Cranelift backend,
  alongside nine existing tone, robust-scoring, measured-wind and two-flyover controls.
- Large fit uncertainties can request substantially larger catalogues. This recovers
  fitted spatial support; arbitrary weather/curvature and the separate 1200 s archive-time
  margin are not made globally complete. The root pipeline wiring test, full workspace
  checks, release CLI selftest and reference/field replays remain unexecuted or incomplete.

### Keep free ridge tracing on an aircraft beside an out-of-band tone

- Select the strongest qualified local peak within each slope's existing profile, reusing
  the guided tracer's in-band vertex, SNR, robust-z and valley-clearance requirements. A
  brighter out-of-band tone's shoulder can no longer hide an eligible aircraft ridge.
- Preserve an eligible original winner exactly and integrate each slope only once. When no
  slope qualifies, retain the original direction only for seed initialization; its SNR/z
  cannot turn an unqualified shoulder into a measured point. Guided selection, thresholds
  and search ranges are unchanged.
- A native analytic-Doppler spectrum regression improves from 40 points over 4.4 s with
  25.854807 Hz RMS error to 401 points over 40 s with 0.032980 Hz RMS error. A shoulder-only
  control verifies that no point or trace is accepted. All 12 trace tests pass.
- All six new tracking, curve-match and tracing regressions also pass in the complete native
  `fdop-core` test executable, built with the pinned nightly's official Cranelift backend and
  real dependencies, including the concurrent source-tone search changes. The LLVM native
  build was SIGKILLed during unchanged dependency code generation; full core production and
  tests pass LLVM metadata checking. Exact-source component Clippy passes with warnings denied
  except dead code from omitted callers. Workspace Clippy was SIGKILLed in unchanged `asupersync`
  before reaching repository crates. Full workspace tests, release CLI selftest and reference/
  field replays remain incomplete. The tracing result does not claim PCM or field accuracy.

### Preserve fitted tone alternatives through the search handoff

- Carry the fitter's generous tone range into `SearchEvent`, using the smallest symmetric
  allowance centred on the best tone that contains the profile and the existing 4 Hz / 4%
  minimum. Short-arc alternatives admitted by the fit can reach exact trace scoring and
  confirmation; constrained profiles retain the original tolerance bit-for-bit.
- Keep the fitted tone, model flags, residual scale, coverage penalties, confidence
  thresholds and atmospheric source-tone conversion unchanged. The same interval reaches
  quick, fine, confirmation, refinement and chance-calibration scoring.
- Add a physical short-arc regression with both lower and higher admitted source tones,
  relative and Unix clocks, the actual measured-event adapter and an explicit comparison
  against the previous clipped allowance. Add a long-arc control for unchanged behavior.
- Nine focused tests pass in the full native core executable using the pinned nightly's
  official Cranelift backend and real dependencies: both new regressions, source-tone,
  robust-tone, measured-wind and two-flyover controls. All four new short-arc cases
  retain full coverage and exact chi below 0.55; the old-tolerance counterfactual refuses
  every case. The long-arc control preserves the original tolerance bits. The ordinary
  LLVM test build was SIGKILLed during code generation. The tested search, fitting, tracking
  and propagation sources remain unchanged after integrating the independent curve-match
  commit `6c7891e`. Full workspace checks, CLI selftest
  and reference/field replays are incomplete; no field-accuracy improvement is claimed.

### Recover supported curve-match locations around rejected coarse centres

- A coarse centre rejected by exact scoring no longer discards its whole retained
  neighbourhood. Search that existing bounded disc before requiring a point from which
  to climb. Preserve successful centres' clocks, scores and refinement priority.
- Retry failed selected centres only in otherwise unspent refinement slots, in coarse
  order; failed attempts consume slots. Apply the same recovery, unchanged scorer,
  physical polish and final ranking to real and decoy clock windows.
- A native two-flight PCM regression changes no candidate into a location 55.813 m from
  the synthetic observer with -0.5 s clock error and two heard passes. Disabled-refinement,
  region, unsupported-terrain, blank-audio and decoy-symmetry controls pass. The existing
  alternative-clock three-flight regression also passes.
- The existing single-move-refinement negative control fails with exactly the same values
  on pristine preceding source and this change; its actual recovery assertions pass.
  Keep that failure visible without weakening assertions. Native component evidence uses
  complete source modules and pinned dependencies; workspace checks, CLI selftest and
  reference/field replays remain incomplete. No field-accuracy change is claimed.

### Reuse completed flight downloads after narrowing the search region

- After the exact raw checkpoint is unavailable, try completed same-feed checkpoints
  whose stored region covers the request, smallest first. Validate the embedded
  coverage and complete gzip stream, retaining exact release/ordered-asset, time,
  aircraft-policy and midnight-context identity checks. Damaged or incompatible
  alternatives cannot hide a later usable checkpoint.
- Keep all raw observations for the ordinary joint altitude and boundary reconciliation,
  then apply the existing final region filter. Existing geoid re-referencing remains
  available; checkpoint contents, the cache format and complete processed-cache
  priority are unchanged. A narrower offline retry can now rebuild a catalogue after
  the larger feed finished but day-store publication was interrupted.
- Add exact/smallest-cache priority, bit-preservation, changed-geoid, incompatible
  identity/coverage and corrupt-cache controls, plus online-ingest reuse and offline
  prod/staging+MLAT reconstruction with both jet policies and no archive opens.
- Source review, formatting of changed Rust hunks and whitespace checks pass. The
  pinned native component compiled the complete production raw-cache, build and ingest
  modules with real dependencies: all 59 tests passed, including the three new covering-cache
  regressions. The same new tests on the preceding loader reproduce both positive recovery
  failures while the incompatible-identity control still passes. The complete fetch
  integration test, workspace checks, CLI selftest and
  reference/field replays remain unexecuted; no field-accuracy improvement is claimed.

### Preserve faster aircraft passes with missing ADS-B headings

- Recover a locally supported faster section even when speed is reported without heading.
  Three consecutive fresh positions must provide agreeing secants, all three positive
  subsonic speed reports must agree with their adjacent chords, and every available
  heading must still agree. Keep the existing gap, vertical and velocity limits.
- Apply the new allowance only to adjacent edges touching a missing heading, after
  preserving all preceding recovery decisions. Retain the earlier winner, its recovered
  missing-speed edges and independently supported parts. Missing headings do not become
  reported velocities; interpolation and report attribution are unchanged.
- The native regression first fails on the preceding implementation at 25 of 38 retained
  reports, then keeps all 38 in 24 physical cases across time directions, flight headings,
  relative/Unix timestamps and missing-heading patterns. Cruise position/velocity and
  Doppler errors stay below 0.001 in their respective SI units. Mixed-missing recovery
  preservation and unsupported-motion controls pass too.
- All 73 active track tests pass in the exact-source native component using the pinned
  nightly and real dependencies; one timing benchmark is ignored. Full core compilation
  was SIGKILLed in unchanged `fsci-linalg`; workspace checks, CLI selftest and reference/field
  replays remain incomplete. No field-accuracy improvement is claimed.

### Prune distant confirmation flights under certified calm weather

- Restore conservative spatial pruning for calm atmospheres whose sound speed varies
  across the weather model or differs from the sound speed used by measurement. Cache
  the certified upper sound speed once per search and round event bounds outward before
  querying the existing complete-path track boxes.
- Preserve the original matching still-air arithmetic and all exact gates, time windows,
  candidate order, scores and budgets. Windy, unknown, malformed and overflowing bounds
  keep the complete scan: wind's projected fitted distance alone cannot certify a physical
  closest-approach radius for every numerical track solution.
- Add focused regressions for conservative bounds, one certificate lookup per index and
  unchanged confirmer results against the unpruned path. Source and mathematical review
  completed; the execution environment remains unavailable. Native formatting, Clippy,
  tests, selftest and reference/field replays have not run. No measured speedup or accuracy
  improvement is claimed.

### Recover radiosonde lookup from damaged station metadata

- Validate the station index before trusting its cache or publishing a replacement.
  Missing features, empty listings and entries without usable US station coordinates
  can refresh online instead of remaining trusted for 30 days. An unusable refresh
  preserves a valid stale listing for the existing fallback.
- Keep usable rows beside malformed entries and validate the shared catalogue before
  applying recording-date eligibility. A valid listing with no historical match remains
  cached and can serve other dates; existing country and legacy identifier rules stay.
- Add three regressions using the existing local HTTP fixture and real cache files for
  refresh, stale preservation, online/offline reuse and mixed valid/invalid entries.
  Source and exact-change review passed. The execution environment disconnected before
  native validation; formatting, compilation, tests, selftest and field replays remain
  unverified. No accuracy or complete quality-gate pass is claimed.

### Preserve accepted speed and distance alternatives in fit/search ranges

- Union every already accepted profile solution into the exported speed and distance
  intervals, as for tone and heard CPA time. Another coordinate's profile can accept
  geometry beyond the original speed/distance sweep bracket; omitting it discarded an
  explanation the fit itself admitted before the catalogue search could consider it.
- Keep point estimates, profile cutoff, solver calls, generous floors and warning logic
  unchanged. Wider valid bounds can increase downstream candidate work within existing
  limits; no confidence-calibration or globally complete region claim is made.
- Add an independently generated short physical pass with 121 retained observations.
  An accepted 40 m/s, 1,068.32 m alternative has residual sum 2.895687 below the unchanged
  24.673421 cutoff, but lies below the original 2,551.21 m distance lower bound. Its native
  regression fails before the correction and passes after it. Diagnostic inspection goes
  from 53 excluded accepted vectors out of 122 to zero; a long supported control is unchanged.
- All 16 active native fit-module tests pass; one existing timing benchmark stays ignored.
  The final core package passes all-targets Clippy with warnings denied and dependency
  linting excluded; pinned formatting and diff checks pass. Full-workspace, CLI selftest
  and reference/field validation remain incomplete.

### Retain observed motion omitted by a preferred duplicate flight report

- Recover missing groundspeed or heading from one fresh, complete duplicate motion pair
  after choosing the preferred position. Require exact coordinates, a shared agreeing
  altitude and no conflicting available heights; processed stores also require the same
  altitude source. Available motion must agree and keeps its exact bits. Invalid values
  remain distinct from missing ones, and separate incomplete donors cannot form a pair.
- Apply the recovery to both raw catalogue building and overlapping processed-store merges.
  Keep original duplicate intervals, position/altitude/flag selection, boundaries and feed
  precedence; raw provenance records the contributing feed. No cache format, dependency,
  motion threshold or downstream confidence gate changes.
- Both new native positive regressions fail on the original builder. All 38 builder tests
  now pass, including 72 compressed-ingest/store-roundtrip cases, 30 refusal cases, and
  exact-value, competing-feed and interval-preservation controls.
- Native checks use the complete production build, ingest and raw-cache modules plus
  verbatim shared definitions in an offline component with real pinned dependencies.
  Full data compilation was SIGKILLed in unchanged `asupersync 0.6.2`, including a lower-memory
  retry. New code follows the pinned formatter; network, full-workspace, selftest and
  reference/field validation remain incomplete. No localization-accuracy claim is made.

### Recover the real engine-tone change after a clustered ridge jump

- After the existing per-side robust refit rejects observations, reuse its masks for
  one additional prefix-sum change-point scan. A short burst on a stray ridge can
  otherwise move the split well past the real RPM change, even after its two tones
  are corrected. Keep the original candidates, inlier mask, split limits and tone
  bounds, and accept the proposal only if its full capped residual score improves.
  Every masked or missing observation still pays its original penalty.
- Add physical retarded-time trace regressions with a 24-of-360-sample ridge burst,
  both rising/falling RPM changes and relative/Unix clocks. All three focused tests
  pass in the actual pinned core package, including after integrating concurrent
  upstream fitting and curve-identity changes. Direct chi is about 1.67327, with
  the true change time and source tones; raw RMS still exposes the contamination.
- Both two-aircraft searches retain the intended core matches, refinement and no
  comparison cut, at 0.122365571 m synthetic error and zero clock error. Tone bounds,
  missing-coverage penalties and wrong-curve controls pass. The added scan has a
  fixed number of passes, not a nonlinear fit at every candidate split.
- Independent source review and changed-hunk formatting pass. A native pre-change
  comparison was not completed after host memory pressure stopped an intervening
  rebuild. Full workspace, release CLI selftest and reference/field replays remain
  unverified; these trace fixtures do not establish field accuracy or calibration.

### Keep qualifying aircraft ridges beside weak high-z interference

- Select the highest-z slope that satisfies both existing tracing gates. A weak peak over
  a tiny noise spread previously won the ranking, then failed SNR and hid an available
  qualifying ridge. Already eligible winning slopes remain identical; when none qualifies,
  preserve the original seed direction and the caller's refusal behavior.
- Keep the same slope proposals, integration, gates and calibration, with no additional
  allocation or dependency. The existing measurement free-trace recovery uses this selector.
- A native analytic Doppler-profile regression returns zero points before the fix and
  401 points across 40 seconds afterward, with RMS below one 0.25 Hz spectral bin. All
  10 trace tests pass, including eligible-winner, nonzero-seed, weak-interference and blank
  controls. This is spectral tracing evidence, not PCM, localization or field accuracy.
- The production change also compiles and passes its physical regression in the actual
  pinned `fdop-core` crate; final module coverage uses an exact-source native component.
  New code follows the pinned formatter. Full workspace checks, CLI selftest and
  reference/field replays remain incomplete.

### Continue a search when an optional MLAT download fails

- A completely ingested and successfully published prod/staging main catalogue now
  survives an optional MLAT stream or ingest failure under the default fetch policy.
  Keep the detailed failed-release error and the missing-aircraft warning in progress
  and final notes. Missing main days, MLAT-only remnants and all final cache-publication
  failures retain the existing error policy.
- Preserve actual feed provenance and raw integrity. A later online request still tries
  the advertised MLAT feed and reuses the completed main checkpoint; a partial archive
  cannot become a raw checkpoint or claim full-feed coverage.
- Add production-path fetch regressions with real/truncated archives for prod/staging
  and both jet policies, recovery and upgrade, both completion orders, a missing main
  on another day, and publication failures. Source review, changed-hunk formatting and
  whitespace checks pass. Native validation stopped when unchanged `asupersync 0.6.2`
  was SIGKILLed before compiling this crate; the new tests have not run.

### Eliminate the emitted-tone search dimension from linear Doppler fits

- At each geometry trial, solve the emitted tone's bounded ordinary-least-squares
  coefficient analytically. The final linear refit searches three nonlinear coordinates
  instead of four; fixed-range and fixed-speed profiles search two instead of three.
  Tone-only fits need no nonlinear solve. Reuse the ratio buffer for residuals, including
  the existing heard-CPA profiler.
- Preserve the robust soft-L1 and explicitly fixed-tone solver paths, physical bounds,
  residual objective, parameter counts used for uncertainty and measurement gates.
  Geometry iterates and profile endpoints can still move because the numerical solver
  has one fewer coordinate; equal objectives do not imply bit-identical estimates.
- All 15 active fitter tests pass in the actual `fdop-core` crate with the pinned nightly
  and core/dependency optimization disabled. The new tests independently verify the
  bounded normal equation, tone-only fits, unchanged robust/fixed-tone paths, and nine
  full/short/one-sided profile cases against the preceding numerical formulation.
  Existing recovery, contamination, profile-endpoint, timestamp and observed-support
  tests pass too.
- Five existing synthesized-PCM measurement checks also pass: deferred/eager diagnostics,
  ordinary detection-to-measurement recovery, independent-emission-phase fast-pass
  recovery, the faint-pass missing-ridge refusal, and support based only on samples
  retained by the solver. No assertions or tolerances were weakened.
- `projected_linear_profile_timing` passes 54 paired comparisons with alternating order
  and an equal-or-better objective requirement on every pair. On this shared Linux
  Intel Xeon Platinum 8573C host, the unoptimized validation build takes 161.008 ms for
  the preceding numerical solves and 89.532 ms with projection (1.798 times faster).
  This is a small fitting-component measurement; release and end-to-end performance,
  CLI selftest, complete workspace checks and reference/field replays remain unverified.

### Preserve the scored flyover through wind-dependent propagation delays

- Retain each exact curve match's emission-time CPA privately. Refinement and the
  along-track ambiguity check previously reconstructed it by subtracting range/343,
  which can miss the visit in wind or substitute a closer return by the same aircraft.
- Keep original lookups bit-for-bit when their time and boundary status still match.
  Otherwise reconstruct the scored
  position and velocity at its retained emission time and the same observer, including
  the original track-end status. A visit outside the supplied track span stays invalid.
  No evidence threshold, calibration, search budget or serialized field changes.
- Add physical climbing-flight regressions at relative and Unix epochs, a closer-return
  case, exact preservation controls, and track-end/missing-span checks, including
  sub-millisecond solutions that straddle the existing interior boundary. Extend the
  existing two-flight wind PCM test to verify metadata from the production scorer.
- All four new visit-recovery regressions pass in the actual `fdop-core` crate on the
  pinned nightly after integrating concurrent upstream track and coarse-search fixes.
  The crate and dependencies were compiled without optimization to fit this host's
  memory. The extended two-flight wind PCM test and existing fractional-clock
  localization test also pass in the earlier exact-source curve/track/physics/spectrogram
  component with real pinned dependencies; its broader run was stopped before completion.
  Default compilation was SIGKILLed in `fsci-linalg`, then in the complete core test crate;
  workspace Clippy was SIGKILLed in unchanged `syn`. Static UBS review finds no actionable
  new issue in production changes; its optional AST-grep rule pack was unavailable.
  No field-accuracy improvement or complete quality-gate pass is claimed.

### Keep genuine flyovers across intermittent speed reports

- Preserve the existing reported-speed and all-missing-triplet recovery passes, then permit
  one further extension when a valid speed report interrupts otherwise supported missing
  motion, or when reported and unreported portions meet. Reuse the existing gap, vertical,
  subsonic and 25 m/s consistency limits.
- Newly permitted mixed reported/missing-speed chords require fresh positional corroboration,
  agreement with available speed/heading reports, and independently supported fresh reported
  motion in the preceding winner. Keep earlier recovery permissions, every retained winning
  report and independently supported separate parts. Complete preceding results remain
  unchanged; missing velocities are not fabricated or credited as reports.
- Add 32 physical coverage, interpolation, Doppler and report-provenance cases across two
  headings, time directions, four report-availability patterns and relative/Unix clocks,
  plus eight preservation cases and refusal controls for unsupported bridges.
- Independent motion/chain calculations retain 38 of 38 reports where the preceding rules
  retain 25 or 32, depending on the missing-report boundary. These are translated arithmetic
  checks, not native Rust measurements. Source review completed; the execution environment
  disconnected during dependency compilation. Native tests, post-change formatting, Clippy,
  workspace/selftest checks, UBS and reference/field replays remain unverified for this change.

### Recover closest approaches whose sampled speed fails the coarse gate

- Extend the existing bounded closest-approach retry to finite proposals rejected by either
  the range or speed gate. A turning or accelerating trajectory can reach its actual closest
  approach at a valid speed even when the approximate proposal is too slow or too fast.
- Keep the retry inside the original neighboring sample interval and reuse its conservative
  path bounds. Reapply the original range and speed limits, explicitly reject nonfinite
  speeds, and preserve every previously accepted valid vote's time and geometry. No grid,
  budget, template, null calibration or confidence threshold changes.
- The native regression loses all four physical cases on the original implementation and
  recovers each with the expected arrival and template after the fix. Independent cubic
  roots verify the true closest-approach time, speed and range. Controls retain exact accepted
  timestamps and refuse truly invalid speed/range or clipped-window cases.
- All 16 focused curve tests and 68 active track tests pass in the pinned exact-source native
  component; one existing track benchmark is ignored. Component Clippy passes with warnings
  denied except unused declarations from omitted callers. New code follows the pinned formatter.
- The existing grazing PCM test still fails at 6.2907996 nats against the unchanged 6.9-nat
  heard threshold. An immutable upstream `051a168` component produces the identical score
  and failure; no fixture or scoring threshold is adjusted. Full workspace checks, CLI
  selftest and reference/field replays remain incomplete, so no field-accuracy claim is made.

### Preserve supported fast turns in flights dominated by slower reports

- After the existing faster-chord recovery fails, require independent turning-arc support
  at both endpoints of that exact report pair. Reuse the established velocity residual and
  strict interval below 30 s, with finite positive subsonic speed/heading reports and the
  original vertical bounds. No other report can vouch for the edge or excuse its own heading.
- Preserve direct-chord successes, complete original chains, every original winning report
  and separately supported parts. The fallback uses two stack positions, with no new
  per-track allocation, dependencies, thresholds or confidence changes.
- The native physical regression fails on the original code at 29 of 38 retained reports.
  All four direction/time-reversal cases now retain all 38, with maximum analytic position
  error 2.549027 m and received-frequency error 0.350646 Hz at a 200 Hz source.
- All 68 active native track tests pass; one existing benchmark remains ignored. New
  bad-report and gap controls pass, as do the concurrently added mixed-speed regressions.
  Correct their unsupported-chord fixture after reproducing its failure on untouched
  upstream: the old endpoint could already win a legacy tie. Keep the expected result and
  add prerequisites proving that the replacement sample needs additional motion support.
  The complete production modules compile with real pinned
  dependencies in an external component; full workspace, CLI selftest and reference/field
  validation remain incomplete. New code is formatted; pre-existing formatting differences
  remain. These are synthetic reconstruction results, not a field-accuracy claim.

### Preserve faster flyovers when only part of a flight reports speed

- After the existing track recovery, a still-incomplete leg with mixed velocity
  availability can retain adjacent missing-speed chords corroborated by three consecutive
  positions. Reuse the existing 25 m/s velocity-consistency, vertical-motion, gap and
  subsonic limits, without widening the whole leg's speed envelope.
- Keep every report in the preceding winning chain and preserve independently supported
  separated parts. Finite or infinite speed reports cannot supply missing-motion support.
  Entirely reported and entirely missing legs retain their original recovery paths;
  search scoring and confidence thresholds are unchanged.
- Add eight physical builder cases with analytic position/frequency assertions, plus
  controls for isolated jumps, unsupported motion and separated coverage. Independent
  scalar-motion arithmetic retains 25/38 reports before recovery and 38/38 after it in
  both time directions; this is not a native Rust or localization result.
- Source review and pre-outage whitespace checks completed. Registry TLS failures and
  execution-environment loss prevented native validation. Formatting verification,
  Clippy, workspace tests, selftest, UBS and reference/field replays remain incomplete;
  no measured interpolation error or field-accuracy improvement is claimed.

### Recover completed flight downloads during a release lookup outage

- When online ADS-B discovery fails and no processed catalogue qualifies, rebuild the
  day from verified completed raw feeds and cached release metadata. This shares the
  offline reconstruction path, including cross-feed altitude and aircraft-type recovery.
- Retain processed-cache priority, main-feed requirements, feed and jet policies,
  geoid conversion, midnight coverage and atomic publication. Report the discovery
  outage and unchecked newer feeds. Without a verified main feed, return the original
  discovery error; a final cache-write failure remains fatal.
- Add compressed-source recovery regressions across 16 main-feed, jet and MLAT
  combinations, requiring exact flight contents, unchanged checkpoints and manifests,
  visible warnings and subsequent cache reuse. Extend invalid-identity, MLAT-only,
  local-manifest failure and publication-failure controls to online outages.
- Source review, changed-hunk formatting and whitespace checks pass. Native data
  tests are pending dependency compilation, with intermittent execution-host
  disconnections; no native recovery, live outage or field-accuracy claim is made.

### Recover turning flyovers that enter hearing range between sampled reports

- When a coarse curve-match proposal fails its range gate, use a conservative bound
  on the neighboring Hermite segments to permit one bounded closest-approach retry.
  Reapply the original local range and speed gates; every originally accepted vote
  keeps its time and geometry. The retry never extends the sampled clock interval.
- Reuse the existing Bézier hull arithmetic for interval bounds, prepared once per
  coarse sample outside the cell loops. Distant cells skip the exact retry. Full-track
  bounds retain their original traversal and arithmetic; invalid bounds fail open.
- Add physical mirrored-flight regressions with reports at 8010/8000.1/8010 m, all
  outside the unchanged 8 km reach. Independent Hermite arithmetic places the actual
  closest approach at 7998.425930 m between reports. Controls cover genuinely outside
  passes, unchanged accepted timestamps, speed limits, clipped windows, track gaps,
  interval containment and full-bound equivalence.
- The native regression fails against the original production code and passes with
  the fix on the pinned nightly. All 13 focused geometry, interval-bound, ownership
  and timestamp-preservation tests pass in an exact-source component using the real
  pinned dependencies. It compiles the complete curve, track, physics and spectrogram
  modules; it does not cover the optimizer, full pipeline or CLI.
- The initial full core build was SIGKILLed in unchanged `fsci-linalg`. Whole-workspace
  checks, selftest and reference/field replays remain unverified; focused synthetic
  recovery does not establish field accuracy.

### Keep cached flight catalogues usable during a release lookup outage

- Defer an online ADS-B release-discovery error until the existing partial day-cache
  policy has checked for a readable covering main-feed catalogue. Reuse an eligible
  catalogue with an explicit warning that newer or additional feeds could not be checked.
- Preserve feed preference, aircraft and jet coverage, time/region coverage, midnight
  context checks and the existing missing-feed warnings. Without an eligible main cache,
  return the original discovery error, even when missing days are otherwise allowed.
- Add regressions using real compressed stores across eight feed/MLAT/jet combinations,
  plus absent, MLAT-only, corrupt, spatially/temporally incomplete, uncertified-jet and
  unverified-midnight caches. They require unchanged cached bytes and flight provenance.
- Source review and whitespace checks completed. Native data-package builds were
  SIGKILLed in unchanged dependencies: first `syn` 2.0.119, then `asupersync` 0.6.2
  after the environment recovered. Neither reached the tests. Full quality checks,
  end-to-end recovery and recording-accuracy results remain unverified.

### Keep distinct recorded flyovers when their extrapolated curves overlap

- Restrict the curve match's shared-pixel test to recorded frames and valid received
  fundamental rows. Shared harmonics must lie within the actual frequency image for
  both paths. Unobserved extrapolation can no longer suppress a distinct visible ridge.
- Preserve the precomputed overlap lookup for fully visible harmonic ranges, the
  existing 40% sharing threshold, scoring order, coverage rules, budgets and calibration.
  The helper borrows existing paths and adds no per-pass pixel allocation.
- Add physical head/tail regressions and frequency/time boundary controls, including
  genuine duplicates, complete visibility and missing path samples. Independent JavaScript
  arithmetic gives 25/61 and 27/61 theoretically overlapping frames but only 11/46 and 12/46
  recorded overlaps; both physical passes retain the unchanged two-sided coverage floor.
- Native Rust checks, formatting, Clippy, selftest, UBS and reference/field replays remain
  unrun because the executor is unavailable. Arithmetic and static review do not establish
  native integration, end-to-end localization, timing or field accuracy.

### Preserve fresh ADS-B positions when duplicates are stale

- In raw day construction and overlapping cached-day merges, prefer a fresh position
  to one readsb marks stale or estimated. Among equally fresh reports retain the
  established non-MLAT and feed priorities; stale-only data stays usable.
- Keep the original duplicate groups, observed timestamps, flight-boundary remapping,
  altitude-donation rules, clipping flags and cache format. This prevents a preferred
  feed's stale coordinates from discarding an available fresh trajectory.
- Add compressed-ingestion and raw/processed-cache regressions, including reordered
  feeds, same-feed duplicates, both sides of the 50 ms interval, 30 s leg boundaries
  and all-stale ties.
- Source review completed. Native validation was interrupted during dependency
  compilation when the execution host became unavailable; no test pass or measured
  recovery is claimed. Full workspace checks and real-recording replays remain unrun.

### Seed fine-grid recovery when exact geometry falls between samples

- Preserve original fine-grid successes and the earlier rejected-trace fallback. When no
  geometrically eligible node exists, reuse the joined centre inside the existing 12%
  quick-check speed/range envelope to seed one bounded spatial polish.
- Keep the same envelope during exploration, then require the original zero-slack geometry
  and trace gates for every accepted point. Interior CPA, gap, shared-clock, region,
  coverage, grid-extent and fine-seed budget limits remain unchanged.
- Add a physical two-flight regression at relative and reflected Unix epochs, requiring
  both actual tracks within 2 m and 0.05 s. Extend the existing physical/search-limit
  controls to the new seed, including an impossible distance interval.
- Native validation did not run: the shared build disk was full and the executor then
  became unavailable. Formatting, Clippy, workspace tests, selftest, UBS and reference/field
  replays are unrun; no native recovery, timing or field-accuracy result is claimed.

### Recover close flight pairs that fit between the fine grid's sample points

- Preserve every successful original fine grid exactly. If all nodes fail their trace gates,
  reuse the best geometrically eligible node's already computed rejected fit as a seed for
  the existing bounded spatial polisher. Probes stay within the original grid and requested
  region, and only points passing every original geometry, clock, coverage and trace gate
  can become candidates. No extra clock/grid construction is needed to retain the seed.
- The existing fine-seed allowance and truncation behavior remain in force. Failed grids can
  add up to 64 eight-direction polishing iterations, so runtime is not claimed unchanged.
- Two twenty-second physical flyovers at 88/95 m/s and about 292 m closest range, with the
  recording start supplied, previously
  joined and passed the quick check but produced no fine survivor in a valid 120 m region.
  With the unchanged default 100 m grid, both zero-epoch and reflected Unix-epoch cases now
  recover both actual core aircraft within 0.203810/0.204260 m, at the correct clock, with
  refinement and no truncation.
- All 118 active native search tests pass, with three annotated benchmark/resource tests
  ignored. New controls preserve bit-exact old success and clock, speed, gap, coverage,
  reversed-curve, region, grid-extent and budget limits. Core Clippy passes with warnings denied.
  The unchanged native engine selftest retains 1.520666 m error, 75 m radius, +0.014271 s clock
  error, four measured events and both intended aircraft. UBS reports no critical findings;
  changed formatting introduces no differences from the existing baseline. Reference/field
  replays and full workspace/release-CLI validation remain incomplete; these are synthetic results.

### Preserve a supported faster pass within a flight dominated by slower reports

- Keep the original median-derived track envelope, then allow an incomplete winning chain
  to extend through a faster chord only when both endpoint speed/heading reports independently
  support its observed motion within the existing 25 m/s consistency limit. Reports must be
  positive and no faster than the nominal sound speed; existing vertical and gap bounds apply.
  The longer chain retains every original winning report and cannot absorb independently
  supported separated parts. Complete original chains and missing-speed recovery are preserved.
- A physical 45-to-145 m/s flight at 20 s report intervals previously retained only 25 of
  38 reports and ended at 480 s, discarding the later flyover. Four accelerating/decelerating
  cases along two headings now retain all 38 reports through 740 s, with maximum analytic
  position error 0.0000599 m and received-frequency error 0.00000792 Hz.
- All 62 active native track tests pass, including new local-motion refusal and separated-part
  controls; one timing benchmark is ignored. Core Clippy passes with warnings denied. The
  native engine selftest passes at 1.520666 m error, 75 m radius, +0.014271 s clock error and
  both intended aircraft. These checks do not establish field accuracy or a full workspace/
  release-CLI build; reference and field recordings have not been replayed.

### Recover short contrast flyovers at the recording's real boundaries

- After all five existing short-window recovery stages, reuse the short survey's contrast
  image in bounded true-edge crops. Compact ordinary and enabled fast templates keep their
  existing strong line, full-template coverage guards and continuous-ridge corroboration.
  Preserve original candidates, observed-ridge ownership, shared budgets and event limits.
- Wire the final stage into recording measurement with `from_contrast` and expanded-search
  provenance. Every seed still needs ordinary refinement and all measurement gates,
  including eight seconds of approach and recede evidence.
- A physical 450 Hz/88 m/s/250 m source under a 20 dB level swell is missed by all earlier
  stages at both 9.13 s and 110.87 s in a 120 s recording. The final stage recovers those
  passes at 250.046937 m and 250.072481 m, with 0.013971 Hz and 0.026874 Hz RMS respectively.
  Repeated ownership keeps one aircraft. The exact-source pipeline regression fails on the
  previous implementation and passes at both ends with the added stage.
- Three new detector tests, six related detector checks and five recording-measurement
  checks pass. Core and recording-component Clippy pass with warnings denied. The unchanged
  native engine selftest passes at 1.520666 m error, 75 m radius, +0.014271 s clock error and
  both intended aircraft. UBS reports no critical findings; changed formatting introduces
  no differences from the existing baseline.
- The previous no-swell tail assertion requires an added event even though the original
  detector already measures all five tail cases accurately; it remains unchanged. Reference
  and field recordings remain unreplayed. This is synthetic recovery evidence, with full
  workspace/release-CLI validation incomplete.

### Recover supported short flyovers from the remaining contrast evidence

- After all four existing short-window recovery stages, use the short survey's existing
  contrast image for complete compact ordinary/fast paths when a second aircraft is still
  missing. Preserve earlier candidates, accepted-ridge ownership, shared budgets, detection
  and event limits, the strong line and continuous-ridge corroboration.
- Send recovered seeds through ordinary refinement and measurement, carrying `from_contrast`
  and the existing expanded-search provenance into the recording pipeline and its warning.
- Add a physical 120 s PCM regression with an inverse-range 450 Hz/88 m/s/250 m pass under
  a 20 dB recording-level swell. Main detection and all four preceding recovery stages find
  no aircraft. The new stage measures 450.009987 Hz, 88.016016 m/s, 250.227703 m and
  60.129611 s, with 0.051412 Hz RMS and 340 trace points. The unchanged pipeline integration
  test also fails with zero aircraft against the previous production stage sequence.
- All three new native detector tests and twelve related controls pass, including weaker continuous-support refusal,
  noise/steady/reversed controls, repeated ownership and exact remaining-limit behavior.
- The exact-source recording-measurement component passes 10 of 11 integration tests.
  Its existing ordinary-edge fixture at 110.87 s still fails on both the current and the
  previous four-stage pipeline with identical native libraries; the assertion is unchanged.
  Core Clippy and Clippy on the exact-source recording-measurement component both pass with
  warnings denied. Thresholds and confidence rules are unchanged; real recordings remain
  unreplayed, and whole-workspace/release-CLI validation is incomplete.

### Recover correct flight pairs through a contaminated engine-tone change

- Robustly refit the two source tones at the existing selected change point for an
  already flagged model-misfit event. Keep the original fit and use the alternative
  only when it improves the same capped residual objective. A segment that trims no
  finite observations keeps its original coefficient exactly.
- Preserve split selection, source-frequency bounds, missing-coverage penalties, quick
  scoring and confidence thresholds. Raw RMS still reports the contaminants, and chance
  calibration uses the same robust scorer.
- Add native physical confirmation and two-aircraft search regressions with a 121/131 Hz
  power change and 6.7% stray ridge samples. Before the correction, the actual aircraft
  cannot confirm; the rising-tone search lands 142.548307 m off with -1.0 s clock error
  and zero core matches. Both corrected tone directions recover both actual core matches
  within 0.122366 m and zero clock error, retaining refinement without truncation.
- All 115 native search tests pass, with three annotated benchmarks/resource tests ignored.
  Controls retain exact clean-fit behavior, wind/source-tone bounds, wrong-curve rejection
  and full missing-data penalties. Focused core Clippy passes with warnings denied.
- The unchanged native synthetic-audio engine selftest also passes: 1.520666 m error,
  75 m radius, +0.014271 s clock error, four measured events and both intended aircraft.
  Validation uses the pinned nightly and locked dependencies; the standalone selftest
  entry point does not establish a full release CLI build. Reference and field recordings
  have not been replayed, so no field-accuracy or confidence-calibration claim is added.

### Keep observed ADS-B geometry when constructing a day from duplicate reports

- Prefer an observed non-MLAT position over an explicitly MLAT duplicate before a day
  store is published, even within the same feed. Retain feed rank for equal position
  quality and the original fallback when no better observation is available.
- Preserve the existing rank-driven duplicate groups. Carry ground/new-leg events through
  separate timestamp remaps, then apply the unchanged gap thresholds to the selected
  reports' observed times. Preserve coherent altitude donation and the store/cache formats.
- Add real gzip/tar and raw-checkpoint regressions. The unchanged physical test fails
  on the preceding builder with 1118.0 m trajectory error; all 48 combinations now retain
  the exact canonical ADS-B points within 0.01 m of truth. Controls cover duplicate chains,
  altitude evidence and boundary consistency through a subsequent store merge.
- All 49 native build/ingest/raw-cache component tests pass with original production
  modules and dependencies verified against the repository lockfile. The complete data
  package remains unvalidated after its earlier `asupersync` compiler SIGKILL. This is
  synthetic trajectory recovery, not a recording-location accuracy result. Existing
  processed day stores are not automatically rebuilt; fresh builds and reconstruction
  from saved raw checkpoints use the correction.

### Preserve preferred-feed geometry across overlapping cached days

- Retain joined points' unambiguous feed origins before combining leg-level source labels.
  After the existing per-position MLAT comparison, use prod, staging, then mlat preference
  when both origins are unambiguous. Mixed or unknown origins preserve the legacy tie.
- Select within the existing duplicate intervals, with unchanged join limits, ground and
  new-leg boundaries, clipping flags and timestamp remapping. Unjoined legs retain their
  original allocation; the store format and observed position flags are unchanged.
- Add real gzip/tar ingestion-to-merge regressions for displaced overlapping positions,
  missing or blank position-source fields, all known feed pairings, both store orders,
  nearby timestamps, explicit position quality, ambiguous origins and three-store joins.
- Native before/after: the preceding merger retains a position 1118.0 m from the known
  trajectory. The unchanged regression now passes all 36 combinations, requiring every
  point within 0.01 m of truth and exact equality with the canonical point sequence.
- All 45 native component tests pass: 27 build, 12 ingest and six raw-cache tests. They
  compile the full original modules and tests with real dependencies, each verified against
  the repository lockfile. Full `fdop-data` compilation was SIGKILLed in `asupersync`, so
  HTTP/fetch integration and full-package Clippy remain unvalidated. Component Clippy
  reports only unused private entry points whose fetch consumers are outside that target.
  This is synthetic trajectory evidence, not a geolocation or field-accuracy result.

### Keep hillside flyovers joinable when the recording clock is less certain

- For a climbing or descending track above different observer terrain, compute the coarse
  fitted-curve centre from the actual source-to-observer vector. A broad clock window can no
  longer admit an erroneous closest-approach assumption that separates two valid flyovers'
  recording clocks before exact scoring.
- Reuse the existing propagation formula without adding a sampling or retry pass. Preserve
  flat-terrain and zero-vertical-motion calm arithmetic, wind handling, physical gates,
  budgets and confidence thresholds.
- Add a physical two-aircraft search regression for known and wider clocks, at relative and
  Unix epochs, with flat-terrain and level-flight controls. It requires both correct core
  matches, a location within 75 m, clock error below 0.2 s and no truncation.
- Native before/after: the preceding source loses the hillside pair at a ±60 s clock window
  (six hypotheses per aircraft, zero joined pairs), although the known-clock case passes.
  The correction passes all twelve searches; the recovered wide-clock cases are within
  1.159 m and 0.003 s at both epochs. Control results are unchanged. These are synthetic
  search results; reference and field recordings have not been replayed.
- The final source passes all 112 search and 59 track tests; four annotated benchmarks or
  resource tests remain ignored. Validation uses pinned nightly-2026-08-31 and locked
  dependencies through RCH, one build job, and command-line optimization overrides for
  `fsci-linalg`, `fsci-special` and `fsci-stats` under the available build memory.
- The unchanged native `src/selftest.rs` also passes the complete synthetic-audio engine
  chain: 1.520666 m error, 75 m radius, +0.014271 s clock error, four measured events and
  both intended aircraft. Focused core Clippy (`--all-targets --no-deps`, `-D warnings`)
  passes. The standalone selftest entry point does not establish the full release CLI
  build; no reference-recording or field-accuracy claim is added.

### Recover valid pairs from failed fine-grid representatives

- Retain deterministic alternatives within each 1 km / 20 s fine-stage cell. Finish
  every original representative before retrying failed cells, stop a cell at its first
  valid grid and preserve successful originals. Exact duplicate seeds consume no retry.
- Count every additional grid against the remaining `max_fine` budget and in
  `funnel.fine_scored`; warn and fail the existing margin gate when real alternatives
  remain unchecked. Keep the physical scorer, grids, gates and confidence thresholds.
- Add a physical two-aircraft fine-stage regression with coherent contamination in
  the quick trace subset, plus deterministic-order, budget, duplicate and bounded-batch
  controls. The test requires the alternative to recover both actual source tracks.
- Native validation: all eight fine-stage selection, ranking and recovery tests pass
  on pinned nightly-2026-08-31 with locked dependencies. RCH used one build job and a
  command-line `fsci-special` optimization override after the standard-profile compiler
  was killed before tests. No field-accuracy or performance claim is made.

### Keep the physical pass identity through wind-dependent search refinement

- Retain the geometric CPA emission time when a match uses a moving medium. Confirmation,
  per-event clock checks, locked refits, spatial refinement and event-plot weather lookup
  now use that original pass rather than subtracting the calm-air `d/c` delay from its
  wind-adjusted arrival time. Calm arithmetic and serialized report fields are preserved.
- Add a returning-aircraft regression at relative and Unix clocks. In its supported
  long-range/high-wind search case, the old seed misses the prior CPA by over 30 seconds
  and excludes the whole track. The retained identity recovers the separate return while
  still excluding the already matched pass. Routine wind/calm and serialization controls
  cover compatibility; this is synthetic search evidence, not audio or field validation.
- The exact-source search/track/physics component passes 167 tests with no failures and
  four ignored benchmarks. Four existing numerical-fitter tests are outside that component.
  Workspace checks, release selftest and reference/field replays remain incomplete.

### Preserve independent aircraft when archive metadata has blank IDs

- Treat an empty or whitespace-only metadata ID as missing before applying the existing
  archive-member filename fallback. Unrelated aircraft no longer share a blank feed-merge
  key and lose simultaneous reports as duplicates. Nonblank metadata keeps its existing
  precedence, case normalization and non-ICAO prefix.
- Add a real gzip/tar ingestion-to-store regression covering two simultaneous aircraft
  with absent, malformed, blank and authoritative IDs. Each case requires two flight legs,
  all eight original positions and zero duplicate or feed-merge losses.
- This repairs fresh ingestion; previously built day stores need fresh source ingestion
  to recover aircraft already merged under an empty key.
- All 36 exact-source ingestion/store-builder component tests pass natively with pinned
  Rust and checksum-verified dependencies. Unrelated data modules, workspace checks and
  recording replays remain outside this result; it does not establish field recovery rates.
  The identical new regression fails against the original production ingester: one flight
  leg survives where two independent aircraft are required.

### Recover an eligible shared clock after an event fails at the aggregate minimum

- At gated fine-grid evaluations, preserve the original clock and evaluation sequence
  whenever its per-event fits are eligible. Otherwise retain the best eligible clock
  already examined and polish only its neighboring scan interval.
- Reuse the same per-event gate as fine-grid selection; reject windows with no eligible
  sample without another scan. Keep a known eligible clock if local polishing misses it,
  and recompute the returned clock's trace fits before building the candidate.
- Leave quick screening, ungated diagnostics and confidence refinement on their existing
  objective. No physical gates, search grids, acceptance thresholds or confidence
  calibration changes.
- Add three scalar regressions for exact successful/invalid-only callback preservation,
  local recovery and final-fit restoration, and retention of a narrow eligible sample.
  Equivalent scalar checks passed separately; the added Rust tests, workspace checks,
  selftest and recording replays remain unrun because the execution environment is offline.
  These selection checks do not establish compilation, pipeline recovery or field accuracy.

### Keep valid fine-grid alternatives when the aggregate winner fails an event

- Apply the existing per-event trace-fit and coverage gates before ranking fine-grid
  points. A low aggregate loss from one well-fit aircraft can no longer erase a nearby
  point that explains both seeding aircraft.
- Preserve each seed's already valid minimum, strict loss comparison and traversal-order
  ties. No grid, budget, acceptance threshold or confidence calibration changes.
- Add focused selection regressions for invalid low-loss winners, valid alternatives,
  boundary gates, NaN rejection and equal-loss stability.
- Native Rust checks, selftest and recording replays remain unrun for this change: the
  execution environment went offline during the pinned dependency build. Source review
  and scalar selection checks do not establish compilation or field accuracy.

### Recover valid locations after a rejected join representative

- A failed quick check no longer rejects every compatible seed in the same flight-pair,
  600 m / 20 s cell. After the original event-pair passes finish, try alternatives in their
  original traversal order until that cell has a passing representative.
- Preserve successful representatives and the original event-pair comparison priority.
  Reuse the same physical gates and spend only the remaining global quick-check allowance;
  count every added attempt. Unchecked alternatives produce an explicit budget cut and
  fail the existing margin gate. No grids, thresholds or budget limits change.
- Stream recovery in bounded batches, skip exact consecutive duplicate hypotheses and
  joined midpoints, and release the clouds before fine scoring; do not collect raw pairs.
- Add physical close-pair recovery at zero/epoch clocks, a three-aircraft original-priority
  regression and controls for successful-cell ownership, exact exhaustion reporting,
  duplicate geometry and bounded delivery. Search grids and ordinary event gates stay
  unchanged. These synthetic event-trace checks do not run the FFT/fitter or field media.
- The identical physical test fails against the previous committed search with no location.
  Both new full-search cases recover the intended core aircraft within 0.17 m, with the
  correct recording clock, one additional quick comparison and no budget cut.
- Native search component: 95 passed, 0 failed, 3 ignored; four existing actual-fitter tests
  remain excluded. Independent review verifies the compiled production/source hashes.
  Patch whitespace passes; workspace formatting reports only previously recorded differences.
  Full workspace checks, release selftest and reference/field replays remain incomplete.

### Recover fast passes from the contrast-first survey

- Append fast full-length and fast edge banks on the existing contrast-first image, after
  every original stage. A curve revealed by broadband-background suppression can now use
  the same supported fast templates as the original survey image.
- Reuse the live residual mask, remaining proposal allowance and detection slots, strong
  line, harmonic grouping and edge coverage/coherence guard. Earlier candidates retain
  their priority and existing family relationships. New candidates carry `from_contrast` and keep the
  pipeline's existing expanded-measurement provenance; no thresholds or caps change.
- Add six regression groups for physical analytic log images, previous-stage preservation,
  proposal/slot exhaustion, ownership, disabled banks, negative signals, sparse edge
  rejection and harmonics. The old detector loses the interior and both edge fixtures;
  the new fast-contrast stage recovers one accurately seeded candidate in each.
- Eighteen selected detector/physics component tests pass with genuine pinned Rust and
  dependencies, including all six new groups. These analytic image tests do not execute the production FFT or fitter.
  Full workspace checks, release selftest and reference/field replays remain incomplete;
  no PCM-measurement, field-accuracy or whole-recording performance claim is made.

### Retain candidates supported by weather at the observer

- Replace aircraft-column speed and reach rejection with conservative whole-provider
  envelopes. Without a certificate, clip the cross-track scan to the finite requested
  region. Every proposed observer uses its own weather and wind frame for the existing
  geometry and recording-clock checks; the old column can propose but cannot reject.
- Probe actual weather-dependent range intervals when a narrow permitted annulus falls
  between regular samples. Preserve uniform calm arithmetic, terrain retries, counted
  hypothesis budgets, exact scoring and confidence thresholds. A constant local ENU wind
  is evaluated in each observer's ECEF frame.
- Add twelve complete synthetic pair recoveries across three physical scenarios, two
  epochs and certified/unknown providers. Include a fast pass using the fitter's actual
  uncertainty floors and pipeline wind allowance, wrong-weather rejection and exact
  storage-budget counts. Keep bitwise calm-cloud compatibility; update only the obsolete
  premise that certified constant weather needs as many queries as an unknown provider.
- The new regression passes natively with errors below 0.4 m and 0.005 s. Unchanged tests
  against the prior search fail with zero hypotheses for the second aircraft. The unusually
  precise direct-API range case uses a 2 m fine grid; the floor-compatible case uses defaults.
  The exact production search component passes 91 tests with no failures and three ignored
  benchmarks, using genuine pinned Rust and dependencies. Four existing tests requiring
  unavailable numerical fitting crates are excluded. Whole-workspace
  checks, release selftest and reference/field replays remain incomplete; no field claim.

### Stabilize path averages and certify conservative weather envelopes

- Expose optional sound-speed and wind bounds over each provider's complete profiles.
  Standard, gridded, scattered and surface-adjusted weather derive them from the actual
  resampled columns; shared fallback profiles preserve the certificates. Unknown or
  numerically uncertifiable providers return no bound instead of trusting sampled weather.
- Compute column path averages from endpoint-cell slopes and the integrated middle in
  constant time. This removes cancellation between large extrapolated cumulative values
  while retaining the existing minimum averaging interval and constant tail extension.
  Evaluate the boundary-layer integral without squaring its depth-sized interval.
- Add seven native regressions for ordinary-path agreement, extrapolated paths, exact grid
  boundaries, interpolation, adjusted profiles and invalid inputs. Independent review exposed a nearly cancelled
  adjusted slowness denominator; account for roundoff before that subtraction and protect
  the exact counterexample. No search or confidence threshold changes.
- The actual atmosphere/track/propagation/geodesy component passes 82 tests, with none
  failed and one timing benchmark ignored, using pinned nightly and genuine pinned serde.
  The shared weather wrapper's exact production-source regression separately passes.
  This also validates the earlier denser-report and corrected-fast-segment regressions.
- Atmosphere rustfmt and patch whitespace checks pass; unrelated workspace formatting
  differences remain. Full workspace checks, release selftest and reference/field replays
  remain incomplete without genuine RCH and pinned numerical dependencies. Component
  checks do not establish field accuracy or whole-recording performance.

### Retain separated fast corrected-height segments without speed reports

- Reuse the existing position-supported motion envelope when attaching independently
  valid corrected-height portions to preferred models. Missing groundspeed no longer
  reinstates the unrelated 200 m/s default after retained positions established fast motion.
- Infer only from the original preferred models' selected samples, with at least three
  reports and the existing secant, gap, vertical and subsonic checks. Require NaN-only
  groundspeeds on both sides; preserve the former envelope for other reports.
  Keep original models, keys and gap separation intact; appended portions cannot raise
  the envelope and discarded positions cannot contribute speed evidence.
- Add physical head/tail regressions at 100, 215, 245 and 270 m/s, exact model preservation
  and Doppler checks, plus unreachable, discarded-rival, insufficient-support and report
  controls. Asymmetric finite-report cases independently protect both eligibility guards.
- Independent WGS84 arithmetic confirms the former rejection and supported reach of both
  fast portions; it does not establish native test success. New Rust regressions remain
  unrun. Pinned rustfmt parses the source and new-line formatting is checked, while
  pre-existing differences remain. Workspace checks, release selftest and real-recording
  replays remain incomplete; no field-accuracy or performance claim is made.

### Use the observer's calm-air path for raw-spectrogram votes

- Map a calm pass's speed, distance and arrival time with its candidate observer's
  path-averaged sound speed. The coarse curve matcher previously sampled that medium
  but retained the region-centre reference column whenever wind was zero.
- Add a physical elevated-observer regression comparing each encoded vote with
  wave travel and equivalent fitted geometry at relative/Unix clocks. Retain a
  constant-medium bit-comparison across straight, turning and track-boundary cases.
  The former varying-medium compatibility expectation now follows the actual path.
- Keep the physical gates, wind mapping, exact scorer, amplitude/null models and
  confidence rules. Independent WGS84/retarded-frequency arithmetic reproduces the
  clock and template mismatch; new native regressions remain unrun.
- Fix only new-line formatting from this change and the preceding search regression.
  Rustfmt parses both changed files; pre-existing formatting differences remain.
  Workspace checks, release selftest and reference/field replays remain incomplete.

### Use the candidate observer's calm-air medium before the clock join

- Calculate a calm hypothesis's arrival time using the path-averaged sound speed
  already sampled at that candidate observer. The old branch instead reused the
  column beneath the aircraft, even though exact trace scoring uses the observer.
- Preserve uniform calm arithmetic, coarse geometry, uncertainty intervals, gates and
  budgets. This branch now uses the candidate observer's path average consistently
  even when the aircraft and observer occupy different weather columns.
- Add a physical two-flight regression with uniform-weather controls, narrow region,
  the existing one-second event tolerance, relative/Unix clocks and the complete
  pair search. Independent geodesy/clock arithmetic reproduces the original exclusion;
  the authored native regression has not run after dependency-build interruptions.
  Workspace checks, release selftest and real-recording replays remain incomplete.

### Try compact ordinary-speed passes at true recording boundaries

- Append a final ordinary-speed edge stage after measured short-interior recovery, only
  while fewer than two independent aircraft remain. Reuse the half-second survey's bounded
  true-edge crops, base/edge coverage guard and compact primary-speed template domain.
- Share the original proposal and detection limits, accepted-ridge ownership and physical
  measurement gates. Preserve the earlier stages and mark all new measurements as past the
  old line. Broaden the incomplete-recovery warning to include the final boundary stage.
- Add physical attenuation-sweep regressions requiring newly usable passes at both ends,
  unchanged earlier observations and strict recovered geometry. Add negative-signal,
  ownership, shared-limit and root pipeline/provenance coverage.
- Validation remains source review and added-line whitespace checks: the execution host is
  unavailable. New Rust tests and formatting, workspace Clippy/tests, release selftest and
  reference/field replays have not run. The new recovery assertions are unverified, and
  no field-accuracy, recovery-rate or timing improvement is claimed.

### Preserve whole fast flyovers when valid position sampling becomes denser

- Retry the existing position-supported speed envelope when a missing-groundspeed chain
  is incomplete. Accept a longer chain only if it retains every report of the original
  usable winner; keep the former empty-model recovery and reject displacement of a rival.
  Preserve the original selection when separated supported parts could otherwise be swallowed.
- Add chain-level regressions for denser genuine reports at multiple times, headings and
  epochs, forward/reversed preservation of separated support, plus model-level checks of
  complete coverage, position, velocity and received
  Doppler at 215, 245 and 270 m/s. Retain the existing invalid-motion and finite-report controls.
- The position-consistency, subsonic, gap, vertical-motion and confidence limits are unchanged.
  Both searches consume the recovered track through the existing shared builder.
- Independent JavaScript arithmetic with WGS84 projection reproduces the loss and restores
  complete support in 32 positive cases, preserving four displaced rivals and both directions
  of the separated-support control.
  This is a numerical cross-check, not a Rust test pass.
- New Rust regressions have not run because the execution host disconnected. Initial workspace
  formatting found existing differences; offline dependency resolution lacked pinned fsci-fft.
  Clippy, native tests, release selftest and reference/field replays remain unverified.
  No field-accuracy claim is made.

### Recover brief ordinary-speed passes when another aircraft is still needed

- Append a compact primary-speed bank to the half-second recovery survey after both
  existing fast stages have been measured. Short, close ordinary-speed passes can now
  reach measurement even without a usable full-length seed. The bank uses primary
  speeds through 175 m/s and only transitions whose natural support fits its short half.
- Keep prior detections and measurements intact, use only accepted observed ridges and
  their harmonic families as owners between stages, and share the original proposals,
  detection slots and event limits. The strong line and all physical/confidence gates
  remain unchanged. Wire the stage into the shared recording pipeline and its existing
  expanded-measurement provenance; warnings cover either fast or ordinary short recovery.
- Native physical regressions demonstrate zero-to-one recovery of an 88 m/s, 250 m pass
  and one-to-two recovery alongside an already accepted aircraft. Seven focused core
  tests pass, including negative signals, repeated ownership, shared limits and prior
  fast-stage/harmonic compatibility, using pinned nightly and official Cranelift.
- Add a root pipeline integration/provenance regression; it remains unrun at this
  snapshot. Whole-workspace formatting still reports existing differences; fix only one
  new track-test wrapping hunk. Workspace checks, release selftest and real-recording
  replays remain incomplete. No field-accuracy or performance improvement is claimed.

### Recover distant corrected-height portions beside surviving GNSS models

- Extend corrected-height recovery beyond complete preferred-track failure. Keep all
  preferred models intact and retry only corrected MSL reports separated from their
  coverage by more than the existing maximum gap. Each added model needs at least
  three retained reports and must remain reachable from its nearest kept neighbours.
- Reuse the existing reported-speed envelope, vertical-motion limit and position
  allowances. Keep recovered portions separate, preserve preferred model order/keys,
  and give added parts deterministic `#correctedN` suffixes. The existing all-failed
  fallback keeps its original model keys; raw pressure heights remain excluded.
- Add physical known-answer regressions for gapped and continuous corrected support
  around one valid GNSS segment, exact preservation of the preferred model, Doppler
  agreement and near/raw/two-point/unreachable controls. No confidence thresholds or
  search budgets change.
- Native validation reproduces the original one-model result where the positive
  regression requires three; its restriction controls already passed. Both pass with
  the fix, and the entire track module passes 54 tests, with 1 ignored timing benchmark
  and no failures. This uses the actual core crate on pinned `nightly-2026-08-31`,
  official Cranelift and unoptimized build profiles. Workspace checks, release selftest
  and real-recording replays have not completed at this snapshot.

### Validate wind recovery and the physical prerequisites of recovery fixtures

- Resume actual `fdop-core` validation on pinned `nightly-2026-08-31` after the host
  recovered. All six focused wind regressions pass. The complete track/search module
  run passes 145 tests, with 4 ignored, no failures and 180 unrelated tests filtered out.
- The actual-fitter wind regression recovers both intended aircraft at relative and
  Unix-epoch clocks: observer errors 0.182087 m and 0.182078 m, zero printed clock error
  to six decimal places, and no search truncation. Its negative geometry/clock controls
  and final reevaluation pass. These are synthetic trace/search results, not field replays.
- Extend only that regression's synthetic source coverage to -300 s: its first received
  sample near 98 s was emitted near -163 s, outside the original -100 s boundary.
  Retain the full observation window, measured intervals, gates and recovery assertions.
- Correct the GNSS-gap fixture to remove missing corrected reports while retaining the
  original 20 s GNSS cadence. Relabelling those reports as GNSS had created 1.25 s pairs
  inside the existing position-noise allowance, legitimately disabling fallback. Assert
  preferred-only refusal and the corrected-only three-part input before the unchanged
  recovery checks. Production GNSS reconstruction and preferred-model priority are unchanged.
- The broader core run reproduced the documented grazing-pass audibility failure and
  was interrupted; it is not a passing full suite. Full-workspace formatting still reports
  existing differences; patch whitespace checks pass. Workspace Clippy/tests, release
  selftest and real-recording replays had not completed at this validation snapshot.

### Preserve wind-supported aircraft through the complete geometry search

- Use separate physical/fitted speed and range conversions in hypothesis reach and
  sampling. Before the observer direction is known, bound every CPA-direction range
  for the sampled medium; exact candidate evaluation checks the actual direction.
- Compare physical aircraft CPAs in the measured curve's fitted coordinates throughout
  quick/fine scoring, calibration, confirmation, terrain recovery and final reevaluation.
  Calm arithmetic, confidence thresholds, slack and counted search budgets are unchanged.
- Add an actual-fitter regression with two subsonic aircraft in oblique headwind,
  ordinary measured intervals, relative/Unix clocks, pair search, confirmation,
  refined reevaluation and wrong-speed/distance/clock controls.
- Correct two earlier synthetic fixtures that encoded the former approximate geometry.
  Preserve their original assertions and tolerances; adjust the synthetic medium so
  each still demonstrates its intended reach or omitted-time-window failure.
- At initial publication, source review and independent wavefront/bound arithmetic
  completed. Native builds failed in locked dependencies before project compilation,
  and the host disconnected before any new Rust regression ran. Workspace checks,
  release selftest and real replays were unverified; no field accuracy, timing or native
  recovery claim was made.
  The preserved patch was reconstructed through GitHub after the host loss.

### Recover independent aircraft from refused coarse harmonic families

- When fewer than two independent aircraft remain, also inspect unused detected
  siblings of a complete primary ridge refused by the fit or aircraft criteria.
  Preserve the primary result and admit a sibling only when the existing observed-ridge
  comparison establishes distinct two-sided motion from every complete refused family
  member. A cleaner harmonic fit or missing overlap cannot overturn that refusal.
- Share this recovery through the existing detect/locate pipeline, retain declined
  sibling traces and fits with an explicit reason, and keep the detection/event budgets,
  quality gates, independent-event grouping and expanded-measurement provenance.
- Add a physical PCM detector/measurement regression and a true-harmonic refusal
  control, including original-record preservation, misleading fit metadata and missing
  or one-sided overlap. Their expectations remain unverified; in particular the positive
  fixture's initial zero-aircraft count and subsequent recovery have not been executed.
- Validation: source review, independent cross-review and patch whitespace checks
  completed. Native LLVM and Cranelift builds were killed in pinned `fsci-stats 0.4.0`
  before core tests compiled, and the execution host disconnected. Native regressions,
  workspace Clippy/tests, release CLI selftest and reference/field replays remain
  unverified. No field-accuracy or performance improvement is claimed.

### Recover corrected-height flights hidden by unusable GNSS reports

- If GNSS bridging removed other reports and the preferred reconstruction yields no
  track, retry the already corrected barometric reports under the same consistency,
  velocity and gap checks. Require at least three retained reports per recovered model.
  Raw pressure altitudes and rejected GNSS positions cannot enter the retry, and any
  usable preferred model keeps its exact original result.
- Add a physical 100 m/s flight whose finite but wrong GNSS positions previously
  erased its coherent corrected-height reports. Controls cover Doppler/position truth,
  raw altitude, insufficient and inconsistent support, coverage gaps, and exact
  preservation of partial and complete usable GNSS models.
- At initial publication: source review, an independent cross-review and patch whitespace checks
  completed. Native LLVM and Cranelift builds both stopped with SIGKILL in pinned
  `fsci-stats 0.4.0`, before core tests compiled; the execution host then disconnected.
  The new regressions, workspace Clippy/tests, release CLI selftest and reference/field
  replays were unverified. No real-recording accuracy or timing improvement was claimed.

### Derive exact fitted geometry for aircraft in wind

- Add the homogeneous-wavefront conversion from physical aircraft motion to the
  equivalent still-air fitted speed and distance. The two coordinates have distinct
  scales; a single first-order factor can exclude a valid aircraft before trace scoring.
- Derive conservative distance-scale bounds before the observer direction is known,
  retain exact calm-air scaling, and reject invalid or degenerate curves. Project the
  range perpendicular to velocity before evaluating it to avoid along-track cancellation.
- Add three regressions for independent wavefront/frequency agreement, rotated and
  shifted coordinates, CPA-direction bounds, calm controls and invalid inputs.
  Independent numerical reproduction checked 450 waveform observations with maximum
  frequency discrepancy below 4.85e-7 Hz; this is not native Rust execution.
- Changed-range formatting and whitespace checks completed before the execution host
  disconnected. Actual core build attempts were killed in locked dependencies cc
  and wide; no new native regression ran. Workspace checks, release selftest and
  real-recording replays remain unverified. Search integration follows separately.

### Resume completed raw ADS-B feeds after a geoid-reference change

- Reuse a verified raw-feed checkpoint when only its finite geoid reference changed.
  Shift finite GNSS heights by old N minus new N before the ordinary day builder
  reconciles feeds and derives barometric corrections. A retry that replaces the
  fallback geoid with an available measurement no longer loses completed raw work.
- Preserve exact release/assets, region/time, engine policy and midnight-context
  matching. Identical references retain the exact path; raw barometric heights, NaN
  payloads, motion, boundaries, statistics and on-disk checkpoint bytes are unchanged.
- Add raw-cache conversion/identity controls and an offline main-plus-MLAT rebuild
  comparison against fresh ingestion at the requested reference. The strict comparison
  uses exactly representable shifts, not a claim of bit equality for every f32 offset.
- Validation: source review and independent height-reference arithmetic checks completed.
  Native Rust regressions and workspace checks could not run after the execution host
  disconnected. No live archive or real-recording result is claimed.

### Recover robust Doppler fits despite a short jump to another ridge

- Rank multistart soft-L1 fits by the same robust objective used to solve them. Ranking
  those fits by linear squared error let a few large ridge errors select a different
  aircraft before outlier trimming. Share the existing 0.5 Hz loss scale between solves
  and ranking; preserve the MAD trim, final linear refit, profile residual sums and gates.
- Add a physical known-answer trace regression with six contaminated observations out
  of 121, plus clean joint and separate-side controls. Existing tests are unchanged.
- Independent SciPy reproduction: the old ranking ended at 199.8 m/s and 255 m for a
  50 m/s, 3000 m pass; the corrected ranking ended at 49.997 m/s and 2999.6 m, rejecting
  precisely the six contaminated observations. This is numerical reproduction evidence,
  not native Rust or real-recording validation.
- Source review and objective arithmetic checks completed. The pinned native build
  lost its execution host during dependency compilation. The authored Rust regressions,
  formatting, Clippy, workspace tests, release selftest and reference/field replays
  remain unverified; no field-accuracy or performance claim is made.

### Keep main ADS-B data usable when optional MLAT discovery fails

- Availability checks and main-only fetches discover prod (or staging when prod is
  absent) without querying MLAT. Default fetches retain a successfully discovered
  main feed when the optional MLAT lookup fails, including reuse of completed
  processed stores; the discovery error remains in progress output and final notes.
  Main-feed lookup errors and the public full-discovery APIs remain strict.
- Cache partial discovery in `releases-main.json`, leaving the full listing's
  contents and modification time unchanged. Main-only metadata never certifies
  optional-feed absence; a later online full request retries MLAT under the existing
  listing-finality rules. Offline availability and raw reconstruction can use this
  main metadata, supplementing a cached MLAT-only listing without publishing the
  combined view as a completed discovery.
- Add five regressions for prod/staging discovery, optional lookup failure, required
  main failure, cache provenance and later retry, offline raw reconstruction, and
  warning retention when reusing a processed main cache.
- Native validation: all 76 tests in the actual data source's adsblol, fetch, build,
  ingest and raw_cache modules pass in an offline component under pinned nightly
  2026-08-31 with LLVM. This includes all five new regressions and the three earlier
  duplicate-altitude recovery regressions. The component uses the real shared
  types and production atomic-write implementation; every HTTP operation is disabled
  and panics. It is not HTTP integration or live-archive evidence.
- Repair pre-existing data-test compilation by comparing complete leg fields and
  floating-point bits instead of serializing a non-serializable type, and annotating
  a weather-test index. Correct one stale cached-staging warning expectation while
  preserving all recovery and progress assertions.
- Normal fdop-data compilation and workspace Clippy were killed while compiling
  locked asupersync 0.6.2. Full workspace tests, release CLI selftest and field
  replays remain unverified; these component checks establish no field accuracy
  or performance improvement. Workspace formatting retains pre-existing differences.

### Match wind-shifted fitted clocks to physical aircraft tracks

- Convert a still-air fit's curve centre to the same moving-medium geometry as its
  source-tone constraint. Oblique wind separates that centre from the geometric
  CPA's acoustic arrival; comparing the two directly could reject the true place
  and recording clock.
- Apply the conversion through hypotheses, joint-clock scoring, null calibration,
  confirmation, refined reevaluation, diagnostic explanation and unheard-pass
  detection checks. Reported geometric CPA arrival times retain their physical meaning.
- Preserve the established calm-air arithmetic and sampling. Moving or undeclared
  media inspect both omitted hypothesis spans and retained confirmation visits,
  because a fitted centre can precede geometric emission. Existing hypothesis
  budgets and truncation reporting still apply; larger scans can add work.
- Add independent-wavefront and actual-fitter regressions, including ordinary
  measured timing tolerances, both relative and Unix-epoch clocks, negative fitted
  centres, confirmation/refinement, wrong-clock rejection and unheard-pass controls.
- Native validation with pinned nightly 2026-08-31 and locked dependencies: all four
  new regressions and four adjacent core controls pass in the actual fdop-core
  crate with Cranelift. The actual physics/track component also passes 50 tests
  (one existing timing benchmark ignored), including the previous emission-solver
  regressions. Workspace formatting still reports pre-existing differences.
  Workspace Clippy/tests, release CLI selftest and real-recording replays are not
  established by these focused checks; no field-accuracy or timing claim is made.

### Recover independent aircraft hidden inside coarse harmonic families

- When fewer than two independent aircraft survive measurement, try unused detected
  siblings of accepted families before short-window recovery and after each recovery
  stage. Preserve existing measurements, stop at two aircraft, and retain the existing
  budgets, quality checks, expanded-measurement provenance, warnings and final event IDs.
- Let observed ridges distinguish independent motion inside a coarse harmonic family.
  Preserve family links through seeds already grouped as duplicates; fitted CPA/frequency
  offsets or a higher-quality alternate must not let one pass count twice. Every family
  merge still compares the surviving observed traces, with unchanged noise and overlap
  requirements. Generic unrelated-event selection retains its existing behavior.
- Add physical PCM regressions at two signal levels, a true-harmonic control and
  duplicate/partial-coverage/fit-offset controls. The two positive subcases change one
  measured aircraft into two and locate the synthetic observer at 0.295028 m and
  0.306380 m error with the recording start supplied, both intended core flights and
  no truncation. The pipeline regression also preserves the already-usable louder case.
- Native validation before the concurrent upstream merge: all eight focused core
  measurement/family tests passed; 45 existing physics/track/search tests passed and
  one timing benchmark was ignored. The actual shared pipeline source passed the
  quiet/loud recovery test in a native runner. Replacing only its orchestration with
  commit `1bdb123`'s body failed the same test with one aircraft instead of two.
  The old harmonic pipeline test preserved its one-aircraft count and primary but
  rejected the intentionally retained sibling record; its updated exact-preservation,
  family and provenance assertions await a rerun. The null test outcome is unconfirmed.
- Preserve concurrent main changes through `d1e4014`, including wind/weather and
  track/ingest fixes. The combined core test harness on
  `e5cca91` compiled, but the subsequent normal library rebuild was killed and the
  host disconnected before the nine combined family/wind test results could be read.
  The earlier unchanged-source selftest passed at 1.673779 m, 75 m radius and
  +0.019586 s clock error; the final combined tree and selftest remain unrun. Full root
  compilation was killed in locked asupersync 0.5.0. Workspace Clippy/tests, release
  CLI selftest and field/reference replays remain incomplete. Changed-range formatting
  and whitespace checks passed; workspace formatting still has unrelated differences.
  Publication reconstructed the preserved source through GitHub after the host loss,
  with the final pipeline file verified against its recorded SHA-256.

### Preserve agreeing altitude evidence from duplicate ADS-B reports

- Keep the preferred duplicate's time, coordinates, motion and position-source flags,
  while recovering its missing GNSS or barometric altitude from a lower-priority
  duplicate with an observed complete altitude pair.
- Require exact coordinates, equality of the shared altitude and a nonstale donor.
  Conflicting positions or heights, incomplete pairs and out-of-window reports cannot
  donate altitude. A complete preferred pair remains unchanged.
- Retain the contributing feed in leg provenance so the existing whole-leg and
  regional barometric corrections can use the recovered observed offset. This
  applies during fresh ingestion or rebuilding from raw checkpoints; existing
  processed stores retain their previously ingested data.
- Add regressions covering both missing-altitude directions, duplicate ordering,
  feed ordering, rejection cases, provenance and preservation of preferred motion.
  Validation: source review and patch whitespace checks completed locally before
  the execution host failed. The authored Rust regressions and remaining native
  checks are unverified; no real-recording accuracy improvement is claimed.

### Recover Doppler predictions when Newton stalls on a turning flight

- Keep converged emission-time solves unchanged. If clamped Newton exhausts its
  iterations or stalls without a valid solution, retry with a bounded signed bracket
  over the same track. Both the still-air and moving-medium APIs use the fallback.
- Preserve strict track-end exclusion, positive reception derivatives and the existing
  reception-time residual. The fallback updates the sweep's interpolation hint at
  its returned solution and changes no detection, measurement or confidence threshold.
- Add synthetic turning-track regressions with known emission times and independent
  reception/Doppler oracles, including bad warm starts, cold starts, Unix epochs and wind.
- Validation: source review and an independent JavaScript numerical reproduction
  completed (32 warm-start cases: original Newton failed 8, fallback failed none).
  This is not native Rust execution. The authored Rust regressions and remaining
  native checks are unverified after the execution host failed. No real-recording
  replay or accuracy-improvement claim is made.

### Match wind-shifted fitted tones in source-frequency units

- Convert a still-air fit's tone interval into physical source-frequency units at each
  candidate's closest approach, using its propagation medium and aircraft velocity.
  The homogeneous-wind scale is `1 + v·w / (c² - |w|²)`; calm air gives exactly one.
  It is exact for constant velocity and a local approximation on turning tracks.
  A 350 Hz source at 175 m/s with a 35 m/s along-track wind can fit at 332.5 Hz or
  369.4 Hz, outside the old interval even though its physical prediction is correct.
- Apply the same conversion to quick/fine scoring, chance calibration, confirmation,
  independent clock checks and refined-candidate reevaluation. Scale both single-tone
  and model-misfit change-point bounds while retaining observed-frequency residuals
  and the existing tolerance.
- Add propagation, invalid-medium, bounded-tone, actual-fit and known-answer search
  regressions, including calm controls and both wind directions.
- Validation: independent propagation arithmetic checked 240 combinations of sound
  speed, wind, geometry and emission time, agreeing with the mapped curve to relative
  error below 8e-16. This is an algebra check, not execution of the Rust code.
  Source/call-site review completed; native tests, workspace checks, release selftest
  and reference/field replays could not run after the execution host became unavailable.

### Retain usable weather across uneven hourly coverage

- Select each weather cell's own UTC rows bracketing the recording. Missing leading or
  trailing hours in one cell no longer discard the other complete pressure-level or
  surface-weather columns.
- Align equal selected timestamps even when downloaded axes start or end differently.
  Preserve complete cells with different hourly phases through the existing scattered
  atmosphere's per-cell temporal interpolation, rather than letting one cell choose
  which other cells survive. Regular grids retain their original interpolation.
- Report missing cells and mixed time axes explicitly. Fully covered mixed-axis responses
  remain complete for cache reuse; partial responses retain the existing repair policy.
- Add regressions for both weather formats, missing temporal brackets, shifted axes,
  single-instant windows, original row/value alignment and cell-order independence.
- Validation: source and integration review completed through GitHub. The execution host
  became unavailable during the native build attempt, before the new tests could run.
  Workspace checks and real-recording replays remain unverified.

### Retain coherent fast tracks when groundspeed reports are missing

- Keep the established track cleaner first. If it produces no usable model and every
  groundspeed report is nonfinite, infer a bounded speed scale from three positions
  with agreeing horizontal secants, then retry the same chain selection once.
  Existing vertical/gap limits apply and the inferred envelope cannot exceed nominal
  sound speed. Finite reports and already-supported models keep their original behavior.
- This restores position-only fast aircraft that the old 200 m/s fallback discarded
  before finite-difference velocities could be constructed. It adds no jet-selection
  default, acoustic model, confidence threshold or dependency change.
- Native evidence: 43 actual physics/track module tests passed, one timing benchmark
  ignored, through a temporary runner using the real fdop-types and configured nightly
  with Cranelift. New tests cover twelve physical flights plus corruption, impossible
  motion, finite-speed and supported-rival controls. Disabling only the recovery makes
  the positive test fail with no model at 215 m/s and 30-second sampling.
- Changed-range formatting and whitespace checks pass. LLVM and unoptimized Cranelift
  whole-core builds were killed in fsci-linalg before project tests; full workspace
  checks, release selftest and real-recording replays remain unverified. The execution
  host then disconnected; the validated patch was reconstructed and independently
  reviewed through GitHub before publication.

### Measure recovery seeds before they can hide shorter flyovers

- Separate true-edge/refused-seed recovery from the final short interior bank in the
  shared `detect`/`locate` measurement path. Measure the earlier candidates first;
  only accepted observed ridges and their harmonic families own later evidence.
  A failed candidate remains counted and reported instead of hiding a potentially
  valid shorter curve or making it an unmeasured harmonic child.
- Carry the unused original proposal allowance between stages and retain every earlier
  detection slot. Original and recovered aircraft share the unchanged 24-event limit;
  skip the final short scan if earlier recovery supplies two independent aircraft.
  Preserve incomplete coverage/cut warnings, ID rebasing and expanded-measurement provenance. Existing
  combined detector APIs retain their behavior; the pipeline uses the staged API.
- Add a fixed 350 Hz, 215 m/s, 900 m, -3 dB synthetic regression that the old combined
  recovery cannot measure. It checks the same legacy seed, remaining proposal/slot
  accounting, physical short-template measurement and accepted-ridge ownership. Add
  the corresponding actual pipeline regression retaining the failed legacy detection.
- Native core regression and budget/coverage controls pass: 350.00314 Hz,
  214.99825 m/s, 900.00779 m, CPA 80.12993 s, RMSE 0.03317 Hz, exactly one
  independent aircraft. The actual pipeline function/helpers and new test, extracted
  verbatim into a temporary native binary, also pass; replacing only that function
  with its old body fails with zero aircraft against the same core. Four original
  pipeline controls also pass: null audio, accepted harmonics, accepted partial ridges,
  and all four missing-second-aircraft cases. Their three actual search/refinement
  subcases recover the synthetic observer within 1.77001 m, 0.23455 m and 0.05090 m,
  with both core flights and no truncation. Core all-targets
  clippy and changed-file formatting pass. The actual unchanged selftest module also
  passes natively against this core: 1.674 m error, 75 m radius, 0.020 s clock error,
  both intended flights, original audio and +/-6-hour clock search. This component
  uses its own measurement path. A renewed full native workspace build was
  killed by `SIGKILL` in pinned `asupersync`; workspace formatting still has unrelated
  existing differences. No full-root, release-CLI or field-accuracy pass is claimed.

### Rebuild interrupted ADS-B day catalogues offline

- When no processed full or partial day cache is usable, reconstruct the day from
  completed raw checkpoints and cached release metadata without creating a network
  client or opening an archive. Reuse the exact online padded day specification.
- Prefer a usable prod checkpoint, then staging, and add requested available MLAT.
  Reconcile all recovered raw parts together before final unknown/jet filtering;
  preserve partial-feed warnings and refuse MLAT-only data. Existing processed caches
  retain their priority. Verify repository, day and feed in addition to raw identity.
- Share online/offline final day publication and retain its fatal write-error policy.
  Report an unavailable prod feed accurately when offline recovery uses staging.
- Wire recent-day CLI availability to completed main raw filenames paired with valid
  same-day release metadata, leaving exact integrity/policy checks to fetch_window.
  Metadata alone, MLAT-only data and temporary files do not count; unfinished days
  remain pending.
- Add seven actual offline-fetch/preflight regressions for fresh-build equality,
  prod/staging and jet policies, unknown-to-known recovery, cache priority/reuse,
  partial feeds, corrupt/mismatched inputs, publication failures and recent-day controls.
- Validation: all changed Rust files pass pinned-nightly rustfmt and whitespace checks;
  independent bounded source review found no blocker. One-job unoptimized data-crate
  Clippy exited 255 while compiling synstructure 0.13.2, without a Rust diagnostic and
  before checking fdop-data. New data tests, full workspace checks, release selftest,
  live-transfer timings and field replays remain unverified.

### Resume incomplete ADS-B days from completed raw feeds

- Save completely ingested, filtered raw feeds before joint day building. On a later
  online retry, reuse matching completed feeds and open archive streams only for misses.
  Either the main or MLAT feed can survive the other failing; prod, staging and explicit
  jet catalogues use the same path.
- Always rebuild cached and new raw parts together through the existing altitude/type,
  duplicate and leg-boundary reconciliation. Never merge independently finalized feeds
  to emulate that operation. Existing complete day-cache and offline selection remain.
- Match the complete declared release/assets, filter/geoid float bits, policy flags and
  midnight-context identity. Preserve every raw float and boundary timestamp by its bits,
  including missing-altitude NaNs. Stream borrowed raw data to an exclusive temporary
  gzip file, finish/flush/sync it, then atomically publish the checkpoint.
- Refetch missing, mismatched or corrupt checkpoints. A raw-checkpoint write failure
  warns and retains the successfully ingested feed; final day-store publication errors
  keep their existing behavior. The cache adds filtered-report disk usage and does not
  resume an unfinished feed across process restarts or reconstruct older processed data.
- Add four codec/identity/publication regressions and two worker/retry regressions.
  Synthetic tar retries cover prod/staging, either failed feed and both jet policies,
  requiring exact fresh-build equality, correct cross-feed altitude/type correction,
  only the failed feed reopened, no truncated checkpoint and normal offline reuse.
- Validation: bounded independent source review and GitHub content verification completed.
  The host disconnected before data-crate Clippy or tests could start. Earlier core
  attempts were killed in dependencies, including Cranelift's build of `wide`; no native
  data-test, full-workspace, selftest, live-transfer timing or field-accuracy pass is claimed.

### Recover brief fast flyovers inside a recording

- After true-edge and refused-seed recovery, scan complete ten-second halves for fast
  transitions whose natural support fits that interval. Use the existing half-second
  survey, strong line and remaining proposal/detection budgets. The short bank can
  revisit a refused neighborhood or find a pass with no ordinary seed; it never treats
  a crop seam as a recording edge and requires actual STFT support on both sides.
- Keep previous detections first and preserve accepted aircraft's observed ridges and
  harmonic families. Bound default survey working audio to 141 seconds per tile.
  The pipeline still retries only with fewer than two independent measured aircraft,
  shares the 24-event limit, and retains expanded-measurement provenance and confidence
  gates. Report incomplete short-bank coverage separately from accepted detections cut.
- Native positive: the fixed 83 Hz, 245 m/s, 700 m interior pass at 79.37 seconds has
  no usable aircraft through ordinary measurement and the complete earlier recovery
  path. The new seed reaches standard measurement at 83.0066 Hz, 244.9895 m/s,
  699.9509 m and 79.3696 seconds, with 91.5% central-drop traversal
  (`short_interior_fast_recovery_finds_physical_passes`).
- `short_interior_fast_recovery_supplies_a_second_independent_aircraft` adds a separate
  450 Hz pass at amplitude 0.04. The old path leaves one measured aircraft; the new
  path supplies two and, with the recording start supplied, search/refinement locates
  the synthetic observer within 0.051 m, with both flights core and no truncation.
  Harmonic, observed-owner, removed-drop, reversed-audio, noise/hum and limit controls
  pass. The matching root pipeline regression is authored but unrun.
- The actual unchanged `src/selftest.rs` module passes through a temporary native
  runner: 1.674 m error, 75 m radius, 0.020 s clock error, both intended flights, the
  original 1300-second audio and +/-6-hour clock search. This is unoptimized Cranelift
  execution, not the release CLI or new recovery orchestration; that binary predates
  concurrent jet-policy commit `5fb4a17`. After integration, the core jet-policy,
  CPA-time, narrow-clock fingerprint and recovery-limit checks and all-targets clippy
  pass. No real-recording improvement is claimed.
- Workspace clippy was attempted with the pinned nightly and Cranelift, one build job
  and optimization disabled; compilation was terminated by `SIGKILL` in `asupersync`
  before reaching the root crate. Changed Rust files pass rustfmt; the workspace still
  has pre-existing formatting differences elsewhere. Full workspace tests, release CLI
  selftest and reference replays have not completed.

### Match explicitly requested tonal jets throughout locate

- Add `--include-jets` to `locate` and `fetch`. Thread the policy through normal,
  metadata-retry and independent curve-match catalogues, both track-building paths,
  trace confirmation, unheard-pass evidence, and every decoy clock.
- Apply `SearchParams.tonal_only` while generating hypotheses, after enumeration so
  filtered tracks retain their original indices. Previously the library search used
  that policy only for confirmation and unheard passes.
- Add `extra.include_jets` to result JSON and an explicit experimental-mode warning.
  The existing tone model, detection/measurement limits and grading thresholds remain.
  Included jets are assumed potentially tonal for unheard-pass evidence too; this is
  not a broadband jet-noise model or field-validated jet geolocation.
- Add CLI-default/opt-in tests, a known-answer synthetic jet-track search with a
  mixed-order index control, an offline synthetic-audio pipeline regression, and
  independent curve-catalogue/decoy coverage. Document matching prefetch flags and
  correct the FAQ's blanket claim that jets cannot produce tones.
- Validation: reviewed the complete integration and read back the GitHub blobs. On the
  pinned nightly, LLVM compilation was killed with SIGKILL in `fsci-special` and
  `fsci-stats`; a single-job retry was also killed in `fsci-special`, before any project
  test ran. The execution environment then disconnected. Tests, Clippy, selftest and
  reference/field replays have not completed. The pre-change workspace formatting check
  had existing failures; no runtime success or real-recording improvement is claimed.

### Honor profiled flyover-time uncertainty during confirmation

- Extend both confirmation's catalogue query and its local closest-approach scan to
  include the event's permitted CPA-time uncertainty. The exact scorer already allows
  that uncertainty; fixed preliminary windows must not discard the flight first.
  Keep the original intervals and sampling phase where they already contain the
  permitted interval and the local scanner's boundary support.
- Retain the physical distance/speed gates, recorded trace and clock scoring, coverage
  requirement and exclusion of already assigned passes. Confidence lines and search
  budgets are unchanged; this does not remove the existing wind-delay approximation.
- Add direct search-input regressions for early/late estimates at zero and Unix epochs,
  a third aircraft that can only confirm, and a long physical trace whose two observed
  sides survive while the old local CPA window misses its true pass. A close-range
  boundary case checks scan support without widening the exact timing gate. These fixtures
  establish the search contract, not recovery from a real recording or an actual fit.
- Native validation: all three new regressions pass; the first two fail against the old
  confirmation windows and the boundary case fails without the extra scan support.
  The three-flight test recovers the synthetic observer within
  0.56 m and the clock within 0.005 s. Five neighboring narrow-window, wind and repeated-
  pass controls pass, as does `cargo clippy -p fdop-core --all-targets --locked -- -D warnings`.
  These runs use the pinned nightly with its Cranelift backend after two LLVM builds
  were killed in numerical dependencies. Full workspace checks, release selftest and
  real-recording replays have not completed; no field-accuracy improvement is claimed.

### Retain jets in explicitly expanded ADS-B catalogues

- Add `IngestSpec.include_jets` for callers that need known jet tracks. Apply the
  policy during parsing, after cross-feed type reconciliation, and after cross-day
  merging. Existing callers continue to exclude jets.
- Give expanded day stores a separate `+jets` feedset suffix and require a boolean
  `stats.include_jets: true` certificate before reuse. Ordinary stores, renamed
  legacy stores, and incomplete coverage markers cannot satisfy an expanded request,
  including offline midnight and partial-feed fallback paths.
- Test compressed trace ingestion, unknown-to-jet metadata reconciliation, expanded
  cache selection, and adjoining-day geometry whose jet type arrives from another day.
  The existing binary still requests ordinary catalogues in this backend change.
- Validation: the local data files passed rustfmt and whitespace checks before the
  execution environment disconnected. The changes were reconstructed from the pinned
  GitHub files and reviewed through the GitHub API to preserve the work. Native
  compilation, tests, selftest and reference replays did not complete; no native
  validation or real-recording accuracy improvement is claimed.

### Preserve completed main ADS-B feeds after MLAT failure

- Keep a completely ingested prod or staging feed when another requested feed fails,
  regardless of completion order. Build it through the existing raw-data reconciliation
  and atomically cache it under its actual feedset. Never promote an MLAT-only remainder
  to a main catalogue.
- Preserve strict online failure behavior. Explicitly permissive callers retain the
  surviving day with a warning; ordinary offline searches can reuse the partial cache
  and report its missing MLAT data. Cache-write failures remain fatal.
- Online retries still rebuild the requested feeds together, preserving cross-feed
  altitude and type reconciliation. This does not provide incremental online completion.
- Add regressions for both main feeds and arrival orders, durable cache reads and offline
  reuse, missing-feed provenance, strict/permissive policy and full-feedset rejection.
  Retain the bounded-channel publication and unrelated-day recovery checks. Update the
  dependent pipeline warning assertion and user documentation.
- Independent source review found no blocker. Native formatting, compilation, tests,
  selftest and reference replays could not run because the execution host is unavailable.

### Keep distant admissible flights in the ADS-B catalogue

- Size the `locate` catalogue from the largest retained event's fitted upper distance
  gate plus the existing 15 km of track context, removing both 30 km clamps. Keep the
  5 km minimum and use the same uncapped range for coarse-terrain prefetch.
- Add an offline archive regression using real day stores and track models: flights
  admitted by 31.25 km and 43.75 km gates survive the new footprint while the previous
  30 km footprint excludes them. Check a distant negative control and unchanged
  ordinary footprints.
- The regression is authored but unrun because the execution host is unavailable.
  Source review and GitHub content verification do not establish a native build,
  selftest, reference-recording result or field accuracy. Fixed context padding and
  arbitrary wind/curvature completeness remain limitations.

### Keep complete weather columns when part of the model grid is missing

- Retain every Open-Meteo cell that covers all required hourly interpolation endpoints
  instead of discarding the whole pressure-level or surface source when one cell is
  incomplete. Partial grids use the existing scattered inverse-distance-squared
  interpolation and harmonic sound-speed averaging; complete grids retain the original
  gridded path. Wrong location counts, mismatched intact time axes and zero usable cells
  still fail into the existing weather fallback chain.
- Identify retained coverage in the source and warning text. Carry the warning through
  preferred pressure-level success, provisional surface results and the final
  radiosonde/surface adjustment. No hourly values are invented.
- Refresh partial cache hits online, preserving their usable columns if the request
  fails or the replacement is unusable or has no more complete cells. Save first partial
  responses for offline reuse. Cell count is a coverage comparison, not an accuracy claim.
- Add two regressions for original-grid equality, independently calculated spatial
  weights, required-hour and all-cell failures, warning propagation, and actual loopback
  cache repair/preservation. Changed-range rustfmt, whitespace checks and source review
  completed; the tests did not execute.
- Native validation remains blocked before project compilation: the exact pinned,
  one-job unoptimized data build received SIGKILL in asupersync 0.6.2. Metadata-only
  Clippy then failed on shared disk exhaustion, followed by executor loss. No native
  weather, service-response, location-accuracy or full-workspace pass is claimed.

### Recover interior fast flyovers hidden by refused detections

- When ordinary measurement leaves fewer than two independent aircraft, keep the
  existing short-window edge recovery first, then try full fast templates around
  actual refused detections. Earlier unmeasurable seeds no longer permanently own
  those neighborhoods. Merge overlapping windows and include full template context,
  so crop seams cannot act as recording edges.
- Mask accepted observed ridges and harmonic families, retain original measurements,
  and share the existing remaining candidate/detection budgets and 24-event limit.
  All recovered candidates use the ordinary refinement, physical measurement gates
  and expanded-search provenance; confidence thresholds do not change.
- The native ten-row physical-PCM regression recovers a previously refused interior
  118 Hz, 215 m/s, 900 m pass at 80.13 s, with tone error under 0.002 Hz, speed error
  under 0.006 m/s and distance error under 0.02 m. Every newly accepted fit must meet
  the original accuracy bounds, and one source must remain one independent aircraft.
  The five 245 m/s, 700 m rows remain unrecovered; this is not universal fast-pass recovery.
- A second native regression combines it with an already measured 450 Hz aircraft.
  Recovery supplies the missing second independent event, and actual search/refinement
  recovers both core flights within 0.235 m, at the correct clock, with a 75 m radius
  and no truncation. Both positive regressions passed on the exact pinned nightly.
- The owner/null control was interrupted after six minutes without an assertion failure.
  Its narrowed version and the extended root-pipeline test are authored but unrun after
  executor loss. Production is unchanged since the positive runs. Edited Rust formatting
  and whitespace checks passed locally; independent source review found no blocker.
  Full-workspace checks, selftest and real-recording replays remain unverified.
- Additional FFT/template work is confined to refused-seed neighborhoods and original
  budgets. No real-recording recovery or end-to-end timing improvement is claimed.

### Let wind-scaled flight distances reach seeding and confirmation

- Expand the coarse spatial reach with the same sampled medium scale already used
  by the distance gate, preserving the original padded region and sampling. Apply
  the change to both ordinary samples and intervening narrow-region probes.
- Use confirmation's raw fitted-distance shortcut only for an explicitly uniform
  matching still-air atmosphere. Other media reach the unchanged exact CPA, speed,
  distance, recording-clock, trace and distinct-pass checks. No confidence threshold
  or search budget changes; the existing confirmation time windows remain in place.
- Add a two-flight regression whose wind-supported 12 km lateral pass lies outside
  both previous spatial shortcuts. The preceding production code fails its first
  hypothesis assertion natively. The regression also checks direct confirmation,
  an undeclared atmosphere, wrong range/clock and exclusion of an already used pass,
  and runs the full search at zero and Unix epochs.
- Native validation on the pinned nightly: the new regression passes, recovering
  both intended core flights within 0.163 m with no truncation; the still-air control
  preserves both complete result fingerprints. Seven neighboring wind, terrain and
  confirmation regressions pass, as do all 30 shared-type tests. The edited search
  file passes rustfmt and whitespace checks. Clippy, selftest and real-recording
  replays are not established by this focused check.
- Variable weather can now require CPA checks for more time-overlapping tracks.
  No end-to-end timing or real-recording accuracy improvement is claimed.

### Retain wind-delayed flyovers before the still-air time crop

- Preserve the original hypothesis scan and sampling phase, then inspect the omitted
  earlier track span for windy, varying, unknown or different-fitting-speed atmospheres.
  A valid pass must no longer disappear solely because its received-time delay exceeds
  the preliminary still-air estimate. The original geometry, clock, track-gap, terrain
  and storage-budget checks still apply; the original scan runs before the added prefix.
- Add an optional `Atmosphere::uniform_medium` declaration with a default of `None`.
  Only an exactly uniform calm medium with the same finite positive search and fitting
  speed takes the established crop alone. Existing providers need no implementation
  changes, and no propagation arithmetic, fit thresholds or confidence gates change.
- Handle the split endpoint without sampling it twice, including a narrow region
  crossed on the final exact-length prefix interval and a track entirely before the
  original crop. Source review rejected a proposed finite wind-delay bound because
  terrain-dependent coarse geometry and the existing CPA retry invalidate that proof.
- Add physical two-flight recovery regressions at zero and Unix epochs, including an
  undeclared provider and zero-budget counting, plus a 12-flight calm-cloud comparison
  and a uniform-provider contract test. The search assertions retain the existing
  chi, 75 m position, 0.2 s clock and no-truncation requirements.
- Cost: real weather providers now inspect the full retained earlier track span.
  This can increase coarse work substantially for long recordings. The 1200 s catalogue
  pre-padding is relative to recording start, not an upper bound per event. The work-count
  regression is unrun, so neither a measured overhead nor an end-to-end timing is claimed.
- Validation: independent source review found no blocker. Native tests, rustfmt, Clippy,
  selftest and reference/field replays did not run after repeated executor loss; initial
  dependency builds had already been killed. This repairs the early time exclusion,
  not the approximate spatial reach, full terrain coverage or confidence calibration.

### Recover winds aloft when the nearest radiosonde archive is unavailable

- Keep the established preferred-station blend, but retain the next-nearest candidates
  inside the existing 700 km and four-station limits. If every preferred station yields
  no usable sounding, try those candidates in distance order and stop at the first
  usable recovery. An empty or unusable nearby archive can no longer hide valid
  profiles already cached at another station. A working preferred blend is unchanged.
- The atmosphere source now names the stations actually used and reports attempted
  and usable stations/soundings, including when a farther station supplied the recovery.
  Existing weather warnings and the temporal interpolation policy remain in force.
- Add one offline regression with seven cases covering recovery, normal preferred
  selection, independently calculated two-station wind weights, stale-date caches,
  the four-station budget, the 700 km limit and completely unavailable soundings.
  Each successful case also exercises the real `fetch_atmosphere` fallback chain;
  a nearer station closed before the requested date must not participate.
- Validation: the edited Rust ranges passed pinned-nightly rustfmt and whitespace
  checks before the execution environment disconnected; source review found no blocker.
  The new native test could not start after the environment became unavailable.
  Baseline core builds had already been killed by SIGKILL in `syn` and then `wide`,
  including a one-job unoptimized retry. Full-workspace formatting reports existing
  differences; Clippy, the workspace tests, selftest and real-recording replays did
  not run. No measured location-accuracy or timing improvement is claimed.

### Recover hillside hypotheses even when the same track has other valid visits

- Replace the whole-track empty-cloud condition with an ordinary-first terrain retry at
  each source-time sample. A later level visit or a different cross-track point can no longer
  suppress the exact closest approach of an earlier climbing or descending hillside pass.
  Keep each original ordinary point and successful fallback; emit only newly recovered
  geometry from the retry. No proximity or clock-padding heuristic discards a valid recovery.
- Every addition must pass the existing exact CPA, zero-slack speed and range, terrain
  clearance, track-gap and recording-clock checks. All hypotheses use the original counted
  storage budget, without a deferred-point buffer. Additional exact evaluations and retained
  hypotheses can increase search cost; sampling, search caps and confidence gates are unchanged.
- The returning-flight regression produces no joined seeds and no location with
  the preceding whole-track guard. The repair recovers the synthetic observer within
  0.547703 m and -0.005003 s, retaining both original return clocks and the earlier hillside
  hypotheses. A wider-region control also preserves a rejected point beside an ordinary one
  on the same sampling slice. All three hillside tests and six adjacent budget/region controls
  pass on pinned-nightly x86-64 Linux. Two intentionally expanded clouds require an explicit
  count of two, exact physical validity of each point and distinct clocks; no location bound
  or refusal gate is relaxed. No reference or field replay is claimed.
- The unchanged production selftest module, linked to the combined rebuilt engine, passes
  the real FFmpeg decode, detection, measurement, search and refinement chain: 1.673779 m
  error, 75 m radius, +0.019586 s clock error, four events and both intended flights. This
  standalone integration run does not establish a full release CLI build.

### Calibrate accepted fast-pass continuations on their own raw spectrum

- Share the existing accepted-aircraft raw-vertex refinement with fitted continuations. A
  recovered pass now calibrates against its actual spectrum and row background, including a
  renewed spectral band, instead of bypassing the calibration stage that ran before recovery.
  Every original aircraft gate and both continuous sides remain required; failed calibration
  preserves the already accepted continuation. No detection threshold or search cap changes.
- The independent emission-phase PCM regression
  `continued_aircraft_use_raw_frequencies_from_their_own_spectrum` fails with the added stage
  disabled: the early 118 Hz pass is measured at 117.855916 Hz, outside the unchanged 0.05 Hz
  bound. With calibration it measures 117.994546 Hz, 215.024854 m/s and 900.708249 m against
  118 Hz, 215 m/s and 900 m. A late 83 Hz, 245 m/s, 700 m pass measures 82.998994 Hz,
  245.000374 m/s and 700.376658 m. Both received CPA times are within 1 ms of truth.
  The new regression and ten neighboring measurement regressions pass, including unchanged
  accepted/refused outputs, missing audio, noise, steady tones, reversed passes and eager/deferred
  diagnostic equivalence. The edited Rust file passes formatting and whitespace checks.
  This is pinned-nightly x86-64 Linux synthetic validation; no reference or field replay is claimed.

### Require an unambiguous strong validator before resuming streamed bytes

- Complete the archive-identity protection by refusing a resume after bytes were delivered
  without a valid strong initial ETag. The preceding conditional-resume change still allowed
  untagged or weakly tagged responses to join a different same-length object's suffix.
  Fail before issuing another request; a streaming archive consumer cannot retract its prefix.
  Uninterrupted complete responses without a tag and retries before any delivery still work.
- Treat duplicate ETag fields as ambiguous, including identical duplicates and fields with
  different capitalization. Trim only HTTP space and tab around a tag, preserving the opaque
  value and rejecting malformed validators. Existing tagged resumption and terminal `416`
  identity checks remain in place.
- Add focused regressions for missing, weak, malformed and duplicate initial validators,
  complete untagged responses and preservation of an existing cache after an interrupted
  unvalidated download. Update the existing successful-resumption fixtures with a stable
  strong tag so their range, idle-timeout and retry-budget assertions still exercise resumption.
- Validation is limited to source review. The native baseline build was killed under shared
  host memory pressure, then the execution environment became unavailable. These new tests,
  formatting, Clippy, the workspace suite and selftest have not run; no live-download or
  real-recording validation is claimed.

### Recover usable weather after an incomplete response was cached

- Validate Open-Meteo's requested hourly profiles and each radiosonde sounding before
  trusting a cached response. A parseable JSON document with missing required hours or
  empty/insufficient sounding levels previously remained cached indefinitely and prevented
  a later online run from recovering winds aloft. Such a cached response now permits one
  refresh through the existing HTTP request/retry policy.
- Reuse the existing time-axis, hourly coverage, pressure-level, wind and sounding-height
  requirements. Validate a replacement before publishing it atomically; a failed refresh
  preserves the old file, which may still serve earlier or narrower windows. Valid cache
  hits make no request, and offline reads keep the current validation/fallback behavior.
- Keep semantic validation outside the transport/provider failure-backoff path. Missing
  data for one hour must not block a different hour served by the same full-day query for
  30 minutes. Existing transport/provider failures still use that backoff. Cache keys,
  atmosphere calculations and fallback order are unchanged.
- Add three native loopback regressions covering surface/pressure-level recovery, empty
  and insufficient sounding recovery, offline preservation, valid-cache reuse, and
  unusable replacements preserving earlier valid hours without a query-wide failure marker.
  These regressions were not executed because the session's execution environment is
  unavailable. Formatting, Clippy, the workspace suite and selftest are unverified;
  no field-weather or location-accuracy improvement is claimed.

### Reuse identical short spectrograms while following a fitted ridge

- Guided measurement rounds now keep one normalized short-window spectrogram together
  with its removed row background. When the fitted chirp selects the exact same window,
  reuse those observations instead of repeating the FFTs and row normalization over the
  unchanged recording context. Fast passes commonly select the 0.25 s floor across several
  rounds, so this removes redundant transforms from measurement.
- The cache belongs to one run of guided rounds: audio slice, sample rate, band, hop,
  frequency resolution and time origin cannot change underneath it. Drop the old allocation
  before changing windows, release it when the main spectrum suffices, and never cache
  a failed transform. Different reseeding/calibration/continuation calls do not share it.
  No detection limit, fit budget, trace gate or confidence threshold changes.
- Add native synthetic-PCM regressions comparing every normalized spectral sample and row
  offset bit for bit with fresh transforms, counting real builds across repeated and changed
  windows, and checking main-window release and actual too-short-input failures.
  Native execution is unavailable in this session, so these regressions, formatting,
  Clippy, the workspace suite and selftest are unverified. No timing, complete-event
  equivalence or real-recording accuracy result is claimed.

### Preserve archive identity when a download resumes

- Pin a strong initial HTTP ETag and send it in `If-Range` on every retry. Check the
  returned identity before forwarding more bytes or accepting a terminal range response.
  A same-length replacement could previously join one archive's prefix to another's suffix
  and pass all transport length checks. Changed, missing or weakened tags now fail explicitly;
  the streamed ingest sink cannot safely rewind. An unchanged full response still discards
  only its already delivered prefix.
- Ignore caller-supplied `Range` and `If-Range` values so resumption owns both. A retry with
  zero delivered bytes can establish a new identity and length. Servers without a strong
  initial ETag retain the previous range/length validation; that fallback still cannot
  distinguish same-length replacements.
- Add native regressions for strong/weak/malformed tags, zero-byte replacement, and a tag
  first appearing after delivery. A loopback server exercises unchanged and changed 200/206
  responses, missing and weak resumed tags, exact delivered bytes and outgoing conditional
  headers, with a case-sensitive opaque tag. A terminal `416` length probe must also keep
  the pinned tag; loopback coverage checks matching, changed, weak and absent tags.
  These tests were authored but not executed: the session's execution environment
  became unavailable. Formatting, Clippy, the workspace suite and selftest are unverified;
  no live archive or real-recording validation is claimed.

### Report an answer from the curve match alone at low

- Where the trace search's answer is low or absent and the curve match stands somewhere else (`CurveCall::Adopts`),
  the curve match's place is now reported at **low**, not medium, and its verdict says why
  (`pipeline::CURVE_ALONE_LOW`). A low trace answer that the curve match confirms in place (`Confirms`) is still
  raised to medium. With a `creation_time` window, a curve-alone answer no longer keeps that window, so the full date
  window is searched, as for any low answer.
- **Observed defect:** on the benchmark's set M, `11313ba` (then `main`) put Washington Square 5.9 km off at medium
  from the curve match alone: 21.4 nats, 0.2 over the best of 48 decoy clocks, six passes heard (`bench/SET_M.md`).
  The decoy clocks test the recording's clock, not its place. On the right date the real window holds real aircraft
  tones, so a place near them can beat every decoy. The lead over the best decoy does not separate right places from
  wrong ones on the 25 benchmark runs where it stood (README "Known issues"), so no line on it was set.
- **The trade, and how it was decided:** the change is commit `8d672af` (parent `1f7b612`, `src/pipeline.rs` only),
  registered with `bench/SET_N.md` before its search, with a landing rule fixed there. Set N's screens found no case,
  so its second clause decided: it lands only if no run of `11313ba`'s code on record has a right answer from the
  curve match alone. None has: its 12 set M rows (one right answer, from the trace search; one wrong, the one above),
  its 15 development and 33 no-answer runs, and development replays on sets J and K (on their eight cases besides
  `k_weehawken` it asserted nothing, and the curve match stood on none). `9087ec4`, older code, had two right answers
  on set K from this path; on `11313ba`'s code those two recordings are high from the trace search (`k_weehawken`)
  and low with the curve match not standing (`k_riversidesouth`).
- **Tests:** `a_standing_curve_match_rescues_an_empty_metadata_trace_search` is now
  `a_standing_curve_match_on_an_empty_metadata_trace_search_is_low_and_widens` (the answer is `Adopts`, low, and the
  metadata attempt falls back to the full window); new `only_a_place_the_trace_search_supports_is_raised_to_medium`
  (`Confirms` medium; `Adopts` low, with a trace answer elsewhere or none). On the benchmark machine, from `git
  archive` of `8d672af`: build, `clippy` and `fdop selftest` pass; `cargo test --workspace` fails only `main`'s four
  known `fdop-core` tests (267 passed, 4 failed, 8 ignored), and every other suite passes. `cargo fmt --check` reports
  only files this change does not touch.

### Stop the fitted null tail three orders of magnitude past its sample

- `EventNull::trace_nats` now stops the fitted lower tail at ln(n+1) + `NULL_TAIL_EXTRA_NATS` nats, where n is
  the size of the event's empirical chance null and the new constant is ln(1000), about 6.91. The 25-nat cap
  stays. Inside the sample nothing changes: below the null's 5 % quantile the tail is still a log-normal fitted
  to the median and the 5 % quantile, and it still rises with a better match until it meets the new limit.
- **Observed defect:** on `b8abf86` the osprey cam on 10-31 (`b1_osprey_1031`) located 0.12 km from the truth
  but was low. It failed only the decoy-clock gate: 28.14 nats against 32.79 for its +1 h decoy. That decoy's
  lead was one chance match at chi 1.05 against a narrow null (median 8.88, 5 % quantile 6.56, n 315). Fitted to
  those two quantiles, the log-normal's spread is 0.18 in log, so chi 1.05 sits 11.6 spreads out and took the
  full 25 trace nats, plus 4.32 gate nats. An empirical null of 315 samples can itself say at most ln(316),
  about 5.76.
- **How often:** in saved top candidates (the 33-null battery on six builds, `b8abf86`'s development rows and
  three `c2c7578` replays), 37 of 484 chance matches earned more than ln(n+1) and 7 earned 15 or more. One
  wrong-date null earned 21.7 to 24.2 on every build. Of 28 true matches, 4 earned more than ln(n+1): 25 on the
  reference recording, 15.9 on the osprey cam on 11-02.
- **How the limit was chosen:** by arithmetic on those saved candidates and scores, with these recordings in
  view. Each limit of ln(n+1) + X was tried. X from 6 to 8 kept every right answer's grade, restored the 10-31
  decoy lead (+7.7 nats at ln 1000) and lifted no null's margin past 3. X of 5 or less lifted one null's margin
  to 3.43; X of 10 lifted another's to 4.82.
- **Replays, `b8abf86` against this change:** macOS arm64 builds from the benchmark machine, run on the same rows
  on one Mac, with the pass rule written down before any row of this change ran. The rule: no null graded medium or
  high, every row `b8abf86` asserts correctly stays correct and asserted, and no wrong assertion anywhere.
  - Development rows (six with a known place, nine wrong-date or wrong-place nulls): 5 right and asserted against
    4, none wrong. The osprey cam on 10-31 rose from low to high at 0.12 km. Every other row kept its grade and its
    distance.
  - The 33-null battery: 26 low and 7 with no location on both builds, every row's grade the same; no medium,
    no high, no fault.
  - The eagle cam's clip, the seventh development recording, is unchanged: low at 0.68 km with the same evidence.
  - The rule passed. The limit was chosen on these rows, so this shows no harm on them; it is not an
    independent test.
- **Set K (read after its seal; development only):** first-order arithmetic on its saved runs. On `b759c6f` and
  `1dec7d6`, `k_weehawken` was 41 m from the truth and low on its decoy clocks alone (23.99 nats against 27.04).
  Its −2 h decoy's best candidate held one chance match with 20.44 trace nats against a null of 262 samples.
  Under the limit that match takes 12.48, the decoy 19.08, and the gate's lead +4.91. No top candidate or rival
  on any set K row changes evidence. Every set K null fails the core-match or margin gate, so none can rise.
  This is not a replay: the search pruned and refined with the old values.
- Test: `search::tests::null_tail_reaches_three_orders_past_the_sample_and_no_further`. On a 315-sample null of
  that shape, a match at chi 1.05 now takes exactly ln(316) + ln(1000), where the fitted tail alone would give
  more than 25. A chi inside the sample keeps its empirical value, and one just below the sample stays positive
  and below the limit. `null_tail_extends_beyond_samples` passes unchanged.
- Checked on rch (Linux, worker vmi1152480): fdop-core 267 passed and the root package 44 passed. Workspace
  Clippy with warnings denied passes. Four fdop-core tests fail, the same four that fail on `0dae249` without
  this change: `fast_edge_passes_reach_measurement_at_both_recording_ends`,
  `grazing_passes_are_heard_across_exact_clock_seeds`, `three_flights_locate_the_observer_and_beat_every_decoy`
  and `refinement_climbs_from_a_start_beyond_one_move_per_scale`. They fail with the same values with and without
  this change, and neither `curvematch.rs` nor `detect.rs` calls `trace_nats`. The same four fail, bit for bit, on
  macOS arm64. The macOS release build passes `fdop selftest`.

### Say why the full date window is fetched before fetching it

- When the `creation_time` window's grade is low or absent, `locate` now logs that grade and that it is widening
  to the full date window before it checks which of those days adsb.lol has published. `af51296` had replaced
  the earlier "widening to the full date window" line with lines written only after that check, so a check that
  fails (no published day covers the window) left no line saying why the wider days were asked for.
  `pipeline::tests::empty_metadata_search_fetches_the_wider_dates` asserts that line and failed on `72e021f`
  (the benchmark machine's `check_72e021f`; 40 of 41 root-package tests passed). No grade, window, gate or warning
  changes.
- Checked on `dc7f11a` plus this change (Linux, rch worker vmi1153651): the root package's 44 tests pass (1
  ignored), that test included; workspace Clippy with warnings denied passes; `fdop selftest` passes (1.7 m,
  radius 75 m). `rustfmt --check` passes on the changed file. The workspace's other crates' tests did not run, and
  no macOS build of this change has finished. `pipeline.rs` is unchanged between `dc7f11a` and the base of this
  commit.

### Recover valid hillside passes rejected by approximate geometry

- Let a terrain-dependent distance or clearance rejection reach the same bounded exact-CPA
  check already used for hillside clock recovery. Finish every original sample and fallback
  first; only a track with zero original hypotheses and eligible terrain differences receives
  the second geometry pass. Preserve any nonempty original cloud and its ordering exactly.
- Reuse cross-track clipping to find an in-region candidate even when every approximate
  distance fails. The new midpoint only records retry eligibility during original sampling;
  it cannot add a point or suppress an established interior fallback. Retry at the actual
  observer through the existing 150-second nearest-CPA search, retaining clock, exact speed
  and range, track-gap, interior-CPA, clearance and hypothesis-budget checks.
- Two crossing climb/descent tracks over a 40% slope previously yield no location despite
  physically valid exact passes. With ordinary three-second timing and 25% distance floors,
  the corrected 6,650 m lateral case recovers both intended flights within 0.351176 m at zero
  clock error. Twelve full-search scenes across three phases/four slopes pass, alongside
  physical/clock/zero-cap controls and fourteen neighboring native tests. All 33 previously
  positive scene pairs retain every ordered hypothesis field bit; three empty cases recover.
- Test-root Clippy passes with warnings denied, and the combined production engine selftest
  keeps its baseline result. Three alternating component timing trials measure accepted flat
  workloads at 0.655 versus 0.657 ms before and accepted slopes at 2.171 versus 2.080 ms before.
  The new recovery costs 0.572 versus 0.309 ms; an incompatible empty sloping case costs 1.318
  versus 0.168 ms per two-event/two-track workload. This bounded extra work buys recovery,
  not a runtime improvement. No full hillside-coverage or field-accuracy claim is made; no
  reference, wrong-date or field replay was available.

### Map wind-distorted flyovers into the coarse curve bank

- Map each retained locally straight pass through its observer-specific moving medium into the
  existing bank's equivalent speed, distance and heard centre. The general quadratic includes
  non-perpendicular CPA anchors; only adjusting arrival delay would leave the wrong frequency
  shape. Query actual source/receiver heights and time, including local wind when the regional
  sound table is calm. Preserve original calm arithmetic and refuse invalid or unrepresentable
  subsonic paths. No additional template, dependency or per-grid cache is introduced.
- Keep exact scoring, physical amplitude weights, empirical nulls, decoy comparisons, thresholds
  and confidence gates unchanged. The mapping is exact for a homogeneous, constant-velocity
  frequency curve; it does not establish equivalent amplitude weighting or field accuracy.
- An actual old-module replay of a fixed 900-second PCM scene, with two 190 m/s aircraft, 35 m/s
  east/north wind, all 221 templates and 25 observer cells, produces no coarse candidates or
  exact starts. Its unchanged exact scorer already hears both aircraft at truth. The corrected
  matcher reaches one mode at the correct synthetic cell with both aircraft, zero clock error
  and 8.606058 nats evidence. Wrong-clock and pure-noise controls return no modes; the positive
  explicitly remains unconfirmed without decoys.
- All six new native regressions pass, covering actual propagation equivalence, invalid media,
  exact calm stamps, prior-clock independence, observer-local atmosphere queries and full PCM
  recovery. Component Clippy passes with warnings denied. The combined production engine
  selftest through real FFmpeg retains its prior two-flight result. No reference, wrong-date
  or field replay, full-workspace build pass, or runtime improvement is claimed.

### Complete a fast pass's central drop without restarting its fitted ridge

- Extend the existing bounded continuation to steep fits beyond the primary detector's speed
  bank whose sole failed gate is central-drop coverage. Retain the final guided tolerance and
  original spectrogram for this case; a new broad band can lose the already converging ridge.
  Missing-side continuation keeps its existing spectral rebuild. Free reseeding, thresholds,
  detector identity, time bounds and the six-round continuation ceiling are unchanged.
- Keep an optional replacement spectrum so a successful central-drop continuation reuses the
  original allocation. Accepted measurements stay on their original path; unsuccessful retries
  retain the original refusal. Every recovered event must have continuous retained support for
  both eight-second sides through the CPA and pass every existing gate.
- The actual detected 180-second tail previously stops at 11% central-drop coverage and no
  independent aircraft. Three additional fits, six total, now follow 91.56% and recover
  83.084086 Hz, 244.897978 m/s, 698.011988 m and 169.360513 s against truth
  83 Hz, 245 m/s, 700 m and 169.37 s. The exact old core fails the updated regression.
- Native controls preserve accepted-event/spectrum output, inaccurate accepted short-pass
  controls, missing-central/one-sided/steady-asymptote refusals, the faint-drop sensitivity
  refusal and existing edge-recovery/crop/negative-audio behavior. Complete-core test Clippy
  passes with warnings denied. The combined actual engine selftest retains both intended flights,
  four events, 1.673779 m error, a 75 m radius and +0.019586 s clock error through real FFmpeg.
  These establish synthetic recovery, not field accuracy; reference, wrong-date and field
  recordings have not been replayed.

### Recover a missing second aircraft without counting the first sound twice

- Run the existing bounded fast-edge survey when ordinary measurement has fewer than two
  independent aircraft. Preserve accepted measurements, masking their observed ridges and
  detected harmonic-family ratios in both residual bank scoring and candidate acceptance.
  Interpolate only through observed stretches with at most three-second gaps; never extrapolate
  or infer ownership from potentially inaccurate fitted geometry. Occupied samples remain in
  scoring denominators. The original empty-owner recovery API remains available.
- Share the ordinary detector's remaining candidate allowance and detection slots. Reserve
  already accepted aircraft against the 24-independent-event limit; retain physical gates,
  expanded-search provenance, harmonic rebasing, final event ordering and cut warnings. Both
  `locate` and `detect` receive the extension through their shared recording analysis.
- Two fixed 30-second mixtures now retain the original accurate 450 Hz aircraft and recover
  a separate 83 Hz, 245 m/s, 700 m aircraft. The preceding routine fails the new regression
  with one event instead of two. The stronger mixture also locates through the actual search
  and refinement: both intended core matches, 2.315639 m error, +0.004065 s clock error and
  no truncation, using a known start and orthogonal synthetic tracks.
- Native controls retain two inaccurate single-pass fits as one event each, preserve a genuine
  150/300 Hz harmonic family as one aircraft, keep the earlier empty-result recoveries, and
  refuse noise, steady tone and reversed audio. Original measurements and spectra are checked
  exactly where applicable. Component Clippy passes with warnings denied.
- The combined actual production engine selftest passes real FFmpeg decoding, detection,
  measurement, association and refinement: four events, both intended flights, 1.673779 m
  error, 75 m radius and +0.019586 s clock error, identical to the prior baseline. These are
  native synthetic component/engine results. Full application execution is still blocked by
  unchanged `asupersync` dependency compilation; no reference, wrong-date or field replay
  is claimed.

### Find the same closest approach without scanning the whole window

- Search outward from the proposed emission time on the original two-second sampling lattice.
  Two three-sample cursors retain constant scratch space. Once an interior closest approach
  is known, stop a direction only when every unvisited refinement bracket is strictly farther
  in time. Keep the same golden-search brackets and arithmetic, first-sample tie order,
  interior-over-boundary preference, and exhaustive fallback for nonfinite window arguments.
- The native track suite passes all 36 ordinary tests. New regressions compare every returned
  closest-approach bit against the previous exhaustive iterator for 3,024 queries across
  straight, turning, sparse and invalid-segment tracks, plus 63 return/tie/boundary queries.
  Complete core test-root Clippy passes with warnings denied.
- `nearest_cpa_benchmark` passes six alternating-order trials of 20,000 queries over a 150 s
  half-window: 256-422 ms exhaustive versus 43-107 ms outward, with a median paired speedup
  of 5.27x. This pinned-nightly O1 native component measurement does not measure total search
  runtime. Search gates, track interpolation, result values and confidence calculations are
  unchanged; the adjacent narrow-clock, wind and full hillside localization regressions pass.

### Retry hillside flyover clocks at the actual observer

- Recover a clock-rejected hypothesis by using the existing exact nearest-pass calculation
  when a climbing or descending flight's coarse CPA line used a different terrain height
  beneath the aircraft. Keep the candidate observer fixed, recompute propagation at its
  actual CPA, and retain that exact emission time in the hypothesis.
- Run this retry only after the original coarse geometry and region checks, and only when
  the original clock estimate failed. Accepted hypotheses keep their original coordinates,
  clocks and emission times. Retried passes must satisfy the unchanged clock window, exact
  speed/distance gates, interior-CPA rule, track-gap limit and microphone terrain clearance.
  Hypothesis accounting, search budgets and confidence rules are unchanged.
- A native probe on the preceding production source used two crossing climb/descent tracks,
  a known recording start and a planar hillside. Flat terrain retained one hypothesis per
  intended flight; grades +0.1, +0.2 and -0.2 retained zero for both, despite the true CPAs
  passing the existing gates. Add an assertive regression for those four scenes, the
  intended flight identities, unchanged flat counts, hypothesis-budget accounting, and
  wrong-clock, track-gap, terrain-clearance, speed and distance controls.
- Native follow-up: the committed hypothesis regression and its extension through complete
  search/refinement pass. The original source finds no location on all three slopes; the
  retry recovers both intended core matches with 0.219068, 0.257398 and 0.493137 m position
  error, at most 0.004065 s clock error, and no truncation. The flat control retains its
  one-hypothesis-per-flight count and 0.000006 m result. Wrong-clock, track-gap, clearance,
  speed, range and hypothesis-budget controls pass unchanged.
- Eight adjacent native search checks also pass, including eleven wind/still-air scenarios
  and fifteen tight-region localization scenarios. Complete still-air result fingerprints
  retain their preceding values. These are synthetic search-layer checks against the actual
  core and locked numerical dependencies; reference, wrong-date and field recordings have
  not been replayed. The coarse terrain locus remains an approximation.

### Keep wind-delayed flyovers inside a known recording clock

- Use the candidate observer's path-averaged atmosphere and moving-medium travel time when
  constructing windy search hypotheses. Previously this stage used `d / c`, even though final
  scoring includes wind; a valid pass could be discarded before the two-event clock join.
  Query the observer's own path after the geometry gates, including when the air beneath the
  aircraft is calm. Preserve the original still-air clock expression and every existing gate,
  hypothesis budget and refinement rule.
- Three native search regressions cover eleven synthetic scenarios: four 35 m/s wind directions
  at two timestamp origins, two still-air controls, and spatially varying wind that is calm at
  the aircraft and windy at the observer. The original source fails both wind tests with zero
  hypotheses for one intended flight and no location pair. The changed source passes all three,
  recovering both intended core matches with under 0.408 m error, about -0.004065 s clock error,
  and no truncation. The complete still-air results have identical before/after fingerprints
  at both timestamp origins.
- This is native search-layer validation using the real production modules and locked numerical
  dependencies. It does not establish wind-affected PCM recovery or field accuracy. The existing
  coarse emission-time bound and terrain projection remain approximations; reference, wrong-date
  and field recordings have not been replayed for this change.

### Let the recording audit recover the same aircraft as the location search

- Route `fdop detect` through `locate`'s complete recording analysis. The audit previously kept
  a separate detector/measurement path and missed the short fast passes recovered by the
  half-second edge survey. Both commands now share the retry, harmonic recovery, independent-event
  limit, physical gates and warnings.
- `detect` now emits events in measured-quality order, with the same final `eN` IDs as `locate`.
  Its event JSON, survey, per-event figures and traces use those IDs together; output filenames
  and JSON field names are unchanged. The command still needs no ADS-B data or network.
- Add a complete media-command regression using fixed synthetic float WAV audio: ordinary
  measurement finds no aircraft in a 30-second fast pass, whereas the shared path must recover
  exactly one accurate aircraft. The command's saved events must exactly equal the shared
  analysis, with matching figures and traces; a noise-only control must remain empty.
- The native media-path regression passes against the complete real core and locked dependencies.
  The exact original `detect` arm fails the same test because its saved events lack the accepted
  aircraft. The new arm passes both the fast-aircraft and noise-only cases, including exact decoded
  PCM, physical-fit bounds, complete saved-event equality, figures and traces. The exact changed
  component also passes Clippy with warnings denied, and changed-file formatting and whitespace
  checks pass. The FFmpeg regression remains opt-in like the existing media tests.
- These are native command-path component checks. Full application execution remains blocked by
  the unchanged transitive `asupersync 0.5.0` dependency being killed during compilation, even with
  a single compiler thread and reduced build memory. No reference or field recording was replayed.

### Recover short fast passes after ordinary recording measurement finds no aircraft

- Give `locate` one half-second survey of the real recording edges only after every ordinary
  family fails aircraft selection. The fast edge bank uses the existing strong line and at most
  48 seconds from each end; overlapping crops are merged and internal crop seams cannot create
  eligible recording edges. Original accepted recordings retain their analysis unchanged.
- Carry forward the ordinary detector's unused 400,000 candidate-cell allowance and remaining
  detection slots. Preserve the combined three-times-cap acceptance stop, residual ownership,
  harmonic families and final 60-detection limit. The ordinary detector API and stage output remain
  available unchanged; its last contrast stage now debits the budget exposed to this retry.
- Refine and measure recovered seeds with the original linear survey and existing physical gates.
  Preserve the 24-independent-aircraft measurement limit, rebase detection/family IDs together,
  retain every recovery event's expanded-search provenance after event sorting, and report the
  fallback and any cut. No detection, measurement or confidence threshold is lowered.
- Five native checks of the complete production recording-measurement routine pass against the
  rebuilt actual core. Two fixed 30-second PCM cases go from zero to one independent aircraft,
  recovering the 245 m/s, 700 m pass within the existing physical tolerances. Noise, steady tone
  and reversed audio stay empty. Accurate and previously inaccurate accepted controls remain
  byte-identical to the immutable original routine, avoiding the naive scan's duplicate aircraft.
  These checks include original-survey refinement, IDs, family links, caps, warnings and expanded
  provenance. Full application/workspace checks and real-recording replay remain uncompleted.
- Six focused native core checks pass: four recovery regressions, contrast-edge budget/coherence,
  and original fast-stage ordering/cap preservation. The 180-second tail control checks exact
  crop-to-recording coordinate equivalence and continued refusal; its longer normalization context
  does not supply an accepted measurement, so no long-recording recovery is claimed.
- Core library/test Clippy passes with warnings denied, changed-file formatting and whitespace
  checks pass, and UBS reports no critical finding. The unchanged production engine selftest,
  freshly relinked to the complete core, repeats both intended flights, four events, 1.673779 m
  position error, 75 m radius and +0.019586 s clock error. Existing unrelated red tests remain separate.

### Recover narrow trace-search regions between sampled flight moments

- Detect when consecutive closest-approach lines skip the entire requested geographic box.
  Bisect that interval using the actual track and terrain projection, then pass the intervening
  line through the existing hypothesis generator. Include the final partial interval without
  changing the regular sampling phase or globally increasing the flight-catalogue sampling rate.
- Keep the existing speed, track-gap, terrain-clearance, distance and recording-clock gates,
  hypothesis counting, deterministic overflow samples and truncation behavior. Invalid or
  discontinuous projection probes do not manufacture a crossing.
- Add a two-flyover regression spanning 15 box, heading, clock-phase and timestamp cases, plus
  physical-gate, budget and nonlinear-projection controls. The original native core loses
  candidates in 11 of those 15 cases; all three new native tests pass. Core library/test Clippy
  passes with warnings denied, changed-file formatting passes, and UBS reports no critical finding.
- The complete native search module finishes with 70 passing, zero failed and three existing
  resource/timing benchmarks ignored. The unchanged production engine selftest, relinked against
  the fresh complete core, passes with both intended flights, four events, 1.673779 m position error,
  75 m radius and +0.019586 s clock error, identical to the prior baseline. Full application/workspace
  checks remain blocked in unchanged `asupersync`; no reference or field recording was replayed.

### Retry the full dates when a metadata-clock candidate remains unconfirmed

- Extend metadata fallback to low-confidence trace candidates, including candidates demoted by the
  existing curve, measurement or decoy-clock checks. A plausible match at an export timestamp no
  longer blocks other recording times. A high or medium final assessment still retains the hint,
  and a standing independent curve can still rescue an empty trace search.
- Share the existing answer assessment between the retry decision and the final report, with the
  same core, clock, margin, unheard-pass, radius and measurement gates. Move required decoy checks
  before that decision; do not widen an explicit `--start` or repeat decoded audio and measurements.
- Retain the original grade and decoy failure when publication clipping leaves no new start times
  to search. A retained curve verdict from another clock window cannot adopt, confirm or conflict
  with the wider answer; its original window remains available in diagnostics.
- Thirteen native tests using the exact production assessment, geometry and gate definitions pass,
  including accepted high/medium answers, rejected candidates, standing-curve rescue, decoy demotion,
  clipped-window preservation and explicit-start controls. This verifies decision logic. Full
  application checking stopped in the unchanged `asupersync` dependency with SIGKILL, including an
  optimization-disabled, serialized retry, before reaching the pipeline. The full synthetic
  recording retry and workspace/field validation remain uncompleted.

### Search the requested curve-grid boundaries at their physical observer positions

- Bound the geographic box's full WGS84 projection instead of a metre-per-degree rectangle. Retain
  centre observers on narrow axes and project a one-cell fringe onto the requested boundary, so tiny
  and long, thin regions do not silently lose their valid search locations.
- Store actual terrain-plus-microphone ENU observers for coarse flight votes. Previously the vote
  combined nominal tangent-plane east/north with only the observer's physical up coordinate, so it
  could score a different location from the one reported. Expand index lookup by the measured
  displacement, then keep the existing exact physical range check.
- Expose checked grid allocation and use it for the CLI's unchanged 200,000-cell limit. Invalid,
  overflowing and unprojectable dimensions are rejected before allocation. Persistent grid storage
  grows by 20 bytes per cell, about 3.8 MiB at the CLI limit; evidence and hearing gates are unchanged.
- Four native regressions pass against the actual production physics, track, spectrogram and curve
  modules. Three fail against the original geometry: a 1 m half-width box has no observer, a long thin
  box misses a boundary by 1,178.44 m, and a coarse arrival differs from its reported observer by
  4.447 s. Independent WGS84 projection and allocation checks also pass. Component Clippy passes
  with only the unchanged helper unused by that subset exempted from dead-code linting. The full
  102-test production-module run finishes with 99 passing and three failures, each reproduced on
  the immutable baseline: grazing-pass hearing, the refinement control, and the three-flight margin.
  Noise, rumble, typed-noise and fast-aircraft controls pass. Workspace and real-recording validation
  remain separate; no field accuracy claim follows.

### Refine the whole clock interval after the scan reaches its sample limit

- Keep a broad fitted recording-clock interval's optimum reachable after the 400-cell scan cap
  enlarges the sample spacing. Continuous refinement uses that actual spacing when it exceeds
  the nominal 0.25 s step; ordinary windows retain their original bracket and evaluation sequence.
- Extract the existing scalar profiler without changing its objective or final evaluation at the
  returned clock. The caller's retained trace fits still describe exactly that clock.
- Add an analytic regression at zero and Unix-epoch offsets, with asymmetric broad windows,
  nonfinite-cost and zero-width controls, plus a weighted two-flyover regression on fixed observations.
- Native pinned-nightly execution of the complete scalar profiler and its analytic test fails
  before the repair at a 0.263864 s error and passes afterward within 0.01 s in all six clock cases.
  The weighted two-flyover regression also passes against the complete native core after its
  dependency build completed. Full-workspace validation is separate; reference and field recordings
  have not been replayed. This is a numerical regression result, not a new accuracy claim.

### Keep usable weather when missing hours lie outside the recording window

- Parse the original hourly rows bracketing the requested interval before requiring their temperature,
  pressure and winds. An incomplete unrelated hour no longer forces a short recording to lose its
  pressure-level or surface weather. Required endpoints still follow the existing failure and fallback rules.
- Validate intact, matching hourly time axes without compacting malformed entries onto another hour's data.
  Require source coverage instead of extrapolating an uncovered window; a late-night request includes the
  following midnight bracket. Exact-hour point windows retain one profile, fractional points both brackets.
- Add offline cached-response regressions for positive recovery, pressure/surface fallbacks, midnight,
  point windows, malformed and shifted axes, and full-day interpolation equivalence. Recovered complete and
  partial responses must agree exactly; comparison with all valid day columns allows only 1e-12 m/s rounding.
- Validation: changed-file formatting and whitespace checks pass, and UBS reports no critical finding.
  The cached-weather regressions have not executed here: the cold dependency build stalled before
  application checks, including after a one-job, reduced-optimization retry through real RCH. No full
  workspace, CLI selftest or real-recording improvement is claimed from this source change.

### Reuse Doppler interpolation coefficients across the recording-clock search

- Prepare each ratio grid's monotone cubic intervals and finite differences once, rather than repeating
  those calculations for every trace sample at every trial clock. The evaluation expression, bounded
  cubic acceptance, linear fallback, missing support and physical prediction spacing are unchanged.
- Add short-grid and affine-curve checks alongside the existing polynomial, turn, plateau and gap tests.
- Validation: the two native interpolation test functions pass. A native comparison using the original
  and changed source evaluates 257,664 samples across monotone, turning, flat, noisy, missing and extreme
  grids: every finite value is bit-identical, and missing support is unchanged. A preliminary interpolation
  microbenchmark was about 30% faster; this is not an end-to-end runtime measurement. Changed-file
  formatting and whitespace checks pass; UBS reports no critical finding. Full core and workspace
  validation could not complete because the shared executor's cold dependency builds stalled.

### Preserve recording clocks when timestamp rounding crosses a boundary

- Round the UTC instant to milliseconds before splitting the clock into hours, minutes and seconds.
  A time such as `23:59:59.9996` now reports the following day's midnight instead of the same day's
  `23:59:00`. Minute, month, year and leap-day carries follow the same rule.
- Keep whole-second and three-digit fractional output, without changing accepted start-time inputs.
- Add explicit civil-boundary examples and 160 parse/format round trips with a 0.5 ms error limit.
- Validation: all five time-module tests pass with the pinned nightly; both new regressions fail when
  run against the original formatter. Changed-file formatting and whitespace checks pass.

### Refine accepted aircraft using locally supported raw spectral vertices

- Preserve normalized-ridge discovery and recovery, then optionally refine an already accepted aircraft
  using only qualified peaks with a valid local raw three-bin vertex. This removes biased normalized
  frequency samples without climbing to a remote raw peak or changing SNR, quality or aircraft thresholds.
- Adopt a replacement only when its own fitted observations pass every original gate and the same
  aircraft bounds. Otherwise retain the original accepted trace/fit. Refusals and fitted-ridge continuation
  retain their existing paths; final coverage, uncertainty and diagnostics use the selected observations.
- Add a raw-vertex regression and extend eager-diagnostics/failure-fallback oracles while keeping exact
  trace/full-fit comparisons. Existing harmonic and fast-pass accuracy assertions are unchanged.
- Validation: all 36 ordinary measurement cases and all eight trace cases pass natively. Harmonic distance
  error falls from 73.7898 m to 0.0620 m; the 245 m/s pass's tone error falls from 0.376272 Hz to 0.002579 Hz
  and its distance error from 46.9282 m to 0.5368 m on the existing fixed PCM fixtures.
- Combined with the detector repair, four contrast-edge physical recovery/control tests and the original
  false-addition regression pass. The production engine selftest through real ffmpeg finds both flights,
  with 1.673779 m position error inside 75 m and 0.019586 s clock error.
- Native execution used actual core source and pinned dependencies, with the statistical path compiled
  from 46 verbatim upstream items plus unchanged beta-kernel modules to fit the executor. Full core
  test-source type checking and native Clippy (`-D warnings`) also pass against original complete
  dependency metadata. Full workspace/CLI builds remain resource-blocked; reference/wrong-date/field
  recordings were not replayed, and no real-recording accuracy or runtime improvement is claimed.

### Corroborate short contrast-edge candidates on a coherent native-frame curve

- Reject short sparse aliases unless the intervening survey frames support one physical Doppler curve
  inside the same frequency/time cell. Hold speed, distance and observed-frame coverage fixed; sweep
  frequency-rounding intervals exactly and check bounded subframe CPA phases.
- Keep the original sparse effective sample counts and existing strong line. Denser sampling earns no
  extra score by itself; owned and out-of-band samples contribute zero with their denominators intact.
  Existing candidate order, budget, reported scores, earlier detections and cap accounting are preserved.
- Add a production detector regression at two survey hops covering continuous support, subcell offsets,
  sparse-only aliases and alternating neighbouring peaks.
- Validation: eight native detector component checks pass. The original 35 dB swell regression fails on
  the baseline's false 747.510 Hz / 35.5 s short curve and passes after the repair. All four cropped PCM
  coarse/refined catalogues are byte-identical to baseline; earlier-stage/cap and negative controls pass.
  Full core test-source type checking and native Clippy (`-D warnings`) pass against the original
  complete dependency metadata. Full workspace/CLI execution remains blocked by dependency-build resource failures. These checks do not
  exercise measurement/search or establish field accuracy; reference and wrong-date recordings were not
  replayed. The separate fast-edge recovery failure is unchanged.

### Preserve usable aircraft through malformed rows and incomplete feed metadata

- Skip non-array scalar trace entries consistently with existing null/object handling. A boolean, number or
  string in an otherwise valid trace no longer discards every good report for that aircraft. Pending ground
  and new-leg boundaries survive the skipped row; malformed JSON remains a parse failure.
- Prefer the first recognized type in the established same-day feed order. An unknown nonempty designator
  from production no longer hides a recognized secondary-feed type or causes strict ingestion to drop its
  flight. Preserve preferred duplicate positions, recognized-feed priority, unknown fallback and boundary-only
  metadata exclusion. Existing caches are not silently rebuilt.
- Add real archive/build regressions for all JSON scalar categories, exact retained geometry across a ground
  boundary, both input orders, strict/permissive unknown policies and boundary-only sources.
- Validation: all 30 native ingestion/build component tests pass (27 existing, 3 new, none ignored). The
  scalar and recognized-type regressions both fail against the original production snippets and pass with
  these fixes; the boundary-only control passes in both. The temporary driver imports the actual source
  modules and exact shared support definitions with workspace-pinned dependency artifacts; it does not
  exercise the HTTP runtime or full crate. Full-crate tests and workspace Clippy remain blocked before
  application checks by SIGKILL while compiling unchanged runtime dependencies. Changed-file formatting
  and whitespace checks pass; no end-to-end or field-accuracy claim is made from component tests.

### Analyse a recording once for all decoy-clock searches

- Share the original media information, decoded duration, detections, measured traces and spectra across the
  four decoy clocks. Each clock still checks archive availability, loads its own tracks and atmosphere, and
  rebuilds its wind-dependent speed gates. Detection, fitting, event ordering, provenance, caps and confidence
  thresholds are unchanged. The shared observations are borrowed without cloning their spectral buffers;
  survey images are released before the searches.
- Keep the audio warnings and per-decoy detection/event artifacts. `result.json` adds
  `extra.audio_analysis_reused`; reused decoys record zero for decode, detection and measurement time, while
  ordinary runs retain their actual timings. Decoys still draw no figures or maps.
- Extend the offline known-answer integration with exact fresh/shared comparisons for detections, events and
  complete search results, covering both the real clock with its matching flights and an empty shifted clock.
  The four decoys must share the original audio artifacts and retain their own atmosphere and search inputs.
- Preserve the concurrent `creation_time` decoy change (`b759c6f`); both explicit-start and metadata-window
  integration cases require four shared-audio decoys.
- **Validation:** changed-file formatting and whitespace checks pass, and independent source review found
  no equivalence or lifetime issue. Native test execution is blocked by SIGKILL while compiling unchanged
  dependencies (`wide`, then `syn`, then `asupersync`) on this memory-constrained executor, including a
  single-job, unoptimized, no-debug retry. The added integration assertions have not run here. No full CLI,
  workspace-pass, field-replay or measured speedup claim is made; historical development timings predate reuse.

### Check creation_time answers against decoy clocks too

- The decoy-clock gate below now also runs when a high or medium trace answer came from the file's
  `creation_time` window, the narrow window a recording without `--start` gets from its metadata, as a phone
  recording usually does. Before, only `--start` runs met the gate, so these answers could be as fragile as the
  wrong date `c2c7578` graded high. No development, null or benchmark row tested this path: every one passes
  `--start`, and none of the six development recordings carries `creation_time`.
- The whole window is moved. Each decoy gets the moved window's centre as `--start` and its half-width as
  `--clock-tol`, so it reads no metadata. Steps are whole hours, at least the window's width plus 10 minutes, so no
  decoy window reaches the true start. `--start` with a `--clock-tol` up to 1,500 s keeps 1 h steps, so `--start`
  runs are unchanged. A one-hour recording's 3,840 s `creation_time` window gets 2 h steps. A full-date search,
  with neither or after the `creation_time` window found nothing, still runs no decoys: it compares every clock.
- Development rows (Mac, `ct_dec4`): copies of the reference recording and the osprey cam's 11-02 recording, with
  the same audio packets and `creation_time` set to their start, run without `--start`.
  - The reference recording: high, 0.26 km from its `--start` answer. Its decoys at −4, −2, +2 and +4 h reach 19.32
    nats at best, against 33.28, so it leads by 13.96.
  - The osprey cam on 11-02: high, 0.04 km from its `--start` answer. Its window is 2.8 h wide, so the decoys step
    by 3 h. The −6 h decoy found nothing, and the best, +3 h, reaches 22.68 against 30.22, a lead of 7.54.
  - At the null battery's three wrong places, all six runs stay low, so none reaches the gate. These rows show no
    wrong answer the old code would have asserted: the change closes a path that no row tested.
  - The reference recording with `--start` (`ab_dec3_dec4`) is unchanged, to the same decoy evidence.
- Tests:
  - `decoy_windows_stay_clear_of_the_searched_window`: the step for windows of several widths, and, for
    half-widths from 0 to 20,000 s, no decoy window within 10 minutes of the searched one.
  - `decoy_runs_move_only_the_start_and_skip_the_curve_match` now also builds a `creation_time` window's decoy.
  - `decoy_shifts_keep_each_clock_window_inside_the_dates` adds the 2 h steps.
  - The `creation_time` known-answer test now requires its answer to pass four decoy clocks, whose directories
    hold no image. It required that none ran.

### Check high and medium answers against decoy clocks

- A high or medium answer from the trace search, on a run given `--start`, now meets a new gate, `decoy clocks`.
  `locate` runs again with the start moved by −2, −1, +1 and +2 hours. Where a clock window would leave `--dates`,
  the next of ±3 and ±4 hours stands in, and a decoy that fails is skipped. The answer's top evidence must lead the
  best decoy's by 3 nats, the medium margin line, or the answer becomes low. Fewer than four decoys also mean low.
  Each decoy writes its own run directory, `decoy_clock_<shift>h/`, inside the answer's, with no figures or map,
  and looks up no place name online. Curve-only answers are unchanged; runs without `--start` were too, until
  the entry above.
- Why: on `c2c7578` the osprey cam's 11-02 recording, searched on 10-31, graded high 34 km off with a 6.34-nat
  margin (`n33_c2c7578`). `8be452d`'s peak-chirp factor tipped it, but the factor is correct physics. Without it,
  the same recording at a wrong place grades high instead (`n33_gnochirp`). The margin compares explanations at one
  clock, so it cannot tell chance fits to a recording's strong passes from a real answer.
- Development rows (Mac, the offline A/B harness, `ab_c2c7578_dec1`):
  - The five right answers keep their grades. Each one's lead over its best decoy, in nats: the reference
    recording, high, +16.0; the osprey cam on 10-31, high, +14.0; on 11-01, high, +23.1; on 11-02, high, +17.9;
    Duke Farms, medium, +67.8.
  - Every low or no-answer row is unchanged, to the same evidence.
  - The wrong date leads by 1.07 and is low (`n1_dec1`).
- Before the gate was coded, the rule was written down and run offline. It was run on these rows' decoy clocks
  (`dclock_c2c7578`) and against 17 fresh wrong dates (`f17_c2c7578`), none of which asserted. It was chosen after
  seeing one wrong answer, so these rows do not test it.
- Cost: the decoys run without the curve match, which the gate does not read. On the development rows the four
  added 229 to 543 s to an answer, and every decoy's evidence was the same to 0.01 nats as with the curve match
  on, which took 1,121 to 3,618 s (`ab_dec1_dec2`, `n1_dec2`). Without figures a decoy's directory takes about
  7 MB, against about 137 MB with them (`ab_dec2_dec3`).
- Tests:
  - `decoy_gate_reads_rows_from_real_runs`: the gate on these rows' numbers, the inclusive 3-nat line, a decoy
    with no answer, and three decoys.
  - `decoy_shifts_keep_each_clock_window_inside_the_dates`.
  - `decoy_runs_move_only_the_start_and_skip_the_curve_match`: a decoy's arguments differ from the answer's only
    in the start, the run directory, `quiet` and the curve match.
  - The long-video known-answer test now requires its answer to pass its decoy clocks, with four decoy directories
    that each hold a result and no image, and the `creation_time` test requires that it runs none.
  - `fdop-core`'s seven red tests are the same as on `c2c7578`.

### Refine curve locations on fixed observations

- Separate local geometry fitting from template-dependent evidence support. After the existing
  evidence search, fit each mode's physical Doppler paths on fixed observed frames, weights,
  approach/recede partitions and per-flight timestamp offsets. Fractional frequency rows fit
  within each original emitted tone's one-row neighbourhood.
- Apply the procedure to every eligible retained real and decoy mode, including modes outside
  the expensive evidence-refinement budget. Preserve the existing refinement-disable controls,
  candidate limits, calibrated scorer, per-flight slack, hearing threshold and radius rules.
- Recompute evidence at the fitted point and shared clock. Require a one-to-one match to every
  fitted independent source visit, with the same track, observed arrival support and tone
  neighbourhood; otherwise retain the original mode. An actual overlap regression caught
  swapped tone identities before this guard, and all original assignment assertions remain.
- **Validation:** ten focused native core checks pass through genuine RCH on integrated main.
  The existing circuit-plus-crossing regression improves from 340.026957 m / -2.500 s error
  to 35.336527 m / -0.500 s, retaining all four heard visits and the original accuracy bounds.
  Controls cover overlap/absence/same-tone assignment, retained modes, real/decoy symmetry,
  alternative clocks, fast crossings, duplicate events, per-flight timing, simultaneous tones
  and noise. The multiple-mode case is coverage-only; the original localization failure and
  the intermediate source swap both have genuine native red/green evidence.
  Core all-target Clippy passes with warnings denied on the integrated source.
- **Limits:** the separate grazing-pass hearing failure remains below the existing threshold.
  No field-accuracy, reference/wrong-date replay or complete CLI/workspace claim is made.

### Continue fast fitted ridges that still lack approach or recede coverage

- After the original guided and free-trace attempts fail, renew spectral support from the
  original fitted geometry when its speed already exceeds the primary bank's 175 m/s limit,
  the ridge is steep, and side coverage is its only failed gate. Continue that same
  observed ridge for at most twice the configured fitting rounds, capped at six. Complete
  the ordinary rounds first, then stop on acceptance or when missing-side coverage stops growing.
- Require both eight-second sides on the retained continuous ridge through the fitted CPA.
  Reuse the existing three-second gap limit; isolated retained points cannot supply a missing
  approach. This corrects a premature 9 dB acceptance and allows the fixed 12 dB case to
  finish converging, without changing a physical-accuracy bound or introducing a tuned cutoff.
- A continuation that loses its ridge records a failure even after a successful fitting round,
  preventing premature acceptance of the preceding fit. A focused failure-injection unit
  regression covers this exit and preserves the original non-continuation behavior.
- Retain the original detection, analysis interval, normalization context and CPA-drift
  limit. Every existing physical and trace-quality gate still applies. Successful recovery
  retains its actual spectrum and uses the existing `reseeded` marker; failed recovery
  preserves the original refusal. Existing accepted measurements retain their full output.
- Add full survey/detection/measurement/independent-event recovery checks for short fast
  passes, exact accepted-output comparisons including spectra, and noise, steady-tone and
  reversed-pass controls. The detector, masks, candidate caps and confidence thresholds
  remain unchanged.
- **Validation:** all four new PCM pipeline regressions and the failed-retrace unit control pass
  on the pinned nightly through genuine RCH. The four previously refused 30-second 215 m/s scenes each recover one
  independent event, with maximum errors of 0.145 Hz, 0.206 m/s, 3.44 m and 0.0108 s in tone,
  speed, distance and arrival time. Existing accepted outputs and spectra compare exactly;
  the late 0, 9 and 12 dB refusals also compare exactly. These tests cover all ten fixed
  early/late attenuation scenes, and the four interference controls supply no aircraft-like
  event. The unchanged accuracy assertions first failed on the original production path.
- Core all-target Clippy passes with warnings denied. The unchanged production selftest module,
  freshly linked to the final real core/types libraries and using FFmpeg, recovers the correct
  two flights with 1.312094 m position error inside its 75 m radius and +0.014154 s clock error.
- The complete early/late attenuation check caught a wrong 159 m/s acceptance from a late
  245 m/s source in the initial broader retry. Restricting continuation to the existing
  fast-fit domain preserves that refusal; a permanent regression covers the counterexample.
- **Limits:** accepted late fast-pass misfits remain unchanged and unresolved. This recovery
  supplies more usable audio measurements; it does not establish field accuracy or repair
  the detector's earlier-ownership masking by itself. Full application compilation remains
  memory-blocked in unchanged `asupersync`, and the workspace formatting check still reports
  differences. Release-CLI, full-workspace and reference/wrong-date/field replays are not claimed.
- The existing harmonic-family and longer 245 m/s accuracy tests still fail. Continuation-off/on
  diagnostics reproduce the same selected events and spectra. In the longer case, continuation
  adds an accurate alternative, but selection keeps the existing 83.37627 Hz fit against 83 Hz;
  its unchanged 0.3 Hz assertion still fails. The diagnostic's broader all-event-equality
  assertion also failed at that newly recovered alternative; it is not a passing regression.

### Recover fast Doppler measurements with physically matched spectral windows

- Size the initial, fitted-round and free-reseed spectrograms from the maximum received chirp,
  which occurs before the heard closest approach. Preserve the public readout's CPA-rate
  meaning and all existing window limits, model bounds and event acceptance gates.
- Exclude the short window's complete Hann/chirp signal width from its noise estimate, as
  the ordinary window already does. Keep the original final frequency tolerance. Correct
  resolution alone had still counted a faint fast tone's own spectral skirts as noise.
- Separate that noise-exclusion width from peak-selection and raw-interpolation bounds.
  Existing callers retain their original behavior; widening a noise reference cannot move
  the accepted peak or its local interpolation outside the original positional guard.
- Measure approach/recede support from the robust fitter's existing retained timestamps.
  Discarded points had inflated one original receding seed's approach span from 7.0302 s to
  30.6302 s, blocking its existing retry. Reusing the stored mask restores that recovery
  without changing the 8 s line, fit, point count, drop accounting, SNR or retry condition.
- Keep four fixed independently synthesized emission-phase/1/r PCM cases and the same tone,
  speed, distance and timing accuracy bounds. Three require accepted measurements. The faint
  260 m/s case also requires accurate physical parameters, but exact physical guidance observes
  only 13.6963% of its central drop, below the existing 15% line; a separate control requires
  that specific refusal. The initial exploratory expectation that all four should be accepted
  failed and was disproved by this exact-guidance check; it is not a four-case acceptance claim.
- Final native core regressions pass, including the original recovery/refusal, no-ridge,
  stepped-tone, slow-source, nearby-ridge, steep-skirt and short-clip contrast-edge controls.
  Core all-target Clippy passes with warnings denied. The unchanged production selftest module,
  linked to the final real libraries and using FFmpeg, recovers the correct flights with
  1.3121 m position error inside its 75 m radius and +0.01415 s clock error. Full application
  compilation remains memory-blocked in unchanged `asupersync`; this is not a release-CLI,
  full-workspace or field/reference/wrong-date replay claim.

### Recover independent tones hidden by overlapping flight claims

- Keep the original strongest-tone assignment, then recover distinct unclaimed peaks for
  trajectories rejected because another flight owns their first-choice pixels. A quieter real
  tone can now credit an overlapping pass instead of being discarded before ownership is known.
- Finish every original claim before recovery, preserving independent original matches. Check
  peaks against the full tone profile, including claimed neighbours, so an owned ridge's shoulder
  is not promoted into a second tone. Keep harmonic ownership, coverage, type priors, nulls,
  timing penalties and the existing 6.9-nat heard threshold. Real and decoy scores share the path.
- Require recovered evidence to survive removal of positive harmonic contributions already
  claimed along full accepted paths. Keep unrelated partials and original normalization; a new
  claim invalidates pending residual scores. Retain the normalized frequency rows for exact
  harmonic ownership, adding one `f32` image the size of the comb without recomputing the STFT.
- Compute and cache alternate profiles only for actual collisions; existing maximum scores
  bound which clock slots can improve the recovery. No wider candidate bank or raised cap.
- Add a synthetic three-flight PCM recovery that fails with two heard passes on the old scorer,
  absent-source and same-tone controls, a competing-owner preservation regression, and an
  exact original-output comparison for noncolliding matches. The single-source control caught
  a false shoulder peak during development and passes with full-profile peak qualification.
- **Validation:** all three focused native core regressions pass together on the pinned nightly
  through genuine RCH: positive recovery and absent/same-tone controls, exact original-owner
  protection, and complete noncolliding-output equivalence. Assertions and thresholds remain
  unchanged. Manual comb images without retained frequency rows keep the original assignment.
  All three also pass after integration with the concurrent retarded-time bank-weight correction,
  alongside its two physical-scoring regressions (five native tests on the integrated source).
  Integrated core all-target Clippy passes with warnings denied; independent source review,
  focused formatting, whitespace checks and staged bug-scan review found no new production issue.
- The unchanged end-to-end selftest component passes through actual FFmpeg decode, detection,
  measurement, search and refinement: correct flights, 2.365 m position error within a 75 m
  radius, and 0.0249 s clock error. This is native component evidence for the committed detector
  path, not curve-matching, full-CLI or whole-workspace validation.
- **Limits:** these are acoustic-assignment improvements. Parallel-flight location/clock
  ambiguity and field confidence calibration remain separate limitations; no real-recording
  accuracy claim is made.

### Match curve-bank weights to retarded flight geometry

- Compute the bank's inverse-range weights at emission time, consistently with its Doppler
  frequencies and exact trajectory scoring. Using the reception-time offset as the aircraft's
  emission offset had calibrated the bank to different amplitude weights, including for a
  straight constant-speed flight.
- Preserve the existing sample times, frequency rows, path durations, score formulas, coverage
  requirements and confidence thresholds. Real windows and decoy windows share the correction.
- Add actual `TrackModel` comparisons at four speeds and three ranges, with time and position
  translations, plus harmonic PCM requiring the same recovered emitted tone and raw score
  from the bank and physical trajectory.
- **Validation:** both new native regressions fail on the original production path and pass
  with the correction. The fast PCM previously scored 94.35496 in the bank versus 81.89703
  on the physical path; they now agree within 0.001 at the same emitted-tone row. The existing
  two-fast-flight location/clock/verdict test and its reversed/steady-tone controls also pass.
  The pre-existing grazing audibility failure remains below its unchanged 6.9-nat line, and
  the short-circuit fixture retains the same 340.027 m displacement and 2.5 s clock error.
  These synthetic checks do not establish complete-suite or real-recording accuracy.

### Recover faint Doppler passes in short, swelled recordings

- Add a final contrast-first edge-template scan after every existing detector stage. Short clips
  can now supply a measurable pass even when the ordinary image is compressed by a broadband
  swell and neither half can cover a full-length contrast template.
- Reuse the existing edge coverage guard, accepted-curve mask, suppression, strong threshold,
  candidate budget and detection cap. Original detections retain their order and priority;
  new seeds carry `from_contrast` through the existing expanded-detection confidence guard.
- Add four known-answer 30-second PCM recoveries, an exact original-output prefix comparison
  across 16 scenes at both 1- and 60-detection caps, and 14 reversed/steady/noise controls through
  physical measurement and independent-event selection. The new recovery regression first
  failed on the unchanged detector because it produced no seed.
- **Validation:** all three new native core tests pass on the pinned nightly through genuine
  RCH. The four recovered passes' largest absolute errors are 1.79 m, 0.114 m/s and 0.0092 s
  for distance, speed and arrival time. Focused formatting, whitespace and staged bug-scan
  review found no new production issue.
- **Limits:** the separate existing fast-edge recovery assertion still fails on the native
  baseline; this change does not loosen it. No new field-accuracy or confidence-calibration
  claim is made, and reference/wrong-date recording replays remain unavailable.

### Preserve separate flight visits when cropping cached tracks

- Keep disjoint retained sections as separate flight legs. Filtering can no longer invent
  a straight path through the reports removed between two real visits to the requested region.
- Preserve the original key for the first surviving section and reserve existing keys before
  naming additional sections. Nested crops keep distinct identities instead of colliding with
  a fragment already present in the input store. Retained endpoint flags preserve the cut
  through serialization; the binary store layout remains unchanged.
- Add a real looping-track regression that rules out a fabricated crossing during the discarded
  excursion, including after save/load, and a three-visit nested-crop regression for unique,
  stable keys and complete point payloads. Existing bracketing tests retain their exact points
  and explicitly require the new endpoint flags.
- **Validation:** all 27 native `fdop-types` library tests pass on the pinned nightly through
  genuine RCH, as does all-target `fdop-types` Clippy with warnings denied. Independent source
  review, focused formatting and whitespace checks pass. These are data-geometry and cache
  tests; no new recording accuracy or whole-workspace result is claimed.

### Recover flight crossings lost between separately filtered UTC days

- Retain bounded original airborne support around each UTC seam before per-day spatial filtering.
  A flight can now cross the requested region between reports on adjoining days even when neither
  day's separate segment enters it. Keep the existing five-minute day-join limit and interpolation
  neighbours; do not add synthetic positions or a candidate cap.
- Preserve filtering cuts and original ground/restart boundaries through raw ingestion, feed
  preference, cache serialization and cross-day merging. Keep ground-only companion evidence
  and exact new-leg times even when overlapping feeds insert reports or choose another duplicate.
  Compact dense ground events during parsing without changing any decision at the existing
  30-second minimum split gap. Boundary-only feeds cannot replace an airborne source's aircraft
  type or registration.
- Mark fresh day caches with their boundary-coverage policy. Online multi-day requests refresh
  unmarked caches; offline requests retain them with a persistent coverage warning. Single-day
  reuse remains unchanged, and a cropped store cannot claim complete boundary support.
- Carry coverage warnings from the curve matcher's independent real/decoy catalogue into the
  final report. Extend the existing real offline-catalogue test to require its missing-MLAT
  warning while preserving the caller's prior warnings and all 48 decoy clocks.
- **Validation:** all 27 actual production ingest/build module tests pass in a native component
  with real `fdop-types`, including seven new seam, boundary, pruning and bounded-support
  regressions. The raw two-day fixture now survives ingestion, cache save/load, merge and final
  filtering with either one or two reports per day. The new offline-fetch policy and pipeline
  integration tests remain unrun: unchanged `asupersync 0.6.2` compilation was killed by SIGKILL
  in both native and metadata-only attempts on the shared 8 GiB machine. The component excludes
  fetch/network/pipeline code; no full-workspace or new recording-accuracy result is claimed.

### Skip unreachable flights during confirmation and silent-pass checks

- Cache complete Hermite trajectory bounds once with the trace search's immutable time index.
  Reuse them for event confirmation and unheard close passes at candidate/refined observers,
  before repeated closest-approach scans. Retain original distance/time gates and fail open
  on unknown geometry.
- Preserve candidate order, exact scoring, selected passes, comparison budgets and confidence
  thresholds. Add a complete-output oracle with 1,024 distant flights, still/windy propagation,
  returning flights and between-knot excursions, plus grazing/invalid-input controls.
- **Validation:** all six focused native search checks pass, including both new regressions,
  narrow-circuit confirmation, same-pass exclusion, upstream streamed pair joining and a closer
  silent return. The latter test now rebuilds its index after moving its fixture's trajectory;
  every original assertion remains, with an added full-list comparison to disabled bounds.
  Production uses one immutable catalogue throughout the index's lifetime.
- Across this continuation, 55 distinct focused core tests passed. This is not a full-suite
  result. Core all-target Clippy passes with warnings denied on the pinned nightly through RCH;
  focused formatting and staged bug scans passed review. CLI selftest and field replays remain
  unrun; no recording speedup or accuracy is claimed.

### Recover independently supported flight-motion components

- Keep valid horizontal turn motion when a corrupt vertical-rate report rejects the full vector,
  and keep a position-supported vertical rate when speed or heading is missing or rejected.
  Unsupported components retain the existing finite-difference fallback.
- Preserve the original full-vector acceptance path and its exact arithmetic/report credit.
  Partial recovery requires actual position support at the existing 25 m/s tolerance, keeps
  the turn-neighbour requirements, and adds no report credit. It cannot combine two individually
  acceptable residuals into a newly accepted vector that exceeded the original joint limit.
- Add analytic circle/cubic-climb regressions through raw track construction, interpolation and
  emission/Doppler prediction, plus unchanged-vector and joint-limit controls. Strengthen the
  existing corruption tests to require both rejection of the bad component and retention of the
  supported one. No cleaning, gap, physical, confidence or comparison-budget threshold changes.
- **Validation:** the same native 34-test track selection changes from 30 passes / 4 failures on
  the original production code to 34 passes / 0 failures. Sparse-turn maximum position error is
  below 30 m (old fallback above 100 m), with less than one quarter of its maximum Doppler error;
  cubic-climb errors are below 0.1 m and 0.01 Hz. README names the oracles and their limits.
  Independent review passed. CLI selftest and recording replays remain unrun; no new
  real-recording accuracy is claimed.

### Score joined seeds before one complete event pair fills memory

- Deliver completed representatives directly to the quick trace check in groups of at most
  4,096. A large pair no longer retains a complete output vector of seeds that the quick check
  will reject; only its survivors carry forward. The deduplication keys, active worker chunks
  and hypothesis clouds still consume memory, so this is not a total-memory cap.
- Preserve every representative, output order and existing scoring arithmetic. The joined
  budget still counts rejected seeds and stops after the complete pair, with the same warnings
  and margin-gate consequence. No candidate cap or confidence threshold changes.
- Add a native regression that consumes all 32,820 distinct flight pairs without collecting
  their outputs, across three input batches and multiple output groups, under one and four
  workers. The existing exhaustive ordered-output regression also passes in the full core binary.
- **Validation:** the pinned-nightly core binary also passes the rejected-seed budget and
  two-flyover localization/refinement regressions. The latter retains correct A/B identities,
  0.2 m observer error and a 75 m reported radius on its synthetic scene. This follow-up has
  no new whole-recording memory or runtime measurement.

### Reuse time interpolation throughout each ridge profile

- Prepare the fixed time coordinate of each integration frame once instead of recomputing it
  for every frequency offset. Reuse it for normalized peak selection and the existing three-bin
  raw-background correction; retain fractional weights, endpoint duplication, frequency arithmetic,
  summation order, peak rules and measurement thresholds.
- Add two bit-for-bit scalar interpolation regressions spanning fractional/large-origin grids,
  boundaries, invalid coordinates and nonfinite values. Both pass in the actual native core crate,
  alongside all six existing trace tests and both existing spectrogram tests.
- The optimized native `ridge_profile_validation` component compared 384 complete original/current
  profiles exactly and recorded seven alternating 2,400-call trials: median paired speedup 1.69x,
  range 1.56-1.79x. README records hardware and build/workload details. This is a synthetic component
  result, not a recording runtime or accuracy result; CLI selftest and field replays remain unrun.

### Restore only the three-bin correction: no climb to a raw peak several bins away

- Remove the raw-peak climb added in 82f26a9. When the three-bin raw correction is unavailable, the
  normalized vertex stands again, as before 82f26a9. 5300665's three-bin-first correction, its
  frequency-band check and its basin-boundary test stay. The climb's own synthetic test goes with it.
- Why: on the 40 real Livermore clips (set D, development), main `0abfbe9` with this change scores
  34 right at 25 %/50 % and 37 at 30 %/60 %, against 33 and 36 without it (`sd_ncl1`, `sd_m0ab`). It
  beats every rival at both tolerances (dopplertrack wide 30 and 36). N1387U_R44 is right again
  (41 m/s, 476 m; truth 33 m/s, 421 m; 44 m/s, 544 m with the climb). Of the 31 clips whose distance
  moved, 23 moved closer to the ADS-B truth. Median distance error is 164 m (11.5 %) against 170 m
  (12.3 %).
- Wrong-date runs had gained evidence from the climb and lose it: `c_ref_0909` 12.95 nats against
  16.54, `c_sapsucker_1101` 5.10 against 6.16. Both stay low. `c_sapsucker_1101`'s search now finds no
  distinct rival place, so its margin check no longer fails, as before 82f26a9; it still fails core
  matches, an unheard close pass and its radius. Accepting only climbs of at least two bins, the shift
  82f26a9 was written for, still left 36 at 30 %/60 % on set D and made one of `c_sapsucker_1101`'s
  matches core, so the climb goes.
- Validation (`ncl1` = `0abfbe9` with this change, `m0ab` = `0abfbe9`; built on the benchmark machine,
  run locally): selftest passes, the six trace tests pass and clippy is clean. The workspace suite
  has the same seven failures on `0abfbe9` with and without this change, with identical messages:
  459079e's edge-pass test, two measure tests and four curve-match tests. On the seven development
  recordings detection keeps every event; three fewer pass quality on the reference recording (14 to
  11), one fewer on the osprey cam's 10-31 and on Duke Farms, and one more on the feeder. `locate`
  with the benchmark's R2 inputs, offline on one cache (`ab_m0ab_ncl1`): all five wrong-date runs stay
  low (`c_ref_0907`, `c_ref_0909`, `c_sapsucker_1101`, `c_osprey_1031`, `c_duke_1102`), and no
  development answer loses a grade. The reference recording stays high (300 m), the osprey cam's 11-01
  and 11-02 high (110 m, 220 m), Duke Farms medium (970 m), the feeder gives no location, and the
  osprey cam's 10-31 rises from medium to high (80 m), its second match core again. The eagle cam
  stays low (290 m off; core matches, radius).

### Preserve complete cross-day flights when an adjoining day supplies their type

- Apply the data API's strict `keep_unknown = false` policy after cross-day merging. A flight
  identified by either day now retains its missing-type half and the same canonical key as
  an inclusive query. Separate flights of the same aircraft do not inherit that metadata.
- Prefer a recognized aircraft type over a nonempty unrecognized designator as well as an
  empty one. Preserve the first recognized type when later joined segments disagree.
- Add an offline fetch regression using real day-cache files, missing and unrecognized types
  in both day orders, separate same-aircraft flights, and strict/inclusive geometry and key
  comparisons. Add a merge regression covering conflicting recognized types in both orders.
- **Validation:** all 20 production build/ingest module tests pass in a native component build
  using unchanged source modules, the real `fdop-types`, the pinned nightly and exact locked
  dependencies. This includes recognized-type precedence and the archive-completion tests.
  Independent source review and focused formatting/whitespace checks also pass. The full
  data-crate build and a serial retry were blocked when their `asupersync 0.6.2` compiler ended
  with SIGKILL, before the new offline-fetch regression could run. The shared environment reached
  its 8 GiB cap during validation. The component excludes `fetch.rs` and is not an HTTP,
  workspace or recording-accuracy result.

### Release rejected pair seeds and completed search stages promptly

- Run the unchanged quick trace check immediately after each event-pair join. Only survivors
  carry into the following pair; candidate order, scores, cumulative joined counts and the
  stop-after-complete-pair budget remain unchanged. Rejected seeds still consume the existing
  comparison budget, so streaming cannot silently search further or erase a truncation.
- Release hypothesis clouds after the join phase and fine-grid seed storage after fine scoring,
  before confirmation/refinement. These arrays previously lived until the whole search returned.
- Add a real three-flight regression that rejects every quick seed and requires the first
  completed pair to exhaust a zero quick budget, recording `pairs: 3 -> 1` with no candidates.
- Record native old/new join measurements in README: three alternating 1,048,576-pair runs
  preserved the answer, with median peak RSS 70,360 -> 9,472 KiB (86.5% lower). The updated
  16,777,216-pair case passed at 9,344 KiB. Both use actual production join source, the pinned
  nightly, real Rayon and per-child kernel resource accounting. They do not measure this
  follow-up's end-to-end effect or a recording's runtime.
- **Validation:** the pinned-nightly full-core binary passes the new budget regression, complete
  ordered-join equivalence, and the unchanged two-flyover localization test (correct flights,
  less than 60 m position error, less than 1 s clock error and successful refinement). Independent
  review and focused formatting/whitespace checks pass. The broader core run exposed two existing
  curve-match tests that fail: short-circuit localization is 340 m off and 2.5 s early; the grazing
  fixture recovers its trajectory but supplies 6.334 nats, below the unchanged 6.9-nat hearing line.
  See README Testing for the incomplete workspace checks and exact scope of the native evidence.

### Require complete flight archives before publishing a day's tracks

- Require both tar end blocks and drain the complete underlying stream before ingestion succeeds.
  A missing final archive part, truncation at a member boundary, a late HTTP error or nonzero trailing
  bytes can no longer be mistaken for a complete feed. Normal zero padding remains accepted.
- Select only the release's own full tar or contiguous two-letter split pieces. Ignore checksum
  sidecars; reject gaps, duplicates, mixed full/split sets, empty assets and unfinished uploads.
  Validate cached part lists too, and publish release metadata through private atomic staging.
- Keep every pre-publication listing provisional, including ones containing both prod and MLAT.
  Always re-list split archives before an uncached online download: a valid prefix cannot prove
  the last part exists, even after the publication window. Complete day-cache hits bypass API
  lookup, while offline mode still uses valid cached metadata. A newly empty lookup no longer
  silently restores an older listing.
- Add termination, transport, split-boundary, sidecar and listing-refresh regressions. The archive
  reader tests now pass within the 20-test production build/ingest component; release-discovery
  tests remain unrun after the full data-crate dependency compiler was killed. This change also
  has independent source review.
- Existing day stores do not retain proof of their source tar's completeness. This prevents new
  incomplete ingestion; it cannot reconstruct tracks absent from an older cache.

### Skip unreachable trajectories before repeated exact-curve scoring

- Build conservative trajectory bounds once per regional shortlist and reuse them across real and
  decoy windows, clock alternatives, spatial refinement and along-track alias checks. Reject only
  tracks whose bounds prove they cannot meet the existing observer-distance gate.
- Enclose each cubic Hermite segment using its Bezier control hull, including excursions beyond
  reported positions. Pad outward for floating-point evaluation and use conservative distance
  rounding; malformed or nonfinite geometry falls back to the existing scorer.
- Preserve scoring arithmetic, pass order, hearing/silence evidence, reach limits, detection caps
  and confidence thresholds. Add grazing/invalid-input regressions and an exact-output comparison
  using the original three-flight PCM plus 1,024 distant tracks at three observers/clocks.
- **Validation:** the geometry/fail-open regressions and the complete exact-score equivalence test
  now pass in the actual native core crate with the pinned nightly and locked dependencies.
  Independent source review and 38,514 auxiliary JavaScript geometry cases also passed. Workspace
  checks, CLI selftest and recording replays remain unverified; no measured speedup is claimed here.

### Recover damaged auxiliary caches without colliding with concurrent runs

- Give downloaded files, weather JSON/failure notes, terrain PNGs and geoid heights separate,
  exclusively created sibling staging files. Sync complete contents before atomic publication;
  simultaneous writers cannot truncate or rename one another's in-progress response.
- Add a validated-download path that parses the writer's own completed file before publication
  and returns that parsed value. A transport or validation failure preserves the published cache.
- Read and parse existing Census ZIPs before reuse. Online place/county/ZIP lookups recover from
  unreadable archives, malformed tables and header-only tables; offline errors identify the path
  and request an online refresh. Valid cached tables remain entirely offline.
- Add local HTTP/concurrency regressions for complete independent responses and failed replacement,
  a simultaneous byte-cache writer/reader regression, and generated-ZIP recovery/preservation tests.
- **Validation limit:** source review only. The pinned-nightly RCH workspace build was killed
  during dependency compilation (exit 137); a serial retry was interrupted for focused checks and
  the executor then disconnected before any new test result was observed. Formatting already
  failed on the untouched checkout. Native tests, Clippy, final formatting and selftest remain
  unrun; this change makes no localization-accuracy or measured-performance claim.

### Keep duplicate hypothesis pairs out of the search's working set

- Deduplicate flight/place/clock seeds inside ordered worker chunks as each pair is generated,
  then merge bounded batches in the original input order. A dense hash bucket no longer allocates
  every raw match before selecting its representatives. Earlier batches' duplicates allocate no
  candidate entry. The hash index and distinct surviving seeds remain proportional to the search.
- Preserve every comparison, the original first representative, f32 midpoint arithmetic, spatial
  and clock-cell keys, same-flight separation, budgets and confidence thresholds. No early cut is
  introduced to obtain the memory reduction.
- Add an exhaustive ordered-pair oracle covering duplicate-heavy and unique cells, negative
  coordinates and clock boundaries, same-flight separation, multiple batches, empty inputs and
  one/four Rayon workers. Add an opt-in 16-million-pair resource regression with one true seed.
- **Validation:** the exact original and updated join source both passed the ordered oracle
  natively on the pinned nightly with real Rayon 1.12.0 in a focused component build. The updated
  file passes rustfmt and the diff passes whitespace checks. Full core/workspace checks and
  recording replays are not established by this component result; no field speedup or grade
  change is claimed.

### Let the curve match judge a run with `--start` and the default clock tolerance

- `--clock-tol` now defaults to 120 s (it was 180 s). The curve match ranks its answer against decoy clock
  windows of the searched window's width, each the width plus 60 s apart within about ±2 h, and needs 40 of
  them to judge. A start ±180 s is a 360 s window, which got 2 × ⌊7200 / 420⌋ = 34. So a run with `--start`
  and no `--clock-tol` could never have a standing curve match: it could not raise a low answer, lower a
  medium one, or exempt a medium from the measurement line. ±120 s gets 48, the configuration the curve match
  was built and checked on. The widest window that gets 40 is 300 s (±150 s), and 120 s keeps clear of it.
- The trace search's window narrows with it. With `--start` and no `--clock-tol` it searches ±120 s instead of
  ±180 s, and nothing widens past it; pass `--clock-tol 180` for the old window, where the curve match cannot
  judge. A `creation_time` window (start or end convention) takes 120 s of slack either side instead of 180 s,
  and still falls back to the full dates when neither search finds an answer. The benchmark's R2 and R3
  commands pass `--clock-tol 120` explicitly, so they do not change, and runs with neither a start nor a
  `creation_time` do not use it.
- A curve match that ran with fewer than 40 decoys now says why in a warning, and what would let it judge.
  For a window wider than 300 s (`curvematch::max_judged_window_s`) the warning is told which window it was:
  a `--start` window gets the `--clock-tol` that fits, a `creation_time` window is told it spans the
  recording's length as well as the tolerance either side, and a date window the published archive cut
  short is pointed to `--start`. A narrower window is told its decoys are confined to the UTC days the
  recording needs and the published archive. Limits are rounded down so the advice never names a window
  past the line.
- README: the option table, the curve match's decoy counts, and a Known issue for windows wider than 300 s,
  which include every `creation_time` window of a clip longer than a minute at the default.
- Tests: `the_widest_judged_window_is_where_the_decoys_run_out` (300 s gets 40, 301 s fewer, 240 s gets 48,
  360 s gets 34), `the_default_clock_tolerance_lets_the_curve_match_judge`, and
  `a_curve_match_short_of_decoys_says_why_and_what_would_judge` (each kind of window, and limits that are
  not whole seconds).
- No recording was re-run. This changes which runs the curve match can judge, not how it scores, so it
  claims no gain in accuracy. Where it now judges, its record applies: on sealed set E one wrong medium, from
  one heard pass before the two-pass rule; outside development, its answers "from the curve match" have been
  1 right and 3 wrong, all but the set E marina on a synthetic injection bed (bench/PROTOCOL.md Addenda 14,
  16, 17).

### Let the independent curve matcher score faster subsonic passes

- Extend the default speed grid by two existing 20% steps, to about 250 m/s. Its unchanged 15%
  trajectory allowance now includes the detector's 215–263 m/s fast passes; previously coarse
  and exact scoring excluded everything above about 199 m/s despite those detector seeds.
- Retain the full analysed received-frequency comb. A visible high-tone approach can exceed
  the old `2.2 * f0_hi` crop even when its emitted fundamental and received spectrum are in range.
- Clip each path sample to its valid emitted-tone interval instead of discarding the entire
  sample when another tone would leave the image. Require the existing 25% squared-weight
  coverage independently on both halves for each tone. Reuse scratch and O(1) range-difference
  updates; fully covered paths keep the original scalar arithmetic. Bank/null and exact/decoy
  scoring all share the same kernel.
- Add five regressions: visible-tone edge coverage, an independent per-tone oracle, default-speed
  coarse admission and its limit, real phase-integrated crossing-fast PCM with 52 decoys and
  negative controls, and a high-tone PCM probe beyond the old received-frequency crop. New fast
  fixtures alone suppress supra-band harmonics; all pre-existing PCM fixtures remain unchanged.
- **Cost/calibration:** default bank paths rise from 187 to 221 and the 4 kHz comb from 238 to
  279 received rows. Added templates also change the tone-prior histogram. Hearing, coverage,
  margin, radius and decoy-count thresholds are unchanged; no runtime or field-grade claim is made.
- **Validation:** independent source reviews found no blocker. A separate f32 arithmetic model
  matched all 624 deterministic cases; 2,000 non-dyadic weighted cases kept the same coverage and
  winning tone, with maximum score difference about 3.8e-6. Straight-path arithmetic validates
  the high-tone fixture geometry. These checks are not native Rust/PCM passes: new regressions,
  formatting, Clippy, release selftest and reference/field replays remain unrun during the outage.

### Recover supported track segments hidden by rejected reports

- Preserve the original longest consistent position chain and recover additional supported
  chains entirely outside its time coverage. Sparse corrupt reports can hide a real coverage
  gap in the raw timestamps; previously the single winning chain discarded the other valid
  section, removing a possible flight match from both searches.
- Keep the existing predecessor time limit, physical predicates and tie order. Extra intervals
  must be more than `max_gap_s` apart and reachable under the same speed/vertical bounds. Each
  interval remains a separate interpolation model; overlapping alternatives stay rejected.
- Preserve the original model's key, geometry, velocities and quality fractions. Extra models
  append `#recoveredN` without renumbering later original models. All returned points contribute
  to the existing cleaning counts. A denser ambiguous winning component is deliberately unchanged.
- Reuse the existing predecessor paths: at most one linear root pass, an O(n log n) endpoint
  ranking/ordered-neighbour scan and linear total traceback. Complete clean tracks avoid that
  recovery allocation/sort when no temporally disjoint part could fit.
- Add six regressions for sparse-gap recovery in both directions, ambiguous/overlapping/unreachable
  alternatives, stable keys and minimum support. An independent planar model completed ten checks;
  removing the old time limit instead admitted a mixed path containing all 800 false reports in
  its overlapping-track control. This is arithmetic evidence, not native Rust execution.
- **Validation:** independent source review found no blocker. New tests, formatting, Clippy,
  release selftest and recording/reference replays remain unrun while the executor is unavailable.
  No change in field accuracy or confidence is claimed.

### Release completed archive-day tracks while other downloads continue

- Once a newly downloaded day is atomically cached, release its built point arrays immediately.
  Retain only the open cache file, original metadata, leg count and per-aircraft bounds until
  every day is ready for global aircraft selection. Active/incomplete ingests and final selected
  tracks still use memory; this removes accumulated completed-day histories, not all memory use.
- Add `TrackStore::save_open`, returning the same exclusively created, finished, synced and
  rewound file that was renamed into place. A competing writer replacing the cache pathname
  cannot substitute different points behind a day's bounds. Existing `save` remains compatible.
- Use one compact representation for both pre-existing caches and newly published days. Fresh
  bounds are derived from the built reports without a first decompression; selected fresh files
  are decoded once before the unchanged geoid, merge and final filtering stages.
- Add retained-generation and concurrent-writer checks, full-merge equivalence after replacing
  every fresh cache path, and an updated bounded-channel publication/reload regression. Exact
  keys, sources, points, day metadata, geoid values and both unknown-type policies are checked.
- **Validation:** independent source review completed. New Rust regressions, formatting, Clippy,
  workspace gates and recording replays remain unrun after the executor disconnected before
  the first edit could be installed locally. The prior 24 types and 31 offline component passes
  belong to `a48f935`; they do not validate this publication handoff. No RSS or speedup is claimed.

### Read cached tracks selectively without losing cross-day flights

- Add a streaming `TrackStore::read_legs` reader. Existing `load` uses it, and every read still
  validates record lengths, the gzip checksum, the complete footer and trailing compressed data,
  even when the caller discards all legs. The `FDOPTRK1` format is unchanged.
- Scan each cached day one leg at a time, combine conservative per-aircraft time/position bounds
  across all cached and newly built stores, and then retain every leg of selected aircraft.
  This avoids holding complete unrelated cached histories while preserving midnight crossings,
  leg IDs, duplicate-position preference, unknown-type policy, geoid adjustment and original
  metadata/source order. The second pass rewinds the same open file across atomic cache replacement.
- Keep wraparound and exact dateline endpoints, nonfinite reports and floating-point endpoint
  hits conservative in the prefilter; the original merge and final filter remain authoritative.
  Files with selected aircraft are decompressed twice. Broad requests may save little memory;
  no peak-RSS or overall speedup measurement is claimed.
- Correct two offline location regressions to require the exact canonical cached flight-leg IDs
  `a1dfeb_20260908_0` and `ace391_20260908_0`. The direct selftest's uppercase names are not the
  report's `icao_date_leg` identities. Both aircraft and every physical accuracy assertion remain
  required; the previously reported `missing A1DFEB` failure is not evidence of a lost flight.
- **Validation:** all 24 real `fdop-types` library tests passed for the exact reader. All 31
  offline component tests passed with the complete unchanged fetch/ingest/build/geoid source,
  real types and pinned data dependencies; panic-on-use HTTP/discovery/download adapters were
  never called. Both data files pass focused rustfmt. The full data-lib Cargo build was killed
  in upstream `asupersync 0.6.2` before our crate compiled. Corrected pipeline assertions, full
  HTTP integration, workspace gates, release selftest and recording replays remain unrun.

### Keep valid closest approaches between range samples

- Refine finite local range minima before applying the physical reach gate in coarse curve
  stamping and exact scoring. A valid 7,999.5 m pass at 100 m/s was discarded because its samples
  two seconds either side were about 8,002 m away. The final 8 km limit is unchanged.
- Evaluate a coarse quadratic timing proposal on the actual interpolated track. Keep the
  original sample whenever the proposal is nonfinite or no closer, so a non-quadratic Hermite
  path cannot lose an already eligible sample merely because its timing estimate is worse.
  This is a bounded comparison of existing candidates, with no new search grid or range slack.
- Add straight/turning track regressions across sampling phases and both sides of the reach,
  a real Hermite interpolation regression, and actual PCM exact-scoring coverage with a separate
  crossing flight and an unrecorded outside-reach control.
- **Validation:** the old coarse regression executed through real RCH and failed at the predicted
  straight-track sampling phase. The original 400-second PCM case failed its aligned-seed
  audibility prerequisite at 3.055 nats, before it could check other seeds. Its revised
  900-second PCM and longer grazing tracks provide more off-pass null background while keeping
  geometry, amplitude and all physical gates. Independent source review and geometric
  arithmetic checks passed, but the revised PCM, production fix, Hermite test, formatting,
  workspace gates and recording replays remain unrun after executor loss. No successful new
  PCM recovery is claimed.

### Remove exact-score evidence jumps between calibration templates

- Replace nearest-template null selection for an exact trajectory with bilinear interpolation
  of fitted median and tail scale on the existing log-speed/log-distance grid. These weights
  interpolate the fitted median and upper-tail quantile together, preserve a positive scale,
  reproduce bank nodes exactly and clamp outside the grid, including singleton axes.
- Use the interpolated scale in the existing tone adjustment and evidence conversion. Real
  and decoy windows share the same scorer; coarse voting, bank density, frequency sampling,
  acceptance lines and the synthetic recording remain unchanged. Work per pass uses at most
  four existing nulls, with no new spectrogram or bank sweep.
- **Observed defect:** on `e925900`,
  `alternative_clock_peaks_recover_the_three_flight_recording` recovered the true clock and all
  three flights but failed its 200 m position assertion at about 213.6 m. The displaced point
  put two passes below the 858.53 m nearest-null boundary. For one, the true raw score was
  158.404 with 9.641 nats, while the weaker displaced score was 147.723 with 15.230 nats.
  All three clock-selector Rust regressions passed. These were real RCH runs, not model results.
- Add focused interpolation regressions for exact nodes, clamped corners, fitted quantiles,
  evidence continuity and singleton axes. Keep the original PCM and 200 m assertion.
- **Validation limit:** independent source reviews and JavaScript f32 arithmetic checks passed.
  The new Rust implementation, interpolation tests, unchanged PCM location assertion, formatting,
  full workspace gates and field replays remain unrun after executor loss. This is a smooth
  approximation to the bank's fitted nulls, not a new calibration proof or an observed recovery.

### Detect fast flyovers near recording boundaries

- Extend the supplemental fast-aircraft bank into the existing short edge-template path.
  Full-length fast templates retain priority; fast edges run afterward only near the recording
  ends and only where their corresponding full-length template lacks enough coverage.
- Reuse the original fast speed ladder and edge-window calculation. Both supplemental stages
  share the residual mask, remaining candidate allowance and detection cap, and require the
  existing strong threshold. Keep ordinary-edge silence-line behavior, physical measurement
  tolerances, original-stage order and the extra-measurement confidence gate.
- Add 30-second physical-phase PCM cases for early 215 m/s and late 245 m/s passes across a fixed
  attenuation ladder. Every new accepted event must satisfy the existing tone, speed, distance
  and timing bounds; at least one recovery per end is required. Noise/hum, steady-tone and
  reversed-pass controls must supply no aircraft event. Extend stage-order and speed-bound
  checks to include the new edge stage.
- **Validation:** on the old production code, the early 215 m/s case failed as expected with
  zero fast-edge candidates at all five attenuations. The test-only source compiled through
  real RCH on the pinned nightly after serializing compiler frontend/backend jobs. Independent
  source review found no concrete blocker. New production compilation, formatting, positive
  recovery, negative controls, workspace gates and recording replays remain unrun after
  executor loss; no measured new recovery or runtime improvement is claimed.

### Try a harmonic sibling only when its primary lost its ridge

- A family's harmonic siblings are now measured only when its primary has no fit, fewer than the
  minimum trace points, a trace short of the closest approach on either side, or too little of its
  frequency drop followed. Before this, any refusal or any fit below the aircraft limits sent the family
  to its siblings, and on real recordings that only replaced right measurements with wrong ones.
- On Livermore set D, clip N456CS_R38 (truth 68 m/s at 2,511 m) had been measured from its primary as
  62 m/s at 2,398 m. Its 392.9 Hz primary was then refused for fit RMS alone (2.13 Hz > 1.50), its
  193.8 Hz half-frequency sibling fitted 109 m/s at 4,914 m, and that event became the clip's scored
  answer, so set D at 30 %/60 % fell from 37 to 36 right. After 82f26a9's trace change also lost
  N1387U_R44, main stood at 35, one below dopplertrack's wide setting (36); with this change it is 36.
  On the seven screening recordings the only other changed event was a feederwatch primary measured
  under 28 m/s and replaced by a 1.5x sibling.
- The designed case, a primary whose ridge breaks through the drop while a sibling stays measurable,
  recovers as before. A new test checks which refusals count as a lost ridge, including a NaN reading.

### Cache completed ADS-B days while other downloads continue

- Drain a bounded queue of completed raw releases inside the download-worker scope. Build and
  atomically save each day as soon as all of its requested feeds arrive, instead of holding every
  raw feed until the final download finishes.
- Drop a failed day's buffered raw parts immediately. Other complete days still reach the cache;
  cache-write errors remain fatal even when missing archive days may be skipped.
- Add offline regressions using actual synthetic tar ingestion, store construction and cache
  round-trips. A bounded-channel handshake requires an earlier day to be readable before the last
  download completes; failure cases check that partial days are never published and unrelated
  successes survive.
- **Validation limit:** source review only for the scheduler and its new tests. The executor
  disconnected before these tests could run. No live-download, whole-pipeline timing or measured
  memory reduction is claimed; active ingests and retained track stores still consume memory.

### Use Alaska and Hawaii radiosonde archives

- Select valid four-character US station identifiers using the provider's country metadata,
  admitting Alaska and Hawaii stations excluded by the former K-only filter. Keep legacy
  cached listings without country metadata compatible with continental K identifiers, and
  exclude explicit foreign entries and aggregate identifiers.
- Preserve non-K station prefixes in sounding requests. IEM prefixes three-character requests
  with K, so stripping an Alaska or Hawaii identifier queried another station. Keep the existing
  three-character continental URLs and cache keys; station lifetimes, sounding brackets,
  geographic limits and atmospheric interpolation retain their existing rules.
- Add an actual offline cached-profile regression for Alaska-style, Hawaii-style, continental
  and legacy identifiers. Independently spelled cache URLs, both 00Z/12Z profiles and the public
  weather fetch must yield the expected sound speed and interpolated 30-knot eastward wind.
- **Validation limit:** source review and the primary
  [IEM sounding endpoint](https://github.com/akrherz/iem/blob/main/pylib/iemweb/json/raob.py) and
  [network endpoint](https://github.com/akrherz/iem/blob/main/pylib/iemweb/geojson/network.py)
  confirm the provider contract. The new Rust tests and formatting did not run before the
  executor disconnected. No live-weather accuracy or runtime claim is made.

### Let exact flight evidence choose alternative recording clocks

- At each already selected spatial cell, revisit positive local peaks in the coarse clock votes,
  retaining every bin of tied plateaus. A stronger coarse alias no longer supplies the only clock
  seed; keep the best exact evidence and carry that winning clock into spatial refinement.
- Share unchanged vote accumulation between shortlisting and selected-cell rescans, with reusable
  per-worker scratch and at most one candidate per window bin. Try the original seed first and
  plateau pivots/endpoints before their interior bins. Coalesce a sweep only when all of its
  in-window timestamps were covered by successful sweeps on the same lattice, retaining unseen
  tails and fractional phases. This is timestamp coverage, not proof that physical pass
  reconstruction is seed-invariant.
- Real and decoy windows use the same search. Preserve the spatial shortlist, refinement budgets,
  bank, acoustic gates and confidence rules. Progress logs report coarse candidates and initial
  exact clock starts; refinement and diagnostic probes are outside those counters.
- Add three selector regressions and a 400-second three-flight PCM regression against a competing
  earlier clock with repeated paths and parallel acoustic explanations. Require the correct
  clock within 3 s, observer within 200 m and all three independent true flight identities.
- **Validation limit:** two independent source reviews found no concrete blocker. JavaScript
  component checks passed 16,200 plateau configurations and 2,000 fractional/large-epoch coverage
  cases; the 2,001-bin plateau used 225 starts for 2,009 timestamps. These are not Rust tests or
  production timings. The old-code PCM build was killed before test execution, then the executor
  became unavailable. New Rust compilation, formatting, regressions, workspace gates and field
  replays remain unrun. No measured recovery or performance gain is claimed; additional clock
  peaks can increase runtime, and places excluded by the existing spatial shortlist remain so.

### Recover historical winds from stations that have since closed

- Select radiosonde stations by their archive lifetimes for the requested soundings, rather
  than rejecting every station that is offline today or has an archive end date. Stations
  that opened after the request no longer consume the nearest-station selection slots.
- Include the existing 00Z/12Z brackets when checking lifetimes. IEM exposes archive dates at
  day precision, so the final UTC date remains eligible. Missing or malformed date bounds
  stay open; contradictory valid lifetimes do not exclude a possibly useful station.
  Keep the existing distance ordering, 700 km reach, neighborhood and four-station limits.
- Add date-boundary regressions and an actual offline cached-profile test: four newer stations
  must not displace a closed station's historical temperature and wind profiles, and a station
  opening at the next 00Z must remain available for that bracket. The fixture checks the
  resulting constant-temperature sound speed and 20-knot eastward wind.
- **Validation limit:** the [IEM network endpoint](https://github.com/akrherz/iem/blob/main/pylib/iemweb/geojson/network.py) confirms separate
  `archive_begin`/`archive_end` dates and current `online` status. Two source reviews checked
  date boundaries, selection, real parsers and atmosphere expectations. The new Rust tests,
  formatting, workspace gates and recording replays remain unrun because the executor is
  unavailable; no observed weather-accuracy improvement is claimed.

### Base archive and weather coverage on the selected audio timeline

- Decode the selected audio before publication-window selection. Use its actual sample count
  for the initial archive requirement and weather request, matching the existing track load,
  retry, curve catalogue and search. A short audio recording inside a longer video can now be
  searched without requiring that video's unrelated unpublished UTC day.
- Preserve the larger valid container duration only for the creation-time start/end ambiguity.
  Missing, understated and nonfinite duration tags cannot exclude the decoded timeline or
  expand a hint to infinity. Keep the existing `extra.media.duration_s` meaning and add
  `extra.media.decoded_duration_s` to report the audio duration used.
- Reuse the existing positive offline location fixture for an additional long-video case:
  losslessly copied 1,300-second audio, an eight-hour sparse video, only one cached UTC day,
  and a fixed publication clock. The old container-length request must fail; the real pipeline
  must recover both intended flights, the observer and clock under the existing assertions.
  A private clock callback makes publication checks deterministic in that test; public
  `locate` still reads the current clock separately at every publication check.
- Also retain eligible endpoints in the new region-clipped cross-track fallback after its
  existing interior probes fail. Eight dyadic boundary cases cover both ends and all four
  directions, preserving the earlier interior probe order and all final acceptance gates.
- **Validation limit:** independent source reviews and boundary arithmetic checks passed;
  these are not Rust execution. The new pipeline/FFmpeg tests and formatting remain unrun
  after executor loss. The attempted current-core command was
  `cargo --config 'profile.dev.package."*".opt-level=0' --config 'profile.test.package."*".opt-level=0' test -p fdop-core --lib --locked --offline narrow_region_does_not_skip_close_fast_flyovers -- --nocapture --test-threads=1`
  on the pinned nightly, one compiler job, two Rayon workers, opt-level 1 for workspace crates,
  and no debug/incremental output. It exited 101 after upstream `fsci-linalg` rustc received
  SIGKILL, before core compilation. A diagnostic rerun of the archived `51d9bb0` one-sided
  measurement test printed only its start before disconnection; no assertion or final outcome
  was captured. The concurrent measurement follow-up records its separate diagnosis and
  unrun revised accuracy assertions.

### Check the newly recovered pass against its physical truth

- Diagnose the previously reported one-sided-recovery test failure on `697eb4a`: all three original
  positive cases, their accuracy/direct-seed checks and their reversed, steady-tone and noise controls
  passed. The failure was the final real-pass fixture's assumption that its first trace still covered
  both sides. With restored frequencies it has zero approach support and 61.11 s of recede support;
  the existing retry runs and returns a quality-passing, reseeded event.
- Keep that fixture's PCM and survey seed unchanged, require its one-sided refusal and recovery, and
  check the original 0.5% tone, 3% speed, 5% distance and 0.5 s timing bounds. Preserve independent
  two-sided-refusal coverage with a real 6 m/s source: require an accurate fit, speed-only rejection,
  no retry and identical complete results with retry enabled or disabled. Production code is unchanged.
- **Validation:** all seven trace tests, including the prior boundary correction, passed through real
  RCH. The diagnostic recovery run reached the identified assertion after 303.09 s. Its final retried
  fit parameters were not printed, so its new accuracy checks and the separate slow-source control
  remain unrun after the executor disconnected. Independent source review passed; this is not a
  complete-suite pass and no field-accuracy claim is made.

### Keep late-evening curve searches inside their required archive days

- Stop the curve catalogue inside its final required UTC day rather than at the following midnight.
  Inclusive archive fetching previously demanded an unrelated extra day, preventing an evening curve
  search from using an otherwise complete offline cache. Derive the final day from the real recording's
  padded endpoint, preserving exact-midnight and crossing coverage and the published archive limit.
- Add an actual cached-store/matcher regression for a 23:10–23:14Z clock and 120-second recording.
  It requires all 48 intended decoys, the real recording's padding and every decoy's existing 60-second
  catalogue guard. Additional cached-fetch cases cover just before, exactly at and just after the
  padded midnight boundary, plus a recording crossing midnight.
- **Validation limit:** formatting and independent source review passed, and an independent arithmetic
  check confirmed the day boundaries and 40 earlier / 8 later decoys. These are not Rust test results.
  Application test compilation did not reach these regressions before the executor became unavailable;
  their Rust execution and full workspace checks remain pending. No measured accuracy or runtime
  improvement is claimed.

### Recover a narrow observer region between cross-track samples

- A valid region can lie entirely between the regular 350 m cross-track samples, while the
  existing distance-only fallback chooses an otherwise valid point outside that box. Such a
  pass previously contributed no hypotheses despite its observer satisfying the acoustic gates.
- Preserve the regular grid and original distance fallback. Only when a side still has no
  accepted point, clip its affine latitude/longitude ray to the requested box and probe the
  clipped interval. Bound distance bracketing to 24 bisections per half; accept only actual
  terrain-dependent samples through the unchanged height, range, region and clock predicate.
- Add compact regressions for axis directions, diagonal clipping, rising/falling range
  brackets, missed boxes, invalid values and discontinuous terrain, plus a full two-flight
  search requiring both intended matches, less than 75 m position error, less than 0.2 s clock
  error and no comparison truncation.
- **Validation limit:** independent source reviews and 13 JavaScript arithmetic cases passed.
  These are not Rust tests. The fresh core build was killed by SIGKILL in upstream
  `fsci-linalg` before compiling project code; Rust regressions, formatting, workspace gates
  and reference replays remain unrun after the executor disconnected. This is targeted strip
  recovery, not exhaustive recovery of every terrain pocket or a measured accuracy claim.

### Keep better flight positions when cached track stores overlap

- Prefer a non-MLAT report over a duplicate MLAT report even when the MLAT timestamp is
  slightly earlier. Previously time-first sorting discarded the later, better position,
  which could introduce a false bend or altitude jump where daily stores overlap.
- Preserve the original merge decisions, duplicate intervals and equal-quality report
  identities with indices into the joined reports. Apply better-quality substitutions only
  after grouping is complete and only within each surviving interval. A third overlapping
  store cannot resurrect a discarded same-quality report, widen an interval or reorder
  the resulting trajectory. Same-store legs remain separate.
- Allocate this bookkeeping only for actual joins. Unjoined legs keep their existing
  point vectors; retain existing metadata/source handling, key format and strict 0.05 s cutoff.
- Add eight regressions covering earlier/equal/later MLAT duplicates at midnight, interval
  boundaries, interleaved three-store chains, equal-quality ties, reintroduced timestamps,
  join limits and separate same-store legs.
- **Validation limit:** independent source review and JavaScript model comparisons support
  the selection and grouping logic. The exact Rust regressions, formatting, full workspace
  checks and reference replays could not run because the executor is unavailable. No
  measured accuracy or runtime improvement is claimed.

### Retain close fast aircraft when sampling outside the search region

- Use the existing distance/velocity timestep on both sides of the padded reach boundary.
  The previous ten-second jump outside the box could skip a whole close pass through a small
  region, leaving an otherwise eligible event with no flight hypotheses. Speed, distance,
  terrain, gap, budget and confidence checks retain their existing values.
- Add a regression using real track interpolation, propagation and full search with two
  orthogonal synthetic passes at 250 and 263 m/s, at the published reference coordinates.
  It verifies the true CPAs pass the existing gates, requires hypotheses for both events,
  both intended flight matches, less than 75 m position error, less than 0.2 s clock error
  and no truncated comparison.
- **Validation limit:** two independent source reviews and a numerical geometry check support
  the failure mechanism: all old ten-second probes lie outside the padded boxes, while the
  normal cadence puts seven and eight probes inside. The Rust regression, formatting check,
  workspace gates and reference replays remain unrun after the executor became unavailable.
  More sampling outside the box changes the scan phase and costs additional work; no
  unchanged-output, runtime or real-recording accuracy claim is made.

### Preserve the original sub-bin correction at a spectral basin boundary

- The multi-bin restoration walk could reach the neighbouring basin-boundary bin and discard a
  valid three-bin interpolation that the original code accepted. With normalized samples
  `[8, 12, 10]` and restored samples `[12, 11, 5]`, the concave raw vertex is -0.7 bins,
  safely between the selected bin and its boundary; retaining the normalized vertex instead
  creates a 0.216667 Hz error at 0.25 Hz spacing.
- Try that original concave, finite, at-most-one-bin correction first, with the current guide-band
  guard. When it is unavailable, retain the multi-bin basin walk unchanged. Qualification, SNR/z,
  gates, fixtures and tolerances are unchanged. Add an analytic regression mirrored across both
  boundaries, checking the exact vertex and unchanged normalized evidence.
- **Validation limit.** Independent source review and exact f32 fixture arithmetic support this
  narrow correction. The executor became unavailable before its Rust formatting, compilation or
  regression could run. Earlier passing tests and Clippy cover the preceding source through
  `51d9bb0`, not this follow-up.
- **Known unresolved test failure.** The broader checks reached 128 distinct passing core tests,
  but `a_one_sided_refusal_is_measured_from_a_free_trace_of_its_ridge_and_tones_are_not` reported
  failure before the process was killed by SIGKILL. Its captured assertion was not printed, and
  a focused rerun was also killed after the clean positive recovery. The failing assertion and
  cause remain unknown; this separate boundary correction is not claimed to resolve it. The
  full core suite, application gates and field-recording replays remain incomplete.

### Stream decoded audio without retaining a second full PCM recording

- Convert FFmpeg stdout incrementally into the final sample vector with a 64 KiB byte buffer.
  Preserve partial sample words across reads, retry interrupted reads and reject truncated words.
  This removes the full raw-byte copy previously held alongside the decoded floats (57.6 MB per
  hour at 4 kHz mono); the final vector remains resident and may have spare capacity. No measured
  total-memory reduction or end-to-end speedup is claimed.
- Drain decoder stderr concurrently while retaining at most 64 KiB of its original bytes. Keep
  truncation visible, preserve failure diagnostics, close stdin as before, and reap the decoder
  on sample-read or worker-start failure. Keep the existing selection and timestamp filters.
- Add fragmented/interrupted-read and bounded-diagnostic regressions, plus a real FFmpeg
  integration comparing every decoded sample byte with the old buffered path and checking
  nonzero decoder failures.
- **Validation:** the complete actual audio module, built with the pinned nightly and real
  shared-type/serde dependencies, passed four ordinary tests and all four opt-in FFmpeg/FFprobe
  integrations, including the existing channel/timestamp cases. Formatting passed. The published
  source was checked against the tested snapshot's SHA-256 after executor recovery failed.
  These are component checks; workspace gates, release selftest and real-recording replay were
  not completed for this change.
- Follow-up validation of the earlier weather-deadline repair: all 13 actual helper/test component
  checks passed with the real atmospheric types, including the seven new regressions; weather
  and pipeline formatting passed. This does not validate the full data crate or network pipeline.

### Load the metadata attempt before requiring the full date range

- Resolve the recording's metadata clock before archive availability and data loading. A timestamp
  search now requests only its own tracks and weather, so an offline cache for the relevant day is
  usable even when surrounding dates are uncached. If the hint is unavailable, its ADS-B load fails,
  or neither the trace nor curve search finds an answer, load and search the full date window once.
  Explicit `--start` remains binding, including publication clipping and midnight coverage.
- Each attempt owns its publication bounds, tracks, atmosphere, wind gates and search result.
  Reuse audio measurement and terrain, preserve independent-event caps, and report the final
  attempt's data. Keep the existing rule preventing a narrow curve verdict from grading a wider
  retry. Preserve upstream weather progress and usable-profile fallback handling.
- Share the curve catalogue span between ADS-B and weather requests. Eligible curve decoys receive
  the same weather coverage, including earlier/later radiosonde brackets and one-sided decoy
  placement at archive edges; disabled or ineligible curve searches retain trace-only coverage.
- Add a real 1300-second synthetic media-to-location regression with creation-time metadata and
  one cached archive day, plus unavailable-hint, explicit-clock, empty-search fallback and weather
  coverage regressions. Extract the existing selftest synthesizer without changing its warm/windy
  run; the offline regression supplies the same standard atmosphere its real pipeline will use.
- **Validation limit.** The pipeline and its new regressions have undergone source review and
  formatting, but full application test compilation and workspace Clippy were killed by SIGKILL
  inside upstream `asupersync` before reaching this crate. These pipeline tests remain unrun.
  The actual `src/selftest.rs`, compiled unchanged through an external entry point against the
  fresh core libraries, passed decode/detect/measure/search with both intended flights: 2.365 m
  position error, 0.0249 s clock error and the existing 75 m radius. That validates the real core
  chain and extracted synthesis, not the metadata pipeline or the full CLI release build.

### Detect faint aircraft beyond the original speed bank

- Append faster subsonic templates after the existing primary, edge and contrast stages. Continue
  the original grid's last speed ratio above 175 m/s, up to the existing 0.8 c measurement bound:
  approximately 194, 215, 238 and 263 m/s at the default sound speed. Keep earlier detections and
  their order, residual masking, the shared candidate budget and detection cap. Added seeds must
  clear the existing strong line; no detector or measurement acceptance threshold is lowered.
- Permit supplemental seeds to refine within the existing measurement domain while preserving the
  original refinement path for legacy seeds. Count an event's faster coarse seed as measured past
  the old line, even if refinement lowers its speed, so added evidence retains the existing grading
  safeguard. This does not change aircraft-type filtering or independent-event caps.
- **Validation.** All four focused fast-bank tests passed through real RCH. Three loud PCM scenes
  at 190, 215 and 245 m/s retain the original accuracy assertions. A complete 14-scene attenuation
  ladder additionally establishes one new recovery: a 215 m/s, 5 km pass attenuated by 18 dB yields
  no baseline event, but the supplemental bank fits 118.01067 Hz (truth 118), 214.97648 m/s,
  4999.652 m and 80.36653 s (truth 80.37). Noise/hum and reversed passes yield no aircraft event;
  stage-prefix, detection-cap and speed-bound regressions pass.
- Legacy detections can still mask some faster curves before this final bank runs. The synthetic
  recovery does not establish that the previously reported field miss is fixed. Full application
  compilation was killed in upstream `asupersync` before pipeline tests ran; the provenance test,
  workspace gates and reference-recording replay remain pending.

### Recover unbiased frequencies after a long tonal asymptote

- A pass that dwells near its asymptotic frequency can contaminate the row background enough to
  displace the normalized peak by several FFT bins. Restoring only the selected three bins then
  misses the raw peak and biases the fitted tone, closest distance and arrival time.
- After the unchanged normalized qualification, climb the restored peak only inside that peak's
  strictly descending spectral basin. Stop at a valley or flat noise floor; accept a concave local
  interpolation only inside the original guide band. Keep the original frequency if restoration
  would leave that basin or band. SNR, robust-z and all measurement acceptance gates are unchanged.
- Add analytic sub-bin vertex checks across positive/negative backgrounds and slopes, and controls
  preventing a hidden hum or an out-of-band vertex from relocating the qualified ridge.
- **Validation.** All six trace tests and the real-PCM harmonic-family recovery regression passed
  together through real RCH with the pinned toolchain. The recovered 118 Hz, 120 m/s, 1500 m pass
  fits at 118.00009 Hz, 119.99997 m/s, 1500.071 m and a 110.00011 s arrival (truth: 110 s),
  preserving its original accuracy assertions and independent crossing-aircraft check. Before this
  fix it fitted 119.09793 Hz and 109.54688 s. Full workspace and reference-recording checks remain
  pending; the synthetic correction does not establish field accuracy or confidence calibration.

### Hear every returning pass in the whole-recording curve search

- Coarse curve matching now keeps every sampled local closest approach, rather than only the closest
  visit within each six-minute chunk. A common sampling lattice and ownership interval prevent lost or
  duplicate visits across overlapping chunks and shortened final chunks. Scratch storage stays bounded
  by one chunk's sampled positions. Real and decoy windows use the same path and evidence gates.
- Interpolate interior closest approaches from squared-range curvature, then evaluate the actual
  Hermite trajectory. This removes the straight-chord timing bias exposed by a fractional circular
  pass. Preserve the existing segment projection at real track endpoints and reject catalogue edges.
- **Validation.** All three focused `coarse_stamps_` regressions passed through real RCH with the pinned
  toolchain: six repeated circuit visits across different chunk partitions; straight, fractional and
  boundary approaches; and synthesized PCM with a returning aircraft plus an independent crossing.
  The PCM case uses the production template bank and locates within 150 m and 2 s while crediting at
  least two circuit visits and the crossing. No acceptance tolerances or calibration were relaxed.
  Workspace checks, release selftest and reference-recording replay remain pending; these synthetic
  results do not establish field accuracy.

### Keep usable weather when another source stalls

- **The fault.** After pressure-level weather failed, the surface and radiosonde requests ran concurrently,
  but neither result reached the pipeline until both had joined. A slow radiosonde request could therefore
  exhaust the pipeline deadline and replace already retrieved historical surface temperatures with 15 °C.
  The reverse stall also discarded usable radiosonde profiles.
- **The change.** A progress-capable fetch publishes each usable fallback directly from its source thread.
  The existing synchronous API still returns the same final source selection, including the combined
  radiosonde/hourly-surface atmosphere when both succeed. Profiles are shared immutably.
- The pipeline keeps these provisional results under its existing single 190-second wait budget. At a
  timeout or early channel disconnection, a received profile survives; winds aloft take precedence over a
  later surface-only update. The standard 15 °C atmosphere is used only if no profile arrived. Warnings
  describe missing data and incomplete retrieval; an unfinished fetch does not acquire a completed timing.
- Two weather regressions cover channel-controlled completion in both source orders, the eventual real
  combined atmosphere, and failed sources producing no provisional success. Five pipeline regressions
  cover cold surface weather at the deadline, wind preference in either order, final-result replacement,
  the no-profile default and early disconnection. Existing pressure-level and fallback-selection tests remain.
- **Validation limit.** Source and independent reviews completed, but the executor became unavailable
  before rustfmt, compilation or these tests could run. The complete patch was recovered through GitHub.
  Workspace checks, selftest and reference/negative replays remain unconfirmed; no real-recording accuracy
  or confidence improvement is claimed.

### Scale candidate deduplication without dropping comparisons

- Large candidate groups sharing the same event-flight matches now use a spatial/clock index before
  the original strict 300 m and 5 s duplicate test. Small groups retain the direct scan; unusual
  coordinates or clocks retain the original fallback. Only retained candidates enter the index,
  preserving greedy representatives and output order without introducing a search cap.
- A copy of the previous algorithm is the regression oracle. Tests cover shuffled candidate clouds,
  reordered match sets, strict distance/clock boundaries, discarded-middle-point chains, cell edges,
  poles, the antimeridian and nonfinite or out-of-domain inputs.
- `benchmark_dedupe_large_clouds`, compiled from the actual code with pinned optimized Rust on a
  shared AMD EPYC 9V74 host, preserved the exact retained identities and order in both 16,000-candidate
  cases. At 100 m spacing, 1,370 were retained: 300.219 ms before, 27.336 ms indexed. At 1 km spacing,
  all were retained: 3.885 s before, 62.172 ms indexed. These single trials measure deduplication only;
  no whole-search or real-recording speedup is claimed.
- **Validation.** Both new regressions and the benchmark passed in the standalone actual-code harness;
  the changed source passed rustfmt. The focused Cargo build was killed by SIGKILL inside upstream
  `fsci-linalg`, before compiling `fdop-core`. Workspace tests, core Clippy, selftest and reference/negative
  replays remain unconfirmed. Separately, the integrated cache changes now passed all 22 `fdop-types`
  tests (including seven store tests) and that crate's all-target Clippy check with warnings denied.

### Say which scatter the model-misfit warning divided by

- **The fault.** The model-misfit test divides a fit's RMS by the trace's local scatter, floored at 0.03 Hz, but
  the warning printed the measured scatter beside a ratio taken from the floor: "RMS 0.39 Hz is 13.0x the
  trace's local scatter (0.00 Hz)". `Diagnostics::local_sigma` was documented as a point-to-point scatter. It is
  1.4826 x the median distance of each point from the median of the points within +-1 s, and on a monotone run
  of points sampled every frame that median is the point itself. The scatter is therefore 0 on most traces, and
  the test reads as an RMS over 0.3 Hz.
- **The change.** When the floor was used the warning says so ("(0.000 Hz, taken as the 0.03 Hz floor)"), the
  floor is the constant `LOCAL_SIGMA_FLOOR_HZ`, and the docs say what the scatter measures. The misfit test
  itself, the warning's place among the others, its `model misfit` prefix (which the search reads) and every
  answer are unchanged. A unit test covers the ratio and wording on either side of the floor, the cases with no
  warning, and a scatter of exactly 0 on a densely sampled constant-velocity curve. On six of the recordings the
  development rows and nulls use (all but the eagle-nest clip), `fdop detect` with this change (bench-built on
  `6c48541`, binary `d50592c8`) writes the same traces, images, stdout and stderr as `e93a269d`, byte for byte,
  and the same `events.json` apart from 189 reworded misfit warnings. Nothing reads the reworded part, so no
  answer can change on any row.
- **Evidence.** `fdop detect` with the bench-built binary `e93a269d` (the contrast stage's tree), its traces
  re-read with a replica of the estimator. On those six recordings, the replica agrees with `fdop` on which of
  the 328 fitted events have a scatter of 0 for 324. Of the 123 events that passed the quality gates, 88 have a
  scatter of 0 and 92 carry the warning. On set D, 72 of the 92 events that passed have a scatter of 0 and 62
  carry it. A second-difference estimate of the same traces' noise is 0.002 Hz at the median (0.001-0.008 at the
  10th and 90th percentiles) on the six recordings and 0.008 Hz on set D (0.002-0.031), also mostly under the
  floor: the points are 0.1 s apart from frames of at least 0.5 s, so neighbours share most of their audio and
  scatter far less than the 0.25 Hz bins. Measuring the scatter that way instead would add the warning to 3 and
  9 events and take it from none, so no estimator change is made here. Every event under the warning is also
  weighted half in the search and may take one change of tone. On `9087ec4`'s R1 development rows (`bench`
  `runs/r1_fdop_9087ec4`), four right answers (osprey_1031, osprey_1101, eagle, duke) have a core match that
  uses a tone change, and so does the one wrong medium (osprey_1102b, e12), so removing that freedom is not a
  clean change either.

### Preserve the physical pass when an aircraft returns nearby

- Add a streaming iterator over local closest approaches within a time window. It retains the
  existing two-second coarse scan and millisecond refinement, with constant scan storage. The
  original globally closest approach remains available to callers that need it.
- When a hypothesis already identifies a pass time, recover the interior local approach nearest
  that time. Use it throughout pair evaluation, null calibration, clock checks, refinement and
  explain-at diagnostics, so a closer return does not silently replace the selected pass.
- Confirmation examines each local approach and applies the existing distance, speed, clock,
  coverage and trace-fit gates to it. Duplicate exclusion compares the recovered physical pass:
  a returning aircraft can confirm another event, while the same pass cannot count twice.
- Add straight-pass and window-boundary regressions plus an independently synthesized narrow
  circuit case. The circuit checks pair identity, confirmation and duplicate exclusion in still
  air and wind, and the full search/refinement path with a third event used only as a confirmer.
- **Validation.** These regressions were added but have not completed compilation or execution:
  the executor disconnected during the core build and remained unavailable during recovery.
  Workspace tests, Clippy, selftest and reference-recording replay remain unconfirmed.

### Recover a usable harmonic when its primary measurement fails

- Measure each detection family's primary first. If it fails the existing quality or aircraft
  eligibility gates, try its detected harmonic siblings in descending score order, with detection
  ID breaking ties. Return the first usable sibling, or the original primary refusal when none
  passes. An already usable primary follows the same measurement path as before.
- Use the shared family measurement in locate, detect and the detector example. Keep one result
  and one independent-event opportunity per family, preserve the measured sibling's harmonic link,
  and retain the existing final duplicate grouping and 24-event cap.
- Count a recovered harmonic as measured past the old line even when its original primary was
  strong. A medium answer relying on that added evidence still needs the existing curve-match
  judgment; recovery does not grant the primary's old calibration status.
- Add three PCM regressions for a broken bright harmonic with a recoverable fundamental and
  another independent flyover, an unchanged usable primary, and retention of the primary refusal
  when no sibling is usable. Extend the measurement-line regression for recovery provenance.
- **Validation.** Synthetic regressions were added, but core compilation and test execution did
  not complete before the executor became unavailable. The recovered source has not been rerun;
  real-recording accuracy and confidence calibration remain unvalidated.

### Bound STFT working storage for long recordings

- Replace the complete column-major spectrogram and its per-frame allocations with a reusable block
  of at most 256 frames and 4 MiB of frequency values, followed by a copy into the final row-major
  output. An exceptionally wide band still requires one full column; FFT worker scratch and the
  final output remain separate allocations.
- Drain FFT trace records between blocks. Preserve the FFT, Hann normalization, frequency bins,
  frame centres, return type and public parameters. This is a storage change; no speedup is claimed.
- Add a direct-frame comparison covering a single frame, multiple blocks and a tail, cropped bands,
  zero padding, nonzero time offsets and the byte-budget boundary. It checks every output value
  bit for bit and checks both axes.
- **Validation.** The new regression and workspace checks did not complete before the execution
  environment became unavailable. The patch was recovered through GitHub after the outage; its
  final source has not been compiled or rerun. No reference-recording improvement is claimed.

### Publish complete track caches under concurrent searches

- `TrackStore::save` now creates an exclusive staging file for each writer in the destination's
  directory. Two searches of the same day and region no longer truncate or modify the same staging
  inode while one of them publishes it. A reused process ID or a leftover staging file is skipped;
  compression, flush and sync still finish before rename.
- `TrackStore::load` extends the footer validation in `6c48541`: it also rejects bytes after the
  first compressed member, including a second store, an empty member and raw garbage. The existing
  fallback to another covering cache or a fresh download handles these invalid stores.
- Regressions exercise four concurrent writers with an active reader, staging-name collisions,
  and trailing compressed data; the upstream footer and undeclared-payload regressions remain.
- **Validation.** Before integration with `6c48541`, all five store tests passed on the pinned
  nightly through RCH with one build job and temporary unoptimized development-profile settings
  (`cargo test -p fdop-types --locked --config 'profile.dev.opt-level=0' --config 'profile.dev.debug=0'
  --config 'profile.dev.package."*".opt-level=0' store::tests`). The integrated source passed rustfmt
  and `git diff --check`. The executor then became unavailable during the core build, before the
  seven-test rerun, workspace checks, Clippy or selftest could finish. Those remain unconfirmed.

### Validate cached track stores through the gzip footer

- **The fault.** The store reader returned after the declared legs and points. The gzip decoder can
  supply those bytes before reading the footer, so a missing footer or an invalid CRC32/ISIZE could
  evade validation and make an incomplete or damaged cache look usable.
- **The change.** Loading now reads through the end of the gzip member after the last declared record.
  A decoder error rejects the store; an extra decoded byte rejects undeclared payload. This lets the
  existing covering-cache recovery try another store or download again. Offline runs can try another
  valid covering cache, and otherwise report the missing usable data.
- **Regression coverage added.** Nonempty and empty stores with each of the last eight footer bytes
  truncated or changed must fail loading; restoring the valid bytes must work. A separate test adds
  undeclared data inside a valid gzip member and expects an invalid-data error. The existing roundtrip
  shares the same synthetic fixture.
- **Validation limit.** The complete repair passed the pinned rustfmt check after the executor briefly
  recovered. A single-job fdop-types test build then lost the executor before completion, so tests,
  Clippy and selftest remain unconfirmed. The patch was also reviewed against the reader and decoder
  behavior. No real-recording or runtime validation is claimed.

### Refresh early partial ADS-B listings after publication

- **The fault.** A cached release listing was accepted as final once the archived day was more than
  two days past its end, even if the lookup itself happened before MLAT or prod was published. An early
  prod-only lookup could therefore keep later runs on an incomplete catalogue indefinitely.
- **The change.** An incomplete listing is final only when its successful cache write occurred after
  the publication window. Earlier listings are rechecked online; complete prod-plus-MLAT listings and
  offline reads retain their existing behavior. A missing modification time also requires an online check.
- **Regression coverage added.** Two deterministic on-disk tests cover a provisional listing on an old
  day, a settled partial listing, exact publication boundaries, complete early listings, staging plus
  MLAT still missing prod, unavailable timestamp evidence, and the public offline cache-reading path.
- **Validation.** The complete repair passed the pinned rustfmt check when the executor briefly
  recovered. Workspace test compilation was killed with exit 137; focused fdop-data builds lost the
  executor before completion. Test, Clippy and selftest results remain unconfirmed.
  No real-recording accuracy improvement is claimed.

### Score a compressed survey image once more, contrast first

- **The fault.** A loud nearby pass swells a short clip's level by 20 dB or more around its CPA. The survey
  image takes each row's robust z before the frame contrast removes the swell, so the swell inflates every row's
  MAD and compresses the pass's own ridges. The spread floor (`min_image_scale`) raises the whole image, but it
  cannot restore a ridge's contrast against its row. On set D's N1387U_R44 (33 m/s at 421 m), a 157 Hz tone
  33 dB over its neighbours at the CPA had a row z of 1 to 1.5, and nothing in its image scored over 2.88.
- **The change.** When the floor raises an image, `survey` also builds a second one from the same pooled and
  clamped levels: each frame's contrast over +-1/3 octave first, then each row's robust z, raised to the floor
  (`LogSpec::contrast`). After the passes and the edge stage, the full bank scores it on the residual of every
  accepted curve at the strong line, 4.5 (the lines were set on the survey image, not this one). Its candidates
  go through the same suppression and marking rules. Its detections follow all the others, strongest first, in
  the room left under the detection cap, and carry `from_contrast` (`"from_contrast": true` in `events.json`).
  Every other detection keeps its order, id, harmonic grouping and measurement; a primary may gain harmonic
  ratios, which nothing in measurement reads. No null recording is under the floor, so no null run tests the
  stage. An answer resting on a contrast detection therefore counts as measured past the old line: the
  measurement-line gate lowers a medium answer on one unless a curve match judged it.
- **What did not work.** Replacing the survey image with the contrast image found 39 passes but was right at
  22 / 29 / 29 / 31 / 33, under `3f408f4`. Scoring the second image from the silence line gave the same
  answers as the strong line with 101 added events on set D instead of 54. Taking it from the levels without
  the 20 dB ceiling made weaker curves of its own in a probe on swelled scenes (strongest 4.07 at 35 dB and 4.82
  at 40 dB from the silence line, against 5.26 and 9.58 with the ceiling). At the strong line, though, it put
  N814SR_R07's first event at 91 m/s and 565 m, right only at 30/60 % (right from 15/30 % on `3f408f4`), and was
  right on set D at 22 / 28 / 30 / 33 / 37. The strong line and the ceiling were chosen on this development set.
- **Evidence.**
  - Metamorphic, on 11 scenes: an image at or above the floor has no contrast image and detects exactly as
    before. Under it, every detection without the stage is in the result with it, first and in order, field for
    field. Each added one is flagged, has a half of at least 24 s and a score of at least 4.5, and they are
    sorted. Swells of noise alone add nothing at 20, 25 and 30 dB. At 35 dB they add two curves (5.26 and 4.56)
    and at 40 dB 18 (up to 9.58).
  - A faint 300 Hz pass (90 m/s, 900 m, CPA 22 s) swelling by 20 or 25 dB with its noise is on no detection of
    the survey image, raised or not. The contrast stage finds it at 21.5 s, its refined seed within 1 % of the
    curve. Measured from that detection it passes every gate at 90.02 m/s and 901.0 m, CPA 22.00 s, and
    nothing else passes. The same audio reversed, and swells of 30, 35 and 40 dB alone (1, 4 and 17 measured,
    up to 16 from the contrast stage), give nothing that passes.
- **Set D** (`fdop detect` on the 40 Livermore clips, read with `bench` `tools/score_d.py`; local runs of the
  bench-built binary `e93a269d`). With the stage: 39 found (38), 37 first event right (36), medians 5.5 m/s
  (6.2 %) and 164.1 m (11.5 %), against 5.5 m/s (6.5 %) and 212.2 m (11.0 %). Right at 10/20, 15/30, 20/40,
  25/50 and 30/60 % of speed and distance:

  | Tool | Found | Right at the five tolerances |
  |---|---|---|
  | fdop `3f408f4` | 38 | 22 / 29 / 31 / 33 / 36 |
  | fdop with the contrast stage | 39 | 23 / 30 / 31 / 34 / 37 |
  | dopplerprint | 39 | 13 / 19 / 21 / 24 / 26 |
  | dopplertrack 60-300 Hz | 37 | 17 / 23 / 27 / 29 / 35 |
  | dopplertrack 40-450 Hz | 38 | 19 / 23 / 26 / 30 / 36 |

  The stage adds 54 events on 11 of the 12 clips under the floor; 18 pass the gates, 15 of them within 15 s of
  the true CPA (two of the other three are on clips with no trusted time). Three clips' answers changed.
  N1387U_R44 is found, 41.4 m/s at 476 m, right from 25/50 %. On N814SR_R07 (90 m/s, 1166 m) a new 248 Hz line
  comes first, 98.2 m/s at 1142 m, right from 10/20 %.
  N451EE_R45's first event is now a contrast detection on a 271 Hz line, 61.1 m/s at 531 m for 64 m/s and
  695 m, right from 15/30 % (54.5 m/s at 431 m, right from 20/40 %, before). Every other clip's answer is the
  same. fdop now has more right answers than every rival at every tolerance and finds as many passes as
  `dopplerprint`. Its one miss is N958JX_R50 (215 m/s at 5 km, past the bank's 175 m/s; no tool gets it right).
- **Falsifier 2 and the development rows.** On the six recordings the nulls, development rows and wrong dates
  use (ref_raw, osprey_1031, osprey_1101, osprey_1102b, duke_1101b, feederwatch), none is under the floor, and
  `detect` writes byte-identical `events.json`, traces, stdout and stderr (46-60 events each) with and without
  the stage. `locate` measures exactly as `detect` does, so no null or development answer can differ from
  `3f408f4`'s.
- **Correction (2026-11-07): the development rows use a seventh recording.** The eagle-nest clip (b2_eagle,
  `swfl_20241228.m4a`) is under the floor, so the paragraph above is wrong for it. With the stage, `detect`
  keeps its 41 events field for field and adds 19 contrast detections after them. 4 of those pass the quality
  gates, and one (18 m/s) is under the search's aircraft bounds. `locate` with the bench's R2 arguments, run
  offline from one local cache for both builds (no cached weather, so not comparable with the bench's rows):
  `3f408f4` is right and low at 0.49 km from the site, and with the stage it is right and low at 0.29 km. Both
  fail the same gates (core matches, radius). R1 is not reported here.

### Score a pass heard near a recording's start or end with a short template

- **The fault.** A short transition (shortest 1.25 d/v at or under `min_half_s`, 24 s) is scored by a 24 s
  template, which needs 8 of its 12 path samples on each side: about 16 s of recording before and after the
  CPA. A nearer CPA has no template that can score it, however loud the pass, and a clip under about 32 s gives
  the bank no cell at all. On set D's N451EE_R45 (64 m/s at 695 m, its ridge crossing f0 about 14 s into a
  40.6 s clip) no detection reached the silence line.
- **The change.** `DetectParams::edge_half_s`, 10 s by default (0 turns it off). Each (v, d) whose shortest
  half is the 24 s floor gets an edge template of that half. After both passes, the edge templates score only
  the cells within 24 s of the first or last frame that their 24 s template cannot cover. They score on the
  residual of every accepted curve, from the silence line, and their candidates go through the passes'
  suppression, residual and marking rules. Every detection the passes accept is the same with or without the
  stage, which only adds detections. Only the frames within 24 s of each end are scored, and the stage does not
  run when the passes stop at three times the detection cap. `refine` keeps a detection's half when it is under
  24 s, so an edge detection's refined score stays finite (over the 3 d/v half it was -inf at the edge, written
  as null in `events.json`).
- **What did not work.** Edge templates inside the passes, scoring wherever their template lacked coverage, ran
  over most of a short clip for long transitions (a template half up to 240 s). The events of 31 of the 40 clips
  changed (26 with 10 s templates), and N451EE_R51 lost its right answer: a steep wrong edge template took its
  ridge first. Restricted to short transitions but still inside the passes, they changed three or four clips and
  cost N451EE_R51 the same way. After the passes, 12 s edge
  templates found N451EE_R45 but listed a wrong steep fit (37 m/s, 204 m) first, and 8 s ones lost N500MG_R17
  at 10/20 %. 10 s was the one half that gained without a loss. It was chosen on this development set.
- **Evidence.**
  - A direct per-cell oracle matches the edge bank bit for bit, score and template index, for 8-, 61- and
    251-frame images. The edge templates score 824 cells near the ends of the longer two and none of 8 frames.
    Partial windows score their cells exactly as the full window and leave the rest at -inf.
  - In a 30 s clip the passes return nothing. A short pass heard 9 s in (600 Hz, 64 m/s, 700 m) is found by an
    edge template at 11.5 s and 584.8 Hz, 1.4 % above its curve there. Measured from that detection it
    passes every gate at 599.99 Hz, 64.00 m/s and 700.1 m, CPA 9.00 s. The same audio reversed gives one
    candidate, refused, and the noise gives none.
  - Metamorphic: every detection without the stage is in the result with it, bit for bit, and each added one is
    an edge template's within 24 s of an end. In a 40 s clip a pass heard 9 s in is found by the passes with a
    wrong shape (21.5 s, 40 m/s, 823 m), and the stage adds nothing on its marked ridge. A pass heard 9 s
    before the end gets an added detection at 4.96. A 600 s interior pass with a flat tone, 40 s and 30 s of
    noise, a flat tone, and a tone sounding for the first 12 s add none.
- **Set D** (`fdop detect` on the 40 Livermore clips, read with `bench` `tools/score_d.py`; local runs of the
  bench-built binary `5ec57458`). With the stage: 38 found (37), 36 first event right (35), medians 5.5 m/s and
  212.2 m (198.2 m). Right at 10/20, 15/30, 20/40, 25/50 and 30/60 % of speed and distance:

  | Tool | Found | Right at the five tolerances |
  |---|---|---|
  | fdop `4c30cd1` | 37 | 22 / 29 / 30 / 32 / 35 |
  | fdop with the edge stage | 38 | 22 / 29 / 31 / 33 / 36 |
  | dopplerprint | 39 | 13 / 19 / 21 / 24 / 26 |
  | dopplertrack 60-300 Hz | 37 | 17 / 23 / 27 / 29 / 35 |
  | dopplertrack 40-450 Hz | 38 | 19 / 23 / 26 / 30 / 36 |

  Two clips changed. N451EE_R45 now has four events. The first listed, at 54.5 m/s and 431 m for 64 m/s and
  695 m, is right from 20/40 % up; `dopplertrack` gives 57 m/s and 455 m, and `dopplerprint` 33 m/s and 174 m.
  N563FX_R21 gains a fifth event (29.1 m/s, 147 m) after its first. At every tolerance fdop has at least as
  many right answers as any rival, and more except at 30/60 %, where it ties the wide `dopplertrack`. It still
  finds one pass fewer than `dopplerprint`. Its two misses are N1387U_R44 (33 m/s at 421 m; nothing scores over
  2.88 in fdop's image) and N958JX_R50 (215 m/s at 5 km, past the bank's 175 m/s; no tool gets it right).
- **Falsifier 2 and the development rows.** On the six recordings the nulls, development rows and wrong dates
  use, `detect` gives the same events (46-60 each) and the same candidate count with and without the stage. On
  osprey_1031, osprey_1101, duke_1101b and feederwatch the passes stop at the cap (180+ candidates), so the
  stage never runs. On ref_raw (82) and osprey_1102b (125) it runs and adds none. `locate` measures exactly as
  `detect` does, so no null or development answer can differ from `4c30cd1`'s. The seventh recording, the
  eagle-nest clip (b2_eagle), was checked on 2026-11-07: the same 41 events, traces, stdout and stderr,
  byte for byte, with and without the stage.
- **The replays the entry below promised** (`44ff60a`, whose locate output `4c30cd1` matches; local runs on an
  Apple M5 Ultra, the later rows written to NFS when the local disk filled). Of the 33 nulls, none is high or
  medium: 27 are low, 6 give no location, and the curve match stands on none. The 15 development rows have the
  same grades and distances as `d9dfc88`'s. The reference row and the osprey cam's three days are high, 250 m,
  90 m, 110 m and 220 m off, and Duke Farms is high 0.96 km off. Sapsucker Woods gives no location, and the c
  and wrong-date rows are low or give none. The reference recording's two wrong dates are low: `n_ref_on_0907_gv` has one core match of three
  and a 1.70-nat margin, and `n_ref_on_0909_gv` has both core matches and a 0.54-nat margin, under the medium
  line. The Nassau reference configuration is high (`r_nassau_gv`, margin 14.43).

### Trace a one-sided refusal once more without the model

- **The fault.** A detection whose template has the wrong shape meets the pass's ridge over one stretch and
  leaves it elsewhere by more than the guided band. The trace then holds one side of the pass and the gates
  refuse the fit, though the trace does lie on the ridge where the curve met it. On set D's N394FX_R20 (135 m/s
  at 1758 m) the bank's best template sat at its top speed, about 175 m/s at 3650 m; the guided trace held 86 s
  of approach and no recede, and its fit drifted to 326 m/s at 137 km.
- **The change.** When the gates refuse a fit whose trace covers less than `min_side_s` (8 s) on either side,
  `ridge_trace` (strongest-peak rule, 1.5 s integration) follows the ridge by its own slope from the refused
  trace's first, strongest and last points, inside the event's analysis window. The free trace is fitted on both
  sides. If that fit is plausible (15 m/s to 0.8 c, 60 m to 25 km), the guided rounds start again from it. The
  second attempt replaces the first only if every gate accepts it; `EventQuality::reseeded` (`reseeded` in
  `events.json`) marks it. Accepted fits, refusals whose trace held both sides, and traces too short to fit are
  measured exactly as before. `MeasureParams::free_reseed` (on by default) turns it off. This is the restricted
  form of the second start removed in the entry below: that one also retried two-sided refusals, and two of the
  five events it turned into accepted ones were wrong.
- **Evidence.** A new test measures three passes from detections of the wrong shape: a clean tone and two
  scintillating ones, detected 7 and 14 s off with speed 25-34 % and distance 80-107 % too high. Each first
  attempt is refused one-sided. Each retry is accepted within 0.5 % of f0, 3 % of v, 5 % of d and 0.5 s of the
  CPA: 367.00 Hz, 135.00 m/s, 1758.0 m; 249.97 Hz, 110.05 m/s, 900.3 m; 300.04 Hz, 90.06 m/s, 1200.4 m. From a
  detection of the right shape, the event is the same with and without the retry. The reversed audio, a steady
  tone and noise give nothing accepted or reseeded, and a two-sided refusal is left as it was.
- **Set D** (`fdop detect` on the 40 Livermore clips, read with `bench` `tools/score_d.py`; local runs of the
  bench-built binaries). On `44ff60a`: 36 found, 34 first event right, medians 4.9 m/s and 212.2 m. With the
  retry: 37 found, 35 first event right, 5.5 m/s and 198.2 m. Right at 10/20, 15/30, 20/40, 25/50 and 30/60 % of
  speed and distance:

  | Tool | Found | Right at the five tolerances |
  |---|---|---|
  | fdop `44ff60a` | 36 | 21 / 28 / 29 / 31 / 34 |
  | fdop with the retry | 37 | 22 / 29 / 30 / 32 / 35 |
  | dopplerprint | 39 | 13 / 19 / 21 / 24 / 26 |
  | dopplertrack 60-300 Hz | 37 | 17 / 23 / 27 / 29 / 35 |
  | dopplertrack 40-450 Hz | 38 | 19 / 23 / 26 / 30 / 36 |

  The retry changed three events, each a one-sided refusal now accepted:
  - N394FX_R20 at 128.0 m/s and 1599 m: right.
  - N8085W_R27's second event at 71.8 m/s and 1689 m, for 67.2 m/s and 1490 m: right.
  - N61NG_R37 at 141.4 m/s and 5211 m, for 102.2 m/s and 2786 m: wrong. Its ranges (128-159 m/s,
    4136-6878 m) miss the truth. The pass climbs through a clip that starts mid-drop, so speed and distance
    trade along v²/d: all four tools give 3.8-4.1 against the truth's 3.73. Its refused fit was wrong too
    (56 m/s, 689 m), and `score_d.py` counts refused fits.

  fdop still finds fewer passes than dopplerprint and the wide dopplertrack. Its three misses are 41-47 s clips
  in which no detection reaches the silence line: N1387U_R44 (33 m/s at 421 m), N451EE_R45 (64 m/s at 695 m; its
  ridge crosses f0 about 14 s into the clip, and a 24 s template half needs 16 s on each side) and N958JX_R50
  (215 m/s at 5 km, past the bank's 175 m/s; no tool gets it right).
- **Falsifier 2 and the development rows.** `locate` measures exactly as `detect` does: c = 343 m/s and default
  parameters, before any date or place is read. On ref_raw and osprey_1031 a locate run's events and `detect`'s
  are identical. The 33 nulls, the 15 development rows and the reference's wrong dates use six recordings. On all
  six, `detect` gives the same events with and without the retry (47-60 events each, none reseeded). A full
  `locate` of the reference row (`a_ref`) with the retry matches `44ff60a`'s in every field but wall-clock
  timings: the same high answer and radius (402 m), gates, log lines, `search.json`, `candidates.csv` and curve
  match. So no null or development answer can differ from `44ff60a`'s. Those replays are reported in the next
  entry that reports them. The development rows also use a seventh recording, the eagle-nest clip (b2_eagle);
  checked on 2026-11-07, it gives the same 41 events with and without the retry, apart from the new `reseeded`
  field (false on every event).

### Keep a steep ridge traced after the guided band narrows

- **The fault.** Frames steeper than the 0.5 s main window holds are read from a shorter window. Their noise
  reference was twice the ridge's half-width (half a Hann main lobe, 2 / win, plus half the chirp smear). A real
  tone's skirts are wider than a pure tone's. Once the rounds had narrowed the band to a few fit-RMS, the skirts
  filled the reference and a ridge standing 8-14 dB up read a robust z of 1.9-2.9, under the line of 4. On set D's
  N394FX_R20 (135 m/s at 1758 m), a first round started from a curve within 5 % of the pass traced 3.6-54 s and
  passed every gate (128.4 m/s, 1610 m); the second round, at a 2.5 Hz band, lost every approach frame, and the
  third ended one-sided at 89 m/s. Doubling the reference raised those frames' z to 3.7-11.
- **The change.** The steep frames' reference is four times the ridge's half-width, as the main window's already
  is (`4 x peak_band`). The band, the SNR and z lines and the main window are unchanged.
- **Evidence.** A new test traces passes whose tone scintillates (amplitude noise low-passed at about 4 Hz, 60 %
  deep) and wanders (1 Hz RMS) at bands of 12, 2.5 and 1 Hz. With the old reference 70 % and 54 % of the steep
  frames were traced at 2.5 and 1 Hz; with the new one 97-100 % at every band. Replays of the falsifier-2 nulls,
  the development rows and set D on this code are recorded in the next entry that reports them.
- **Also in this code.** `measure_with_fit` is split into `guided_rounds` (trace, fit, narrow the band) and
  `gate` (the quality gates), with the same arithmetic and order. An experimental second start for refused fits
  (a free ridge trace from the refused trace's points) was committed with it by an automatic commit of a working
  tree and is removed here: on set D it rescued no missed pass, and two of the five events it turned into accepted
  ones were wrong (N4004R_R19 at 55 m/s and 539 m for 82 m/s and 1427 m; N61NG_R37 at 141 m/s and 5211 m for
  102 m/s and 2786 m). A temporary diagnostic test committed the same way is removed too.

### Score a compressed survey image at the spread its detection lines were set at

- **The fault.** A recording that is loud mostly while one pass goes over (a short clip, a livestream near
  traffic) inflates every row's MAD with that swell. Noise and ridge shrink together, so the survey image's robust
  spread (1.4826 x MAD over every cell) falls to 0.18-0.4 on set D's 40 Livermore clips, where the development
  and null recordings sit at 0.567-0.776. The fixed detection lines (3.5 and 4.5) then ask several times more of
  the image.
- **The change.** `survey()` measures the image's spread. Under `DetectParams::min_image_scale` (0.5) the image is
  multiplied up to it, at most `MAX_IMAGE_GAIN` (4) times, and clamped again to [-3, 8]. At or above 0.5 the image
  is left exactly as it is. `locate` warns when it raises an image and the detection log line gives the spread;
  `detect` prints the warning on stderr.
- **Evidence.** A metamorphic test (an image above the floor is unchanged bit for bit; below it, the unscaled image
  times floor / spread, clamped) and a known-answer test (a pass inside a 25 dB swell, spread 0.241, scores under
  the silence line without the floor; with it, gain 2.08, it is detected and measured with the right speed,
  distance and CPA, and its reversal and the swell alone give nothing that passes the gates). Set D, `fdop detect`
  on the 40 clips, read with `bench` `tools/score_d.py`: 34 found on `981fad1` (`runs/setd_981fad1`), 36 on
  `d9dfc88` (`runs/setd_d9dfc88`; N373DF_R06 at 90.5 m/s and 934 m for 91.6 m/s and 941 m, N451EE_R51 at
  100.7 m/s and 690 m for 84.7 m/s and 704 m). First event right 33 and 34; median errors 4.9 m/s on both,
  247.5 m and 235.4 m.
  Every falsifier-2 null and development recording replayed so far on `d9dfc88` logged a spread of 0.567 or more,
  so their survey, detection and everything after it are as before this change.

### Keep sparse flight segments that cross a requested data window

- **The fault.** Archive ingestion and cached-track slicing required a reported ADS-B point inside both the
  region and time window. A valid segment could cross the window between reports and be discarded entirely,
  removing a flight before the acoustic search could consider it.
- **The change.** Both paths retain original bracketing samples when a linear segment intersects space and
  time together, with the existing two-neighbour padding. Ingestion respects restart and ground reports,
  including ground markers on malformed rows; cache slicing respects stored flight-leg boundaries. Dateline
  crossings follow the shorter longitude arc. Track gap, geometry, scoring and confidence rules are unchanged.
- **Cache scope.** Existing wider stores benefit when they still contain the bracketing samples. An older
  narrow store that already omitted the aircraft needs fresh ingestion; no automatic cache invalidation or
  redownload was added.
- **Evidence.** The pre-fix cached-store regression discarded a valid 120 s crossing. Tests cover the same
  crossing after filtering and a gzip-JSON/tar ingestion through track construction, store save/load and time
  slicing, with wrong-time and separated-flight controls. Validation outcomes are recorded in the commit;
  these synthetic tests make no reference-recording or field accuracy claim.

### Let later flyovers fill slots lost to duplicate or non-aircraft fits

- **The fault.** Ranked measurement stopped after 24 fits passed its quality gates. Only afterward did the
  pipeline exclude non-aircraft fits and the search group duplicate seeds and harmonics of one pass. Those
  discarded fits could exhaust the allowance before a later, independent flyover was measured.
- **The change.** Both `locate` and `detect` count independent aircraft events using the search's existing
  eligibility, quality ordering and measured-curve comparison. All measured results remain in detection-rank
  order until reporting, and original ranks still determine the measurement-line gate. No detection, quality,
  harmonic or confidence threshold changes. The search still receives at most 24 independent events; a final
  cap and warning cover changes in greedy grouping caused by a new, better representative.
- **Evidence.** Regressions exercise ranked batches and real measured synthetic flyovers, including duplicate
  first-pass seeds that previously hid a later pass. Validation outcomes are recorded in the commit. No new
  reference-recording or field accuracy claim is made.

### Preserve alternative recording clocks for repeating flight pairs

- **The fault.** The pair join retained 20 s clock cells, but the quick-to-fine merge then keyed survivors
  only by the event/flight pair and 1 km spatial cell. Two aircraft repeating their routes could agree at
  two different recording times, yet only one time reached fine scoring and the later confirming events.
- **The change.** The merge retains the join's clock-cell identity, with deterministic ordering of equal
  quick scores. It still merges duplicate seeds inside the same place/clock cell and scores each flight
  pair's best cell before its next. The existing budgets, truncation warnings, gates and definition of a
  different location explanation are unchanged.
- **Regressions.** A focused merge test covers clock-bin boundaries, duplicate seeds, equal-score ordering,
  invalid clocks and the per-pair ranking order. A full synthetic search test gives two aircraft identical
  repeated circuits and a third flyover that can only confirm the later clock; it requires both alternatives
  to survive and the three-event later explanation to win. These are synthetic checks, not field accuracy
  evidence. Validation results are recorded with this change's commit.

### Keep curve-only recovery inside a usable recording-clock hint

- **The fault.** When the trace search found no candidate in a metadata-derived clock window, `locate` widened
  to the full date before running the independent curve match. That widened clock usually made the curve match
  ineligible, precisely when untraceable ridges needed its alternative reading of the recording.
- **The change.** The curve match now gets its attempt in the original window before fallback. A standing result
  uses the existing curve-only adoption gates. Otherwise the trace search widens; the matcher retries too when
  publication clipping leaves the widened window eligible. A narrow attempt cannot grade a wider trace search.
  `extra.curve_match.clock_window` and `judged_search_window` describe that scope in `result.json`.
- **Work avoided.** Clock and region eligibility are checked before building the whole-file harmonic image;
  date-only and oversized-region searches no longer allocate that unused second spectrogram. `curve_match_s`
  now includes image construction and any eligible fallback attempt.
- **Tests.** Pipeline regressions cover curve-only adoption, absent/failed curve results, explicit-start behavior,
  decoy-count and clock-scope requirements, and both eligibility limits. Scientific scoring and thresholds are
  unchanged. No new real-recording accuracy or timing claim is made here.

### Offline searches reuse the agreed cached geoid height

- `locate --offline` and `fetch --offline` now resolve the validated exact-point cache before using the −30 m
  default. Previously they bypassed that cache, so loading the same `.fdtrk` offline could shift its GNSS-derived
  altitudes from the agreed online height to the default. Missing, unreadable or invalid heights still fall back
  with a warning; offline mode never opens a geoid connection.
- `offline_uses_the_agreed_height_and_defaults_only_without_a_valid_cache` covers valid, absent, malformed,
  nonfinite, implausible and unreadable caches. `offline_cache_roundtrip_and_geoid_adjust` loads a real synthetic
  track-store file with the cached height and requires its original GNSS altitude to remain exactly unchanged.

### Analyse alternate audio tracks and individual microphone channels

- **The gap.** `locate` and `detect` could read only the first audio track's mono mix. Ambient audio in another
  track was inaccessible, and opposite-polarity stereo channels could cancel a useful tone to silence.
- **The change.** Both commands accept zero-based `--audio-stream` and `--audio-channel` selections. The default
  remains the first audio track mixed to mono. Probing, decoding, progress and `result.json`'s `extra.media` identify
  the same selected source. Missing tracks or channels fail before analysis. Recording-clock metadata comes from
  the container or selected audio stream, so an unrelated dubbed track cannot supply the clock hint.
- **Tests.** `selected_audio_supplies_the_probe_and_clock_hint` checks stream/channel bounds and metadata isolation;
  `media_commands_accept_audio_selection_and_keep_defaults` checks both CLIs. The real-FFmpeg regressions
  `multistream_decode_matches_the_probed_audio`, `selected_channel_recovers_antiphase_audio_with_its_timestamps` and
  `decode_preserves_recording_timestamps` cover alternate-track tones, cancelled stereo, delayed starts, packet gaps
  and seeks. These use generated audio; they are not real-recording accuracy evidence.

### A machine with more than 32 GiB runs the same search

- **The fault.** The hypothesis budget grew with RAM, up to 2 G, and the budgets of the stages after it did not: 20 M
  joined points, 2 M fine cells, 2 M confirmations. So a bigger machine built more hypotheses than those
  stages could take, a comparison was cut, and a cut fails the margin gate. The three-day reference search on 256 GiB
  (`r_md_gh`) passed 7,477,352 cells through the quick check to a 2 M fine stage, so the cut was certain and the grade could
  be low at best. It had reached 1.1 M of the 2 M after 4.6 hours when it was paused, and it was stopped unfinished. On 32 GiB
  (`r_md_gc`) the same search scored 102,247 cells and graded high. More memory gave a worse search, and a result could only
  be repeated on a machine of the size that gave it.
- **The change** (`crates/fdop-core/src/search.rs`). `MAX_HYP_TOTAL` caps the budget at what a 32 GiB machine gets, 172 M
  hypotheses and 57 M per event, about 3.4 GB. Unknown memory uses the same cap, not 200 M. Below 32 GiB the budget is
  unchanged. On 32 GiB nothing changes, so no registered build's row and no bench row is affected.
- **Tests.** `budget_scales_with_memory_up_to_32_gib`: 32 GiB, a byte more, 33 GiB, 256 GiB, `u64::MAX` and unknown memory
  all give the same budget, and 16 GiB and zero give what they did.
- **Effect.** The reference recording's five configurations and both feeder runs were replayed with this change on
  `main`'s tip on a 256 GiB machine (`*_cp`). Each equals its 32 GiB row (`*_gc`, AGENTS reference case) in every field
  but the paths in its log. `r_md_cp` is high, radius 388 m, margin 8.44 nats after refinement, with 102,247 fine cells
  and no cut, where `r_md_gh`, without the change, was cut on the same machine. None of these runs gives a start, so the
  curve match is skipped in all of them. No registered build has the change, and set F runs on 32 GiB, where it changes
  nothing (bench/PROTOCOL.md Addendum 16).
- **Docs.** Two sections below said `np_o02_p3` moved 5 cm; it moved 4.9 mm. The comparable-rival section's
  real-recording note now gives the tip's replays.

### The curve match checks its answer along each heard flight's track

- **The fault.** One heard flight fixes when its closest approach was heard, not where along its track the
  recorder stood. Move the place along the track and the clock by the distance over the flight's speed, and that
  flight's curve stays where it was (exactly, for a straight, level, steady flight). Another heard flight with a
  different velocity breaks that tie. One with the same velocity does not: a parallel track flown the same way
  at the same speed, or the same leg flown again. The curve match's radius came only from its other modes, at
  least 1 km apart and 16 at most, and a climb moves the place only a little at a time, so nothing in the search
  had to look along that line. In set E, 1d's reading found `e_olympia`'s one-flight modes moving that way along
  their track. Set E is used up as a test, and this change was not tuned on it.
- **The change** (`crates/fdop-core/src/curvematch.rs`: `along_track_aliases`, `verdict`).
  - After the real window's search, the best place is scored every 1 km out to 6 km either way along each heard
    pass's track, with the clock moved to match. Only places inside the region and clocks inside the window count.
  - Each twin within 3 nats of the best, or better than it, widens the radius as a mode does. Past 5 km, the
    answer does not stand.
  - No evidence, mode, margin or decoy changes, so the decoy calibration is unchanged. The check can only widen
    the real window's radius. In `src/pipeline.rs` that can remove a stand (past 5 km). Where a stand survives,
    it can turn `Adopts` into `Confirms`: a low trace answer inside the wider radius is asserted at its own place
    instead of the curve match's, medium either way. `Agrees` and `Conflicts` use the fixed 3 km, not the radius.
  - The new `aliases` field of `curvematch.json` lists the twins. The verdict line says how many of them tied.
- **Tests.**
  - One heard flight: twins tie past 5.5 km, and the answer is refused.
  - Two flights on parallel tracks, same direction and speed: the same.
  - The same leg flown twice by one aircraft (`a_lap_flown_twice_still_slides`): the same, each pass checked from
    its own closest approach.
  - The parallel pair flown opposite ways: no twin 1 km or more out ties.
  - A twin counts toward the radius exactly as a mode does (`a_tied_alias_widens_the_radius_like_a_mode`).
  - In the three-flight scene, with tracks crossing, nothing ties 4 km or more out. One twin 3 km along a track
    is 2.67 nats down: there that flight's curve, and a silent flight's curve landing on another flight's sound,
    explain the audio. So the radius reaches at least 3 km, and stays inside 5 km.
  - A heard flight is worth only about 3 to 5 nats (11.5 nats of curve give 4.9), so this check is strict by the
    radius rule's own 3-nat standard.
- **The three-flight test.** `3164272` widened its clock tolerance from 2 s to 3 s, justified by a place-clock
  trade along one track that crossing tracks do not have. It keeps the 3 s and now also requires the truth itself,
  scored at its own place over a wide clock range, to be within 3 nats of the best at a clock within 2 s.
- **Effect.** Full `locate` runs with the benchmark's R2 inputs (start ±2 min, 25 km region) on the development
  machine, binary `cd639aca`, against a rule written before any of them ran. Its source differs from this commit's
  only in the test module and one comment. The verdict without the twins is recomputed from each run's own modes,
  so geoid-service noise between runs cannot enter the comparison.
  - **15 development rows** (runs `alias_dev`, with `b3_sapsucker` rerun in `alias_rest/dev` after a disk guard
    stopped it). The check changed no stand, call, grade or radius on any of them.
    - The four right answers the curve match agrees with still stand, radius 1 km: `b1_osprey_1031` (110 twins),
      `b1_osprey_1101` (67), `b1_osprey_1102b` (41) and `b3_duke` (147). No twin tied.
    - `a_ref` is right and high from the traces. The curve match stands neither way there (margin −4.12).
      `b3_sapsucker` has no answer either way (margin −5.45).
    - On the nine rows with no right answer, the curve match stands on none, either way. Twins tied on six of
      them (1 to 7 each, out to 6.0 km), but those radii were already wider from the modes.
  - **33 no-right-answer runs** (`nulls42_full.sh`: wrong dates, and places 90 km or more from the truth; runs
    `alias_nulls` and `alias_rest/nulls`). 28 had finished when this was written; the other five are in the
    benchmark's Addendum 15. The curve match stands on none of the 28, with or without the twins, and none is
    asserted (27 `Silent`, 1 `Unsupported`). Twins widened four radii, all on runs that do not stand:
    `nd_o01_1102` 1000 to 1001 m, `nd_o31_1101` 1000 to 1996 m, `np_o01_p2` 1000 to 2998 m and `np_o31_p3`
    4967 to 5997 m. The largest margin is −0.67 (`np_o31_p2`).
  - **Cost:** 0.0 to 4.4 s per run (`b3_duke`, 147 twins), against 242 to 2202 s for the whole curve
    match in `c_ref_0909`, `b3_duke` and `b1_osprey_1031`.
  - So on these recordings the check changed nothing. Their four stands are all `Agrees`, and no row is
    `Confirms` or `Adopts`. It guards against the one-flight slide, which they do not show. It can raise an
    answer one way only: where the curve match stands more than 3 km from a high trace answer (`Conflicts`,
    lowered to low) and the check removes that stand, the high answer stays high. No row here is `Conflicts`.
- **On `main`.** This lands as a merge of `5f6348c` (the registered build, a child of `c6e5800`) onto `main`,
  after `e13f2d2`.
  - `e13f2d2` keeps every exact clock inside the window, so twin clocks are bounded by `start_hi` here. In
    `5f6348c` the bound is `start_hi`, or `start_lo` plus two frames if the window is narrower than that.
  - Twins are checked for every pass heard at 6.9 nats, credited or not. That is a superset of
    `counts_as_heard`, so no slide is missed.
  - Its two-flyover rule and this check apply together.

### The geoid height comes from two reads that agree, and it is kept

- **The fault.** The NGS geoid API can answer a request with the height and error of another made at the same
  moment, while echoing the coordinates it was asked for, so one reply cannot show it. In a check of four simultaneous
  requests on 2026-11-05, a point in Georgia came back with a Pennsylvania point's values. `fdop` asked once per run
  and kept nothing, against this project's rule to cache every response. Local runs in parallel lanes crossed:
  `np_o02_p1` got −24.07 m where it had −31.36 m (`nh`, `nm`), which moved its curve-match margin from −1.35 to −1.287
  nats, and `np_o02_p3` got −33.48 m for −33.66 m, which moved its place 4.9 mm. No cited row shows one, and none of the
  benchmark's 125 `fdop` rows, on 60 pairs of case and region, differs from another of its pair. A lookup that
  hangs costs a run up to 240 s and then the −30 m default for that run. Two local rows did that around 21:10Z on
  2026-11-05 (`x_32d4e1a`, beside `fh`, `nh`): 0.58 m of height kept `b1_osprey_1031` high but moved it 29 m and took
  its radius from 349 m to 575 m.
- **The change** (`crates/fdop-data/src/geoid.rs`). A height is taken once two reads agree to 1.5 mm, in at most three
  reads, with a pause of 300 ms to 1 s between them that depends on the point. Only different points can cross, and
  a kept height outlives the run, so runs started together must not read in step. It is kept at
  `<cache>/geoid/<lat>_<lon>.txt`, written by rename, and later runs read the file and not the service. Reads that
  fail or never agree fall back to the −30 m default and its warning, as a failed lookup did. An unreadable or
  implausible file counts as nothing kept. `geoid_height_or_default` now takes the cache directory.
- **Tests.** `a_height_needs_two_reads_to_agree`: a crossed read on the first or second read is never taken, and
  three different heights give no height. `a_failed_read_stops_the_reads`. `the_read_gap_depends_on_the_point`.
  `a_kept_height_is_used_and_a_bad_file_is_not`, which reads the kept height back through the lookup without the
  network.
- **Effect.** One real row, `b1_osprey_1031` (`g1`): two reads gave −30.58 m, the height `fh` used, and its
  `result.json` equals `fh`'s in every field but run time and paths. A height that was right before gives the same
  answer. Set F's registered builds ask once, as before, and each run's log keeps the value it used (bench/PROTOCOL.md
  Addendum 14).

### The curve match needs two heard passes

- **The fault.** On the benchmark's sealed set E, `6914ab7` graded the marina `e_harbourgate` **medium, 7.97 km
  off** (limit 1 km; bench/PROTOCOL.md Addendum 14). The trace search detected nothing in its two hours. The curve
  match stood +1.86 nats over the best of 48 decoy clocks on one heard pass, at a clock 110 s from the true one, and
  adopted its own place. That pass was a chance fit. At the true clock the aircraft was 9.76 km from the site, so
  the site did not hear it. Nor is the place a slide along its track: a clock 110 s early needs a place behind the
  truth along the heading, by the 3.2 km the aircraft flew in that time, and this one is 7.9 km ahead of it.
- **Why one pass does not fix a place.** One pass's Doppler curve fixes when and how close it passed. The curve
  match searches a window of clocks, so place and clock trade along the track at the flight's speed: moving the
  observer `v·dt` along it and the clock by `dt` leaves the curve where it was. Set E's Olympia shows this on a real
  recording (`r2_fdop_9087ec4`). Six of its eight best places hear only its first flight, each where that flight
  was at that place's own clock: 147 s early and 10.8 km off, back along the track, or 55 s late and 6.1 km off,
  ahead along it. The best of them scores 13.81 nats against the true place's 17.23, and the second flight adds
  3.97 nats at the true place. The trace search asks for two core events before it grades medium, for the same
  reason. The decoy test does not cover this: it asks whether the recording's clock beats the decoy clocks, not
  whether one curve fixes a place. The tied-place radius can see the slide only where the other places along the
  track fall inside the clock window and among the kept modes.
- **The change, in two forms.** `32d4e1a`, the build registered for set F, does it in `src/pipeline.rs`: a curve match
  that stands on fewer than two heard passes no longer adopts its place or confirms a low trace answer, and a failed
  `curve match` gate says why. An asserted trace answer is settled as before. `e13f2d2` reached `main` with a stricter
  form while `32d4e1a` was being landed: `verdict` itself needs two heard passes, so such a curve match does not stand
  at all. It raises nothing, it neither agrees with nor vetoes an asserted answer, and a medium answer where it ran
  with enough decoy clocks is lowered, as where it stands nowhere. The merge keeps that form and drops the rule in
  `src/pipeline.rs`, which could no longer be reached, with `CurveCall::HeardTooFew`, its gate and its two tests.
  `extra.curve_match.call` gains no value on `main`. These are passes, not aircraft: one aircraft heard twice counts
  as two.
- **Where it was chosen.** This is the one wrong medium in the record that rests on the curve match alone, and it
  is on set E, so set E is not a test of this change; set F is (Addendum 14). In the runs read for this (the
  development, no-answer and benchmark `fdop` runs), the curve match stood on fewer than two heard passes exactly
  once, at `e_harbourgate`. It stood on two at set E's Olympia (two aircraft; right, 66 m, under both registered
  builds) and on 4 to 14 in every development row where it stood (all right). It stood on none of the 42 runs with
  no right answer. On this change's own code the curve match does not stand at harbourgate at all (−0.17 nats, no
  pass heard; a local diagnostic, in-sample, run `eh`). That curve match is `3164272`'s, and its heard-range
  profile already removed the stand. So on the current code this rule changes no recorded row. It closes the path,
  which `ce02222` keeps with `6914ab7`'s curve match.
- **Needed, not sufficient.** Two heard passes flying the same way at one speed leave the same trade, and this
  rule does not catch them: two flights on one approach, or one aircraft flying the same lap twice. See README
  "Known issues". Flights going opposite ways do not leave it, since a later clock moves one's place forward and
  the other's back. Olympia's two flew 158° apart.
- **Tests.** `e13f2d2`'s verdict regression checks zero, one and two heard passes.
  `one_flight_trades_place_and_clock_along_its_track_and_a_crossing_flight_fixes_them` (metamorphic, exact curve
  scores on a synthetic recording): one flight north at 70 m/s scores within 1 nat at the observer and 2.8 km along
  its track with the clock 40 s later. A second heard flight crossing at 90° puts that moved place more than 3 nats
  (the tied line) behind. A second flight on a parallel track, the same way at the same speed, leaves it tied.
- **Effect.** On `32d4e1a`'s form, no grade changes on any run read, on binary `bb8bdce`, that form before its docs and
  wording. On the 33
  no-answer runs outside the development rows (`nh`), 26 are low and 7 give no location, every grade equals
  `edf1a09`'s (`nm`), and no curve match stands. The 15 development rows (`fh`), which hold the other 9 of the 42, are
  identical to `edf1a09`'s (`fm`): 5 right, all high, none wrong. `e_harbourgate` gives no location (`eh`).
  `r_nassau_gh` is identical to `r_nassau_gc`: 270 m off, radius 406 m, high, 14.78 nats. Two `nh` rows differ in
  numbers and not in grade: `np_o02_p3` by 4.9 mm and `np_o02_p1`'s curve margin from −1.35 to −1.287. Both are the NGS
  geoid race (README "Known issues"), not this change. The other four reference and wrong-date configurations and
  the two feeder runs give no start, so the curve match is skipped and this rule cannot reach them; their `gc` rows
  carry over. Replays of those six on a 256 GiB machine were running or queued when this landed. They did not repeat
  `gc`, which ran on 32 GiB, because the hypothesis budget then grew with RAM. With the cap above, they do (`*_cp`).
  `e13f2d2`'s form has not been replayed. Recounting the best place's passes in the saved `fh`, `eh` and `nh` runs under
  its stricter heard line changes no count, and the four stands among them are on 4 to 14 passes, so its heard rule
  alone changes no stand there. That is a recount, not a run, and it does not cover its clock bounds or track filter.

### Preserve sparse passes and bounded clocks in the curve match

- **Sparse tracks** (`crates/fdop-core/src/curvematch.rs`). The exact-stage track filter now samples the
  interpolated trajectory over the catalogue span, at the closest-approach sampling interval. Checking
  only every fourth original ADS-B position could discard a sparse crossing pass that had already voted
  in the coarse search.
- **Recording clocks.** Exact scoring clamps its frame-quantized seed to the supplied start interval and
  keeps every shared-clock trial inside it. Spatial refinement retains those bounds through each move.
  The real window and every shifted decoy use their own intervals, including fixed and fractional-second
  starts. Diagnostic probes retain their wider exploratory clock sweep and never choose the answer.
- **Two credited flyovers.** A curve-match verdict now requires at least two independently credited
  passes as well as its existing margin, decoy-count and radius conditions. A pass counts as heard only
  when it reaches the existing 6.9-nat line, retains positive value after the timing penalty, and is not
  excluded by the shared-pixel assignment. A strong lookup with no positive credited value cannot supply
  a second flyover.
- **Synthetic regressions.** `sparse_interpolated_passes_survive_the_exact_track_filter` checks a crossing
  pass whose original knots lie outside both filters, plus nonoverlapping controls.
  `exact_curve_scores_respect_fractional_start_bounds` checks exact and sub-frame intervals from seeds
  on either side; `a_fixed_fractional_clock_still_locates_the_observer` checks spatial localization with
  a fixed clock. `timing_penalties_do_not_count_uncredited_passes_as_heard` covers positive, zero,
  negative and shared credit. The verdict regression checks zero, one and two heard passes, and
  `one_audio_event_cannot_credit_two_flights` now also checks that a duplicate flight leaves the heard
  count unchanged.
- **Real-recording evidence.** No reference or field replay has been completed for these changes. The
  documented reference video's metadata was reachable, but its audio host returned a 195-byte
  "Site Unavailable" page instead of audio. Existing logged accuracy and grade results remain evidence
  for their named builds, not a validation of this change.

- **Validation of these corrections (2026-11-05).** The pinned `cargo fmt --all -- --check` and
  `git diff --check` passed before these final notes. The combined core/data test build exited 101 when
  `asupersync 0.6.2` compilation received SIGKILL during shared-host memory exhaustion. A smaller core-only
  retry reached `fsci-stats`, but the host subsequently filled its disk and lost the process handles;
  no runtime test result was recovered. Workspace Clippy, the full workspace tests and the release
  self-test have no completed result for this change.
- **Checks on the merged tree (2026-11-05).** `a032bf8`, which also holds `32d4e1a`'s merge and the geoid fix, passed
  `cargo fmt`, clippy with `-D warnings`, the workspace tests (229 passed, 0 failed, 2 ignored, with `--no-fail-fast`)
  and the release self-test (PASS: error 2.4 m, radius 75 m, clock error +0.02 s, 4 events), direct on the benchmark machine. That run was the first compile of this
  section's changes and of the comparable-rival correction below. It needed one correction:
  `margin_compares_the_leader_and_its_rival_at_the_same_polish` failed on every tree with `5ab7f48`, because it kept
  the old list of attempts. When a rival overtakes the leader, the rule below gives an attempt to each rival closer to
  it at the fine cells, so the case now lists those attempts. Its assertions on the leader, the margin, the basis and
  the radius are unchanged, and production code did not change. README's current-check table records the commands.

### Compare every rival at the same stage after refinement

- **The fault.** The margin compared its chosen rival at the same stage as the leader, but chose that rival
  from a list mixing refined and unrefined scores. A refinement gain could hide a stronger comparable rival.
  In the synthetic regression, fine scores 30, 29.8 and 29.7 become 35, 30 and an unrefined 29.7: the old
  selection stopped with a 5-nat gap while the third candidate still gave a 0.3-nat fine-grid gap.
- **The change** (`crates/fdop-core/src/search.rs`). Both rival refinement and the reported margin select
  the smallest comparable gap across different explanations. Another threatening rival gets an attempt
  when earlier gains change that ordering. Each candidate is still attempted at most once; a failed
  refinement keeps its intact fallback, and a promoted winner keeps its own coordinates, clock and radius.
  This may refine additional rivals. The margin remains uncalibrated to the size of the search.
- **Tests.** `refinement_reaches_rivals_hidden_by_earlier_gains` covers a third rival whose refinement fails,
  remains below the second candidate, or overtakes the leader. It checks the margin, comparison basis,
  attempt count, fallback state and winner/radius consistency. Existing equal-stage and promoted-candidate
  regressions retain their numerical and coherence assertions.
- **Real-recording evidence.** Replayed with the later changes on `main`'s tip, `981fad1` (bench/PROTOCOL.md
  Addendum 16). `r_nassau_gt` has the same funnel as `r_nassau_gc`, 93,179 fine cells with no cut, and the same margin.
  On the 15 development rows only `c_ref_0907`'s margin moved, 6.32 to 6.30 nats, from this change's choice of rival, and
  no grade did.

### Recover from an unreadable or incomplete covering ADS-B cache

- **The fault.** Cache lookup chose only the smallest covering filename. If that file could not be read,
  a larger valid cache was ignored: offline runs failed despite having the data, and online runs could
  download the day's archive again.
- **The change** (`crates/fdop-data/src/fetch.rs`). Try covering stores in area order, with path as a stable
  tie-breaker, until one can be loaded. Verify its actual spatial and temporal metadata against the request's
  slice of that UTC day. The same recovery applies to eligible partial feeds, with their priority and
  missing-feed warnings preserved. A damaged or inadequate candidate is named in progress output.
- **Tests.** `offline_cache_recovers_after_unreadable_candidates` covers complete prod, partial prod and
  staging fallback, using real synthetic stores and an unreadable smaller file. It checks the recovered
  flight, cache-hit count and diagnostics. `offline_cache_requires_readable_covering_metadata` refuses
  unreadable stores and filenames whose actual box or either time bound does not cover the request. The
  existing offline roundtrip still checks geoid adjustment and missing-day behavior; its stored fixture now
  truthfully covers the full day that the later request needs.

### Measurement goes down the list until 24 events pass, from the silence line up

- **The fault.** Only primary detections scoring 4.5 or more were measured, and only the strongest 24 of them,
  passing or not. On the osprey cam's 11-02 recording, 19 of the 24 measured places failed the quality gates while
  a 568 m pass sat at detection rank 45 (README, Known issues). On the Livermore single-flyover recordings
  (benchmark set D, pinned `7e66501`, a diagnostic, not blind), 8 of `fdop`'s 14 misses of 40 passes detected
  under 4.5 and were never measured.
- **The change** (`crates/fdop-core/src/measure.rs` `measure_ranked`, `src/pipeline.rs`, `src/cli.rs` for `fdop
  detect`). Every primary from the silence line (`thr_silence_db`, 3.5; pure noise peaks near 3) up is a
  candidate, strongest first. Each batch measures as many as passes are still missing, until `MAX_MEASURED` (24)
  pass or the list ends. The first batch is exactly what the old cap measured, and no more than 24 can pass.
  Detection is unchanged.
- **The safeguard** (`src/pipeline.rs`, `leans_on_added`). More events give chance alignments more to work
  with, and the medium margin does not count them. Build C, this front end on `9087ec4` without a safeguard,
  graded the wrong-date run `nd_o31_1102` medium, 35 km off, on a weak event (detection 2.54 after refinement)
  and one past the old top 24, and was stopped at its own null gate. Here a medium answer whose core matches
  include an event the old line would not have measured is low unless a curve match with enough decoy clocks
  judged it. Where the curve match ran, the medium rule below already requires it to stand (it does not on
  `nd_o31_1102`: −3.21, and −5.17 before the heard range was profiled), so this adds a `measurement line` gate
  only for runs without a start or with too few decoys.
- **Tests.** `measure_ranked_fills_refused_places_and_never_passes_more_than_the_cap`;
  `a_pass_under_the_old_measure_line_is_measured_and_noise_tones_and_reversed_audio_are_refused`, a synthetic
  weak pass between the two lines, a flat tone, noise and the same audio reversed in time;
  `a_medium_on_events_past_the_old_line_needs_a_curve_match_that_judged`.
- **Effect** (full `locate`, the benchmark's R2 inputs, on the development machine). The runs are `fm` and `nm`,
  compared with the parent's `r50_dev` and `r50_nulls` (`r50g_confirm` for the two runs its gate regraded). The
  nulls were read first.
  - On the 15 development rows, 5 right answers are asserted and no wrong one, as in the parent. The osprey cam's
    11-02 goes from medium to high, 240 m to 220 m off. The parent's medium rested on the curve match alone: 0 of 2
    core matches, a trace margin of 0.16. Here 2 of 4 matches are core and the trace margin is 23.16, with the
    curve match agreeing. The trace margin rose on the osprey cam's other two days (11.69 to 13.88, 24.28 to
    29.26) and is unchanged at Duke Farms (13.18). Every other right answer keeps its grade and distance.
  - On the 42 runs with no right answer, none is medium or high and none stands. Seven went from no answer to
    low, six of them on the reference recording. The curve match's margins are the parent's except on two runs,
    which moved by at most 0.86 nats, and the largest is still −0.47.
  - One wrong-date run, `nd_o31_1102`, now has 2 core matches and an 8.07-nat trace margin. It is low only
    because the curve match does not stand there (−3.21). In the parent the same was true of `nd_o31_1101`.
  - The `measurement line` gate failed on none of these runs. Each gave a start, and the curve match judged it
    with 48 decoy clocks.
  - A median of 59 detections were measured per run (27 to 60), against 24.
  - Reference replays (`r_*_gc` and four wrong-date and feeder runs). None gives a start, so the curve match does
    not run. They ran on this change's code before its rebase onto the heard-range profile, the one part they
    never reach. All three configurations stay high, against `9087ec4`'s `*_b1`:
    - state-wide, 264 m off, radius 379 m, margin 12.79 (was 263 m, 397 m, 8.12);
    - county, 270 m, 406 m, 14.78 (was 270 m, 406 m, 16.00);
    - three days, 263 m, 388 m, 8.44 (was 263 m, 388 m, 8.19).

    Each measured all 60 detections from the silence line up, and 12 passed. That gives 10 usable events where
    there were 3 (`funnel.events_used`). The core matches are still N22NY and N501EX. A King Air 350 and a
    Robinson R44 match as weaker events. The wrong dates stay low. On 09-07 the answer is 119 km off, core 1 of 3,
    margin 2.00 (was 138 km, core 2 of 2, 0.60). On 09-09 it is 104 km off, core 0 of 3, margin 0.15 (was 73 km,
    core 1 of 2, 0.35). The Ithaca feeder's two runs stay low, at 0.19 and 0.99 nats (were 0.76 and 2.17).
  - The field recordings quoted in README "Honest status" have not been re-run on this change.
- **Cost.** A full `locate` takes a median 1.18 times the parent's CPU time (quartiles 1.05 to 1.38, at most 2.13,
  48 runs).

### The curve match profiles how far each recording hears

- **The fault.** The curve match credits each pass by its chance of being heard at its slant range. The range
  heard half the time (`r50_m`) was fixed at 2 km for every recording and every type. On the reference recording, a
  diagnostic run confined to 3 km around the published site (it used the truth) found its best place 612 m from
  the site. There, three turboprops 3 to 8 km out carry 8.2, 5.5 and 4.9 nats and were credited 0.8, 0.2 and 0.7. At the osprey cam's
  winning places, passes 4 to 6 km out with 8 to 12 nats were credited the same way.
- **The change** (`crates/fdop-core/src/curvematch.rs`). `r50_m` is a list: 1, 2 and 4 km. Exact scoring takes
  the best total over the clock and the range together, at every place it scores and in every decoy window
  (`search_window` is shared). It reports the range it took as `r50_m` on each mode and decoy in
  `curvematch.json`. The longest is half of `reach_m` (8 km), so a pass the reach leaves out would be heard at
  most about one time in eight. A first version also tried 8 km. With an 8 km reach that range expects to hear
  passes the search never looks at, and in the synthetic three-flight scene it took 8 km on chance lookups at
  the two silent flights.
- **Effect** (full `locate`, the benchmark's R2 inputs, on the development machine). The runs are `r50_dev` and
  `r50_nulls`, compared with `disc_dev` and `disc_nulls` on `6914ab7`.
  - The margin over the best decoy at the osprey cam rose on all three days: 10-31 from +9.23 to +22.24, 11-01
    from +13.29 to +21.36, 11-02 from +1.14 to +5.29.
  - It is unchanged at Duke Farms, +44.81 (it keeps 2 km). It fell on the reference recording, from −3.95 to
    −4.32.
  - Every grade is unchanged. Every distance is unchanged except the osprey cam's 11-02, from 220 m to 240 m.
  - On the 42 runs with no right answer, none stands. The largest margin is −0.47 (it was −0.18): 20 rose, 18
    fell and 4 are unchanged, median change 0.00.
  - The one medium among the 42, `nd_o31_1101`, was medium before and is low under the gate below.
  - The real windows at the osprey cam took 4 km on all three days. Most of their decoy windows took 1 km (31,
    39 and 36 of 48), because at a wrong clock nothing far lines up.
- **How it was chosen.** An offline rescoring of the stored best places suggested it. That rescoring matched the
  stored evidence exactly at 2 km, and in it the osprey cam's wins rose with the range while most null winners
  fell. Those places had been picked under 2 km, so the rescoring was a screen, not the test. The test was the
  full runs above, judged by a rule written before they started:
  - on the 42, no new medium or high and no stand;
  - on the 15, no right answer lost and no wrong one asserted;
  - the margin up on at least 3 of the 5 right rows.

  A four-recording railcam battery was dropped from that rule before any of its results on this build, because
  its operators' terms prohibit recording. All of these recordings are development data; set F is the test.
- **Cost.** A full `locate` takes a median 1.06 times the CPU time it took before (quartiles 1.02 to 1.10, 48
  runs).
- **Tests.**
  - `a_recording_that_hears_far_takes_a_long_heard_range` moves the three synthetic flights 2.8 to 4.6 km out.
    The profile takes 4 km, and its margin over the decoys is 4.42, against 2.08 with 2 km fixed, at the same
    place.
  - `the_heard_ranges_stay_inside_the_reach` is new.
  - `close_silence_costs_and_far_silence_does_not` now also checks three things. The longest range only scales
    distance: it charges a silent pass twice as far out what 2 km charges. Silence 3 km out costs 0.8 nats there.
    And a 10-nat curve 4 km out is worth 1.2 nats more there than at 2 km.
  - `three_flights_locate_the_observer_and_beat_every_decoy`'s clock tolerance goes from 2 s to 3 s. That scene
    has two near-tied fits, 79 m at +0.5 s and 150 m at +2.5 s. A fixed 2 km lands on the first; a fixed 1 km
    or 4 km, and the profile, land on the second, with the decoy margin 6.03 against 6.10. Place and clock trade
    along the first flight's track at 70 m/s, so the test's 200 m place bound allows about 2.9 s.

### A medium answer needs the curve match to stand wherever it ran

- **The fault.** With the knot rule (`069c971`, `9087ec4`, `6914ab7`), the osprey cam's 10-31 recording searched
  on 11-01 with the benchmark's R2 inputs (`nd_o31_1101`, a wrong date) graded **medium** at a wrong place: two
  core matches and a 4.98-nat margin. The curve match ran on the same audio and clock with 48 decoy clocks and did
  not stand (margin −5.65). That medium fired the benchmark's falsifier 2 for those builds (bench/PROTOCOL.md,
  Addendum 8). Earlier recall changes failed the same way: build C (measure primaries from the silence line
  until 24 pass) and a flat-tone guard with a harmonic-line fallback each graded `nd_o31_1102` medium, 35 km off,
  where the curve match does not stand either (−5.17 on `6914ab7`).
- **The change** (`src/pipeline.rs`, `curve_call`). A trace answer graded medium becomes low, with a failed
  `curve match` gate giving the reason, when the curve match ran with at least `MIN_DECOYS` (40) decoy windows
  and stands nowhere, including when it found no place at all (`CurveCall::Unsupported`). High answers, the
  calls where the curve match stands (agrees, conflicts, confirms, adopts) and runs where it did not run or had
  fewer decoys are unchanged.
- **Why, on its own terms.** The medium grade's margin is an evidence-score gap with no calibrated false-alarm
  rate, and a wider or more thorough trace search finds more chance alignments. The curve match's verdict has
  one. With a wrong date or place, the real window is one more clock among at least 41 that the same search
  scores, so it beats every decoy, which it must do to stand, about once in 41 at most, whatever the trace
  search's margin did. The bound assumes the windows are interchangeable, which traffic that changes with the
  hour weakens.
- **Effect.** The rule reads only `result.json`, so applying it to logged runs is exact. On `6914ab7`'s R2 runs
  of the 15 development rows (`disc_dev`) and 33 more no-right-answer rows (`disc_nulls`), it lowers one run,
  `nd_o31_1101`, from medium to low. It keeps all five right asserted answers: the reference recording, the osprey
  cam on 10-31 and 11-01 and Duke Farms (high), and the osprey cam on 11-02 (medium, the curve match's own answer).
  The reference replays have no start, so the curve match does not run there and they keep their grades
  (`r_ny_b1`, `r_md_b1`, `r_nassau_b1`, all high). All of this is in-sample: the rule was written after seeing
  `nd_o31_1101`.
- **Cost.** A right answer that only the trace search grades medium becomes low wherever the curve match runs
  and does not stand. No development row has one, but the reference recording is right and high with a curve
  match that does not stand (−3.95), so such answers exist. On inputs with the right date, which is all the
  benchmark's R2 has, this is the rule's main effect.
- **Tests.** `curve_call_table` covers every grade with the curve match judging or not, standing or not.

### The curve match searches the whole kilometre each of its starts stands for

- **The fault.** The coarse vote keeps one start per kilometre (`nms_m`, 1,000 m: no other start is kept within
  that distance of it). Refinement then made one 5 × 5 move at each of 100, 50 and 25 m, so a start could move at
  most 350 m along each axis, although `refine_point`'s comment said it climbed. On the osprey cam's 11-02 recording with the
  benchmark's R2 inputs (start to the minute ±2 min, a 25 km circle), the real window's best place was a broad
  bump 0.61 km from the cam at 13.84 nats, and the best decoy clock beat it with 14.89 (margin −1.06; 1d's local
  run `f10` on `069c971`). A diagnostic run confined to 3 km around the cam found 15.74 nats 120 m from it, in the
  same disc, across a valley: a sharper peak from a P28A passing at 553 m slant. That run is a diagnostic only;
  it used the cam's position and is not a result.
- **The change** (`crates/fdop-core/src/curvematch.rs`, `refine_point`). Each refined start first scores every
  point of its disc on the coarsest refinement step (radius `nms_m` on 100 m: 316 points besides the start;
  `disc_offsets`, at most 20 steps). Then each scale moves the 5 × 5 grid to its best point until none beats the centre, up to enough
  moves to cross `nms_m` (`refine_moves`: 5, 10 and 20 moves). Every decoy window runs this same code through
  `search_window`, so a more thorough search lifts a decoy exactly as it lifts the real window.
- **Effect, R2 inputs, local runs on an Apple M5 Ultra** (`069c971` plus this change; 15 development rows
  `disc_dev`, 33 more no-right-answer rows `disc_nulls`; baselines `f10` and `nb1`). These are development
  recordings, so none of this is a clean test; the benchmark's run of this commit on set E is. `069c971` lacks
  `9087ec4`'s terrain fix, so osprey 11-02 and `np_o31_p2` were rerun on this commit's own code (`final`). Both
  gave the same numbers to the hundredth.
  - osprey 11-02: low, 14 km (trace search), curve match −1.06 → **medium, about 220 m from the cam**, from the
    curve match (15.95 nats, +1.14 over the best of 48 decoys, which went from 14.89 to 14.81; radius 1,000 m).
  - The other right answers keep their grade and place: the reference recording at 0.25 km, the osprey cam at
    0.09 km on 10-31 and 0.11 km on 11-01, and Duke Farms at 0.96 km, all high. The curve match still stands at
    the last three (+9.23, +13.29 and +44.81, against +9.78, +13.23 and +44.41) and still does not at the
    reference (−3.95 both). Sapsucker Woods still gives no location. Scored with the benchmark's `score.py` on
    R2's 12 development cases: 5 right and 0 wrong, against 4 and 0 for `f10`. The eagle cam (`b2_eagle`) was
    run for neither.
  - No-right-answer runs, 42 in all (the 9 wrong-date and wrong-place development rows and the 33 in
    `disc_nulls`): no grade changed and the curve match stands on none. Their margins rose on 17 and fell on 16
    (median change 0.00, largest rise +3.55). The largest is now −0.18, the osprey cam's 10-31 recording
    searched around a wrong place (`np_o31_p2`; −0.62 before). The real window and every decoy run the same
    search, so when the date is wrong the real window is one more clock and beats all 48 decoys about 1 time in
    49 whatever the search does. The one medium among the 42, osprey 10-31 searched on 11-01 (`nd_o31_1101`), comes
    from the trace search and was medium before; the curve match does not stand there (−5.65).
- **Cost.** About four to five times the curve stage. On the osprey 11-02 row, with eight threads and every
  ADS-B day cached on a shared Apple M5 Ultra, it took 217 s against 47 s for `f10`, both at load about 50 to
  70 (the 1- and 5-minute averages each run logged at its start); in the batch, at load about 190 to 210, it
  took 659 s. The disc adds 316 exact scores for each of the 4 refined starts in each of the 49 windows, against
  73 for the old climb. Runs without a start are not affected.
- **Not affected.** A run with no `--start` (or a clock known only to worse than 1800 s) skips the curve match,
  so the reference replays in AGENTS.md and README (`*_c1`, `*_b1`) cannot change and were not rerun; each logs
  "curve match skipped".
- **Test.** `refinement_climbs_from_a_start_beyond_one_move_per_scale`: on the synthetic three-flight scene, a
  start 600 m from the observer (420 m north and 430 m west, past 350 m on each axis) ends within 200 m of it with
  at least the observer's own evidence. The old refinement, one move per scale and no disc (what `nms_m` 0
  gives), is checked in the same test to stop more than 200 m away with less. The disc's points are checked
  against Gauss's lattice counts (316 for 10 steps, 1,256 for the 20-step cap, 348 for 10.5 steps, besides the
  centre).

### Spike pixels in the terrain tiles no longer put an observer under the sea; the air column extends past its grid

- **The fault.** The terrain elevation is only ever the observer's ground. The cached z13 Terrarium tiles near the
  development sites hold single pixels of −796 to −1,026 m beside pixels of 0 to 3 m (z12 has one of −1,972 m), and
  `fdop`'s bilinear sample reproduced them. Candidate 5 in the pinned benchmark build's osprey run on 10-31
  stood at −599 m, and candidates in two osprey runs on 11-01 at −654 m and −722 m. The 8 × 8 median around each spike is
  0–2 m, and z10 gives about 1 m at the same points. Traced by cc_1 (research session e9).
- **The second fault, which the first exposed.** `Column::cum` clamped its integrals to the column's −500 m to 15 km
  grid while `mean` divided by the full height, so any path reaching outside the grid inflated the sound speed:
  those candidates got 375–432 m/s against about 340. cc_1's fix extends the integral past the grid at the edge
  cell's rate, which is exact because the column is constant beyond its levels; its test fails without the fix
  (376.93 against 340.28 m/s) and passes with it. Landed unchanged.
- **The rule.** A tile pixel below −430 m, lower than the lowest dry land on Earth (the Dead Sea shore), is left out
  of the bilinear blend and the other corners are renormalised. A cell with no corner left is open water and counts
  as sea level, 0 m. Every other pixel is sampled exactly as before, so a field down to −430 m (Death Valley is
  −86 m) is unchanged. Seabed between −430 m and 0 m is still read as ground: a candidate over shallow water stands
  on the seabed, which this does not fix.
- **Tests.** `a_spike_pixel_below_any_ground_is_left_out_of_the_blend` (the −895.4 / 1.0 cell from the cache),
  `a_cell_with_no_ground_is_open_water_at_sea_level`, `real_low_ground_and_values_just_above_the_floor_are_kept`,
  `a_point_on_an_excluded_corner_takes_the_kept_corners_mean`, and cc_1's
  `a_path_reaching_past_the_grid_keeps_the_column_mean`.
- **What it did.**
  - **Development rows.** Full `locate` on the 15 rows with R2 inputs, on a local Apple M5 Ultra with 256 GiB
    (`fb1` against `f10`). Every answer, grade and margin is bit-identical. It removed the three stored
    candidates below −430 m, two on the osprey cam's 10-31 recording and one on 11-01.
  - **33 more runs with no right answer** (`nb1`). One graded medium. The knot rule caused it, not this change
    (README Known issues).
  - **Benchmark machine.** The county reference search is bit-identical to `r_nassau_c1` (`r_nassau_b1`). The
    state-wide, three-day and wrong-date replays were still running when this was committed.

### ADS-B points without GNSS height no longer bend a track between GNSS points

- **The fault.** A merged ADS-B leg mixes points that carry a GNSS height with points that do not. The second kind
  sits a median 89 m from the line through the GNSS points around it (p90 417 m: 21,022 points on the 364 mixed legs
  of 2026-11-01's search box over about four hours). The Hermite track model passes through every point, so each one bends the track,
  and the bend becomes Doppler that no aircraft made. On one pass in the osprey cam's 11-01 recording, the
  predicted tone differed from a smoothed track's by 8.99 Hz rms and 92.55 Hz at worst at a 166 Hz tone, against a
  measurement sigma of 0.36 Hz. Most points without GNSS height are probably multilateration positions. The archive
  keeps a leg's feed (`source`) and drops it per point. On 2026-11-01's search box, the points with a corrected barometric
  height and no flags number 687 on legs that came only from `mlatonly`, 19,598 on legs merged from `prod` and
  `mlatonly`, and 84 on legs from `prod` alone. So
  the origin is near certain for the leg and inferred for the point.
- **The rule.** `drop_bracketed_non_gnss` drops a point without GNSS height when GNSS-height points on both sides lie
  within `BuildParams.gnss_bridge_s` (60 s) of each other. A point outside such a bracket is kept, and so is a leg
  with no such points. The 60 s span comes from a synthetic test with offsets drawn as measured: on a sustained
  standard-rate (3°/s) turn, bridging costs less than the noise it removes up to 60 s and more by 90 s. `the_bridge_stops_where_a_turn_costs_more_than_the_noise`,
  `noisy_points_without_gnss_height_do_not_bend_a_straight_pass`, `a_real_turn_stays_intact_when_its_points_are_dropped`,
  `points_the_bridge_does_not_cover_are_kept` and `a_leg_of_gnss_height_points_is_untouched` are its tests. The
  rule and its tests are cc_1's, landed unchanged.
- **What it did, with the trace search alone.** These runs used the benchmark's R2 inputs: the start to the minute
  ±2 min, and a 25 km region centred 10 km from the truth (`bench/PROTOCOL.md`). They ran on `cb95fbb` on an Apple
  M4 with 32 GiB, with the rule off and then on (cc_1's `cb_off`, `cb_on`). Each cell is grade and distance.

  | Recording | Rule off | Rule on |
  |---|---|---|
  | Reference | high, 0.25 km | high, 0.25 km |
  | Osprey cam 10-31 | low, 13.91 km | **high, 0.09 km** |
  | Osprey cam 11-01 | high, 0.21 km | high, 0.11 km |
  | Osprey cam 11-02 | low, 14.22 km | low, 14.18 km |
  | Duke Farms | low, 1.07 km | **high, 0.96 km** |
  | Sapsucker Woods feeder | no location | no location |

  The nine runs at wrong dates or wrong places stayed low or gave no location with the rule on. The two thinnest
  are both held low by the core gate alone. The Duke Farms recording searched 90 km from its site is low at a margin
  of 3.43 refined against refined, with 1 core match; the flight nearest to core (e8) is 0.59 trace nats short of
  the 2.0 line. The reference recording on 09-07 is low at 2.62 with 1 core match.
- **Reference and feeder replays** (`*_c1`), with bf's flags and environment, on a release build of `703d232` with
  this change. They ran one after another on the benchmark machine, an Apple M4 with 32 GiB, with other jobs (the
  Duke row below among them) sharing it.
  None gives a start, so the curve match is skipped in every one, and these are the knot rule's effect alone. The
  build had the curve match before its review fixes, which change nothing on these runs. Each cell is grade,
  distance from the published point (the feeders' from their town's centre), radius and margin, as in the `cb95fbb`
  entry:

  | Build (runs) | County | State-wide | Three-day | 09-07, wrong | 09-09, wrong | Feeder, wrong |
  |---|---|---|---|---|---|---|
  | `a827820` + `cb95fbb`'s change (`*_r5`) | high, 270 m, r406, 17.85 | high, 264 m, r385, 8.64 | high, 263 m, r388, 7.21 | low, 138 km, 2.95 | low, 73 km, 1.07 | low, 338 km, 1.81 |
  | `703d232` + this change (`*_c1`) | high, 270 m, r406, 16.00 | high, 263 m, r397, 8.10 | high, 263 m, r388, 8.19 | low, 138 km, 0.61 | low, 73 km, 0.35 | low, 338 km, 0.75 |

  The county and 09-07 margins compare fine cells, because refinement was refused for one side; the others are
  refined. Every answer is at the same place as before. The three wrong rows' margins fell, by 2.34 (09-07), 0.72
  (09-09) and 1.06 (feeder). The right ones moved both ways: county down 1.85, state-wide down 0.54, three-day up
  0.98. The 09-07 run still has both core matches and is low on its margin alone. All of this is on the recording
  every build was developed on.

  | Recording | Run | Error | Radius | Grade | Margin | Failed gates | On `cb95fbb` (`*_r5`) |
  |---|---|---|---|---|---|---|---|
  | wrong date, bird-feeder cam | `n_feeder_on_1101_c1` | 254 km | 300 m nominal | low | 2.15 | core, margin, radius | 326 km, low, 2.07 |
  | wrong date, eagle cam (Duke Farms) | `n_duke_on_1102_c2` | 63 km | 300 m nominal | low | 1.36 | core, margin, radius | 64 km, low, 4.79 |

  The feeder's error is from its town's centre and Duke Farms' from the cam's site. The Duke run used a second
  build of the same code (before the review fixes, curve match skipped). On `cb95fbb` it cleared the medium line at
  4.79 and was low only on its 1 core match of 4. With the knot rule it has no core match of 5 and 1.36 nats.

### A curve match reads the spectrogram along every logged flight, ranked against 48 decoy clocks

- **Why.** The trace search can only use a pass whose ridge it measured. A ridge too faint to trace, or one crossed
  by another, adds nothing, and the reference recording's answer rests on 3 events (`funnel.events_used`). `dopplerprint` (MIT,
  © 2026 Henry Alexander) asks the other way round: if the recording was made here at this clock, is there energy
  along each logged flight's exact curve? `crates/fdop-core/src/curvematch.rs` reimplements that question and
  attributes it. Three things differ. A bank of (speed, distance) paths scores every arrival time and tone in one
  sweep per path. Each path's own scores across the recording give the null for that path. And the whole search
  runs again at 48 decoy clock windows, so an answer is ranked against 48 clocks that cannot be right, not two.
- **How it grades.** It stands when it beats every decoy (margin above 0 over at least 40 of them) and every place
  within 3 nats of its answer lies within 5 km. That line was set from runs with no right answer before reading the
  rows with one. On 42 such runs (six recordings at wrong dates and at places 90 km or more from the truth; curve
  match only, `v4k`) none was above 0, and the largest margin was −0.8. On this code's defaults, the largest of the
  same 42 is −0.6 (`v10t`). The runs share six recordings, so they are not 42 independent trials. A verdict
  that stands can raise a low trace answer to medium, at the trace answer if that lies inside its radius and
  otherwise at its own place. It can lower a high or medium answer to low when it stands more than 3 km away. It
  never grades high. It runs only when the start is known to 1800 s or better and the region has at most 200,000
  cells. A state-wide search with no `--start` uses the trace search alone. `--no-curve-match` turns it off, and
  `curvematch.json` records it.
- **The decoys get the real window's search.** In the first versions a decoy window got only the vote, while the
  real window was also rescored and refined. That made margins look better than they were. It was found by
  reading the code, before any grade line was set. Every window now goes through one `search_window`, and
  `a_decoy_window_gets_the_search_the_real_window_gets` is the test.
- **A fresh review before landing found eight faults, all fixed** (another model, reading the code without the
  author's conclusions). Lookup e-values could overflow to infinity on a bright curve over quiet audio, and two
  infinite places then tied without widening the radius; they are now kept in logs, and evidence that is not finite
  never stands. A pass worth under 1 nat claimed no pixels, so faint copies of one sound could each be credited;
  every credited pass now claims. The coarse stage took one sound speed at the prior's time for every window, which
  favoured the real window slightly (about 0.03 s of arrival per 1 °C); each pass now takes the speed at its own
  time. A place exactly 3 nats down was not counted as tied. A confirmed trace answer kept the curve match's radius
  without adding the distance between the two centres. Failing to write `curvematch.json` failed the run. The null
  tests used 10 decoys, too few for any verdict to stand, and checked a margin under 3 rather than the verdict; they
  now run 80 decoys over a repeated sky and assert refusal. The tone prior's mean was 1 under its smoothed
  distribution rather than the counted rows; it is now scaled to the counted rows. Each fix has a test: `huge_lookups_stay_finite`,
  `a_pass_gets_the_same_sound_speed_whichever_window_is_the_prior`, the new stanzas of
  `a_verdict_needs_margin_decoys_and_one_place`, `a_confirmed_answer_keeps_every_tied_curve_place_inside_its_radius`
  and the rewritten null tests. Every row below ran after them.
- **A tone prior, and a first version that failed.** A typed propeller aircraft's tone is weighed by whether its
  blades × rpm can make it (`TONE_TABLE`, typical figures from general knowledge, not checked against type
  certificates; helicopters left out). The first version divided by a flat spread over tones. On real audio it
  added evidence to wrong-date runs (one place's evidence rose from −1.8 to 38.3 nats), because rumble puts chance
  peaks on the propeller bands, and the osprey cam's 11-01 answer moved from 0.20 km to 20.32 km (`v6t`). It was not adopted.
  The version that landed divides by where this recording's best tones fall at chance, scaled so its mean over those rows is 1
  (`the_tone_prior_has_mean_one_under_chance_and_favours_its_bands`,
  `a_tone_prior_on_a_rumbling_recording_lifts_no_place_over_the_decoys`). That centres it; the decoy windows,
  weighted the same way, are what the answer is judged against. On the knot rule's base with the prior off and
  on, the largest of the 42 null margins went from −0.8 to −0.7. The osprey cam's 11-02 recording went from −0.1 to
  +1.6, so it stood, until the review fixes; 11-01 went from +16.9 to +13.2, 10-31 stayed at +9.8 and Duke Farms went from +44.1 to
  +44.8 (`v8n`, `v8t`). **The default was turned on after those rows with a right answer were read**, and two
  table entries were corrected after them (the Meridian's blades, the King Air class's top rpm). The grade line
  did not move. Its synthetic test shows only the direction: 0.79 nats over three flights.
- **What it did on the development rows: it changed no grade.** These are full `locate` runs with R2 inputs on this
  code, run locally on an Apple M5 Ultra with 256 GiB (`f10`). The fifteen rows gave four right answers, all high,
  and no wrong one: the reference recording at 0.25 km, the osprey cam at 0.09 km on 10-31 and 0.11 km on 11-01, and
  Duke Farms at 0.96 km. The curve match stood and agreed within 3 km on three of them; on the reference
  recording it did not stand. On the osprey cam's 11-02 recording it stood at 0.61 km before the review fixes
  (`f9`, margin +1.62), and the run graded medium from it. After them the same place scores 13.84 nats against
  13.69, but the best decoy rose from 12.07 to 14.89, so the margin is −1.06 and the trace search's low answer
  (14.18 km) stands. Across the 48 decoys of that run the median rose 1.03 nats, most for windows over an hour from
  the prior. That is what giving each window its own sound speed predicts, but the fixes were not run one at a time.
  On every other row the margin moved by under 0.7 nats. The Sapsucker Woods feeder gave no location: its three
  passes in reach all sit at track ends on the band floor. The five wrong-date and four wrong-place runs were low or
  gave no location, and the curve match stood on none of them. The pinned benchmark build `7e66501` gave one right
  answer on these inputs. All of these recordings were used in development, so the benchmark's labelled rerun and
  its sealed set E are the tests. The curve match took 4–80 s per run on that machine, up to about half the run.
- **Interface.** `result.json` gains `extra.curve_match`. It is null when the curve match did not run. Otherwise it
  holds the call (`Silent`, `Agrees`, `Conflicts`, `Confirms` or `Adopts`), the verdict, and a line naming the passes
  that gave its best place at least 1 nat. `result.json` also gains `timings.curve_match_s`. When the curve match
  stands, `answer.gates` gains a sixth gate, `curve match`, which fails only on a conflict. The run directory gains
  `curvematch.json`, and `locate` gains `--no-curve-match`.

### The margin compares a leader and its rival at the same polish; refinement survives a bound it sits just past

- **Refinement no longer refuses a match just past a search bound.** On `630bba5` all three reference searches lost
  their refined radius and graded medium at a nominal 300 m (`r_nassau_t630`, `r_ny_t630`, `r_md_t630`). `refine_on`
  profiles the fit with gates off, so its minimum can land past a bound a nearby grid cell passed, and
  `refresh_refined_candidate` then required every match inside its bounds with no slack. In the county search the
  C208's refined distance was 8443 m against a bound of 8379 m, 0.76 % over, inside a 399 m contour. Locating matches
  now get `LOCATING_GATE_SLACK` (5 %), the value hypotheses already used; optional confirmers keep none, as in
  `best_confirmer`. `refinement_survives_a_gate_bound_just_inside_its_minimum` and the last stanza of
  `refined_reporting_recomputes_physics_evidence_and_veto_at_one_fixed_clock` fail without it.
- **The margin credited the leader alone with refinement's gain.** Since `630bba5` the leader is rescored at its
  refined point while its rival stayed at its fine cell. Measured on `630bba5` with the slack above, the gain was 0.23,
  0.80 and 0.90 nats on the county, state-wide and three-day searches and 0.15 and 0.25 on the wrong dates; on the
  Ithaca feeder it was 0.95, on `b8c0819`. On this code it is 1.21 on the county search and 0.94 on the feeder, the two
  runs whose margin keeps the fine score (`top_score` minus `margin_top_score` in `r_nassau_r5`, `f_feederwatch_r5`).
  **The slack fix alone would have added a wrong medium:** it grades the
  feeder's wrong answer medium at 3.10 (`f_feederwatch_b8`). Without the slack that refinement is refused, by one speed
  of 37.0 m/s against a bound of 36.8, and the fine cells' margin is 35.12 − 32.97 = 2.15, which is low. That is
  arithmetic from an instrumented run (`f_feederwatch_diag`); exact `b8c0819` was not replayed on the feeder.
- **Now both sides are refined, or neither counts.** The best different explanation is refined as well. A rival that
  overtakes becomes the answer with its own radius, one that falls yields to the next, and no candidate is attempted
  twice. If either side cannot be refined, the margin compares both at their fine-grid cells. Refining the rival was
  not enough by itself: on the feeder its refinement was refused, and the margin stayed 3.10 until that case compared
  fine cells (`f_feederwatch_ri`, then `f_feederwatch_r3`). No threshold or constant changes.
  `margin_compares_the_leader_and_its_rival_at_the_same_polish` is the metamorphic test. Two mutants of the search code
  ran against the same tests on `42677a4`: crediting the leader alone fails it and
  `refinement_reranks_promoted_leaders_without_mixing_candidate_state` (88 passed, 2 failed), and taking the margin from
  the reported scores fails it at the refined leader's refused rival, `margin_nats` 2.5 for a gain of 0.5 (89 passed, 1
  failed).
- **`result.json`:** `margin` gains `margin_top_score`, `margin_rival_score` and `margin_basis` (`refined` or
  `fine_grid`). `margin_nats` and `ratio_distinct` follow that pair; `top_score` and `next_distinct_score` stay the
  reported scores. The margin gate's text prints the compared pair at two decimals, because 2.95 printed as "3.0 nats"
  on a gate that failed, and names the fine-grid case. The refused-refinement warning now reads "that candidate keeps
  its fine-grid position and evidence", because it can be about a rival.
- **The clock at the reported point has a test.** `630bba5` regenerates the winner at its refined point, which removes
  an outlier: on the code before the wind change, the county search reported a start of +4.66 s from its fine cell while
  the fit at the refined point gave −0.75 s. Reverting `refine_on`'s `t_start_utc` to the grid centre's clock still
  passed all 81 runnable core tests on `630bba5`, so `refinement_fits_the_clock_at_the_point_it_reports` now starts
  seconds off the true clock and fails that mutant at +2.38 s. The reference starts are now −0.40, −0.26 and −0.25 s
  against 20:17:29.1 UTC, itself known to ±1 s. This removes an outlier and does not make starts exact.
- **What `e13c7fc`'s gap-aware `n_eff` also moves.** It feeds the profile threshold, so it widens or narrows the distance
  and speed gates, and it feeds `quality.score`, so events reorder and IDs renumber: match them by `t_rec`. In the
  three-day search the C208's hypotheses now overflow what the budget has left (64,412,380 against 57,266,230,
  `r_md_r5`), so that event only confirms, with a warning.
- **Reference case and wrong dates.** Every row is a replay, on one recording, and the runs ran with other jobs on the
  machine. Each cell is grade, distance from the published point (the feeder's from its town's centre), radius and margin.

  | Build (runs) | County | State-wide | Three-day | 09-07, wrong | 09-09, wrong | Feeder, wrong |
  |---|---|---|---|---|---|---|
  | `7e5cf3e` (`*_s7*`) | high, 306 m, r316, 12.77 | medium, 271 m, r304, 5.01 | low, 271 m, r304, 2.92 | low, 138 km, 2.37 | low, 73 km, 5.49 | low, 338 km, 2.89 |
  | `630bba5` (`*_t630`) | medium, 130 m, r300 nominal, 15.68 | medium, 383 m, r300 nominal, 8.25 | medium, 62 m, r300 nominal, 7.63 | low, 138 km, 2.51 | low, 73 km, 6.67 | not run |
  | `b8c0819` + slack (`*_b8`) | high, 270 m, r407, 19.26 | high, 264 m, r385, 10.03 | high, 264 m, r387, 8.21 | low, 138 km, 2.23 | low, 126 km, 0.90 | **medium**, 338 km, 3.10 |
  | `42677a4` + this change (`*_r3`) | high, 270 m, r407, 19.29 | high, 264 m, r385, 9.43 | high, 264 m, r387, 7.99 | low, 138 km, 2.18 | low, 126 km, 0.87 | low, 338 km, 2.15 |
  | `0693e30` + this change (`*_r4`) | high, 270 m, r406, 17.87 | high, 264 m, r385, 8.63 | high, 263 m, r388, 7.23 | low, 138 km, 2.95 | low, 73 km, 1.04 | low, 338 km, 1.81 |
  | `a827820` + this change (`*_r5`) | high, 270 m, r406, 17.85 | high, 264 m, r385, 8.64 | high, 263 m, r388, 7.21 | low, 138 km, 2.95 | low, 73 km, 1.07 | low, 338 km, 1.81 |
  | `a827820` as it stood, before this change (`*_a82`) | medium, 130 m, r300 nominal, 17.85 | medium, 383 m, r300 nominal, 8.64 | medium, 73 m, r300 nominal, 7.20 | **medium**, 138 km, 3.01 | low, 73 km, 1.11 | low, 338 km, r300 nominal, 1.81 |

  Refused refinements, by run on `*_r5`: the county's rival and the feeder's rival, neither within a nat of a grade
  line; the other four compare refined scores. No run recorded a cut. Selftest on the same binary: 2.4 m, radius 75 m,
  clock +0.02 s. Refinement's distance from the published point is not a score: the fine cells kept when it was refused
  (`*_t630`, `*_a82`) were nearer on the county and three-day searches, inside that nominal 300 m, and further on the
  state-wide one, outside it at 383 m. The refined answers lie inside their own radii, and one reference point cannot say
  which estimate is better. Radii grew from 304–316 m to 385–406 m.
- **`0693e30`'s first replay: it narrowed the gap between right and wrong on this recording.** Compare the `*_r3` and
  `*_r4` rows, where only upstream differs. The commit holds the robust tone candidate and cubic interpolation, not
  separated here. The candidate replaces a fit only when its capped residual is lower, so it can only lower a match's chi,
  chance matches included. On 09-07 the leader rose from 28.30 to 32.19 and its rival from 26.11 to 29.24, so that wrong
  date's margin rose from 2.18 to 2.95, **0.05 under the medium line**, with both core matches. Right-date margins fell:
  state-wide 9.43 to 8.63 and three-day 7.99 to 7.23, both refined against refined. The county fell from 19.29 to 17.87,
  but its rival changed (34.6 km to 20.1 km) and that rival's refinement is refused, so that pair is not like with like.
  The feeder's fell from 2.15 to 1.81, at fine cells both times. The 09-09 answer moved from 126 km back to 73 km, with
  one core match of two instead of none. This is one recording and a few wrong answers, and a near miss is not a
  regression, but the trend is the wrong way for a margin that has to separate them. **On `a827820` as it stood, 09-07
  is a wrong-date medium:** 138.14 km off, core 2 of 2, margin 3.008 (`n_ref_on_0907_a82`), the refined leader's 32.19
  against the rival's fine 29.18. The same rival refined scores 29.24, so this change grades it low at 2.95. That
  removes the regression by 0.05 nats and does not reopen the gap. Its three reference searches and the feeder lose
  refinement there, so they report a nominal 300 m; the reference margins match this change's within 0.01 nats, and
  the radius gate alone separates its medium from the high here.
- **`a827820`'s dedicated profile bounds barely moved these rows.** Compare `*_r4` and `*_r5`: margins moved by 0.03 nats
  or less. Hypothesis counts per event match on all six rows, compared to 0.1 M, and no new budget
  warning appears, so the wider `t_tol` it can pass to `SearchEvent` did not visibly grow the search here. One refusal went
  away: the 09-09 rival refines on `*_r5`, so that margin is refined against refined (1.04 at fine cells, 1.07 now).
  `measure_s` rose on five of six rows and fell on the three-day, under different load, so that timing says nothing.
- **Field recordings.**

  Town level or coarser, and only the rows finished when this was written; the rest follow in a later commit. A wrong answer at low
  is a grading pass and a locating fail. The moves come from every change since `7e5cf3e`, not this one alone.

  | Recording | Run | Error | Radius | Grade | Margin | Failed gates | On `7e5cf3e` |
  |---|---|---|---|---|---|---|---|
  | wrong date, bird-feeder cam | `n_feeder_on_1101_r5` | 326 km | 1,002 m | low | 2.07 | core, margin, radius | 56 km, low, 1.31 |
  | railcam, Rochelle, IL | `f_rochelle_r5` | 371 km | 885 m | low | 1.59 | core, margin | 36 km, low, 0.49 |
  | railcam, Tucson, AZ | `f_tucson_r5` | no location | | | | | no location |
  | railcam, Plant City, FL | `f_plantcity_r5` | no location | | | | | no location |
  | railcam, Fullerton, CA | `f_fullerton_r5` | no location | | | | | no location |
  | eagle-nest cam, Lee County, FL, state search | `s_swfl_fl_r5` | about 17 km from the county's centre | 487 m | low | 0.07 | core, margin | 135 km from the site, low, 0.20 |
  | same recording, county search | `s_swfl_lee_r5` | about 17 km from the county's centre | 467 m | low | 1.78, fine cells | core, margin | about 4 km from the site, low, no rival |
  | eagle cam, Hillsborough, NJ, county search | `f_duke_county_r5` | about 6.5 km from the township's centre | 300 m, nominal | low | 26.83, fine cells | core, unheard, radius | not replayed |
  | wrong date, same eagle cam | `n_duke_on_1102_r5` | about 70 km from the township's centre | 158 m | low | 4.79 | core, margin | 106 km, low, 2.07 |
  | osprey cam, Oyster Bay, NY, 11-02 | `f_osprey_1102b_r5` | 365 km | 244 m | low | 0.16 | margin | 365 km, low, 0.47 |

  Only the core gate keeps `n_duke_on_1102_r5` from a wrong-date medium: its margin, 4.79 refined against refined,
  clears 3, and 1 of its 4 matches is core. The nearest other match, e11, passes on chi (1.86) and on its own clock
  (−4.0 s, exactly the 4 s limit) but its trace is only 0.7 nats better than chance, against 2.

- **Checks.** `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -j 2 -- -D warnings`
  exit 0; `cargo test --workspace --locked -j 2` 179 passed, 0 failed, 2 ignored; `cargo run --release --locked -j 2 -- selftest`
  PASS: 2.4 m error, 75 m radius, +0.02 s clock error, 4 events, both intended aircraft. They ran on a probe commit with this code and `a827820`'s docs, from clean snapshots on remote workers. `ubs` on
  `search.rs` and `pipeline.rs`: 0 critical, 726 warnings and 355 info items across the two files, not triaged here. Not run on
  this code: the full decoy bank, and any field row not in the table above. The replays ran on a build that differs only in the
  margin gate's printed decimals.

### Profile tone and received CPA directly instead of borrowing speed/range slices

- The fit previously reported tone and received-CPA extrema encountered while profiling speed and distance.
  Those nuisance paths cover only two slices of the accepted parameter region and can exclude valid timing
  solutions before they reach the shared-clock search. Both coordinates now have dedicated lower/upper
  profile searches under the existing F cutoff and model bounds. Previously accepted extrema are retained.
- The received-time profile fixes `t0r`, refits speed and distance, and solves emitted tone analytically.
  Centered times make it independent of the recording's timestamp origin. The original emission-time box
  becomes a distance constraint through `t0e = t0r - d/c`; boundary cases keep that constraint too. Four
  extra profile sides run only in final `PreparedFit::complete`, after iterative ridge fitting has finished.
  Point fitting, generous floors, dependencies and output fields are unchanged. A profile that reaches
  the model box uses the existing `unbounded-within-search` warning form for `f0` or `t0r`.
- `reported_tone_and_heard_time_ranges_profile_their_own_coordinates` independently refits nuisance
  parameters inside and beyond each interval. On its 80 Hz / 60 m/s / 8 km fixture, the timing interval
  changes from 1022.542478–1024.586037 s to 1018.326404–1028.824827 s. Two accepted clock witnesses at
  the best time ±4 s (costs 3.590266 / 3.529333, threshold 3.785475) no longer fall outside the generous
  timing gate. The tone interval changes from 79.886360–80.068367 Hz to 79.499727–80.460123 Hz.
  Independently optimized points 2% beyond every corrected endpoint exceed the unchanged threshold.
- `heard_time_profile_preserves_emission_bounds_and_timestamp_translation` checks the original parameter
  box, including extreme allowed received times, and shifts of ±10,000.25 s. The one-sided profile test
  retains independently accepted tone/time witnesses on both sides of CPA. These are conditional synthetic
  calibration checks; real-recording/wrong-date replays and empirical confidence coverage remain pending.
- Final integrated validation passes all 97 core and 13 shared-type tests (110 total, none failed or ignored),
  including FFmpeg/FFprobe integration and the added checks that accepted tone/time nuisance solutions remain
  inside the reported speed/distance ranges. Core/shared-type all-target Clippy passes with warnings denied;
  workspace formatting and diff checks pass. The unchanged 1,300 s synthetic selftest, linked to fresh core
  libraries through an external entry point, again gives 2.365 m error, 75 m radius, +0.0249 s clock error,
  four events and both intended aircraft. Its position and clock results match the preceding `b8c0819` run.
  Full-workspace/release CLI validation remains incomplete after the previously observed `asupersync 0.6.2`
  build memory failures; the entry-point selftest does not exercise ledger/report integration.

### Robust emitted-tone fitting and accurate fractional Doppler predictions

- Search trace scoring adds a median-frequency-ratio tone candidate, followed by the existing trimming
  and bounded tone refit. The original single-tone and tone-change proposals remain available; the new
  candidate replaces the result only when its existing capped residual score is strictly lower. It reuses
  the trace scratch buffer. No residual cap, tone bound, coverage penalty or evidence threshold changes.
  `robust_tone_recovers_doppler_curve_despite_masked_contaminants` reproduces the old fit's chi 7.596113
  and 0.372711 Hz tone error with 15% stray tone points; the new fit recovers the known tone and chi 3.75,
  passing the unchanged core-fit limit of 4. Raw RMS still reports contamination. The paired negative
  controls cover wrong curves, out-of-bounds tones and incomplete coverage.
- `RatioGrid` interpolates finite monotone stretches with a four-point cubic, constrained to the two
  bracketing values, with the existing linear fallback at boundaries, reversals and gaps. Invalid or huge
  query times return an unavailable prediction rather than overflowing an index. The grid density and
  number of physical emission-time solves do not increase.
- `ratio_grid_interpolation_resolves_close_passes_between_samples` checks an independent analytic
  retarded-time/radial-velocity oracle across six physical passes, three grid phases, two timestamp
  origins and both grid spacings. Full-grid maximum error falls from 3.352338 to 0.228055 Hz; quick-grid
  maximum error falls from 20.252859 to 6.355502 Hz. `ratio_grid_interpolation_preserves_support_and_local_bounds`
  checks cubic exactness, gaps, boundaries, plateaus and reversal bounds.
- `close_pass_refinement_is_stable_across_prediction_grid_phases` exercises actual spatial and shared-clock
  refinement with 200 m and 228 m slant-distance passes. All three phases recover the synthetic observer
  within 0.212 m, retaining the 75 m radius floor and strict 0.5 m position / 0.01 s clock test limits.
  The old linear interpolation also gives 0.211475 m maximum error on this fixture: it checks integration
  stability, not a measured position improvement. The fractional-query test establishes the frequency gain.
  These are conditional numerical tests, not empirical coverage or field accuracy; real-recording and
  wrong-date replays remain pending.
- All 43 search tests pass with the pinned nightly, including unchanged exact trace-buffer and tone-change
  regressions, candidate/refinement coherence, wrong-curve controls, and still-air/wind localization.
  Workspace formatting and `git diff --check` pass.

### `search.json` no longer grows with the search; missing winds aloft fall back

- **`search.json` keeps the best 10,000 candidates, with a new field `candidates_total`.** A complete comparison had
  made it 521 MB on the busy osprey run and 290 MB on the osprey cam's 10-31 recording, built in memory and written
  before `result.json`, so a run short of memory or disk could fail at the very end. The answer sits at the front.
  `margin` keeps the rival's score, distance and flights wherever it ranks, but a rival past the cap loses its place
  and clock from this file. `result.json` does not change.
  `search_json_keeps_the_best_candidates_and_counts_the_rest` fails without this.
- **A forecast with no winds aloft is refused instead of copied from the surface.** A pressure-level response with
  no upper winds at some hour copied the 10 m wind to every height, and a radiosonde with no winds read as calm air.
  Both still reported `winds_aloft: true`, which keeps the speed gates narrow. Such a response now fails with
  `open-meteo: no winds aloft`, which falls back to radiosondes with the usual warning, and a sounding with no wind
  above its lowest level is skipped. This covers only the all-missing case: wind at one upper level is still spread to
  the others, and a missing 10 m wind still reads calm. One such hour at one grid point refuses the whole grid, and the
  refused response stays cached, so it replays until its file under `<cache>/weather/` is removed. In the cached
  weather of the recordings here, 0 of 40 pressure-level responses (235 locations) are refused and at most 1 of 106
  soundings is skipped. `pressure_levels_without_winds_aloft_are_refused` and `a_sounding_without_wind_is_not_calm_air`
  fail without this.
- **The radiosonde source now reads `N of M soundings usable`.** A sounding that could not be fetched, or was too short
  or too low, was dropped silently, and the source counted only those kept. This changes the atmosphere's description
  in `result.json` on any radiosonde run. `radiosonde_source_counts_the_soundings_it_could_not_use` fails without this.
- **The ridge check's refusal now says what it measures:** `trace follows only N % of the central frequency drop`,
  in `quality` and in `reasons`. The check is unchanged. It compares against the central 80 % of the fitted drop,
  so the 15 % line is 12 % of the whole drop, and a tone that keeps falling can read above 1.
- **Correction to the message of `4b88d7c`.** It says the 2 Hz step limit comes from the guided trace because "its
  band floors at 1 Hz, so a clean fit cannot step further than that". A floor is not a ceiling: the band reaches
  4.5 Hz at a passing RMS, a steep frame allows the larger of that and 0.25 s of chirp, and a wider band can step
  further, which makes a real ridge read low. Removing the limit
  changed none of the synthetic passes, and the comment now says this.
- **Replays on this code.** On `630bba5` with these changes, the county and state-wide reference searches match exact
  `630bba5` on answer, radius, margin, rival, funnel, gates, warnings and every candidate's score, and `fdop selftest`
  gives the same 7.1 m. The three-day run and the wrong dates were not replayed. The weather change does feed the
  search, and what stands in for those replays is the scan above: no cached pressure-level response is refused, so
  these recordings' forecast winds do not change. At most 1 of 106 cached soundings is skipped, which matters only
  on a radiosonde fallback.
  `b8c0819`, which this lands on, has no real-recording replay of its own yet.

- **Corrections to `42677a4`, all in text or comments except the radiosonde source above.**
  - `max_roc` is the rate at the CPA as heard, `t0r`. Its comment said the steepest fall comes just after that, and the
    README called it the steepest slope. The steepest fall comes a full `d / c` earlier, at `t0e`, faster by
    `(1 - M^2)^(-3/2)`. `max_roc_is_the_rate_at_the_heard_cpa_and_the_steepest_comes_earlier` checks this numerically.
  - The README said a rough `--start` would rule out the wrong field answers, "so give one". That advice could exclude
    the true clock: `--start` means the exact start, the default `--clock-tol` is 180 s, and nothing widens past it.
  - "Twice, one of them graded low" overstated the recordings not developed on. One right answer is at the reference
    site, and both recordings informed the ridge check's line.
  - The Lee County "about 4 km" was stated as chance without a test. Now it has one, and reads "probably". With the
    events of `s_swfl_lee_s7a` and archived passes within 8 km of the site, the stream's clock lines up one usable event
    with a flight, in gates (dt 0.2 s). The two answers' clocks (+53 to +56 min) and eight control offsets from −90 to
    +120 min line up none. That is one event, and why the state and county answers' clocks agree within about 2 minutes
    is unexplained.

### Frequency calibration through the full Doppler curve

- Ordinary-window ridge integration now follows the complete model curve, as the steep branch already
  did. A local tangent had biased an averaged peak even with the correct physical guide. The analytic
  ridge test failed at 0.172154 Hz in its first case on the old path; the final maximum across six
  cases is 0.004141 Hz, below the unchanged 0.01 Hz bound. The guide is deliberately offset by 0.37 Hz
  so copying the guide cannot pass the test.
- The ordinary noise exclusion accounts for the Hann main-lobe half-width (`2 / win`) and half of
  the within-window chirp smear. Its reference extends beyond that signal support. This keeps a real
  ridge from entering its own noise estimate when the iterative frequency tolerance shrinks. The
  frequency tolerance and SNR/z thresholds remain unchanged; the reference bins change deliberately.
- Row normalization can tilt the local log-spectrum and bias sub-bin frequency interpolation.
  Measurement now retains transient per-row offsets, uses the normalized profile for every peak
  qualification/clearance check, then restores the three local interpolation bins along the curved
  path. A finite, concave vertex must remain within that same three-bin neighborhood. Otherwise the
  normalized estimate is retained. The final original frequency-band check still applies. Public
  `normalize_rows`/`guided_trace` signatures and the stored `Spec` format are unchanged, with no new
  dependency or full production spectrogram clone.
- `curved_integration_limits_distance_bias_across_audio_phases` synthesizes six 180 s recordings from
  retarded emission phase, physical `1/r` amplitude and seeded noise, with perturbed detection seeds.
  All pass the original 0.5% distance, 0.5 m/s speed and 0.1 s CPA-time limits plus the quality gates.
  Maximum final distance error is 2.339 m (0.2924%), speed error 0.0270 m/s, and CPA-time error
  0.00721 s. The traced drop covers 98.3–99.1% of the expected drop. Distance errors before and after
  restoring the local background shape are:

  | True slant distance | Before, phases 0.13 / 1.27 | Final, phases 0.13 / 1.27 |
  |---|---|---|
  | 800 m | 7.310 / 6.951 m | 1.580 / 2.339 m |
  | 2,000 m | 4.155 / 6.125 m | 0.663 / 0.508 m |
  | 1,500 m | 1.638 / 1.703 m | 0.465 / 0.297 m |

- Five trace tests pass, including 27 combinations of frequency phase, background slope and offset;
  frequency invariance below 20 microhertz for a known parabolic log-spectrum; identical normalized
  SNR/z values during restoration; a fractional-frequency curved-path oracle; and rejection of
  unqualified shoulders, invalid curvature and remote vertices. Both new measurement tests pass.
  These are synthetic frequency/range calibration results, not real-recording location accuracy or
  empirical confidence-coverage claims. Reference and field replays remain pending.
- Integrated validation passes all 88 core tests, including both FFmpeg/FFprobe cases, and all 13
  shared-type tests (101 total, none ignored). The unchanged `src/selftest.rs` also passes when linked
  through an external entry point to the fresh core libraries: 2.365 m position error, 75 m radius,
  +0.0249 s clock error, four events and both intended flights. The archived prior selftest reported
  0.417 m and +0.192 s: position error is larger on this one fixture while clock error is smaller.
  This verifies the full synthetic core path, not the CLI release/ledger/report integration.
  Core/shared-type all-target Clippy passes with warnings denied, and workspace formatting passes.

### Continuous spatial refinement with coherent reported evidence

- The observer is now polished below the contour grid spacing with bounded physical-model evaluations.
  The same step improves the pilot before estimating excess-noise scales. Every accepted move reprofiles
  the shared clock under the fixed calibrated objective; interpolated contour values never replace
  trace fits. The search remains local to the selected assignment and refinement window.
- Four continuously profiled edge minima detect thin rotated contours crossing between grid nodes.
  Edge minima can replace the position minimum before deltas are formed, preventing negative deltas.
  An open contour widens the window. A contour with zero accepted nodes instead recenters and halves
  the grid spacing; if still unsampled, it fails the radius gate. `radius_lower_bound` keeps its existing
  window-clipping meaning, while `region_cells == 0` identifies unresolved sampling. Padding is now
  half a cell diagonal rather than half a cell side. The 75 m systematic floor and 5.99 cutoff stay.
- `search::RefineResult` adds the fitted `t_start_utc`. The winning candidate's position, elevation,
  clock, event fits, free-clock checks, evidence, core status and unheard-close-pass veto are rebuilt at
  the refined solution. The CLI reports and plots consume this coherent candidate. Every locating
  assignment must survive; failed reevaluation retains the coarse candidate with a warning and no
  refined radius. Newly promoted candidates are checked and refined before the final margin is built,
  with each candidate attempted at most once. Refined clocks obey the existing search interval slack.
- All 37 search tests pass. `subgrid_polish_recovers_analytic_observers_across_grid_phases` uses an
  independent closed-form Doppler generator across 25/50/100 m grids and three phase offsets: worst
  grid-only error is 68.809 m, versus 0.265 m after polishing. The noisy-third-pass regression now
  improves from a 52.0 m raw-grid pilot to 6.0 m. The still-air and wind two-flyover searches each
  recover the observer to about 0.2 m while retaining a 75 m reported radius.
- Further regressions cover parallel equal-velocity tracks rotated by 0/7/17 degrees, including an
  open contour missed by all boundary nodes; a narrow contour requiring resampling; bounded search
  around unscorable points; and direct-emission verification of regenerated trace fits, terrain
  elevation and a close-pass veto that changes at the refined point. Candidate promotion tests
  prevent an unchecked single-event survivor or a stale radius from becoming the reported winner.
- These results calibrate numerical behavior under the synthetic model. Reference/field recordings
  have not been replayed; empirical spatial coverage, propagation/track error and search-wide
  confidence calibration remain unvalidated by these tests.

### Consistent spatial calibration and shared-clock refinement

- Fit diagnostics count the observed union of six-second correlation supports, capped by the samples
  actually observed and retained for search. A long silent gap no longer earns independent information;
  repeated or more densely sampled points do not increase the count. Two 24 s stretches separated by
  156 s previously earned 34 effective points and now earn 10. This retains the existing six-second
  correlation assumption, not a covariance-derived or empirically validated effective sample size. An
  uninterrupted span now earns `1 + span / 6`, rather than `span / 6` with an artificial floor of eight.
  The F-distribution's separate minimum residual-degree guard remains a numerical safeguard.
- Refinement previously chose its location and recording clock with the raw trace objective, then reported
  a confidence region using per-event excess-noise scales and misfit weights. The selected point could fail
  to minimize that reported surface, producing negative delta-chi-square cells. Refinement now estimates
  noise scales from a pilot fit, freezes them across window expansions, and uses the same calibrated objective
  for the joint clock, spatial minimum and confidence deltas. The broad search and its ranking retain their
  existing objective.
- Focused synthetic regressions compare the shared clock against direct emission-time solves, check exact
  equivalence with unit weights and invariance to assignment order, and exercise a noisy third flyover with
  an off-grid observer. The third-pass fixture explicitly reproduces the old negative-delta inconsistency.
  The existing four-edge expansion test also checks that widening retains the original calibration.
  Additional tests check sampling-density and duplicate invariance, sparse traces, gap-length invariance,
  and the actual fitted uncertainty ranges of a gapped physical Doppler curve.
- Reference and field replays are not available in this environment: there is no recording/archive cache
  or `yt-dlp`. No new real-recording accuracy or confidence-coverage claim is made. The 75 m radius floor,
  5.99 contour threshold, detection caps and confidence-grade thresholds are unchanged.
- Validation at `e13c7fc`: both `search::tests::calibrated_` regressions, all five `fit::tests`, and all 13
  `fdop-types` tests pass. In `calibrated_refinement_recovers_clean_pair_and_has_nonnegative_deltas`,
  the noisy third pass has an 80 m transverse bias: pilot position error is 52.0 m and calibrated
  grid position error is 17.5 m. The previous mixed objective gives a minimum delta of -27.80 in
  this fixture; the calibrated surface has no negative deltas. These are synthetic results.

### Consistent moving-medium physics and a faster frequency kernel

- The wind-aware propagation model now solves the advected acoustic wavefront
  `|r + w T| = c T`, including crosswind displacement, and differentiates that same travel time
  for both the Doppler ratio and Newton emission-time steps. Previously travel time, predicted
  frequency and Newton updates used different approximations. The stable positive root avoids
  cancellation for downwind propagation; invalid media cannot yield an emission-time match.
  Sound speed and wind are still path averages, treated as a homogeneous medium: this is not
  refractive ray tracing. First-order coarse-gate rescaling and all confidence thresholds stay as before.
- Constant-velocity frequency evaluation now differentiates the retarded-time root directly.
  It needs one square root instead of two, retaining the same subsonic model. Two regressions
  cover 53,970 comparisons against the previous reconstruction and 675 independent pulse pairs.
  Five wind regressions cover a bisection wavefront oracle, analytic one-dimensional propagation,
  reception-time derivatives, rotation invariance, near-sonic cancellation, 72 cold/warm solves,
  and invalid media. They passed on the pinned nightly.
- Optimized component probes on a shared AMD EPYC 9V74 host measured a 1.78× median speed ratio
  for 16,777,216 frequency calls. The earlier detector changes measured 3.57× and 8.67× median
  ratios on 3,600- and 10,800-frame synthetic spectrograms, respectively; all six full outputs
  agree exactly with the baseline. Clean two-event point scoring was 1.17× faster, with no
  material improvement for the changing-tone or quick probes. These are isolated measurements
  with scheduling noise, not real-recording or end-to-end speedups; details are in README.
- **Real-recording limit.** Reference, wrong-date and field replays with the corrected wind model
  remain unrun: the reference media download returned a “Site Unavailable” HTML page. README
  now explicitly labels the existing real-recording errors and grades as `7e5cf3e` baseline
  evidence. No real-world accuracy improvement is claimed from the synthetic checks alone.
- **Checks.** All 70 default core tests and 13 shared-type tests pass, with two opt-in media tests ignored. Core/shared-type
  Clippy passes for all targets with warnings denied, and workspace formatting passes. The actual
  unchanged selftest, invoked through an external launcher using a fresh optimized current-core
  build, passes with 0.417 m error, 75 m radius, +0.192 s clock error and both intended flights.
  Two full workspace test attempts, including a one-job/lower-memory retry, were killed while
  compiling the unchanged `asupersync 0.6.2` dependency, before tests ran. The standalone selftest
  covers the real core pipeline but not the full CLI, ledger or reporting build.

### Reuse trace-fit buffers throughout the search

- Clock scans reuse model-ratio, robust-deviation and tone-change prefix buffers instead of
  allocating them for every trial. The per-clock match-results vector is reused too. This applies
  to fine/quick point scoring, null calibration, confirming flights and independent clock checks.
  The ratio callback can be inlined. Search coverage, clock/spatial grids, arithmetic order,
  tone-change candidates, thresholds and budgets are unchanged.
- `reused_trace_scratch_preserves_fit_results` checks all fit fields bit-for-bit against outputs
  recorded from the allocating Rust implementation at `695f952`, repeatedly alternating long and
  short traces, clean/outlier-contaminated tones, tone changes, missing coverage and early returns.
  An external comparison of the actual old/new functions also passed 2,178 trace/clock cases.
  The complete point evaluation agrees bit-for-bit at 75 synthetic observer points covering clean,
  changing-tone and quick pairs, with the same unchanged track implementation on both sides.
  These are synthetic equivalence checks, not real-recording performance measurements.

### Detector scoring with bounded per-worker scratch

- The matched-filter bank now scores independent frequency rows with reusable row buffers. It
  removes the padded coverage mask, four full work matrices per template, and per-worker copies
  of the winning-score map. Scratch per worker scales with the number of time frames instead of
  frames times frequency rows. Valid-frame intervals provide the same sample counts without
  adding a mask value for every template sample.
- The templates, evidence addition order, float32 coverage boundary, template-index tie break,
  residual denominators, thresholds and detection caps are unchanged.
  `template_bank_matches_scalar_with_edges_and_residuals` checks every score bit and winning
  template against a direct scalar oracle, including short recordings, both grid edges,
  duplicate templates, masked evidence and one versus three worker threads. The existing
  noisy-audio detection, cap, overlap and measurement regressions also passed on the working tree.
- A standalone comparison against `695f952` produced identical serialized full detection results
  in three runs each of synthetic 240-row, 3,600- and 10,800-frame log spectrograms. This is synthetic equivalence
  evidence; the historical reference-recording results and timings below have not been remeasured.

### Low answers say they are unconfirmed; `fdop detect` warns on high-passed audio

- **The text of `verdict` in `result.json` changes** for answers below high, and so does the same line in the CLI
  summary, `report.md` and `report.html`. A low answer now reads `unconfirmed, failed: <gates>. This place can be
  close or far off, and the radius holds only if it is right. <match>`. A medium answer reads
  `failed: <gates>. <match>`. A high answer keeps the bare match, and "no location" is unchanged. No field name,
  gate, grade, number or exit code changes. Before this, a low answer printed the same "N flyovers matched" sentence
  as a high one, under a location and a radius: `f_feederwatch_s7a` did so at 338 km from the true town with an
  818 m radius. `verdict_says_when_an_answer_is_unconfirmed` fails without this.
- `fdop detect` now prints the high-pass warning that `fdop locate` already reported, through a shared
  `low_band_warning`. Pink noise put through three cascaded 200 Hz high-passes (`c1_detect/steep.wav`, a local
  synthetic file) warns "39 dB below" on `7e66501`; `7e5cf3e` printed nothing, and the unfiltered file warns on neither.
- **Checks.** `cargo test --workspace --locked` passed 140 with 0 failed and 2 ignored, clippy with warnings denied
  passed, and `fdop selftest` passed: 0.4 m error, 75 m radius (known answer, not evidence about real recordings).
  Reruns of three real searches, one at each grade (`v_nassau` high, `v_ny` medium, `v_rochelle` low), match their
  `7e5cf3e` runs in every field of `result.json` except the verdict text, the timings and the run's own metadata.
  The change moves no number or grade, so the reference and field results recorded on `7e5cf3e` stand. Four
  deliberate breaks of the new code each failed the test meant to catch them.

### Complete comparisons, and refusing fits with no ridge through their drop

- **Why.** `9620d2e` fails the margin gate on any recorded comparison cut, and `fine: N -> 4000` fired on every real
  search with candidates, so every real recording graded low. The cut also hid real answers: on the county search
  with `3f00c61`'s events, the best explanation sat at position 40,145 of 48,347 in the fine queue.
-
  [`2605b0d`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/2605b0dbe97c9ff81145fc79da48226f7e7b6d81)
  **Budgets.** `max_quick` 3 M → 20 M, `max_fine` 4,000 → 2 M, `max_confirm` 2,000 → 2 M, above the largest searches
  estimated from real runs (about 11 M joined points, 1 M fine cells). A cut is still recorded and warned, and it
  still fails the gate. There is no flag for them. `dedupe` compares a candidate only with kept candidates that have
  the same matches, with the same result, and the fine grid logs its progress on stderr.
-
  [`f390c60`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/f390c6039bbe02fde6b5c554cd809c9d1c94005c)
  **Speed.** Each solve in a ratio grid's time sweep starts from the last solve's interval, and Newton stops at a
  1e-4 s step there, which makes these grids 2.54 times faster on 806 cells of a real run. Chi moved by at most
  0.024 and no best point changed. Extrapolating the start reached 3.57 times but changed 2 best points, and a
  coarser ratio table lost best points in 21–37 % of cells, so neither is used.
-
  [`4b88d7c`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/4b88d7c1708cd85b33826ace03562ead48828029)
  **False events.** A complete comparison reached fits that join two steady tones across an empty stretch. With the
  budgets alone the state-wide reference search went 34.8 km off, low, resting on one. `events.json` now has
  `quality.drop_traversed`, the share of the central 10–90 % of the fitted drop that the trace travels, and an event
  under 0.15 is refused. The 0.15 line was picked with these recordings in view; synthetic tests justify its two
  sides, and the replays can show harm, not validate it. This is a new field in `events.json`. `result.json` keeps
  its fields, and a refused event's `quality` text there gives the reason.
-
  [`4b88d7c`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/4b88d7c1708cd85b33826ace03562ead48828029)
  **Steep passes.** A first version of that check exempted chirps above 4 Hz/s, because real passes read 0 traversal
  there too. An exempt false event (805 Hz, about 30 nats at chi 0.18) then put the state-wide search 15.6 km off,
  so the exemption is gone and the tracer follows those passes. The limit came from `window_for_roc(roc).clamp(0.5,
  2.0)`: a 0.5 s window stops holding a chirp at 1/win² = 4 Hz/s. Frames steeper than the main window holds read a
  second spectrogram with a window matched to the latest fit. The first hypothesis, that the tangent integration was
  the cause, was wrong: integrating along the curve alone left traversal at 0 from about 13 Hz/s.
- **Synthetic evidence**, through `measure()` with the gate off, 81 passes at three tone strengths: silent crossings
  over 0.15 went from 5 rows (3 accepted) to 1 (at 4.00 Hz/s, rejected by another gate). Real passes at or below 4
  Hz/s are unchanged; median traversal above 10 Hz/s went from 0.00 to about 0.8; 6 of 81 stay under the line, all
  at the weakest strength and at least 20 Hz/s. A detection half as steep as the pass still reads at least 0.42; a
  quarter leaves 8 of 12 under the line, so the event is refused.
- **Replays**, a local build of `7e5cf3e` whose code is that of `4b88d7c`, on an Apple M4 with 32 GiB, two runs at a
  time (so the times are not clean). Each is read from its own `result.json`. No run recorded a pair, fine or
  confirmation cut. The detection and measurement caps cut on most of them, with warnings: the reference runs kept
  60 of 82 curves and measured 24 of 42, and the busiest recordings measured 24 of up to 59. Hypothesis-budget
  demotions, also with warnings: four on the osprey run, five on its wrong-date run, one on `f_osprey_1031` and one
  on each bird-feeder run.

| Configuration | Run | Off by | Radius | Grade | Margin (nats) | Fine cells | Time |
|---|---|---:|---:|---|---:|---:|---:|
| county | `r_nassau_s7b` | 306 m | 316 m | high | 12.77 | 755 | 58 s |
| state-wide | `r_ny_s7b` | 271 m | 304 m | medium | 5.01 | 12,119 | 226 s |
| three-day | `r_md_s7b` | 271 m | 304 m | low | 2.92 | 50,751 | 509 s |
| wrong date 09-07 | `n_ref_on_0907_s7a` | 138 km | 539 m | low | 2.37 | 30,171 | 359 s |
| wrong date 09-09 | `n_ref_on_0909_s7a` | 73 km | 412 m | low | 5.49 | 8,456 | 124 s |
| wrong date, bird-feeder cam | `n_feeder_on_1101_s7b` | 56 km | 1,619 m | low | 1.31 | 53,514 | 534 s |
| wrong date, osprey cam | `n_osprey1101_on_1031_s7a` | 40 km | 665 m | low | 0.07 | 627,310 | 6,685 s |
| wrong date, eagle cam | `n_duke_on_1102_s7a` | 106 km | 269 m | low | 2.07 | 233,794 | 1,489 s |
| osprey cam, right date | `f_osprey_1101_s7b` | 223 m | 214 m | high | 24.93 | 893,697 | 9,602 s |
| osprey cam, 10-31 | `f_osprey_1031_s7a` | 152 km | 403 m | low | 0.51 | 553,311 | 7,382 s |
| osprey cam, 11-02 | `f_osprey_1102b_s7b` | 365 km | 193 m | low | 0.47 | 125,677 | 1,142 s |
| eagle cam, Hillsborough, NJ | `f_duke_s7a` | about 2.3 km from the town | 214 m | low | 0.11 | 282,170 | 1,950 s |
| bird-feeder cam, Ithaca, NY | `f_feederwatch_s7a` | 338 km | 818 m | low | 2.89 | 41,012 | 434 s |
| railcam, Rochelle, IL | `f_rochelle_s7b` | 36 km | 474 m | low | 0.49 | 1,170 | 81 s |
| railcam, Tucson, AZ | `f_tucson_s7a` | no location | | | | 0 | 80 s |
| railcam, Plant City, FL | `f_plantcity_s7a` | no location | | | | 0 | 52 s |
| railcam, Fullerton, CA | `f_fullerton_s7b` | no location | | | | 0 | 54 s |
| eagle-nest cam, Lee County, FL, state search | `s_swfl_fl_s7b` | 135 km | 75 m | low | 0.20 | 408 | 219 s |
| same recording, county search | `s_swfl_lee_s7a` | about 4 km | 92 m | low | no rival | 20 | 237 s |

- **The clock each field answer implies, against the stream's.** Osprey cam on 11-01 +0.1 s; eagle cam at Duke Farms
  −6.4 s; osprey cam on 10-31 −3.8 h and on 11-02 +1.1 h; bird-feeder cam +7.0 h; Rochelle +9.3 h; eagle-nest cam in Lee
  County, FL +53 min searched by state and +55 min by county. So the county search's "about 4 km" is probably chance, and the
  Duke Farms answer is a real match despite its low grade: it searched the whole day and its 0.11-nat rival is 140 m
  away. Without a known start the search cannot make this check. `--start` means the exact start, the default `--clock-tol`
  is 180 s and nothing widens past it, so a start 10 minutes off excludes the true clock too. A start known to within
  25 minutes with `--clock-tol 1500` would keep the true clock and exclude all of these wrong ones; what the search
  answers instead has not been measured.
- **What got worse.** Against `d55ef79` the reference answers are 47–85 m further from the published location, the
  state-wide search falls from high to medium and the three-day window from medium to low. The reference recording
  has 4 usable events of 24 where `d55ef79` had 19, 3 of them searched. One refused event, at 13 %, was a confirmer
  in a correct county answer, and whether it was a real pass is not settled. The osprey run's time went from 584 s
  to 9,602 s for a margin of 24.93 nats against 23.29, and four of its events dropped to confirmer-only on the 32
  GiB hypothesis budget (one on the bird-feeder run). The osprey cam on 11-02 went from 39 km to 365 km off, low on
  both builds: a site check found no refused event that was a real pass, and a 25 km box round the site does not
  locate it on either build. Usable events also fell on the osprey cam's other days (17 to 9, 13 to 5), the
  bird-feeder cam (19 to 9) and Rochelle (15 to 5). Fullerton's one usable event is refused at 3 %, with no location
  on both builds. Tucson's wrong answer (238 km) became no location because every event went, and nobody has checked
  whether any of them was real.
- **What got better.** The county search returns to high with no comparison cut. The state-wide answer is no longer
  low. A wrong bird-feeder answer `d55ef79` graded medium is low, by 0.11 nats, which is a narrow miss and not a
  fix.
- **Margin does not separate right from wrong here**: true 2.92 (low) against false 2.89 (low), and true 5.01
  (medium) below a wrong-date 5.49 (low on one core match). Core passes on three wrong answers, leaving margin alone
  to keep them low: the bird-feeder cam (2.89), the reference recording on 09-07 (2.37) and the osprey cam on 11-02
  (0.47). A small margin can also mean other flights at one place: the eagle cam's 0.11 is against a rival 140 m
  away, and the bird-feeder's against one 1.1 km away. With no rival the gate passes: the Lee County search found
  none on 20 fine cells, and is low on its other gates. These gates do not scale with the size of the search (README
  "Known issues").
- **A lead, not landed.** On one recording, measuring all detections instead of the strongest 24 moved a wrong low
  answer (365 km) to the right place (0.61 km, still low, radius 338 m): `f_osprey_1102b_s7b` against a throwaway build
  with `MAX_MEASURED` at 60, `f_osprey_1102b_cap60`. Its new event is a 568 m pass at detection rank 45, 99 % traversed.
  On the reference recording that build gave, with times overlapped:

| Run | At 24 | At 60 | Time |
|---|---|---|---:|
| `r_nassau_cap60` | high, 306 m, margin 12.77 | high, 306 m, margin 11.06 | 58 → 92 s |
| `r_ny_cap60` | medium, 271 m, margin 5.01 | medium, 271 m, margin 4.72 | 226 → 340 s |
| `r_md_cap60` | low, 271 m, margin 2.92, rival 138 km away | low, 271 m, margin 1.91, rival 52 km away | 509 → 940 s |
| `n_ref_on_0907_cap60` | low, 138 km, core 2 of 2, margin 2.37 | low, 138 km, core 2 of 2, margin 0.25 | 359 → 513 s |
| `n_ref_on_0909_cap60` | low, 73 km, core 1 of 2, margin 5.49 | low, 73 km, core 1 of 2, margin 1.89 | 124 → 210 s |

  Peak memory went from 3.06 to 4.66 GiB on the county run and from 8.83 to 9.67 GiB on the three-day run; the state-wide
  run stayed near 5 GiB. Only one new event passes quality on this recording (at 958 s, 534.5 Hz). No archived flight
  fits it out to 40 km, and whether it is a real sound is unresolved: its ridge is faint and intermittent, and the fit
  could be joining separate sounds. It joins the best rival on all five runs, so margins fall on right and wrong dates
  alike. The other three wrong-date runs and the other field recordings have not finished on it, so the effect on false
  grades is only partly measured, and AGENTS wants the medium grade's scaling fixed first.
- **Checks.** On `7e5cf3e`, whose code is that of `4b88d7c`: `cargo test --workspace --locked -j 2` passed 139 with
  0 failed and 2 ignored, and clippy with warnings denied passed. A release build passed `fdop selftest`: 0.4 m
  error, 75 m radius, +0.20 s clock error, 4 events (known answer, not evidence about real recordings).

### Track, weather and feed fixes

-
  [`a4df296`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/a4df296c3209d46371b8c77d6beab8ce8e3628cb)
  The turn check added in `f717f6f` no longer excuses half of a wrong heading. It built its expected chord from the
  heading under test, so a wrong heading moved its own prediction: at 100 m/s on straight flight it accepted heading
  errors up to 28.8°, against 14.3° for the finite-difference check it backs up. The tangent at a knot is now
  predicted from the chord and the neighbour's reported heading, and the whole reported vector is compared, so wrong
  speeds and vertical rates are still rejected. Exact 3°/s turns sampled every 24–29 s keep their reported tangents.
  One chord that agrees is enough: a turn that starts or ends between samples breaks the constant-rate assumption on
  that side only. In a planar simulation of 4,000 sparsely sampled flights, requiring both chords kept 76 % of the
  correct reports that fail the finite difference, with a 349 m worst interpolation error; one chord keeps 99 %, at
  205 m, against 100 % and 155 m for the old check. At the knot where a turn starts or ends, a wrong heading
  matching the other side's arc can still pass.
-
  [`a306fb1`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/a306fb1d5bb66e60f6bed1fadff2b74b3f4b4a27)
  The binary crate no longer lists frankenpandas; only `fdop-geo` uses it.
-
  [`42d659f`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/42d659f3c46d3b9ee6839e8466ccbd12129e3a31)
  Radiosondes without hourly surface temperatures no longer count as "no wind data". The pipeline read an empty
  weather-warning list as "winds modelled", so that fallback's one warning widened the speed gates by 10 m/s and put
  "No wind data" in the report, although soundings carry wind profiles. `fetch_atmosphere` now says whether winds
  aloft are modelled. Falling back from Open-Meteo to radiosondes also warns now; with hourly surface data it used
  to leave no trace.
-
  [`4df0133`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/4df013301a3b0a15b42c9843d63d0e5020638130)
  A UTC day built without its mlatonly release, or from staging in place of prod, is now a report warning; it used
  to reach only the log. Without mlatonly, aircraft located only by multilateration (transponders without ADS-B Out)
  are missing: they can neither match an event nor count as an unheard close pass.

### A guided peak must clear any stronger bin; reference and field reruns

- `9aeeb9a`'s nearest-peak rule (next section) also accepted ripple on a ridge's top. The nearest ripple hugs
  the model, so a trace could confirm its own model: the fit RMS fell while speed and distance went wrong. On
  the reference county search one matched event moved from v 76.2, d 7374, RMS 0.190 to v 60.5, d 4909,
  RMS 0.124, against 81 m/s and 8,430 m from ADS-B, and stopped matching its flight.
- A candidate must now stand `min_snr` above the valley separating it from any stronger bin (`clearance` in
  `trace.rs`). No parameter was added, and a separate aircraft's ridge still qualifies because a real valley
  divides them: the same-tone overlap tests still pass. `guided_peak_ignores_ripple_on_a_stronger_ridge` fails
  without this. An audio-level wrong-seed test passed with and without the change, so it was not kept; the
  replays below are the evidence that this fixes the reference recording.
- Replays at default budgets, each read from its own `result.json` and `search.json`. `18d8476` is a local build
  with the same production code as `8b4bea3`, which has one test fewer. "Three-day" is the New York window that
  `md2` used; the `r_md` run names follow that name and do not mean Maryland.

| Build | Configuration | Run | Off by | Radius | Grade | Margin (nats) | Recorded cuts |
|---|---|---|---:|---:|---|---:|---|
| `d55ef79` | state-wide | `r_ny` | 224 m | 292 m | high | 7.27 | pairs 66→64, fine 434,223→4,000 |
| `d55ef79` | three-day | `r_md` | 224 m | 292 m | medium | 5.37 | fine 292,213→4,000 |
| `d55ef79` | county | `r_nassau` | 221 m | 292 m | high | 8.05 | fine 48,344→4,000 |
| `3f00c61` | county | `r_nassau_3f00c61` | 221 m | 292 m | low | 7.73 | fine 48,347→4,000 |
| `9aeeb9a` | state-wide | `r_ny_9aeeb9a` | 86,692 m | 360 m | low | 4.51 | pairs 66→58, fine 348,439→4,000 |
| `9aeeb9a` | county | `r_nassau_9aeeb9a` | 14,357 m | 757 m | low | 6.03 | fine 58,725→4,000 |
| `18d8476` | state-wide | `r_ny_18d8476` | 267 m | 316 m | low | 7.72 | pairs 66→63, fine 395,037→4,000 |
| `18d8476` | three-day | `r_md_18d8476` | 267 m | 316 m | low | 6.56 | fine 225,239→4,000 |
| `18d8476` | county | `r_nassau_18d8476` | 306 m | 316 m | low | 11.47 | fine 43,497→4,000 |

- **Why everything is low.** `9620d2e` (after `d55ef79`) fails the margin gate on any recorded pair, fine or
  confirmation cut, and the fine stage cut on every run above. On `18d8476` the other four gates pass on all three
  configurations. So these grades say the comparison was incomplete, not that the point is wrong. No flag raises
  the fine budget.
- **What got worse against `d55ef79`.** The answers are 43–85 m further from the published location. A Robinson
  R44 is now the confirmer where the King Air 350 was; the county search also matches the King Air, at chi 8.79.
  Against `3f00c61`, the corrected event's trace is identical on all 911 points they share but loses the first
  14, giving v 69.6, d 6,437, RMS 0.172. That fit is weakly determined: dropping the first 14, 60 or 100 of
  `3f00c61`'s points gives v 69.6, 73.4 or 80.4. Those 14 points were not restored, because they sit 0.58 Hz above
  the curve with ADS-B's v and d. Other traces also differ, some for the worse: at 2560 s d goes from 526 to 978
  and RMS from 0.368 to 0.865, and 1641 s now fails the RMS gate at 1.54.
- **Field recordings.** Two were rerun on `18d8476`. The osprey cam lands 222 m from the reference recording's
  published location, radius 214 m, low, failing only margin on its recorded cuts at 13.20 nats (`f_osprey_1101_18d8476`).
  `d55ef79` had it 150 m from that point at high, 23.29 nats. The bird-feeder cam stays wrong, on the same Long
  Island town: low, radius 1,176 m, 2.85 nats (`f_feederwatch_18d8476`). `d55ef79` graded that wrong answer
  **medium**, radius 2,019 m, 5.06 nats, which retracts the README's earlier claim that no committed build graded
  a wrong answer above low. The other seven field recordings were not rerun.
- **Wrong dates.** All five wrong-date runs on `d55ef79` were low, failing the core and margin gates on their
  own numbers, one also failing the unheard-pass gate. They have not been repeated on the current code.
- **Checks.** See README "Testing". Release builds of `18d8476` and of the pushed tip `b4c3107` each passed
  `fdop selftest`: 0.4 m error, 75 m radius, +0.20 s clock error, 4 events (known answer, not evidence about real
  recordings).

### Warn when the audio looks high-passed

- `fdop locate` adds a report warning when 45–95 Hz is more than 15 dB below 150–600 Hz, measured as mean power
  over 1 s Hann frames. Nine outdoor recordings read +10.0 to +19.5 dB; the Fullerton, CA railcam, high-passed at
  about 125 Hz, read −26.1 dB. Turboprops' fundamentals sit at about 95–135 Hz, so the warning says the filter
  removes slower propellers' fundamentals and weakens those near the cut, not that most lie below 100 Hz.
  Speech-heavy audio can also read low. The warning changes no answer or grade. Test:
  `low_band_ratio_flags_high_passed_audio`.

### Offline county estimate scales by county size

- When the Census API is unavailable, the county came from the nearest county centroid in the state. Over all
  36,291 county-subdivision internal points in the 2024 Gazetteer, that named the wrong county for 11.8%. The
  estimate now divides distance by each county's equal-area radius and names a second county when its scaled
  distance is within 1.5× of the best. On the same points this names two counties for 33%, and 2.7% end up
  wrong. These percentages come from a one-off evaluation that is not in this repository. The Census API path
  is unchanged, and the search and grades do not use the county. Test:
  `offline_county_names_both_when_too_close_to_call`.

### Recover overlapping tones through detection and measurement

- Detection no longer suppresses a nearby same-tone seed unless its Doppler shape also agrees. Strong
  curves are accepted before weak fallback detections; one residual template-bank scan can recover a
  hidden curve that lost every initial time/pitch cell to another aircraft. The residual scan keeps
  masked samples in the original coverage counts and denominators. Both scans share the existing
  400,000-candidate allowance, detection cap and measurement cap. Weak-only recordings retain their
  ordinary scan at the unchanged silence threshold.
- Guided measurement associates each frame with the nearest local spectral peak meeting the existing
  SNR and robust-z gates inside its model band. This addresses a separate failure where the brighter
  aircraft took over the distant aircraft's trace, even from an exact initial model. Generic unguided
  ridge tracing keeps its strongest-peak behavior; fitting thresholds and physical models are unchanged.
- `simultaneous_same_tone_passes_survive_detection_and_measurement` first reproduced a 1 km pass being
  lost behind a simultaneous 7 km pass with the same 118 Hz tone. Both original and stronger-near-aircraft
  cases now retain two independent measured events and pass the unchanged 0.3 s CPA, 0.3 Hz tone, 4 m/s
  speed and 8% distance tolerances. The single-aircraft controls each contribute one independent event.
  The guided-selector regression and weak-only/cap control also pass. Reference and field recordings
  had not been rerun at this commit; the section above reports the regression those reruns found.
- The extra bank scan has bounded storage: each retained score/index map uses 6 bytes per cell instead
  of the previous 14; temporary scoring arrays still require additional memory. Raw aliases remain a
  measurement-budget cost: the distant-only control now measures two seeds instead of one, although
  measured-curve filtering correctly counts one physical pass. No detection or measurement cap was raised.
- Final targeted and integrated verification passes all 49 default core tests, all 13 shared-type tests
  and both opt-in media integration tests. Core/shared-type all-target Clippy passes with warnings denied,
  and workspace formatting passes. A fresh run of the unchanged `selftest::run` against the final libraries
  exercises the real decode, detect, measure, search and refinement path on 1,300 s of generated audio:
  0.4 m synthetic position error, 75 m radius, +0.20 s clock error and both intended aircraft matched.
  This uses a small external entry point; full workspace checks and the release CLI remain unverified
  after the earlier dependency-compilation SIGKILLs documented in the README.

### Match individual passes by returning aircraft

- An aircraft already assigned to one event can now explain a later confirming event. Confirmation
  excludes the used physical pass, with the same 30 s emission-CPA separation used by pair joining,
  rather than excluding its whole track. The original CPA is recovered geometrically from its stored
  heard time; failed or boundary recovery keeps the conservative exclusion. Existing fitting, clock,
  quality and event-limit rules are unchanged.
- The unheard-pass check also no longer exempts an entire explained track. Its half-distance threshold
  already excludes the explained CPAs themselves; later, closer CPAs must satisfy the same 25 s detection
  window as any other aircraft. Hearing one distant pass cannot hide a silent close return.
- `returning_aircraft_pass_can_confirm_a_candidate` first reproduced a genuine third event being lost
  when two driver slots were occupied. It now retains that event as a core confirmer, recovering the
  synthetic observer within 60 m and the clock within 1 s. The same-pass duplicate control passes in
  still air and wind. `unheard_closer_return_of_an_explained_aircraft_counts` reproduced the silent return
  being missed and covers the original explained passes, a detected return and a detection outside the
  existing hearing window. These are synthetic checks; reference and field recordings have not been rerun.

### Preserve recording time through missing audio packets

- Decoding now preserves timestamp gaps as silence instead of shifting later flyovers earlier in the
  recording. It retains long transport-stream discontinuities, normalizes arbitrary container origins,
  preserves audio delayed behind video, and shifts seeked output to the requested relative origin.
  FFmpeg's fill/trim mode does not enable signal stretching. A duration limit is applied after filling,
  so a requested interval wholly inside a gap returns the appropriate silence. First-stream selection
  remains consistent with the media probe.
- `decode_preserves_recording_timestamps` reproduced 4 s of decoded samples from a 6 s timeline before
  the fix. Both actual FFmpeg/FFprobe integration tests now pass, covering the exact 2 s gap, four seek
  windows, a nonzero 123 s origin, delayed audio and a 16 s MPEG-TS gap. Surviving unresampled PCM samples
  are identical to the continuous reference, and the first-track selection test stays green. These are
  generated fixtures; the reference configurations and field recordings have not been rerun.

### Provisional numerical margins after comparison cuts

- Both numerical and absent-rival margins now fail the confidence gate after a recorded pair, fine or
  confirmation comparison cut. An observed gap against partially evaluated rivals is an upper bound on
  the completed gap, so it cannot establish either minimum-margin threshold. Candidate ranking and the
  existing 3/6-nat thresholds are unchanged. Reports preserve the numerical gap, label it provisional and
  identify the cut; they no longer describe an exponentiated evidence difference as a likelihood ratio.
- Both margin tests pass. `margin_from_incomplete_confirmer_scores_cannot_certify_a_winner` uses the actual
  evidence calculation to reproduce an 8.79-nat apparent lead whose rival wins once two unchecked confirmers
  are included, with just a 0.0245-nat final separation. The new test and updated boundary test failed before
  the correction. Pipeline formatting passed; full CLI compilation and real-recording replays remain
  unverified. Historical truncated reference runs may receive lower confidence under this gate.
- This completes the explicitly truncated-comparison correction below. It does not establish search-wide
  calibration: driver and hypothesis limits can also leave unseeded explanations. Detection and measurement
  caps remain unchanged.

### Track recovery across dense corrupt reports

- Track cleaning now considers every possible predecessor within the configured time gap, replacing its
  fixed 48-report lookback. Dense bursts of corrupt ADS-B positions can no longer hide both sides of a
  genuine flight from the longest-chain calculation. An exact prefix bound stops the scan when earlier
  chains cannot improve the answer, retaining fast processing of clean tracks without changing physical
  speed, vertical-rate or gap limits.
- `dense_bad_position_bursts_do_not_replace_the_real_track` first reproduced half of a valid trajectory
  being discarded after 49 bad reports. All five track tests pass with the correction. The regression
  retains all 160 genuine samples with 2, 49 or 97 corrupt reports, keeps the actual 21 s gap visible and
  interpolates through it within 1 m of synthetic truth. The reference configurations and field recordings
  have not been rerun; integrated core and selftest checks are recorded separately when completed.

### Interior hypotheses inside the requested region

- A cross-track side now skips its interior sample only when an ordinary grid point passed all
  hypothesis acceptance checks. A terrain/distance-valid point outside the requested region or clock
  window cannot replace a usable interior point. The shared central point follows the same rule.
  This resolves an interaction between the close-pass fallback and the expanded hillside scan;
  the original distance, terrain-clearance, region and clock predicates are retained.
- The actual hypothesis-generation regression `outside_region_grid_points_do_not_suppress_interior_hypotheses`
  reproduced a valid observer losing every hypothesis when the scan continued to an out-of-region
  hillside point. It covers both flight sides and an otherwise valid shared center outside the region.
  The regression failed before the flag correction; all 21 search tests passed on the combined code,
  including the concurrent confidence-margin correction. The other
  core and shared-type tests passed in the preceding integrated run (39 default core tests and 13
  shared-type tests), and the explicit multi-track media test passed too. The reference configurations
  and field recordings have not been rerun.
- The unchanged `src/selftest.rs`, invoked through an external entry point linked to the final core
  libraries, passed the real FFmpeg decode/detect/measure/search/refine chain on its full 1,300 s
  synthetic recording: 0.4 m error, 75 m radius, +0.20 s clock error and both intended aircraft matched.
  This was not a full CLI or default release-profile build; workspace compilation was blocked by the
  host killing the `asupersync` compiler process.
- Core and shared-type Clippy passed for all targets with warnings denied, and workspace formatting
  passed, using the pinned nightly and the same one-job, unoptimised-dependency settings as the tests.
  The final workspace-wide Clippy attempt also ended in SIGKILL, while checking `asupersync 0.5.0`
  metadata before reaching project crates. Neither workspace-wide check is reported as a pass.

### Confidence after incomplete rival comparisons

- An absent distinct rival no longer automatically passes either confidence margin threshold when pair,
  fine or confirmation comparisons were cut. Confirmation-budget cuts are now included in the funnel and
  warnings. Explicit numerical margins retain the existing 3/6-nat comparisons; missing or malformed margin
  records cannot supply confidence. Reports explain when the comparison is incomplete.
- The new policy regression covers both threshold boundaries, absent/malformed margins, empty candidates,
  and all three recorded comparison cuts. It passes in an isolated Rust build of the production helper and
  data fields using the pinned `serde_json` dependency. Both changed Rust files pass pinned rustfmt, and
  targeted UBS reports no critical issues. Core integration subsequently passed in the 21-test search
  suite above. Full CLI integration, workspace checks, release selftest and real-recording replays
  remain unverified under the host's resource limits.
- This does not establish search-wide calibration or resolve the documented expanded-cap false-medium case;
  detection and measurement caps stay unchanged. The concurrent Doppler-shape harmonic fix is preserved.

### Overlapping flyovers and harmonic families

- Distinct Doppler curves no longer disappear solely because their closest-approach times overlap and
  their tones have a harmonic ratio. Detection compares modelled shapes using the existing coarse
  ridge-mask width; search compares measured traces at the same recording times using their combined
  noise scales and the existing clean-fit threshold. A fitted frequency ratio allows for different
  sampling and imperfect tone estimates. Insufficient two-sided overlap keeps a possible harmonic
  grouped rather than treating it as another aircraft.
- Harmonic ratios are symmetric, so a stronger high harmonic and a weaker fundamental stay in one
  family. Search now uses the detector's small-integer ratio limits (numerators through eight,
  denominators through four); its former numerator limit of six could let a seventh or eighth
  harmonic of the fundamental count as an independent flyover.
- A synthetic simultaneous two-flight regression recovers both correct matches, the observer within
  60 m and the recording clock within 1 s. Regressions also cover fifth, seventh and eighth harmonics
  in both strength orders, neighbouring coarse templates, unequal sampling, independent noise,
  fitted-tone/CPA offsets and insufficient overlap. The reference configurations and field recordings
  have not been rerun; these are synthetic checks only.
- After integrating the concurrent terrain, hypothesis-budget and clock-pruning changes, all 39 default
  core tests and all 13 shared-type tests passed. The explicit multi-track media test passed too. Workspace
  formatting passed; the full workspace test build was killed while compiling `asupersync` under the
  shared host's memory limit, before any workspace tests ran.

### Resumable archive completion

- A successful partial response no longer implies that the whole archive is complete. Its range-body length
  stays separate from the object's total length, including `Content-Range: bytes 10-49/*`. Downloads continue
  through successive capped ranges and require an explicit matching total, a complete full response, or an
  exact `416 bytes */N` completion proof. Successful progress does not consume the no-progress retry budget.
- Each response's end offset is checked before forwarding bytes, including chunked responses without
  `Content-Length`. Invalid or changed totals, reversed or overflowing ranges, and premature EOF are rejected.
  Servers that ignore `Range` still use the existing prefix-skip recovery without duplicating bytes.
- Three tests of the exact production byte-extent helper passed, with the previous unknown-total inference
  reproducing a failure. Standalone Clippy with warnings denied, pinned formatting and the Rust bug scan passed.
  Three additional loopback regressions are present but unrun because the execution environment disconnected.
  The recovered source's Git blob matches the tested/formatted source exactly. Object identity/ETag handling
  is unchanged; these checks establish byte accounting and completion, not cryptographic identity.

### Close-flyover search coverage

- Close flyovers can now seed the search when their allowed distances fall entirely between the
  regular 350 m cross-track samples. On a side with no sample satisfying the distance and
  terrain-clearance gates, the search tries an interior offset using the actual terrain at
  every probe. The ordinary grid and all acceptance gates are retained.
- The synthetic regression `close_flyovers_between_cross_track_grid_lines_locate_the_observer`
  reproduced two valid event/flight combinations with zero hypotheses. With the correction,
  both correct flights seed the answer, recovering the observer within 60 m and the recording
  clock within 1 s. Additional checks cover rising and falling terrain, impossible altitude,
  missing or discontinuous terrain, and minimum-clearance rejection. Both new tests passed.
  The reference configurations and field recordings have not been rerun.

### Multi-track media decoding

- Audio decoding explicitly selects the first audio stream, matching the stream inspected by the probe.
  Previously FFmpeg could automatically prefer a different default or higher-channel-count track, so the
  detector could analyse an alternate mix instead of the probed recording.
- An opt-in media integration test synthesises a two-track file with distinct tones and a preferred stereo
  alternate, then verifies that the actual probe/decode path reads the first mono track. It passed with
  FFmpeg and FFprobe installed; it is ignored by the default offline unit suite because it needs those tools.

### Confidence-radius refinement

- Refinement checks whether the accepted 95% contour reaches any edge of its actual grid before
  deciding whether to widen and recenter. Previously it compared the contour's extent around the best
  point with the grid's half-width, which could mistake a clipped contour for a complete one when the
  best point was near an edge. The search now explores the wider window in that case; if the contour
  remains clipped after the existing expansion limit, the radius is reported as a lower bound.
- A synthetic two-flight regression covers minima at all four grid edges and checks that widening
  recovers a complete contour around the known observer. The reference configurations and field
  recordings have not been rerun; their historical distances and grades do not validate this change.

### Search recovery and memory use

- Hypothesis generation now follows the full cross-track reach across varying terrain. A valley point outside
  the slant-distance gate no longer suppresses valid observers on a later hillside. The synthetic regression
  covers both sides of a flight and a flat-ground negative control; the old loop produces no eligible cloud.
- Clock pruning now removes candidates that no longer explain two distinct events, and checks newly promoted
  leaders until the leading set is finalized. A strong one-event coincidence can no longer block a valid weaker
  pair, and the former eight-round cutoff cannot leave a promoted winner unchecked. Synthetic regressions use
  180 rejected candidates and an actual trace/track case whose incompatible pair collapses to one event.
- Hypothesis budgets now respect the intended tenth of detected RAM on smaller machines instead of imposing
  a 4 GB minimum. Generation accounts for retained hypotheses in batches, before completing an entire track;
  over-budget and confirmer-only events still keep exact counts and the unchanged deterministic chance sample.
  Regressions compare retained clouds and samples with the former algorithm and bound retained elements across
  interleaved workers. This is a payload allowance, not an exact process-memory ceiling.
- All 30 core tests pass on these search changes before integration of the concurrent close-flyover, confidence-radius
  and multi-track audio fixes. The terrain regression fails with the former early exit. The combined tree has not
  been rerun since the execution environment disconnected.
  Cargo used the pinned nightly, one build job and unoptimised dependencies under the shared host's memory limit.
  Core Clippy was attempted but its `simba` dependency received SIGKILL before project checking completed;
  workspace formatting and the targeted Rust bug scan passed.
- Detection and measurement caps, scoring formulas and confidence thresholds are unchanged. Reference recordings
  and field cases have not been rerun, so these changes establish synthetic recovery and memory behavior only.

### Search driver selection ([`b2a6906`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/b2a69069876e5d25f319305ffc7f46ca9ffd6ba0))

- Events with no eligible ADS-B hypotheses no longer consume `--max-events` driver slots or form empty
  event pairs. Previously, a stronger unmatched flyover could occupy a slot and exclude a weaker, genuinely
  matchable flyover, leaving no location even when the necessary pair was present. Zero hypothesis counts
  remain visible in the funnel. Detection caps, measurement caps, memory budgets and confidence rules stay
  the same.
- The synthetic regression `unmatched_events_do_not_consume_pair_driver_slots` reproduced that failure with
  two driver slots: one empty cloud, one retained real cloud, and the second real cloud demoted to confirmer.
  With the correction, both archived flyovers seed the answer and recover the observer within 60 m and the
  recording clock within 1 s. The reference configurations and field recordings have not been rerun.

### Curved-track reconstruction ([`f717f6f`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/f717f6faec84803d360207884e91c8b830e3578c))

- Correct reported ADS-B velocities are retained on sparsely sampled turns. The old comparison treated a
  position chord as an instantaneous tangent, so a 100 m/s aircraft turning at 3 degrees/s could lose its
  correct velocity when reports were 25–29 s apart. The builder now also compares each nearby position chord
  with the circular-arc average implied by the reported headings, using the existing 25 m/s residual limit.
  The fallback requires neighbouring headings and still rejects inconsistent speed, heading and vertical rate.
- Synthetic regressions cover both turn directions, uneven sampling, endpoints and heading wraparound, with
  interpolated positions checked against an analytic circle. These are synthetic checks only: the three
  reference configurations and field recordings have not been rerun on this change.

### Changes

- Streamed download resumption now validates every `206 Partial Content` response before accepting bytes: `Content-Range` must start at the requested offset, its span must agree with `Content-Length`, and the total object length must stay constant across reconnects. A contradictory partial response fails instead of silently splicing the wrong bytes into an ADS-B archive. Servers that ignore `Range` with `200 OK` still use the existing safe skip fallback. Three loopback regressions cover wrong offsets, changed totals and mismatched partial lengths.
- The pipeline's weather deadline now includes the preferred pressure-level request's 40 s timeout in
  addition to the previous 150 s fallback allowance. Without that adjustment, deferring fallback requests
  could discard weather that the previous concurrent schedule would have received and instead use a standard
  atmosphere. The deterministic scheduling regression passes in an isolated Rust build and fails with the
  former wait; it performs no network calls or sleeps. Workspace Clippy was retried with one job and
  unoptimised dependencies but its `asupersync` dependency was killed by the host's memory limit, so full
  workspace tests, weather-selection tests and release selftest remain unverified.
- The deferred-measurement regression now also exercises first-round and later-round fitting failures on
  synthetic audio. It checks that a failed later round retains the last successful trace and its own complete
  fit, reports the failure, and rejects the event. A failed first round retains its trace for inspection and
  returns no fit. The concurrent `PreparedFit` implementation and its eager/deferred equivalence tests are
  preserved. All 25 core tests pass on the integrated code, including curved-track and search-driver recovery.
  Core all-target Clippy with warnings denied, workspace formatting and the Rust bug scan also pass.
- Successful Open-Meteo pressure-level weather no longer waits for or requests unused radiosonde and surface
  fallbacks. If the preferred source fails, the two fallbacks still load concurrently with the same selection
  order and warning behavior. Five offline tests cover the preferred source and every fallback combination.
  Pinned formatting and source review passed; the new tests could not run after dependency OOM failures and
  execution-environment loss. No live-service latency claim is made.
- Measurement now computes profile-likelihood ranges and manoeuvre diagnostics only once, for its final
  accepted ridge trace. All refinement rounds keep the same robust point fits and model/band updates; the
  public fitting API still returns complete diagnostics. A failed later round retains the last successful
  trace with its own fit. Two synthetic regressions compare exact point estimates, trace arrays and all
  serialized fit fields against eager refinement. The diagnostic arithmetic is unchanged. These equivalence
  tests now pass as part of the 25-test core suite after recovery from the earlier dependency OOM and
  environment loss. The run used the pinned nightly with one build job and unoptimised dependencies;
  real-recording timings remain unverified.
- An explicit `locate --start` now limits archive-availability checks, weather retrieval and ADS-B downloads
  as well as the search. A broader `--dates` range no longer requires unrelated UTC-day archives, so a known
  recording clock can run with only its required days cached. Track padding and recordings crossing UTC
  midnight still request both days. The clock window must overlap the selected local dates, its tolerance
  must be finite and nonnegative, and unpublished coverage clips the actual requested window. An unusable
  metadata hint no longer creates an inverted search window; a metadata fallback reports the window actually
  searched. Four offline regressions cover day selection, midnight coverage, invalid clocks and metadata
  conventions. No new real-recording accuracy or timing claim is made.

### Representative commits

- [`3e62867`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/3e62867b3d5d278a8588bccf9528a43e5ebd99bb) Initial
  public import of the workspace: the `fdop` binary and the five `fdop-*` crates, 67 offline unit tests and the
  synthetic `selftest`.
- [`d79d90d`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/d79d90dc334099e9a4594bc28c0b1dea216c1a5c) Evidence
  calibration for tiny regions: when an event has fewer than 20 chance matches to calibrate against, a fit with
  chi ≤ 2 can stand in for the nats-over-chance test of a core match (section 11). The reference-case runs
  `ny9`, `md2` and `nassau3` used this code.
- [`593e41f`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/593e41fd673a9e026178cc31a63462ab36697c3c) README,
  AGENTS.md, this changelog, and a GitHub Actions workflow (later removed: the project uses dsr, see below).
- [`e872b1c`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/e872b1c001592b2d732d3bc49779a15c6b15238e) Recent
  recordings no longer fail on the newest UTC day. adsb.lol publishes each day a few hours after it ends, and a US
  local date runs into the next UTC day, so `--dates <yesterday>` used to stop with "no ADS-B data for UTC day(s)".
  `locate` now searches up to the published part and warns which days are pending.
  The same commit fixes two cache bugs:
  - a day streamed before its mlatonly (or prod) release existed was cached as complete;
  - an incomplete `releases.json` was never re-checked.

  It also adds the `truth` example, which lists the archived passes near a known place and clock.
- [`1f321cb`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/1f321cbcc9cc861a49eb2d12dce95716bd304fb5) Junk
  positions inside an archived leg no longer fake an unheard close pass. MLAT mis-solutions, or a second aircraft
  under the same ICAO address, can put isolated points kilometres off the real path. Track models are now built
  from each gap-free segment's longest physically consistent chain of points:
  - horizontal step ≤ v_lim·dt + 250 m, with v_lim = max(1.5 × median ground speed + 30, 80) m/s;
  - vertical step ≤ 30 m/s·dt + 120 m.

  Evidence: in the 2026-11-01 osprey-cam field test (below), a P28R leg with such points made a phantom pass
  300 m from the answer, and the unheard-pass gate failed. With the filter, the same point went from medium
  (margin 5.9 nats) to high (margin 8.3 nats). The reference case (`ny10`) is unchanged. The `truth` example gains
  `dump=<icao>`, which prints an aircraft's archived points and its track models' closest approaches. 2 new tests,
  70 in total.
- [`6c7f535`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/6c7f535a1eb8a19a51aba77387625add87266a32) Three silent fallbacks now put a warning in the report:
  - a default geoid height when the NGS lookup fails or the run is `--offline`;
  - terrain tiles that could not be fetched and were read as 0 m, with their count;
  - an event dropped to confirmer-only because its hypotheses did not fit the budget.

  `fdop fetch` now fetches only the published part of the archive, like `locate`. Before, it failed on a date
  that ran into an unpublished UTC day. The `--near` and `--cache` help texts now match the parser and the cache
  precedence. 1 new test, 71 in total.
- [`25f12ff`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/25f12ffa96af6411dbb7a3a177a9b514b11641b9) A
  streamed download whose server goes silent no longer hangs. `fdop fetch --dates 2026-11-01 --near CA` sat at
  0% CPU on open connections to the GitHub release CDN: the client's request timeout does not cover a streamed
  body. Each body frame now has a 60 s idle timeout, after which the download resumes with an HTTP `Range`
  request. 1 new test (a loopback server that stalls mid-body), 72 in total.
- [`852067a`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/852067a4442c5bf96da8ed1c0dd50216dc5b265d) The GitHub Actions workflow is removed. The project never uses GitHub Actions: its checks (rustfmt, clippy
  with `-D warnings`, the tests and `fdop selftest`) run through `dsr quality franken_doppler_finder`.
- [`4cb7aff`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/4cb7affc057fa9eabcc78d9cde8f8e0d310c2369) Unused dependencies
  dropped: `fsci-signal` leaves the build, and `fsci-runtime` and `fsci-opt` stop being direct dependencies where
  nothing used them.
- [`5770663`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/5770663ff5ec510421d38cf01504ccb84ffcdb8a) CLI
  fixes:
  - a date must start with its four-digit year: `09/08/26` used to parse as 26 August of year 9, and now gets
    "put the four-digit year first";
  - `fdop detect` no longer takes `--cache` and `--offline`, which it ignored;
  - the `--dates` help lists every accepted form;
  - a selftest that finds no candidate prints FAIL and exits 1 instead of 2.
- [`b2256c7`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/b2256c73df4fc170ecaa1ab280dd35eb8a5d1855) The detection cap
  (60 candidate curves) and the measurement cap (24 events) now put a warning in the report when they cut. Every
  reference run cuts both (82 curves, 32 strong flyovers). A state search whose answer reverse-geocodes into
  another state is flagged. A `locate` that stops with an error is recorded in the run ledger. 2 new tests, 74 in
  total.

  The caps themselves stay. A working-tree build that scaled them with duration gave the reference recording
  the ny10 answer. On the 3 h osprey-cam recording of 2026-10-31 it measured 72 events instead of 24, and a
  wrong answer graded low became a wrong answer graded **medium**, 103 km off. Its two core events were ones the
  old cap never measured, and its margin was 3.01 nats against the medium bar of 3. The medium bar does not grow
  with the number of events searched; raising the caps waits on that.
- [`532fb15`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/532fb15ab0d4daf2c6b7303d4ad89e78465d6384) `fdop doctor` prints an `[info]` line naming the Census gazetteer tables that are not cached yet. `--offline`
  needs them for place, county and ZIP regions and for the report's place names.
- [`77529e3`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/77529e368ec5c6b54508676b1352e918315d2892) When the answer's state comes
  from the gazetteer (offline, or when the Census Geocoder fails), the outside-state warning says it is an
  estimate, since only the Census lookup tests containment. A `locate` that fails without `-o` now records the
  default run directory holding its partial outputs.
- [`b92a799`](https://github.com/Dicklesworthstone/franken_doppler_finder/commit/b92a799ceca8f6b92b9ede73b718cd0d8807e8e9) A `locate` that fails
  without `-o` names its run directory in the error message, if it wrote anything there. README Troubleshooting
  covers the year-first date refusal, the cap warnings and the outside-state warning.

---

## Version Timeline

| Version | Kind | Date | Summary |
|---|---|---|---|
| `0.1.0` | Workspace version only (no tag, no GitHub Release) | 2026-11-03 | Initial public import: the full `fdop locate` pipeline, `detect`, `fetch`, `runs`, `doctor`, `selftest` |

### Reference-case runs

All runs use the raw recording from the source video (one hour) against the published answer
(40.876466, −73.524951). The distance is great-circle, from that answer.

| Run | Time | Arguments | Result | Off by | Radius | Confidence | Total |
|---|---|---|---|---|---|---|---|
| `ny1` | 09:12 | `--dates 2026-09-08 --near NY` | did not finish (hypothesis volume) | — | — | — | — |
| `ny2` | 09:25 | same | Old Lyme, CT | 116 km | 490 m | low | 167 s |
| `ny3` | 14:51 | same | Oyster Bay (town), NY | 843 m | 1,441 m | low | 607 s |
| `ny4` | 15:07 | same | Oyster Bay (town), NY | 831 m | 1,446 m | low | 300 s |
| `ny5` | 15:19 | same | Oyster Bay, NY 11771 | 129 m | 304 m | medium | 262 s |
| `ny6` | 15:27 | same | Oyster Bay, NY 11771 | 129 m | 304 m | medium | 264 s |
| `ny7` | 15:34 | same | Oyster Bay, NY 11771 | 129 m | 304 m | **high** | 212 s |
| `nassau1` | 15:50 | `--dates 2026-09-08 --near "Nassau County, NY"` | Oyster Bay, NY 11771 | 202 m | 304 m | low | 133 s |
| `md1` | 15:51 | `--dates 2026-09-07..2026-09-09 --near NY` | Southold, NY | 102 km | 377 m | low | 833 s |
| `nassau2` | 16:05 | `--dates 2026-09-08 --near "Nassau County, NY"` | Oyster Bay, NY 11771 | 344 m | 976 m (lower bound) | high | 119 s |
| `ny8` | 16:07 | `--dates 2026-09-08 --near NY` | Oyster Bay, NY 11771 | 383 m | 997 m (lower bound) | high | 273 s |
| `nassau3` | 16:38 | `--dates 2026-09-08 --near "Nassau County, NY"` | Oyster Bay, NY 11771 | 221 m | 292 m | **high** | 101 s |
| `ny9` | 16:41 | `--dates 2026-09-08 --near NY` | Oyster Bay, NY 11771 | 224 m | 292 m | **high** | 295 s |
| `md2` | 16:50 | `--dates 2026-09-07..2026-09-09 --near NY` | Oyster Bay, NY 11771 | 224 m | 292 m | **high** | 440 s |

Times are when each run finished. ADS-B was cached for every run after `ny1`, on an Apple M5 Ultra. Every wrong
answer was graded low. `nassau2` and `ny8` kept the R44 as a fourth match, and their radius touched the
refinement window's edge; the import's radius gate fails a radius that is only a lower bound. `nassau3`, `ny9`
and `md2` are the results on `d79d90d` (section 11). `ny10` repeated `ny9` on `1f321cb`:

| Run | Time | Arguments | Result | Off by | Radius | Confidence | Total |
|---|---|---|---|---|---|---|---|
| `ny10` | 17:56 | `--dates 2026-09-08 --near NY` | Oyster Bay, NY 11771 | 224 m | 292 m | **high** | 226 s |

### Field tests

Nine recordings from public YouTube live cams, 2–3 h each, all at sites with published locations. Each true
clock came from the stream's fragment timestamps. Each was run blind with
`fdop locate FILE --dates <local date> --near <state>`. The first six ran on working-tree builds made just before
`e872b1c` was committed, and all six again on `1f321cb`; the table gives both where they differ. The last three
ran on a build of the tree at `25f12ff`.

| Recording | Date | Result | Confidence |
|---|---|---|---|
| Osprey cam at the reference site (Oyster Bay, NY) | 2026-11-01 | Oyster Bay: about 150 m from the cam's geocoded street address, just outside the 147 m radius; start off by 0.33 s | medium before `1f321cb`, **high** after |
| Same osprey cam | 2026-10-31 | wrong: Commack, NY before `1f321cb`, Wethersfield, CT after | low |
| Railcam, Rochelle, IL | 2026-11-02 | wrong: Charrette, MO (about 400 km off) at first; Roscoe, IL (about 50 km off) on `1f321cb` | low |
| Railcam, Tucson, AZ | 2026-11-02 | wrong: Williamson, AZ (about 300 km off) at first; Wet Camp Village, AZ (about 140 km off) on `1f321cb` | low |
| Bird-feeder cam, Ithaca, NY | 2026-11-02 | wrong: Lincoln, VT (about 330 km off) at first; Hillsgrove, PA (about 120 km off) on `1f321cb` | low |
| Railcam, Plant City, FL | 2026-11-02 | no location (0 usable flyover events) | none |
| Railcam, Fullerton, CA | 2026-11-01 | no location (1 usable flyover event of 4) | none |
| Eagle cam, Duke Farms (Hillsborough, NJ) | 2026-11-01 | Hillsborough, NJ 08844, the right township: about 2.2 km from the property's entrance address. The nest position is not published and the grounds span about 3 km, so a smaller error cannot be scored. Start 5.3 s before the stream's first-frame stamp | low |
| Same osprey cam, a thin day | 2026-11-02 | wrong: Islip, NY (about 40 km off) | low |

Of the first six, one was located, at the site the reference recording also came from. Every wrong answer was
graded low. On `1f321cb` each wrong answer moved but stayed low. Each had only 1 of 2 core matches, and each margin
over the best different explanation was 0.4–2.1 nats. In Rochelle the first build's answer became the runner-up.
A low answer that moves between builds is what a chance match looks like.
The four other sites had only 0–3 non-jet passes within reach during their windows, and their detections were
mostly trains, idling locomotives, wind and traffic.

The last three:
- **Fullerton** had 13 non-jet passes within 3 km in its 3 h window, training traffic from an airport about 5 km
  away, but none was audible. The audio is high-pass filtered, −3 dB at about 125 Hz and falling 24 dB per
  octave. Relative to 200–300 Hz, 45–95 Hz is 20–40 dB down and 100–120 Hz is 8–13 dB down, so the
  fundamentals of slower propellers are gone and turboprop fundamentals (95–132 Hz in the reference recording)
  are weakened. Broadband wind and road noise fills 120–300 Hz, where the harmonics sit. Either could have
  hidden the passes; the audio cannot say which. Its 4 detections were trains and vehicles (one with a 42 m
  closest approach). An earlier version of this entry blamed wind and road noise across 50–300 Hz alone, but
  such noise raises the low band, and here 45–95 Hz is 26 dB below 150–600 Hz.
- **Duke Farms** had 16 passes within 3 km, but a wind-saturated microphone. All four matched aircraft (two core,
  two confirming) were real passes over the property, so the search found the right flights and clock and
  placed them loosely. Only 1 of 4 traces fit cleanly (chi 1.2; the others 10–12), and a C172 passed 604 m from
  the answer unheard. The margin passed at 8.7 nats; the core-match and unheard-pass gates failed, correctly.
- **The osprey cam on 2026-11-02** (15:45–18:30Z) had only 4 passes within 3 km, one of them close: margin
  4.8 nats, 1 of 2 core.

Neither dense-traffic site reached high: one was high-pass filtered under road noise, the other had a
wind-saturated microphone. Every wrong answer from a committed build is still low: nine across the field tests
and builds.

---

## 0) Method capture, before this repository

Starting at 04:39, the user had colsto's video ("I discovered a sound that leaks your exact location (and it's
everywhere)", https://www.youtube.com/watch?v=UytYrhYLOKI) downloaded, transcribed and analysed frame by frame,
and the datasets it uses researched. That pass produced the private `doppler-sounds-for-geolocation` agent
skill, outside this repository. It holds a Python reference oracle; method, physics, data-source and
countermeasure notes; and validation gates V1–V4 on the author's raw recording and the free adsb.lol data.

Those notes fixed the physics (the emission-time model and its closed forms at c = 343 m/s), the reference
answer, and the reference flights: a PC-12 and a King Air 350, 924 s apart.

At 07:03 the user asked for every step to be automated in high-performance Rust on the franken libraries and
asupersync, in this repository. The target: given a recording, a date range and a rough US region, produce a
latitude and longitude, a radius, a map, and the nearest town and ZIP code.

## 1) Workspace and foundations (07:32–07:48)

These are the Cargo workspace, the HTTP client and the shared types everything else builds on.

### Delivered capability

- **Workspace:** Rust 2024, resolver 3, pinned to `nightly-2026-08-31`; the `fdop` binary skeleton.
- **`fdop-http`:** an asupersync HTTP/1.1 client over rustls. It retries transient failures with backoff,
  resumes streamed downloads with `Range`, and reads several URLs as one stream. The `probe` example measures
  archive throughput.
- **`fdop-types`:**
  - WGS84, ECEF and ENU geodesy;
  - civil time and lenient ISO 8601 parsing;
  - the ICAO engine-class table (2,614 type designators);
  - the gzip `.fdtrk` track-store format (magic `FDOPTRK1`, 42-byte points).
- **`src/probe_deps.rs`:** written first to confirm the franken APIs. It was never declared in `src/lib.rs`, so it
  is unreferenced at import.

### Key files at import

- [`Cargo.toml`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/Cargo.toml),
  [`crates/fdop-http/src/lib.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-http/src/lib.rs),
  [`crates/fdop-types/src/store.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-types/src/store.rs)

## 2) Data layer: adsb.lol ingest and the track store (07:56–08:24, subagent)

This wave turns a ~4 GB global daily archive into a small regional store that the search can scan in
milliseconds.

### Delivered capability

- **Release discovery** per UTC day: `prod`, with `staging` as a fallback and `mlatonly` added. Split tar parts
  are concatenated into one stream.
- **Streamed ingest** of readsb `trace_full_*` members, parsed in parallel on rayon without extracting the
  archive. Jets are dropped and region and time filters are applied as each member is parsed.
- **`build_store`:**
  - merges feeds per ICAO address and deduplicates points;
  - splits legs on gaps and readsb new-leg markers;
  - corrects barometric to geometric altitude, from the leg's own offsets first, then regional medians.
- **Caching:** day stores are reused whenever their box covers the request. Multi-day windows merge legs across
  midnight.
- **Terrain and geoid:** AWS Terrarium elevation tiles with an offline fallback; the NOAA NGS geoid API with a
  −30 m default.
- **Examples:**
  - `ingest_ny`: the reference-case ingest;
  - `check_oracle`: interpolated positions of the two reference flights against the oracle;
  - `store_stats`.

### Key files at import

- [`crates/fdop-data/src/ingest.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-data/src/ingest.rs),
  [`build.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-data/src/build.rs),
  [`fetch.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-data/src/fetch.rs),
  [`adsblol.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-data/src/adsblol.rs)

## 3) Geo layer: regions, places, maps and reports (07:54–08:10, subagent)

This wave covers everything between a user's "somewhere near Oyster Bay" and the finished report.

### Delivered capability

- **The `--near` grammar:**
  - states and state lists, and CONUS;
  - Census places and counties;
  - ZIP codes (ZCTAs) and DC;
  - points with an optional radius, and S,W,N,E boxes;

  each with its UTC-offset range, DST included.
- **Place data:** the Census 2024 gazetteer, downloaded lazily; reverse geocoding through the Census Geocoder,
  falling back to the gazetteer's internal points offline. The headline reads "Town, ST ZIP (County)".
- **Static maps:** a pure-Rust static map on USGS Topo tiles, labelled with an embedded bitmap font, plus an SVG
  twin.
- **Reports:** HTML (Leaflet), Markdown and CSV, the tables built with frankenpandas.

### Key files at import

- [`crates/fdop-geo/src/region.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-geo/src/region.rs),
  [`geocode.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-geo/src/geocode.rs),
  [`staticmap.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-geo/src/staticmap.rs),
  [`report.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-geo/src/report.rs)

## 4) Signal core: from audio to fitted flyovers (08:31–08:52)

This wave finds inaudible curves automatically and measures them with honest ranges. It replaces the oracle's
hand-placed seeds.

### Delivered capability

- **`physics.rs`:** the closed-form emission-time model for a straight pass, plus the readouts used to seed
  fits.
- **`audio.rs`:** decoding through ffprobe and ffmpeg, plus parsing of `creation_time` and ISO 6709 location
  tags.
- **`spectro.rs`:** STFT on fsci-fft, row-median normalisation, and PNG rendering.
- **`detect.rs`:** a log-frequency matched-filter bank of emission-time templates over speed × distance, scored
  by the weaker of the approach and recede halves. It is followed by non-maximum suppression, harmonic grouping
  and coordinate-descent refinement.
- **`measure.rs` and `trace.rs`:** an adaptive STFT window (≈ 1/√ steepest slope), a model-guided ridge trace,
  and quality gates.
- **`fit.rs`:**
  - fsci-opt bounded trust-region least squares, with multistarts and soft-L1 then linear loss;
  - profile-likelihood ranges via an fsci-stats F test;
  - manoeuvre, side-disagreement and structured-residual diagnostics that widen the ranges.
- **`track.rs`:** velocity-Hermite ECEF track models, emission-time solves and CPA search.
- **The `detect_file` example.**

### Key files at import

- [`crates/fdop-core/src/detect.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-core/src/detect.rs),
  [`measure.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-core/src/measure.rs),
  [`fit.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-core/src/fit.rs),
  [`physics.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-core/src/physics.rs)

## 5) Search and the `fdop` CLI (09:01–09:31)

This wave joins measured events to flights and wraps the whole pipeline in one command.

### Delivered capability

- **`search.rs`:**
  - flight-centric hypothesis clouds;
  - a spatio-temporal pair join;
  - a fine grid with the exact emission-time model and a clock scan;
  - confirmers, the unheard-close-pass veto, and 25 m refinement with a Δχ² radius.
- **`pipeline.rs`:** `fdop locate` end to end. It derives the search window from local dates and the
  region's time zones, then writes the figures and reports.
- **The other subcommands:**
  - `ledger.rs`: the FrankenSQLite run ledger behind `fdop runs`;
  - `doctor.rs`: `fdop doctor`;
  - `selftest.rs`: `fdop selftest`, a synthesised two-turboprop recording with three silent decoys.
- **The `explain` example,** which scores named (event, flight) pairs at a point.

### Key files at import

- [`crates/fdop-core/src/search.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-core/src/search.rs),
  [`src/pipeline.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/src/pipeline.rs),
  [`src/cli.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/src/cli.rs),
  [`src/selftest.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/src/selftest.rs)

## 6) Scaling the search to a whole state (09:13–09:27)

The first state-wide run, `ny1`, did not finish. Jets were already dropped at ingest, so the 7,167 legs were all
tonal or unknown-type, and the problem was hypothesis volume.

### Delivered capability

- **The hypothesis and join layer was rewritten:**
  - hypotheses are compact (20 bytes of f32 each) with per-event and total budgets;
  - event selection and pair ordering account for cloud size;
  - a quick check runs on a precomputed ratio grid, with no cold emission-time solves.
- **Results:** the selftest still recovered the observer to 0.4 m. `ny2` then completed in 167 s but named the
  wrong place (Old Lyme, CT, 116 km off). The gates graded it low.

## 7) Weather-aware search (14:25–15:01)

The search moved from still air to the real atmosphere.

### Delivered capability

- **Atmosphere types** (`atmo.rs`): standard, uniform, gridded, scattered and surface-adjusted. Sound speed uses
  moist air; each path's speed of sound is a harmonic mean, and its wind a height average.
- **Propagation through a moving medium** in the track models. The fitted speed and distance are rescaled
  consistently, by λ, before they are compared with ADS-B. The medium is threaded through every search stage,
  and the selftest gained wind; it still recovered 0.4 m.
- **The weather chain** (`weather.rs`). A 64-location × 64-variable Open-Meteo request hung, so the chain became:
  1. a lean Open-Meteo pressure-level grid;
  2. IEM radiosondes, adjusted to surface observations in the boundary layer;
  3. surface values with a lapse rate;
  4. a 15 °C standard atmosphere.

  It runs in the background under a 150 s deadline.
- **Results:** `ny3` named the right town, 843 m off, with a 1.4 km radius at low confidence. `ny4` was 831 m
  off.

### Key files at import

- [`crates/fdop-types/src/atmo.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-types/src/atmo.rs),
  [`crates/fdop-data/src/weather.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-data/src/weather.rs),
  [`crates/fdop-core/src/track.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-core/src/track.rs)

## 8) Calibrated evidence and graded confidence (15:10–15:34)

The ranking moved from fit quality alone to evidence against chance.

### Delivered capability

- **A per-event chance-match null.** Evidence is measured in nats, with a margin over the best *distinct*
  explanation.
- **Refinement restricted** to well-locked, well-fitting events.
- **Confidence gates** that use the margin in nats.
- **Faster weather:** the three sources are queried concurrently, and failures are cached for 30 minutes.
- **Results:** `ny5` landed 129 m from the published answer, inside a 304 m radius, at medium confidence. `ny7`
  gave the same point at high confidence in 212 s.

## 9) Robustness runs and review findings (15:37 to import)

### Delivered capability and findings

- **Two robustness runs:**
  - `nassau1`, with a narrower region, found the right spot (202 m off) but graded it low: it kept a
    coincidental R44 helicopter pass as a fourth match;
  - `md1`, with a three-day window, named Southold, NY, 102 km off, and graded it low.

  Both are open problems, recorded as regression rows in `AGENTS.md`.
- **Labelled spectrogram figures:** the bitmap font moved into `fdop-types` so the figures could get time and
  frequency axes, and the report tables were reworked.
- **A read-only review** by the session that published the repository found seven defects. The builder
  confirmed all seven and fixed them before import, together with an eighth (see section 10).

## 10) Fixes and search revisions before import (15:52–16:33)

The builder reached a green checkpoint at 16:29: `cargo fmt --check`, `cargo clippy -D warnings`, the workspace
tests and `fdop selftest` (0.4 m) all passed. The gate rewrite landed just before the import snapshot at 16:34.
That snapshot passed fmt, clippy with `-D warnings`, and the tests again.

### Fixed

- **`--include-jets` removed.** It never worked: jets are excluded at ingest.
- **`--cache` on `runs` and `doctor`.** Both now read the same ledger `locate` writes.
- **`fetch --offline`** no longer calls the NGS geoid API.
- **Gazetteer path:** the doubled `gazetteer/gazetteer/` directory is gone.
- **Failed downloads:** `fetch_window` saves finished day stores when a stream fails, then reports the failure.
- **`doctor`:** the FrankenSQLite check is now a real write and read-back round trip.
- **`fdop detect`** writes `survey.png`, `e<N>.png` and `e<N>_trace.csv`, as its help text says.
- **Cache root:** the `fdop-data` examples and `fdop-geo` resolve it with `fdop_types::default_cache_dir`.
- **Lint:** the code is rustfmt-clean, and clippy passes with `-D warnings`.

### Changed (re-validated in section 11)

- **Lock pruning** now also drops unlocked *paired* events, then refits the clock. This targets nassau1's R44
  coincidence.
- **The margin's "different explanation"** now means a shared event matched to another flight, no shared
  match, or more than 5 km away.
- **Hypothesis budgets** are sized from physical memory (a tenth of RAM, between 200 M and 2 G). In md1 the true
  pair had been lost to the fixed 30 M per-event cap.
- **Fine-stage truncation** keeps the best cell of every flight pair first.
- **Misfit events** get a one-change-point tone model, for an RPM or power change during the pass.
- **Five gates instead of six.** "Core matches" replaces "events explained" and "curve fit". A core match has
  chi ≤ 4, its own clock within 4 s, and ≥ 2 nats over chance. Lock tolerance is capped at 4–6 s. The radius
  gate also fails when the radius is only a lower bound.
- **Reports:** reworked tables (winning matches, all candidate flights, calibration, atmosphere), and labelled
  axes on the figures.

### Key files at import

- [`src/pipeline.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/src/pipeline.rs)
  (the gates),
  [`crates/fdop-core/src/search.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/3e62867b3d5d278a8588bccf9528a43e5ebd99bb/crates/fdop-core/src/search.rs)
  (`hyp_budget`, `lock_tol`, the tone change)

## 11) Evidence calibration for tiny regions, and re-validation (16:35–16:51)

A county-sized region leaves some events with too few chance matches to calibrate their null, so a good fit
could not reach "≥ 2 nats over chance" and could not count as core. The builder's change to `evidence()`: when an
event has fewer than 20 null samples, a fit with chi ≤ 2 (close to trace noise) passes in place of the
nats-over-chance test. The core match still needs chi ≤ 4 and its own clock within 4 s. With 20 or more
samples, nothing changes. In all three runs below, both core matches also cleared 2 nats over chance.

### Re-validation

All three reference configurations were re-run on the import plus this change. All three pass the five gates at
high confidence, match N22NY (PC-12) and N501EX (C208) as the core pair, and use N93CQ (B350) as a confirmer:

| Run | Configuration | Off by | Radius | Margin |
|---|---|---|---|---|
| `ny9` | `--dates 2026-09-08 --near NY` | 224 m | 292 m | 8.5 nats, over PC-12 + PA-32 + P212 23.8 km away |
| `md2` | `--dates 2026-09-07..2026-09-09 --near NY` | 224 m | 292 m | 7.9 nats, over a PC-12 + PA-32 + SR22 130 km away |
| `nassau3` | `--dates 2026-09-08 --near "Nassau County, NY"` | 221 m | 292 m | 6.8 nats, over a PC-12 + S76 10.3 km away |

The R44 coincidence from `nassau1`/`nassau2` is gone, and the true pair now survives the three-day search that
`md1` lost. The county margin (6.8 nats) is the closest to its gate (6 nats).

### Key files

- [`crates/fdop-core/src/search.rs`](https://github.com/Dicklesworthstone/franken_doppler_finder/blob/d79d90dc334099e9a4594bc28c0b1dea216c1a5c/crates/fdop-core/src/search.rs)
  (`evidence`)

---

## Notes for agents

- **Chronology:** read the reference-case table. For the reasons behind each change, read sections 6–8. They
  are the history of the search.
- **Current behaviour:** the README is the contract, and its "Honest status" and "Known issues" describe the
  state at import (section 11 for the reference-case results).
- **Before changing detection, fitting or search:** reproduce the three reference configurations in `AGENTS.md`,
  and report all three, including regressions.
- **New entries:** user-visible changes go under "Unreleased", with live commit links.
