# franken_doppler_finder (`fdop`)

<div align="center">

[![Status](https://img.shields.io/badge/status-alpha%20%C2%B7%201%20real%20case%20validated-orange)](#honest-status)
[![Core](https://img.shields.io/badge/core-Rust%202024%20%C2%B7%20nightly--2026--08--31-b7410e)](#installation)
[![Runtime](https://img.shields.io/badge/runtime-asupersync%200.6-6f42c1)](#architecture)
[![Data](https://img.shields.io/badge/ADS--B-adsb.lol%20(ODbL)-2ea44f)](#data-sources)
[![License](https://img.shields.io/badge/license-MIT%20%2B%20AI%20rider-yellow)](LICENSE)

</div>

**Give `fdop` a recording, the day it was made and a rough US region. It finds the propeller aircraft you
can't hear in it, fits their Doppler curves, matches them against archived ADS-B flight tracks, and returns a
latitude and longitude, a confidence radius, a map, and the nearest town and ZIP code.**

```bash
git clone https://github.com/Dicklesworthstone/franken_doppler_finder && cd franken_doppler_finder
cargo build --release                  # rustup fetches the pinned nightly from rust-toolchain.toml
./target/release/fdop selftest         # offline known-answer run on a synthesised recording (needs ffmpeg)
./target/release/fdop locate clip.m4a --dates 2026-09-08 --near "NY"
```

A recording with no GPS tag and nothing recognisable in frame usually still carries the drone of light
aircraft passing kilometres away. Each pass leaves a falling tone whose shape fixes the aircraft's speed and its
closest distance. Two passes, with their real time gap, fix a place and a clock. Public ADS-B archives record
where every transponder-equipped aircraft was, second by second. `fdop` automates the whole chain, from
finding the faint curves in a spectrogram to naming the town.

> **Use it responsibly.** Only analyse recordings you made or have permission to analyse. The most useful
> application is defensive: checking whether your own footage leaks where it was recorded before you publish
> it (see [Protecting your own recordings](#protecting-your-own-recordings)).
>
> **Credit and affiliation.** The method comes from colsto's video
> ["I discovered a sound that leaks your exact location (and it's everywhere)"](https://www.youtube.com/watch?v=UytYrhYLOKI)
> (2026-11-02). colsto released no code; `fdop` is an independent re-implementation from the video. It is not
> affiliated with colsto, adsb.lol or any data provider named here.

### Companion skill

The [Doppler geolocation skill](https://jeffreys-skills.md/skills/doppler-sounds-for-geolocation?utm_source=github&utm_campaign=franken_doppler_finder) on Jeffrey's Skills.md teaches Claude Code, Codex and other coding
agents to run `fdop` on a recording and to check your own footage for location leaks before you publish it.
It needs a paid subscription; `fdop` works without it.

---

## Honest status

**Real-recording validation baseline:** the numbers below belong to the archived builds and runs named with
them. `main`'s code with the budget cap was replayed on the reference recording's five configurations and both feeder runs
(`*_cp`, 2026-11-06), and every row equals the measurement build's (`*_gc`) in every field but paths. None of them gives a start,
so the curve match is skipped there. `main`'s tip before the cap kept every right answer on the 15 development rows (5, all
high), gave no wrong one, and put none of the 42 no-answer runs at medium or high ([bench/PROTOCOL.md](bench/PROTOCOL.md)
Addendum 16). No accuracy or grade change is claimed from these.
The reference searches, the reference recording's two wrong dates and the Ithaca feeder were replayed on the
measurement build (`*_gc`), `9087ec4` (runs named `*_b1`), on the commit before it that added the knot rule and the curve match (`*_c1`), and on the build before the knot rule (`*_r5`). Between `*_c1` and `*_b1` no grade changed and no margin moved by more than 0.02 nats. Field rows replayed on those builds are in the [CHANGELOG](CHANGELOG.md). The row on the knot rule and the curve match names its own runs. Every other number in this
section comes from the archived `7e5cf3e` replays, which predate the moving-medium propagation correction, spatial
refinement, frequency calibration and robust tone fit. Those are not measured results for this code.

The archived three-day reference search (`r_md_gc`) exceeded its hypothesis budget for two flyovers.
It completed on the 32 GiB benchmark machine and reported high. Under the current grading rule, that same
search record has an incomplete comparison and would grade low. A new run on the reference recording,
its wrong dates and the field recordings is needed to measure current grades.

| Question | Answer |
|---|---|
| Does it run end to end? | **Yes.** `fdop locate` goes from a media file to a report with a map, a radius and a ZIP code. Every stage is automatic: detection, curve fitting, ADS-B download, weather, terrain, search, geocoding and reporting |
| Has it located a real recording? | **One recording, three ways, one area: high on all three.** The recording is the raw upload colsto published with the video: one hour of audio. Three configurations were tried: the right date across the whole state (`--dates 2026-09-08 --near NY`), a three-day window (`--dates 2026-09-07..2026-09-09 --near NY`), and a county (`--near "Nassau County, NY"`). All three match the same aircraft, a Pilatus PC-12 and a Cessna 208 as the core matches and a King Air 350 and a Robinson R44 as weaker ones, and land near the location published in the video. The county search is 270 m off, radius 406 m, margin 14.78 nats (`r_nassau_gc`). The state-wide search is 264 m off, radius 379 m, margin 12.79 nats (`r_ny_gc`). The three-day window is 263 m off, radius 388 m, margin 8.44 nats over a rival 119 km away (`r_md_gc`). Before measurement went past the old line they were 263–270 m off with margins 16.00, 8.12 and 8.19 nats (`*_b1`), and before the knot rule 263–270 m with 17.85, 8.64 and 7.21 nats (`*_r5`). The grades have moved between builds on this same recording: `7e5cf3e` gave high, medium and low at 271–306 m with a 304–316 m radius, and `d79d90d` gave high on all three at 221–224 m with a 292 m radius, the results shown in [See it work](#see-it-work). Each answer lies inside its own radius, and one reference point cannot say which of these estimates is best. The margin is not calibrated, so these grades are not a measured error rate ([Known issues](#known-issues)) |
| Has it been wrong? | **Yes, at low and at medium, and on `c2c7578` at high on a wrong date. `11313ba` was wrong at medium on a sealed set, from the curve match alone; the current code reports such an answer at low.** On the reference recording, earlier builds named Old Lyme, CT (116 km off) and later Southold, NY for the three-day window (102 km off); `9aeeb9a` put the county search 14.4 km off and the state-wide search 87 km off, both low, until the guided-peak fix. A complete comparison without the ridge check described below put the state-wide search 34.8 km off, low. In the field tests below, five answers are wrong on the validated `7e5cf3e` build, all low, and a sixth lands near its site, probably by chance. On `d55ef79` one of them was **medium**: a bird-feeder cam in Ithaca, NY placed on Long Island. The validated `7e5cf3e` build grades it low, 0.11 nats under the medium line, which is a narrow miss and not a fix. An intermediate build of the current refinement code graded it medium again, margin 3.10 (`f_feederwatch_b8`), because refinement raised the leader's score by 0.95 nats and left its rival's alone. `cb95fbb` compares the two at the same polish and grades it low, margin 1.81 (`f_feederwatch_r5`), and with the knot rule 0.75 (`f_feederwatch_c1`). The answer is still wrong. A working-tree experiment that measured more of a 3 h recording's flyovers also graded a wrong answer **medium** (103 km off; see [Known issues](#known-issues)), so medium alone does not prove an answer. A low grade does not mean wrong either: on `7e5cf3e` the three-day reference search landed 271 m off at low. All five runs with a deliberately wrong date grade low on the validated `7e5cf3e` build, but two came close to medium: one had both core matches and was 0.63 nats short, and one had a 5.49-nat margin but only one core match of two. On the current code the reference recording's two wrong dates stay low: 119 km off with one core match of three and a 2.00-nat margin (`n_ref_on_0907_gc`), and 104 km off with no core match of three and a 0.15-nat margin (`n_ref_on_0909_gc`). Before measurement went past the old line they were 138 km off with both core matches and a 0.61-nat margin (`n_ref_on_0907_c1`), and 73 km off with one core match of two and 0.35 (`n_ref_on_0909_c1`). Before the knot rule the first was 2.95, **0.05 under the medium line** (`n_ref_on_0907_r5`), and `a827820` graded it **medium** at 3.01 (`n_ref_on_0907_a82`), a wrong-date regression that `cb95fbb` removed only narrowly (CHANGELOG). The field rows replayed on `cb95fbb` so far stay low or give no location, though two wrong answers moved much further off: the feeder on a wrong date from 56 km to 326 km (`n_feeder_on_1101_r5`; 254 km, low, with no core match with the knot rule, `n_feeder_on_1101_c1`), and Rochelle from 36 km to 371 km (`f_rochelle_r5`). The [CHANGELOG](CHANGELOG.md) has every run. On the benchmark's sealed set E, `6914ab7` graded a marina **medium**, 8 km off, from the curve match alone on one heard pass ([bench/PROTOCOL.md](bench/PROTOCOL.md) Addendum 14); on the same set `dopplerprint` with a ground model was wrong at medium at another site, 14 km off. On the sealed set M, `b8abf86` and `11313ba` graded Washington Square, Manhattan **medium**, 5.9 km off, from the curve match alone with six passes heard ([bench/SET_M.md](bench/SET_M.md); [Known issues](#known-issues)). On `c2c7578`, the osprey cam's 11-02 recording searched on 10-31, one of the 33 runs with no right answer described below, grades **high**, 34 km from the cam, with all five gates passed and a 6.34-nat margin (`n33_c2c7578`). `c0204f6`'s code grades the same run low, and so does `c2c7578` with `8be452d`'s peak-chirp window factor taken out (`bis_o02_1031`; [Known issues](#known-issues)). With the [decoy-clock gate](#the-gates) it is low: its evidence, 18.41 nats, leads the same search at four decoy clocks by only 1.07 (`n1_dec1`). Treat **low** as "unconfirmed", whichever way it points |
| Is it tested? | **Offline unit tests,** plus opt-in FFmpeg/FFprobe integration tests: synthetic known-answer checks of detection, fitting, emission-time physics, track models and a two-flyover search, plus audio-track/channel selection, parsers, formats and a stalled download resuming over a loopback socket. See [Testing](#testing) for the latest checks and earlier validation. `fdop selftest` runs the real decode, detect, measure and search path on a synthesised recording |
| Has it located a recording it was not developed on? | **Two right answers, neither a clean test.** One is at the reference site, one is graded low, and both recordings informed the ridge check's line. Nine recordings from public YouTube live cams (2–3 h each, with published locations, and true clocks from the stream timestamps) were searched with only the local date and the state, and all nine were replayed on the validated `7e5cf3e` build. An osprey cam at the reference site, recorded on a different day with different flights, came out **high**: 223 m from the reference recording's published location, just outside its 214 m radius, with a 24.9-nat margin. The same cam on two other days gave wrong answers graded **low**, 152 km and 365 km off. An eagle cam at Duke Farms (Hillsborough, NJ) came out in the right township, about 2.3 km from the town centre, graded **low** (the nest position is not published, so a smaller error cannot be scored). The clock its answer implies is within 6.4 s of the stream's, from a search of the whole day, so that match is real whatever its grade: the low comes from a rival 140 m away. At five other sites, a bird-feeder cam in Ithaca, NY was placed on Long Island (338 km off) and a railcam in Rochelle, IL at Sycamore, IL (36 km off), both **low**, and railcams in Tucson, AZ, Plant City, FL and Fullerton, CA gave no location, because no event passed the quality gates. All but Fullerton held only 0–3 non-jet passes within reach. Fullerton (13 within 3 km) and Duke Farms (16) had more traffic but poor audio. Fullerton's is high-pass filtered at about 125 Hz, which removes or weakens the propeller fundamentals, under broadband wind and road noise; Duke Farms has a wind-saturated microphone. A tenth recording, a public eagle-nest live cam in Lee County, FL, recorded 2024-12-28, is the only one that did not inform the ridge check's line: searched across Florida it is wrong and **low** (135 km off), and searched in the county it lands about 4 km away, **low**, on two events. Its clock there is 55 minutes off the stream's, so the 4 km is probably chance and not a location: at the stream's clock one usable event matches an archived flight within 0.2 s, and at the two answers' clocks and eight other offsets none does. That rests on one event, and it leaves a coincidence unexplained: the state and county answers' clocks agree within about 2 minutes though they are about 135 km apart. Each answer's clock is a check the search cannot make on its own: the two real matches are within 6.4 s of the stream's clock, and the wrong answers are 53 minutes to 9.3 hours off. Using this takes care. `--start` means the exact start, `--clock-tol` defaults to 120 s and the search does not widen past it, so a start 10 minutes off excludes the true clock too. A start known to within 25 minutes with `--clock-tol 1500` would keep the true clock and exclude all of those wrong ones. What the search answers instead has not been measured |
| Do the knot rule and the curve match change this? | **Both do, on the development recordings with a known start. On the first sealed test the better build tied `dopplerprint`, and another was wrong at medium.** With the start given to the minute (±2 min) and a 25 km region whose centre is 10 km from the truth (the head-to-head benchmark's R2 inputs in [bench/PROTOCOL.md](bench/PROTOCOL.md)), fifteen runs on this code gave five right answers and no wrong one. They were the reference recording at 250 m, the osprey cam at 90 m, 110 m and 220 m on its three days, and Duke Farms within its 5 km limit, all graded high. None of the nine runs at wrong dates or wrong places was graded above low. Of 33 more runs with no right answer, none was above low on that code, but on `c2c7578` one is **high**, and the decoy-clock gate grades it low ([Known issues](#known-issues)). One would be medium on the trace search alone: the osprey cam's 10-31 recording searched on 11-02. The curve match does not stand there, and a medium needs it to, so it is low (CHANGELOG). That rule was written after seeing the same at its 11-01 search, before measurement went past the old line. On the benchmark machine the trace search gave two right answers on these inputs without the knot rule and four with it, and the pinned benchmark build `7e66501` gave one. Of the other four, the curve match stood at three and agreed with each, did not stand on the reference recording, and changed none of their grades. Since it profiles how far each recording hears (CHANGELOG), its margin over the best decoy on the osprey cam's three days rose from +9.2, +13.3 and +1.1 nats to +22.2, +21.4 and +5.3; it is unchanged at Duke Farms and went from −3.95 to −4.32 on the reference recording, and no grade changed. On the osprey cam's third day the trace search measured only the strongest 24 detections, 19 of which failed the quality gates, and its answer was 14 km off and low. The curve match stood near the cam and graded that day medium from its own place: 220 m off once it searched the whole kilometre around each of its starts, 240 m with the heard range profiled (CHANGELOG). Now that measurement goes down the list until 24 pass, the trace search itself lands 220 m from the cam with two core matches and a 23.16-nat margin, the curve match agrees, and the day is high. All fifteen recordings were used to develop these changes, and these runs (`f10` before that search fix, `disc_dev` with it, `r50_dev` with the heard range profiled, `fm` with measurement past the old line, `fh` with the two-pass rule below, the same in every grade and distance as `fm`) were on an Apple M5 Ultra with 256 GiB of RAM, not the benchmark machine. The benchmark's sealed set E is the first test, read on 11-05 ([bench/PROTOCOL.md](bench/PROTOCOL.md) Addendum 14). On its eight cases with these inputs, `9087ec4` gave one right answer, Olympia at 66 m (medium), and no wrong one: the same count as `dopplerprint`, so it did not beat it. `6914ab7` gave the same right answer and one wrong **medium**, a marina 8 km off, placed by the curve match alone on one heard pass. The curve match no longer stands on one heard pass (CHANGELOG). The pinned build gave no right answer. Set F, captured on 11-05, was read on 11-06 with these inputs and with no area ([bench/PROTOCOL.md](bench/PROTOCOL.md) Addendum 19): no tool was right on its ten cases. No `fdop` build asserted an answer, nor did `dopplerprint`, and `dopplertrack` was wrong once, so set F cannot tell the tools apart. On set E with no area (Addendum 21), `6914ab7` asserted nothing: it put Olympia 67 m off but graded it low, and `dopplerprint` was wrong once. `9087ec4` and the pinned build asserted nothing there either, and `dopplerprint` with its ground model declined all eight (Addendum 24). With only the date and the state (R1, Addendum 22), neither `6914ab7` nor `9087ec4` asserted anything on set E: both put Olympia 65 m off and graded it low, and `dopplerprint` gave no answer on any case. The pinned build and `dopplerprint` with its ground model asserted nothing there either, and no tool was right on set F with only the date and the state (Addendum 25). Sets G and H, live cams captured on 11-05 and chosen for aircraft passing within 3 km, were read on 11-06 with the R2 inputs ([bench/SET_G.md](bench/SET_G.md), [bench/SET_H.md](bench/SET_H.md)). Every registered build declined all three cases: the one where no aircraft passed, and the two that passed the hearing screen. That screen's tonal read was later found biased: against chance lines of passes as close, `fdop`'s own filter, aimed with the true passes, hears neither case's aircraft, and only band power hears one (Deerfield Beach). No true pass reached the detector's floor, so no build found a flyover to fit. Set I, three wildlife and nature cams with close traffic, was read on 11-08 with the R2 inputs ([bench/SET_I.md](bench/SET_I.md)). At Winter Park `dopplerprint` was right, 3.2 km off within the 5 km limit, and so was `9087ec4`, 1.3 km off at medium, so `9087ec4` tied it. The pinned build declined all three cases, and `a0795de` placed Winter Park 32 km off at low. No tool asserted anything on the other two cases or on the three wrong-date runs. Set J, live cams in large US metros away from busy airports, kept one case, a Chicago cam, and was read on 11-09 with the R2 inputs ([bench/SET_J.md](bench/SET_J.md)): no tool was right, every `fdop` build declined the case and its wrong-date run, `dopplerprint` asserted nothing, and `dopplertrack` was wrong on both. Set K, stationary field recordings in New York and Los Angeles whose descriptions give the site and the start, was read on 11-09 with the R2 inputs ([bench/SET_K.md](bench/SET_K.md)). `9087ec4` was right on two of its eight cases, at 137 m and 20 m (medium), and `3c51eae` on one, at 33 m (high), and neither asserted anything wrong on a case or a wrong-date run. `dopplerprint` was right on one case and wrong at high on one wrong-date run, and could not download the ADS-B archive for five cases (it reads only releases split into parts). With those days ingested by hand, as its documentation describes (a run registered before it ran), it was right on one more case and wrong at high on one more wrong-date run. That makes 2 right and 2 wrong, so `3c51eae`, right once, has fewer right answers on that reading, while `9087ec4` still has as many right and fewer wrong. `dopplertrack` was wrong on all 16 runs. The pinned build, `b759c6f` and `1dec7d6` asserted nothing, so each had fewer right answers than `dopplerprint`; `b759c6f` and `1dec7d6` put four cases within 256 m but graded each low. Set L, radio aporee field recordings with a logged place and start ([bench/SET_L.md](bench/SET_L.md)), found no case: of 1,838 recordings, two in a large metro reached the traffic screen, and neither had close traffic on record. Set M, six more New York field recordings from set K's screen, was read on 11-09 with the R2 inputs ([bench/SET_M.md](bench/SET_M.md)). `9087ec4`, `b8abf86` and `11313ba` were each right on one case, Fort Wadsworth, Staten Island, at 23 m and 32 m (high), and so was `dopplerprint` in each of its three regimes, at 19 to 36 m. `b8abf86` and `11313ba`, the same code with and without the null-tail limit, gave the same answer on all twelve runs, and both were wrong at **medium** on one case, 5.9 km off: the curve match stood alone, 0.2 nats over the best of its 48 decoy clocks. `9087ec4` asserted nothing else. `dopplerprint` was wrong at medium on one wrong-date run, and `dopplertrack` was wrong on seven runs and failed on five. Over sets J, K and M, `9087ec4` was right on 3 of 15 cases with no wrong answer, and `dopplerprint`, with its 2023 days ingested by hand, was right on 3 with 3 or 4 wrong, by regime. Without a start the curve match does not run (CHANGELOG) |
| What is not validated? | Any site other than the reference one; large US metros (on sets J, K and M the best build was right on 3 of 15 cases, and `11313ba` was wrong at medium on one, from the curve match alone, an answer the current code reports at low, [bench/SET_M.md](bench/SET_M.md); two further searches for such recordings, sets L and N, found none that passed every screen, [bench/SET_N.md](bench/SET_N.md)); low-traffic or rural sites (all four tried failed); following real passes steeper than 4 Hz/s (real ridges that steep exist in the recordings, but no event follows one, so that side rests on synthetic tests); CONUS-wide searches on real data; recordings outside the US; phone-call or heavily processed audio |
| Which code produced these results? | The `*_r5` runs used a release build of the commit that added this sentence, on `a827820`; the only difference is that the margin gate's text now prints two decimals, because 2.95 printed as 3.0 on a gate that failed. They are the three reference runs (`r_ny_r5`, `r_md_r5`, `r_nassau_r5`), two wrong-date runs (`n_ref_on_0907_r5`, `n_ref_on_0909_r5`) and `f_feederwatch_r5`, and the field runs named in the CHANGELOG. They ran one at a time on an Apple M4 with 32 GiB of RAM, with other jobs sharing the machine. The other replays used a local build of `7e5cf3e`, whose code is the same as `4b88d7c`: the earlier reference runs (`r_ny_s7b`, `r_md_s7b`, `r_nassau_s7b`), five wrong-date runs, all nine field recordings and the Lee County recording. The later verdict wording and high-pass warning changes were replayed without changing numbers or grades (CHANGELOG). Those ran on the same machine, two at a time; the Performance timings are separate runs with nothing else running. The older reference runs `ny9`, `md2` and `nassau3` used the second commit, `d79d90d`: the import plus a 5-line change to evidence calibration, which only matters when a region leaves an event fewer than 20 chance samples to calibrate against (CHANGELOG section 11). `ny10` repeated the state-wide run on `1f321cb` with the same answer. The field tests ran first on working-tree builds made just before `e872b1c` was committed, then all six again on `1f321cb`. The last three ran on a build of the tree at `25f12ff`. Before `1f321cb` the osprey-cam answer was the same point graded **medium**, and the four wrong answers named other towns, also graded **low**. See [CHANGELOG.md](CHANGELOG.md) |
| Is it fast? | **It depends on the search.** On an Apple M4 with the ADS-B days cached, the reference recording took 36 s for a county, 119 s state-wide and 356 s for a three-day window. A busy 3 h recording searched across a state took about 2 hours 40 minutes while another replay ran. Narrowing the region is the way to shorten a search. See [Performance](#performance) |

The real-recording evidence is limited to these replays: one recording that every build was developed on, and the
field tests. It does not establish the wind model's accuracy in the field. The search now compares every rival at its
default budgets, and none of these runs recorded a pair, fine or confirmation cut. Two findings came with that. A complete comparison reached false events, fits that join
two steady tones across an empty stretch, and they could decide the answer, so an event with no ridge through its
drop is now refused. That took the reference recording from 19 usable events on `d55ef79` to 4 on `7e5cf3e`, 3 on `9087ec4`, and 10 on the current code, which measures past the old line (`funnel.events_used`). A complete
comparison also finds more chance alignments, so margin does not separate right from wrong on these runs ([Known
issues](#known-issues)). The detection and measurement caps still cut on most of these recordings, with a warning.
Historical high grades from truncated runs are not evidence of the current grade.

---

## TL;DR

**The problem.** Light aircraft are everywhere, and their propellers and engines hum at steady pitches,
typically 80–500 Hz. As one passes, the Doppler effect bends that hum into a falling S-shaped curve. The curve
is usually inaudible under wind, voices and traffic, but it shows up clearly in a properly normalised
spectrogram. The height of the drop gives the aircraft's speed; the steepness gives its closest distance.
Locating a recording this way by hand takes a spectrogram viewer, a curve-fitting tool, a paid flight-data API,
custom search scripts and hours of judgement.

**The solution.** One command. `fdop` detects every flyover in the file, fits each with a physically correct
emission-time model, downloads the free adsb.lol archive for the dates, and searches every flight in the region
for the single place and recording clock at which two or more flyovers agree. It then checks that answer
against everything else in the recording and grades it.

### Why use `fdop`?

| Feature | What it means |
|---|---|
| **Fully automatic** | Media file + dates + region in; lat/lon, radius, map, town and ZIP out. No spectrogram reading, no seeds, no API keys |
| **Physically correct** | Fits the emission-time ("retarded") Doppler model, not the naive one. At 6 km the sound of closest approach arrives about 17 s after the aircraft was there, and the curve is asymmetric |
| **Weather-aware** | Speed of sound and wind come from Open-Meteo pressure levels or nearby radiosondes, averaged along each sound path |
| **Refuses rather than guesses** | Five gates grade every answer **high / medium / low**. One flyover, or no consistent flight pair, gives "no location" and exit code 1 |
| **Explains itself** | `report.html` shows a map, a heat map, ranked alternatives, per-event fits against the ADS-B prediction, the search funnel and the margin over the next-best explanation |
| **Free public data** | adsb.lol (ODbL), NOAA, USGS, Census and Open-Meteo. Everything is cached, so reruns work `--offline` |
| **One native binary** | Rust on frankenscipy (FFT, bounded least squares, F distribution), asupersync (HTTP over rustls), frankenpandas and FrankenSQLite. `ffmpeg` and `ffprobe` are the only external tools |

---

## See it work

The reference case: colsto's raw upload of the recording ([youtu.be/4CxVxuMVkMc](https://youtu.be/4CxVxuMVkMc),
the recorder's 1:00:00–2:00:00 window), searched across all of New York State with only the date given.

This section shows run `ny9` from an early build (`d79d90d`), kept for its complete walk through the stages. **The
current code does not reproduce these numbers:** the same search matches the same three aircraft, also grades high, and
lands 264 m off with a 379 m radius and a 12.79-nat margin, and also matches an R44 (`r_ny_gc`; 263 m, 397 m and
8.12 nats before measurement went past the old line, `r_ny_b1`; 264 m, 385 m and 8.64 nats before the knot rule,
`r_ny_r5`). `7e5cf3e` graded it medium, 271 m off, at 5.01 nats
([Honest status](#honest-status)).

```console
$ fdop locate ref_raw.m4a --dates 2026-09-08 --near NY -o runs/ny9
location   40.876388, -73.527613
radius     292 m  (high)
place      Oyster Bay, NY 11771 (Nassau County)
zip        11771
verdict    3 flyovers matched to N22NY PC12, N501EX C208, N93CQ B350 at one location and one recording clock (start 2026-09-08T20:17:29.254Z)
report     runs/ny9/report.html
map        runs/ny9/map.png
```

That is run `ny9` (2026-11-03), 224 m from the location published in the video. Its [gates](#the-gates), from
the run's `result.json`:

| Gate | Passed | Detail |
|---|---|---|
| core matches | yes | 2 of 3 matches locate the observer: e15 chi 1.21, trace 11.1 nats over chance; e20 chi 0.65, 3.9 nats. e16 (chi 5.59, 0.9 nats) is not core |
| clock lock | yes | each match's own best clock offset: e15 −0.2 s, e20 −0.2 s, e16 +2.8 s |
| margin | yes (historical gate) | evidence 39.2 nats vs 30.7 for the best different explanation (PC-12 + a PA-32 + a P212, 23.8 km away): 8.5 nats of evidence-score separation |
| no unheard close pass | yes | every much-closer tonal pass left a detection |
| radius | yes | 292 m |

The three matched passes. The fitted values come from the audio alone, in still air at 343 m/s; the search
rescales them for the real atmosphere before comparing them with ADS-B:

| Event | Heard CPA (s into file) | f0 (Hz) | Fitted v, d | Matched aircraft | ADS-B v, d at CPA | Role |
|---|---|---|---|---|---|---|
| e15 | 2155.8 | 112.79 | 140.5 m/s, 6,407 m | N22NY, Pilatus PC-12 | 136.8 m/s, 6,153 m | paired |
| e20 | 778.2 | 94.66 | 76.2 m/s, 7,374 m | N501EX, Cessna 208 | 81.0 m/s, 8,414 m | paired |
| e16 | 3074.2 | 131.99 | 95.4 m/s, 2,328 m | N93CQ, King Air 350 | 102.8 m/s, 3,483 m | confirmer |

In the search, the King Air's match uses the one-change-point tone model: its tone steps up by about 4 Hz
partway through the pass.

The search funnel for that run:
- 10,550 track models (from 7,167 ADS-B legs) in the padded state box;
- 24 flyovers measured, 14 used: 12 drove the pair join and 2 only confirmed;
- about 3.4 M joined place-and-clock hypotheses, after which the pair join stopped at its 3 M budget with 64 of
  its 66 event pairs done (reported in `funnel.truncated` and the warnings);
- 1.1 M passed the quick check and merged into 426 k cells, of which the best 4,000 were scored exactly and 535
  passed.

On that build, the same recording with a three-day window (`--dates 2026-09-07..2026-09-09`, run `md2`) gave the same point,
radius and flights at high confidence, with a 7.9-nat margin over a rival 130 km away. Searching only Nassau
County (run `nassau3`) gave a point 221 m from the published one, also high, with the same 292 m radius.

A known-answer check that needs no network:

```console
$ fdop selftest
selftest: PASS | error 2.4 m, radius 75 m, clock error +0.02 s, 4 events, flights ["ACE391", "A1DFEB"]
```

---

## How it works

### The physics

A propeller aircraft emits a steady tone `f0`. Sound leaves the aircraft at emission time `t_e` and reaches the
recorder `x` at

```text
heard time        t_r = t_e + |p(t_e) − x| / c
heard pitch       f(t_r) = f0 · c / (c + v_r(t_e))            v_r = radial speed, positive receding
```

For a straight pass at speed `v` with closest approach (CPA) distance `d`, the emission offset has a closed form
(`crates/fdop-core/src/physics.rs`):

```text
τ   = (c²u − √(c²v²u² + d²(c² − v²))) / (c² − v²),      u = t_r − t0e
t0r = t0e + d / c                                          the CPA as heard, later than the CPA itself
f_pre = f0·c/(c − v)    f_post = f0·c/(c + v)    slope at t0r = f0·v²/(c·d)
steepest slope, at t0e = f0·v²/(c·d) · (1 − v²/c²)^(−3/2)
```

The frequency calculation differentiates the closed-form emission time directly, evaluating one square root
per prediction instead of reconstructing the range with a second one. It agrees with the radial-velocity
form over the subsonic fit domain to floating-point roundoff.

The pitch drop sets `v`, the steepness sets `d`, and the curve's centre sets the heard CPA time `t0r`. Matched to
one flight, one flyover therefore puts the recorder on a line beside that flight's path, each point of it tied to
a different recording clock. Two flyovers, with the real time gap between them, intersect at a point and fix the
recording clock. Detection and fitting use still air at 343 m/s. The search uses path-averaged sound speed
and wind for each pass as a homogeneous moving medium. For `r = source − observer`, wind vector `w`,
source ground velocity `v_s` and acoustic travel time `T`, its predictions satisfy
`|r + w T| = c T` and `f/f0 = 1 / (1 + dT/dt_e)`. The emission-time solver uses that same derivative,
including crosswind displacement. This approximation does not trace refracted rays through atmospheric
layers. Physical aircraft speed and distance are converted separately to the equivalent fitted
coordinates; coarse hypotheses bound the possible distance scales before the observer direction is known.

The fitted still-air curve's centre is also converted to the candidate's moving medium.
With oblique wind it differs from the arrival of sound emitted at geometric closest approach,
and can even precede that emission time. The trace search uses the converted centre for
seeding, joint clocks, calibration, confirmation, refinement and matching detections to
otherwise unheard passes. Geometric CPA arrival timestamps in reports retain their physical
meaning. Moving or undeclared media examine the retained track spans beyond the former time
crops; this can add work, with the existing hypothesis budgets and truncation warnings.
The conversion is exact for constant velocity in a homogeneous medium and uses the local
CPA velocity on a turning track. It changes no measurement or confidence threshold.

For recorded flight tracks, an emission-time solve that fails to converge with Newton's method
retries inside a signed time bracket. A turning aircraft can otherwise make Newton alternate
between distant parts of its path even when the sound has one valid emission time. The retry
uses the same trajectory, atmosphere and Doppler derivative, requires an interior solution and
the existing reception-time residual, and rejects invalid propagation. Successful Newton solves
retain their original results.

### The pipeline

```text
 media file ──ffprobe/ffmpeg──► mono f32 @ 4 kHz
      │
      ▼  detect   1 s STFT, 35–1100 Hz ─► 48 bins/octave robust z-map (raised to a robust spread of
      │           0.5, at most ×4, when one loud pass compressed it) ─► matched-filter bank of
      │           emission-time templates over speed (40–175 m/s) × CPA distance (250 m–12 km);
      │           both halves of a pass must light up, so steady hum and clicks are rejected;
      │           a short pass heard too near the start or end for the 24 s templates gets a
      │           10 s one, on what the full bank left unexplained; a compressed image is scored
      │           once more, contrast first, for strong curves the rest left unexplained
      ▼  measure  per event: STFT window ≈ 1/√(slope at the CPA), at least 0.5 s, with a matched shorter
      │           window for frames steeper than that holds; model-guided ridge trace, bounded
      │           trust-region fit with multistarts and robust loss, profile-likelihood ranges,
      │           manoeuvre / side-disagreement / structured-residual warnings that widen the ranges;
      │           a fit with no ridge through its frequency drop is refused; a fit refused because its
      │           trace held one side of the pass is traced once more without the model
      ▼
 events (f0, v, d, t0r, each with a "generous" range)
      │
      │   adsb.lol day archives ─► regional track store     Open-Meteo / IEM radiosondes ─► air column
      │   AWS Terrarium DEM (z10, z13)    NOAA NGS geoid    Census region and time-zone tables
      ▼
 search   1. hypotheses: for every (event, flight), the ground points where that flight's CPA matches the
             fitted speed and distance, with the recording start each implies
          2. pair join: a spatio-temporal hash join keeps (place, clock) cells that two events share
          3. quick check, then a 100 m grid with the exact emission-time model and a 0.01 s clock scan
          4. confirmers (other events at the locked clock) and the unheard-pass veto (a tonal aircraft that
             passed much closer than anything heard costs evidence)
          5. evidence in nats against a calibrated chance-match null; margin over the best distinct rival
          6. refine the leader and its best rival below grid spacing; sample the 95 % Δχ² region on a 25 m grid (75 m floor)
      │
      ▼
 curve match  each logged propeller flight predicts one exact Doppler curve for a (place, clock): score the
              spectrogram along it against the same curve at other times, then run the same search at 48
              decoy clocks; the answer stands only if it beats every one
      │
      ▼
 decoy clocks  a high or medium trace answer from a --start or creation_time window: the same locate
               again with that window moved by −2, −1, +1 and +2 steps (1 h for --start); the answer
               must lead the best of them by 3 nats, or it becomes low
      │
      ▼
 gates ─► confidence ─► reverse geocode ─► map.png / report.html / report.md / result.json ─► run ledger
```

### The gates

When archive availability cuts off part of the active recording-start window, the remaining candidates can earn at most low confidence. A missing day that only shortens the extra track padding leaves this gate open. The active window follows the explicit start, the metadata hint, or the full dates used for that attempt. In `result.json`, `extra.archive_clock_coverage` gives the requested and searched analysis-start bounds in Unix seconds and lists the pending UTC days. An audio-only refusal that skipped the flight search omits this field.

A trace comparison with documented unreadable ADS-B trace members can report at most low confidence. Those members could contain competing flights. The shifted-clock check skips incomplete control catalogues and tries replacement clocks. A curve match with unreadable catalogue members keeps its scores in `curvematch.json`, records `catalogue_parse_errors`, and cannot certify the location. Older catalogues with no recorded error count retain their existing behavior.

| Gate | Passes when |
|---|---|
| core matches | At least two matches must qualify. Each needs chi ≤ 4 and its own best clock within 4 s. A calibrated trace must beat chance by ≥ 2 nats. With fewer than 20 chance samples or no calibration, the stricter chi ≤ 2 fit can qualify instead. Each match’s `core_basis` records which rule it met, including whether calibrated evidence came from the empirical sample or its fitted tail. Older reports retain an unspecified basis. |
| clock lock | every match has a finite independent clock fit covering at least 60% of its trace, and its best supported clock is within its timing tolerance (clamped to 4–6 s) of the shared clock. An unavailable offset fails the trace clock-lock gate |
| margin | the search completed its configured comparison and the answer beats the best *different* explanation by ≥ 6 nats or no rival survived. A memory budget that prevents an event from seeding a possible pair fails this gate, as does a pair, fine or confirmation comparison cut. A rival is different if it matches a shared event to another flight, shares no match, or lies more than 5 km away. Both are compared at the same polish (below) |
| no unheard close pass | no supported tonal aircraft passed much closer than the heard ones without leaving a detection; its closest approach must be interior to the archived track and its surrounding reports at most 90 s apart |
| radius | the 95 % radius is ≤ 1,000 m, its contour is sampled by the grid, and it does not reach the refinement window boundary |
| curve match | listed when the [curve match](#the-curve-match) stands: an asserted trace answer is within 3 km of it, and the curves support the trace answer's exact place and recording start under the common-point checks below. Also listed, failed, on a medium answer when the curve match ran with enough decoy clocks to judge (40) and stands nowhere |
| measurement line | listed, failed, only on a medium answer that rests on a core match measured past the old line (a detection score under 4.5, past the strongest 24, found only on the contrast image, from a faster supplemental seed, or recovered from a harmonic after its primary failed) when no curve match ran with enough decoy clocks to judge it |
| decoy clocks | listed on a high or medium answer from the trace search when `--start` is given or the answer came from the file's `creation_time` window: `locate` runs again with that clock window moved by −2, −1, +1 and +2 steps (the next of ±3 and ±4 steps when a window would leave `--dates`), and the answer's evidence must lead the best decoy's by ≥ 3 nats. A step is whole hours, at least the window's width plus 10 minutes: 1 h for `--start`. Four complete decoy comparisons are required. An archive-clipped clock or a truncated trace comparison is skipped and the next eligible shift is tried |

Refinement uses the grid to find a basin, then improves the observer position with a bounded continuous
search that evaluates the same physical trace model at every proposed point. The grid spacing controls
contour sampling, not the number of decimal places permitted in the location. The pilot used to estimate
event noise is also polished, so grid quantization is not mistaken for excess measurement noise.

The contour is checked both at grid nodes and at continuously profiled minima on all four window edges.
This catches thin, rotated uncertainty regions crossing between edge nodes. Refinement widens and recenters
the window when the contour reaches a boundary; if it still reaches an edge after the available expansions,
the radius remains a lower bound. If no grid node samples the contour, refinement recenters and halves the
grid spacing instead. A still-unsampled contour fails the radius gate. Radius padding uses half a cell's
diagonal, and the systematic floor remains 75 m. Sub-metre numerical convergence in synthetic cases is not
a claim of sub-metre accuracy for recordings.

Refinement estimates each event's excess noise once from a pilot fit and holds those scales fixed, including
when the window expands. The shared recording clock, best location and confidence contour all minimize the
same weighted trace objective. This prevents a noisy pass from pulling the reported position under one
weighting while the radius describes another. The radius remains conditional on the flight assignments and
propagation model; this numerical consistency does not calibrate the search-wide confidence grade.

When broad fitted timing intervals reach the shared clock scan's 400-cell limit, continuous
refinement covers the actual spacing between those cells. It no longer confines the optimum to
the nominal 0.25 s neighbourhood of a sample when the samples are farther apart. Narrow timing
windows keep that original scan first; a successful fit retains its evaluation sequence.
The scan budget and confidence gates are unchanged.

Trace scoring retains the original least-squares tone fit and also tries a robust emitted-tone estimate
from the median of observed frequency divided by predicted Doppler ratio. The alternative is used only
when it improves the same capped residual objective. This prevents a minority of stray ridge points from
shifting the fitted tone enough to escape the existing outlier trim. Tone bounds, missing-coverage penalties,
the raw RMS diagnostic and the core-match thresholds remain in force.

For an event already allowed one engine-tone change, the scorer also robustly refits each
side of the existing selected split. A real power change can otherwise broaden the initial
residual mask enough that stray ridge points bias both tones and reject the correct flight.
The alternative must improve the same capped objective, and a segment whose trim rejects
no observations keeps its original coefficient exactly. If those side masks reject observations,
one additional prefix-sum scan can also recover a split displaced by a burst of stray ridge points.
It retains every original candidate, the original split limits and the initial inlier mask;
the recovered proposal must improve the same score across all original points. Masked and
missing observations still pay their original penalties. Source-tone bounds, coverage penalties
and confidence gates are unchanged; chance calibration uses the same scorer.

A still-air fit's reference tone can differ from the aircraft's physical source tone in wind.
For each candidate flight, trace scoring converts the fitted tone and its permitted interval into
source-frequency units using the same path medium and aircraft velocity as its Doppler prediction.
The conversion is exact for straight, constant-velocity motion in one homogeneous medium;
using the local closest-approach velocity on a turning track remains an approximation.
It applies to quick and exact scoring, chance calibration, confirmation, independent clock checks
and refined matches, including the allowed tone change for model-misfit events.
Calm-air intervals stay unchanged. This preserves the existing tolerance instead of discarding
a physically supported windy pass because its source tone lies outside the unconverted interval.

The measurement-to-search handoff also retains the fitter's generous tone profile.
The permitted interval is centred on the best fitted tone and is the smallest symmetric
one containing both that profile and the existing minimum allowance of 4 Hz or 4% of
the best fitted tone, whichever is larger.
A short observed arc can support physically different tones beyond that minimum; those
alternatives now reach exact scoring and confirmation. A tightly constrained profile
keeps the original allowance exactly. This changes no residual, coverage or confidence
threshold, and the candidate's wind conversion still applies to the whole interval.

The speed and distance intervals from a still-air fit also require separate wind conversions.
Exact candidate checks now predict both fitted quantities from the aircraft's physical CPA and
compare them with the measured intervals. A common first-order factor could exclude the true
aircraft even when its propagated frequency curve fitted exactly. Before an observer is known,
hypothesis generation prunes only with conservative bounds certified by the complete weather
provider. A column sampled beneath the aircraft may propose a location, but cannot exclude an
observer in another column. Each candidate then uses its own medium for speed, distance and
recording-clock checks. Without a certified envelope, the finite requested region bounds the
cross-track scan. Uniform calm arithmetic, search budgets and confidence thresholds retain
their existing behavior. The conversion is exact for constant velocity in
homogeneous wind; using a local tangent and sampled weather on a turning or spatially varying
path remains an approximation.

Between stored Doppler predictions, the search uses a four-point cubic on a finite, monotone stretch,
bounded by the two bracketing predictions. This reduces curvature bias for close, fast passes without
additional emission-time solves or a denser table. Boundaries, turns, plateaus and gaps retain the linear
fallback; missing bracketing samples remain missing.
Each prediction grid now prepares its monotone intervals and cubic differences once, then reuses them
through the repeated recording-clock fits. This costs 16 extra bytes per interval and preserves the
original interpolation values and fallback rules; it does not change the search grid or scoring model.
When a recording-clock window extends beyond a flight's possible arrival times, grid construction
skips emission solves outside conservative support bounds. The upper travel-time bound encloses the
interpolated trajectory and follows the same wind propagation calculation; both ends include the
solver's existing residual allowance. Uncertifiable bounds retain the ordinary solver. The original
grid nodes, missing samples and interpolation rules remain unchanged.

The reported candidate is regenerated at the refined position and its fitted recording clock: terrain
elevation, trace fits, independent clock checks, core matches, unheard close passes, evidence and the final
margin all refer to that same solution. A locating match may sit up to 5 % past its distance or speed bound, the
slack hypotheses get: those bounds limit the search, and the trace fit is what scores the match. If a locating match
still fails reevaluation, the coherent coarse candidate is retained with a warning and no refined radius. A changed
ranking causes the newly promoted leader to be checked and refined before reporting it.

Refinement's shared-clock fit retains the requested recording-start window, including the
search's existing one-second numerical allowance. When event-implied clock intervals do not
overlap, an ungated contour evaluation can still profile a local clock inside that window;
it cannot reopen a clock outside the prior. This prevents parallel flight paths from recovering
an otherwise excluded position/time trade. Geometry and trace support remain ungated while
profiling the contour, and reported candidates still pass the normal reevaluation checks.

The rival is the different explanation with the smallest comparable score gap: refined scores when both
refinements succeeded, or both fine-grid scores otherwise. The search attempts refinement for that rival too,
then checks whether another explanation now gives a smaller comparable gap. Each candidate is attempted at
most once. A rival that overtakes becomes the answer with its own radius. When either side cannot be refined,
`margin_basis` in `result.json` reads `fine_grid`; the answer still reports its coherent position and evidence.
The reported rival can therefore differ from the runner-up in current-score order.

Effective trace counts use the observed union of six-second correlation supports, rather than counting the
elapsed time across silent gaps. Duplicate samples and denser resampling do not add independent information,
and the count cannot exceed the points retained for scoring. Six seconds remains an assumed correlation
length; these counts are not an empirical covariance or coverage calibration.

Fit intervals profile each reported coordinate directly: speed, distance, emitted tone and the heard
closest-approach time. The heard-time profile fixes received CPA time, refits speed and distance, and
solves the emitted tone analytically. It keeps the original emission-time bounds through the corresponding
distance constraints. This prevents a valid recording clock from being discarded because timing uncertainty
was inferred only from the nuisance fits along the speed and distance profiles. The F cutoff and generous
floors are unchanged; the extra profiles run once on the final retained trace.

Every solution accepted during any of these profiles also contributes to all four reported
coordinate ranges. A speed or distance sweep can reach its search bracket while another
profile finds an accepted slower, closer geometry beyond that sweep's interval. Retaining
that geometry prevents the exported search bounds from discarding an explanation already
admitted by the fit. This adds no solver calls and leaves the best fit, cutoff and generous
floors unchanged. Wider bounds can admit more downstream candidates under the existing
search limits; they do not establish a globally complete or calibrated confidence region.

**High** confidence needs every gate. **Medium** needs two core matches, clock lock, and a margin of at least
3 nats (or no rival), also with no recorded comparison cut. Everything else is **low**. The full gate details
are in `result.json` and `report.html`. An incomplete comparison still reports its observed numerical gap,
labelled provisional: an unchecked rival can increase its score or overtake the leader. These gaps are
evidence-score differences, not calibrated likelihood ratios or a correction for searching many events.

The curve match then reads the recording a second way, independent of the traces. Where it stands it can raise a
low trace answer that lies inside its radius to **medium**, provided the curves also support that trace answer's
exact place and recording start and the trace comparison completed. A cut leaves the grade low because a rival
may still outrank the candidate both readings support. The matcher scores that common point with its existing bank and catalogue,
fixing the shared clock while retaining normal penalized per-pass timing slack. It must hear two independently
credited flyovers, beat the same best decoy, and remain within the existing 3-nat evidence tie. This allows a
physically supported trade between nearby positions and recording times; it adds no arbitrary clock-difference
cutoff. The verdict reports the common-point evidence and the two recording starts.

For a low trace answer without that common-point support or outside the curve radius, or when the trace search
found nothing, the answer is the curve match's own place at **low**, and the verdict says it comes
from the curve match alone. Its decoy clocks test the recording's clock, not its place: on the right date a place
near the aircraft heard can beat every decoy clock. Before this rule such an answer was medium, and on the
benchmark's set M it put Washington Square 5.9 km off ([Known issues](#known-issues)). It does not stand on one
heard pass: one pass's Doppler curve fixes when and how close it passed, which leaves place and clock free to trade
along its track, and its decoy test checks the clock, not the place. That rule was added after a curve match on one
heard pass graded a marina medium 8 km off on the benchmark's sealed set E (CHANGELOG).
Where it stands more than 3 km from a high or medium answer, or cannot support that answer's exact place and
recording start, that answer becomes **low**. It never makes an answer high. Where it ran with at least 40 decoy clocks
and stands nowhere, a **medium** trace answer becomes **low**. The medium grade's margin has no calibrated
false-alarm rate. The curve match's decoy test has one: with a wrong date or place, the real window is one of at
least 41 interchangeable clocks, so it stands by chance about once in 41 at most. This rule was added after a
wrong-date run graded medium at a wrong place (CHANGELOG), so its effect on the development recordings is not a
test. An otherwise high answer keeps its grade when the curve match stands nowhere. Where the curve match does not run or has too few decoy clocks, the grade
is the trace search's, except that a medium answer resting on a core match measured past the old line (below)
becomes **low**: nothing calibrated then checks that the extra events did not just give chance more to work with.

A high or medium answer from the trace search then meets its **decoy clocks** when its clock window was narrow:
given by `--start`, or by the file's `creation_time`. `locate` runs again four times with that window moved by −2,
−1, +1 and +2 steps, each into `decoy_clock_<shift>h/` inside the run directory. A step is whole hours, at least
the window's width plus 10 minutes, so no decoy window reaches the true start: 1 h for `--start`, and 2 h for a
one-hour recording's `creation_time` window, which spans the recording. A decoy draws no figures or map and looks
up no place name online. Each shift keeps the width of the start window actually searched, including a primary
window narrowed by the dates or by archive publication. A control can count with no candidate when its shifted
clock was fully covered and its trace comparison finished. Such an empty control contributes zero nats even when other controls find candidates with negative evidence. A nonfinite candidate score makes the control unusable. The gate records skipped shifts and their reasons,
tries the remaining shifts, and grades the answer low if fewer than four complete comparisons remain.
Hours off, no true pass lines up, but the recording, the place and the day's traffic are
the same, so the best decoy shows how much evidence chance fits to this recording's sounds reach there. The answer
must lead each completed control by 3 nats, the medium margin line, or it becomes **low**.
When both clocks use refined evidence, the gate compares their refined scores. When either clock uses fine-grid evidence, it compares both winners at their fine-grid scores. The report shows the scores and basis for each nonempty control. The margin gate cannot see this, because it
compares explanations at one clock. The gate was added after a wrong date graded high on `c2c7578`
([Known issues](#known-issues)), so the development rows are not a test of it. On them it lowers that run and keeps
every right answer: the five lead their decoys by 14.0 to 67.8 nats, the wrong date by 1.07 (`ab_c2c7578_dec1`,
`n1_dec1`). The decoys run without the curve match, which the gate does not read. Before sharing the audio
analysis, the four added 4 to 9 minutes to an answer on the development rows, with the same evidence as with
the curve match on (`ab_dec1_dec2`, `n1_dec2`).
On copies of two development recordings given their start as `creation_time` instead of `--start`, both answers
stay high, leading decoys at 2 h and 3 h steps by 13.96 and 7.54 nats, and all six runs at wrong places stay low
(`ct_dec4`). A search of the full dates, with neither or after the `creation_time` window found nothing, runs no
decoys: it already compares every clock in the dates.

All four decoys now borrow the original recording's decoded duration, detections and measured events, including
their traces and spectrograms. Probing, decoding, survey generation, detection and measurement run once; the
large event spectra are shared without copying. Each decoy still checks its own archive availability and loads
its own flight tracks and atmosphere, rebuilding wind-dependent speed gates before searching. Audio warnings,
event IDs, measurement provenance and the independent-event limit are preserved. In each decoy's `result.json`,
`extra.audio_analysis_reused` is `true`, and `decode_s`, `detect_s` and `measure_s` are zero; an ordinary run records
`false` and its actual stage times. The search and confidence rules are unchanged. Overall time savings depend
on how much of a run is spent analysing audio; the historical timings above are not measurements of this reuse.

### The curve match

The trace search can use only a pass whose ridge it measured; a ridge too faint to trace, or one that crosses
another, adds nothing. The curve match asks the question the other way round. If the recording was made at this
place with this clock, every logged propeller flight predicts one exact Doppler curve: is there energy along it,
more than along the same curve at other times? Scoring logged flights along their curves with one shared clock,
and checking the result against flights from other times, follows
[`dopplerprint`](https://github.com/Hexay/dopplerprint) (MIT, © 2026 Henry Alexander). `fdop` reimplements it
in `crates/fdop-core/src/curvematch.rs`:

- **Image.** A 1 s STFT at 0.5 s hops on 48 rows per octave, each row standardised against its own running low
  quantile over 60 s and clipped, then a weighted comb over the first six harmonics.
  Wholly zero PCM windows do not enter the running background floor or row spread and carry
  zero curve evidence. Partial windows remain observations, and no recording time is removed.
  The comb retains the full analysed received-frequency band. An approaching high-tone fast pass is
  no longer cropped merely because its received frequency exceeds 2.2 times the maximum emitted tone.
- **Bank of curves.** On a log-frequency axis a constant-speed pass is one fixed path for each (speed, distance),
  and the emitted tone is only a row shift, so one sweep per path scores every arrival time and tone. That
  path's scores at observed arrival centres are its null: a lookup becomes a p-value, then an e-value.
  Wholly zero PCM centres supply neither null samples nor chance-tone counts, so an empty lead-in
  or tail cannot dilute those distributions. Every frame remains available to the actual scorer,
  with its original coverage and normalization. Both halves of a pass must light up.
  The default speed bank keeps its original eleven rows and adds two 20% steps, about 208 and
  250 m/s. The existing 15% trajectory allowance then includes the detector's 215–263 m/s fast
  passes in both coarse voting and exact scoring. Each emitted-tone hypothesis independently
  needs at least 25% of the full squared weight on each half within the time/frequency image;
  an out-of-band neighbouring tone cannot discard its usable pixels. Reused range-difference
  buffers accumulate clipped coverage, while fully covered paths keep scalar normalization.
  The bank's inverse-range weights use the aircraft's position at retarded emission time,
  matching the physical amplitude convention of exact trajectory scoring. The received
  frequency and the distance weight therefore describe the same emitted sound.
  Real windows, null calibration and decoy windows all use this same scorer.
- **Tone by type.** For common propeller types a tone the propeller can make (blades × rpm / 60, from typical
  published figures) earns more and other tones less. The weights are divided by where this recording's best
  tones fall with no weighting, and scaled to average one over those tones, so they do not favour every flight.
  Weighing against a flat spread instead credited every flight at every clock on rumbling audio, because the
  rumble sits where the propeller tones are. The decoy clocks are weighted the same way.
- **Search.** Flights vote for (place, clock) cells 200 m apart. The best 16 places are rescored with the exact
  curve (the real trajectory, emission-time solve, modelled wind and sound speed).
  The coarse vote uses the same terrain and microphone position as its reported latitude and longitude.
  A retained CPA queries the atmosphere at that observer and the actual source/receiver heights.
  In wind, its locally straight frequency curve is mapped to the existing bank's equivalent
  speed, distance and heard centre; correcting travel time alone would leave the wrong shape.
  Its coarse lookup also shifts the physical source-tone interval into that equivalent
  curve's frequency rows. A valid source tone near either end of the default 40–350 Hz
  interval can otherwise leave the unshifted bank before exact scoring. Each pass uses
  its own quantized wind offset and the original number of source-tone rows, with a null
  calibrated for that lookup. Required offsets are collected across both real and decoy
  passes; extra frequency rows are shared across offsets of the same shape. The original
  source-tone histogram, type prior and exact-score null remain unchanged, and calm paths
  retain their original coarse surfaces. Quantization uses the supplied image's resolution.
  Calm paths use that observer's sound speed for both bank geometry and arrival time, so a
  regional reference column cannot select another template or shift the recording clock.
  This mapping changes which supported candidates reach exact scoring; exact trajectory
  scores, amplitude weights, nulls and decoy gates retain
  their existing models. It assumes a homogeneous path-averaged medium and local constant velocity.
  The grid bounds the geographic box's ellipsoid projection, keeps a centre point on narrow axes, and
  includes a one-cell fringe clipped onto the boundary. Small boxes and long, thin regions therefore
  retain searchable locations at their edges instead of losing them to a tangent-plane approximation.
  At each selected place,
  positive local peaks in the clock votes, including tied plateaus, supply alternative recording times.
  Exact evidence ranks the centres for spatial refinement. Each centre awarded an existing refinement
  slot tries its winning exact clock first, then the other positive clock peaks across that same disc.
  Final evidence after physical fitting chooses the clock, so a weaker clock at the centre can win at
  a nearby observer. Centres outside that budget retain their original centre scoring and polishing.
  Initial centre scoring and rejected-centre disc recovery skip a later clock sweep only when every
  in-window timestamp was already covered on the same clock lattice by successful sweeps. Eligible
  centres keep every seed through refinement: their exact centre winner can move the disc's search
  clock, so coverage inferred from the requested seeds would incorrectly hide unsearched timestamps.
  Each of the best 4 places stands for every place within 1 km of it, so every point of that disc is scored
  on a 100 m grid before it is climbed to 25 m. A close pass with no energy costs evidence, as in the trace
  search, and one audio event can credit only one flight. This recovers clock alternatives at selected
  places; the existing spatial shortlist still limits which places reach exact scoring.
  A selected centre that fails exact scoring can still hide a supported point in that disc,
  for example where fine terrain differs from the coarse model. After preserving every
  successful centre's rank and refinement allowance, otherwise unused refinement slots
  try rejected centres in coarse-vote order. Each retained disc tries the same positive
  clock peaks as its centre, starting with the original coarse clock and skipping fully
  covered clock sweeps. Recovered candidates are compared after their physical fit, since
  that fit can lower evidence. Clock alternatives can add work inside these spatial slots.
  Failed discs consume slots too. The same disc search runs for real and decoy windows; region,
  physical reach, hearing thresholds and the four-place refinement budget remain in force.
  If two trajectories initially prefer the same bright tone, the original strongest-tone assignment
  finishes before recovery looks for a distinct, unclaimed peak for the rejected trajectory. A recovered
  peak must clear the existing 6.9-nat heard threshold and timing penalty, with the same coverage, type
  prior and null. Peak qualification includes claimed neighbours, so the shoulder of an owned ridge
  cannot become a new tone simply because the ridge itself is excluded. Harmonic pixel ownership counts
  only central samples inside the recording and received-fundamental band. A shared harmonic must also
  be inside the frequency image for both curves; extrapolated paths and cropped harmonic intersections
  cannot merge distinct recorded ridges. The existing 40% sharing threshold remains, and an original
  independent match keeps priority over every recovered alternative. Recovery
  subtracts only positive harmonic contributions on already claimed full paths, retaining independent
  partials, all original coverage weights and the original comb normalization. Its remaining evidence
  must still clear the heard threshold. The normalized frequency rows are retained for this check,
  adding one `f32` image the size of the comb without another STFT. Tone profiles are computed only
  for collisions and cached within the exact score; their unmasked maxima bound which profiles can
  improve it. A new claim invalidates pending residual scores before they can be accepted. Real and
  decoy windows use this same recovery.
  Each retained mode with at least two independently heard visits then fits its location and
  shared clock on a fixed set of observed frames. The frames, range weights, approach/recede
  partition and per-flight timestamp offsets stay fixed during this fit, so moving farther from
  a circling aircraft cannot win merely by adding audio to its window. Fractional frequency rows
  fit within the original emitted tone's one-row neighbourhood. Every retained real and decoy
  mode receives the same procedure, including modes outside the expensive evidence-refinement
  budget; disabling refinement still disables it. The ordinary calibrated scorer then evaluates
  the fitted point at that shared clock with its original per-flight timing slack. The point is
  adopted only if each fitted source visit remains independently heard, matched one-to-one by
  track, observed arrival support and tone neighbourhood. Otherwise the original mode remains.
  Refinement and the along-track ambiguity check retain each scored visit's actual emission time.
  If subtracting a nominal still-air delay selects a clipped point or a closer return by the same
  aircraft, they reconstruct the scored source position and velocity at that observer instead.
  Successful original lookups keep their exact results, and scored track ends keep their boundary
  status. This internal timing metadata adds no fields to the JSON reports.
  Flights are screened for exact scoring using their interpolated paths over the catalogue span, at the
  closest-approach sampling interval. This retains sparse passes that enter the search area between logged
  ADS-B positions.
  The coarse votes retain every sampled local approach, including several visits by a circling aircraft
  within one six-minute chunk. A shared sampling lattice and chunk ownership give each visit one vote per
  place. Interior approach times use the curvature of squared range and the interpolated trajectory;
  real track endpoints remain eligible, while an artificial catalogue boundary cannot create a pass.
  Coarse and exact scoring refine a sampled local minimum before applying the physical reach limit,
  so a pass just inside the limit can survive when its nearby samples are outside. Coarse refinement
  keeps the original sampled point if its proposed time is no closer on the actual trajectory.
  If the proposal fails the range or speed gate, a conservative bound on the neighboring
  flight segments can admit one exact closest-approach retry inside those same sample times
  (at most eight seconds at the default spacing). This recovers turning or accelerating paths
  whose sampled-range quadratic misses the real approach, including a valid approach whose
  approximate time has an ineligible speed. The original range and speed gates still apply;
  an already accepted coarse vote keeps its time and geometry. Clearly unreachable cells skip the retry, and
  artificial catalogue boundaries and track gaps remain excluded.
  An actual closest approach outside the reach remains excluded.
  Exact trajectories between bank shapes use interpolated fitted null quantiles on the existing
  log-speed/log-distance grid. This removes evidence jumps caused solely by selecting a neighbouring
  calibration template. Bank nodes remain exact, exterior values clamp to the endpoints, and real
  and decoy scoring share the same interpolation and tone adjustment. It uses at most four existing
  nulls per pass, with no additional image scan or denser bank.
- **How far it hears.** A pass is credited by how likely it was to be heard at its slant range: a logistic in dB
  around the range heard half the time. That range depends on the microphone, wind and noise, and is not known
  before the match: the osprey cam's 10-31 recording has 9- to 12-nat curves from passes 4 to 6 km out. So every
  place is scored with it at 1, 2 and 4 km (6 dB apart)
  and keeps its best. A longer range credits far curves more and charges more for far passes that left
  nothing. The longest is half the 8 km reach, so a pass beyond the reach would be heard at most about one time
  in eight. Each decoy window profiles the same way. On the development recordings the real window took 4 km
  on all three of the osprey cam's days and 2 km at Duke Farms; most of the osprey cam's decoy windows took 1 km
  (31, 39 and 36 of 48).
- **Decoy clocks.** The same search, step for step, runs at other clock windows of the same width, each the
  width plus 60 s apart, out to about ±2 hours, on whichever side the UTC days this recording needs cover
  before the published archive ends. A clock that far off cannot be right, so the best decoy is what this
  recording and this sky give by chance. A start known to ±120 s (the default `--clock-tol`) gets 48 decoys
  and ±150 s gets 40, the fewest that can judge. A wider window gets fewer (±180 s gets 34), and so does the
  `creation_time` window of any clip longer than a minute, which also spans the recording's length. Up to
  30 min such a window is still searched, but its verdict can neither stand nor change a grade, and a
  warning says why.
  Exact scoring and every spatial refinement keep the recording start inside the supplied interval,
  including fixed and fractional-second starts. Each decoy enforces the same interval shifted to its own
  clock window.
- **When it stands.** At least two independently credited passes must be heard: each reaches the 6.9-nat
  heard line and retains positive value after the timing penalty and the shared-pixel check. The answer
  must also beat every decoy (margin over the best of them above 0), with at least 40 decoys, and every
  place within 3 nats of it must lie within 5 km. Those places are the other modes and the answer's
  physically checked alternatives around the flights it heard (next item). Its radius is that spread, and at least
  1 km, because its places are 1 km apart. Under exchangeable windows a place beats all 48 decoys by chance
  about 1 time in 49. On 42 runs with no right answer (six recordings at wrong dates and at places 90 km or more
  from the truth) none beat every decoy. The largest margin in those logged runs was −0.47, the Ithaca feeder's
  11-02 recording searched on 11-01 (full `locate` runs `r50_dev` and `r50_nulls`, and the same with measurement past
  the old line, `fm` and `nm`). It was −0.18 before the
  heard range was profiled, −0.6 before each start's whole disc was searched, and −0.8 on the version the line
  was set on. Those runs share six
  recordings, so they are not 42 independent trials.
- **Alternative places around a track.** One heard flight fixes when its closest approach was heard, not where along its
  track the recorder stood. Move the place `s` metres along the track and the clock `s / v` later, and that
  flight's curve does not move (exactly, for a straight, level, steady flight). A second heard flight with a
  different velocity breaks the tie: a crossing track, or a parallel one flown the other way. One with the same
  velocity does not: a parallel track flown the same way at the same speed, or the same leg flown again. The
  search's modes are at least 1 km apart and few, so nothing made it look along that line. So the answer is
  also scored every 1 km out to 6 km either way along each heard flight's track, with the clock moved to match,
  wherever the place is in the region and the clock in the window. A twin within 3 nats of the answer, or
  better, counts toward the radius as a mode does. It changes no evidence, margin or decoy, so it can only widen
  the radius, and a radius past 5 km removes the stand. Where the answer still stands with a wider radius, a low
  trace answer inside it keeps its own place (confirmed, medium) instead of taking the curve match's (adopted,
  low). A stand it removes no longer conflicts with the trace answer either. The verdict line says how many
  alternative places tied, and `curvematch.json` lists them under `aliases`.
  A fixed recording clock can still leave a mirror location across collinear flight paths, even
  when two aircraft fly in opposite directions. The matcher also reflects the observer across
  each heard flight's plane of motion at closest approach, keeps the same recording clock, and
  scores that place using its actual terrain, atmosphere and the full flight catalogue. This adds
  at most one proposal per heard visit. A crossing flight or different terrain or weather can
  reject the mirror through the ordinary evidence calculation. A surviving mirror widens the
  radius under the same 3-nat tie and 5 km stand limits; it never replaces the winner's evidence.
- **When it runs.** Only when the recording clock is known to 30 min or better and the region holds at most
  200,000 allocated cells, including the enclosing grid and boundary fringe (roughly 8,000 km² for a compact
  region); otherwise it is skipped with a log line. Invalid or unprojectable grids are also skipped before
  allocation. A state-wide search with no start
  therefore uses the trace search alone. It fetches its own wider ADS-B span, and the trace search's tracks are
  unchanged. Eligibility is checked before constructing its harmonic image, so a skipped match does not build
  an unused whole-file spectrogram. `--no-curve-match` turns it off.

What it did on the development recordings is in the [CHANGELOG](CHANGELOG.md). The sparse-track,
clock-bound and counted-pass changes have synthetic regressions. On `main`'s tip, which has all three, the 15
development rows kept their 5 right answers, all high, and gave no wrong one ([bench/PROTOCOL.md](bench/PROTOCOL.md)
Addendum 16). The logged outcomes describe the builds named with those runs.

---

## Design principles

1. **Refuse rather than guess.** A single flyover constrains the recorder to a line, not a point, so `fdop`
   refuses it. "No location" is a normal outcome with its own exit code. A low-confidence answer is labelled
   low, its verdict starts `unconfirmed` and names the failed gates, and the report shows the alternatives it
   beat.
2. **Physics before heuristics.** Templates, fits and the search all use the emission-time model. The search
   uses the real atmosphere and Hermite-interpolated ADS-B tracks, not straight lines.
3. **Every number carries its uncertainty.** Each fit reports profile-likelihood ranges, widened when
   diagnostics fire. Candidates are scored in nats against a calibrated null. The radius comes from a Δχ²
   region, not a guess.
4. **Free, public, cached data.** No accounts or API keys. Each source is cached on first use, so a rerun, or a
   run on another recording from the same days, is fast and can be fully offline.
5. **One native binary on the franken stack.** No Python, no tokio, no C solvers. frankenscipy does the
   numerics, asupersync does the networking, and `ffmpeg` decodes the media.

---

## How it compares

| | **`fdop`** | Same method by hand | Thunder timing | Mains-hum (ENF) analysis | Visual geolocation | Embedded GPS tag |
|---|---|---|---|---|---|---|
| Needs in the recording | ≥ 2 propeller flyovers | ≥ 2 flyovers | thunder | mains hum | landmarks, skyline | a location tag |
| Typical result | point, radius and recording clock | point | city-scale (about 5 km per colsto) | power grid and time, not position | varies | exact point |
| Effort | one command, minutes | hours of spectrogram reading, fitting and scripting | manual | specialist tools and grid records | manual | none |
| Flight data | free adsb.lol archive | the video used a paid Flightradar24 API | n/a | n/a | n/a | n/a |
| Survives metadata stripping | yes | yes | yes | yes | yes | no |
| Grades its own answer | five gates, high / medium / low | analyst judgement | analyst judgement | analyst judgement | analyst judgement | n/a |

---

## Installation

### Requirements

- **Rust** via [rustup](https://rustup.rs). The repository pins `nightly-2026-08-31` (Rust 2024 edition) in
  `rust-toolchain.toml`, and rustup installs it on the first build.
- **A C compiler** (Xcode Command Line Tools, or `build-essential`): a few dependencies compile C or assembly,
  among them `ring` for TLS and the SQLite that frankenpandas bundles.
- **FFmpeg 7.1 or newer and ffprobe** on `PATH`, for decoding. Check `ffmpeg -version` after
  installation: the decoder uses linked filtergraphs to preserve time when an audio stream
  changes sample rate or channel layout, which older FFmpeg releases do not support.
- **Network** on first use for each date and region, plus disk for the cache (see
  [Configuration](#configuration)). Expect about 4 GB of download per uncached UTC day; only the regional
  store, tens of MB, is kept.

### From source (recommended)

```bash
git clone https://github.com/Dicklesworthstone/franken_doppler_finder
cd franken_doppler_finder
cargo build --release
./target/release/fdop --version
```

### With `cargo install`

```bash
cargo +nightly-2026-08-31 install --locked \
  --git https://github.com/Dicklesworthstone/franken_doppler_finder franken_doppler_finder
```

`cargo install` does not read the repository's `rust-toolchain.toml`, hence the explicit `+nightly-…`. The
installed binary is `fdop`. There are no prebuilt binaries or crates.io releases yet.

### Check the setup

```bash
fdop doctor             # ffmpeg/ffprobe, cache directory, numerics smoke tests
fdop doctor --network   # also probes adsb.lol releases, NGS geoid, Census geocoder and terrain tiles
fdop selftest           # offline end-to-end known-answer run
```

---

## Quick start

1. **Check the tools:** `fdop doctor --network`.
2. **Run the known-answer test:** `fdop selftest`. It should print `PASS`.
3. **Locate a recording.** Give the local date and a coarse region:
   ```bash
   fdop locate clip.mp4 --dates 2026-09-08 --near "Nassau County, NY"
   ```
   The first run on a new date downloads the ADS-B archive, which takes minutes depending on bandwidth.
4. **Read the report:** open `fdop_runs/<name>_<time>/report.html` in a browser. The map, the per-event
   `*_match.png` figures and the gates show why the answer was chosen and how strongly.
5. **If it says "no location",** check the dates and region, widen them, or look at `survey.png`: the recording
   may hold fewer than two clean propeller passes.
6. **List past runs:** `fdop runs`.

---

## Command reference

`fdop` has seven subcommands. Run `fdop <cmd> --help` for the built-in text. The shared options `--cache`,
Put `--offline` after `locate`, `fetch` or `detect`. For `locate` and `detect`, both FFprobe and FFmpeg restrict media inputs to local files and embedded data. A local playlist that needs a remote segment will fail in this mode. `detect` needs no archive data and also takes `-o`, `-q`, `--json` and the audio selection options below. `--include-jets` belongs to `locate` and `fetch`. `runs` and `doctor` take `--cache` too.

For media with multiple audio tracks, `locate` and `detect` analyse the first audio track by default, matching
the stream described by the media probe. Select another with `--audio-stream N` (audio tracks counted from 0).
The selected track is mixed to mono unless `--audio-channel N` selects one channel, also counted from 0. This
lets an ambient track be used instead of commentary, or one microphone channel be used when a stereo mix
cancels its tones. An unavailable track or channel is an error. The selected audio retains its timestamps,
including initial delays and missing-packet gaps; only the container and that track supply `creation_time`.
The first usable finite timestamp wins, with the container taking precedence. A malformed or nonfinite
container time can therefore recover from the selected track; unrelated tracks never supply a clock hint.
Original tags remain in the report, including unusable timestamps.
Decoding preserves elapsed recording time: missing packet intervals become silence, and audio delayed
relative to video retains that delay. The container's arbitrary starting timestamp is normalized without
collapsing internal gaps. Short gaps and overlapping packets are corrected above the selected stream's
timestamp and sample-resolution allowance, rather than waiting for FFmpeg's default 100 ms discrepancy.
Unusable or coarsely quantized timing metadata retains the previous decoder tolerance. Tones are not
stretched to repair timing, so a gap does not shift later flyovers or change their Doppler frequencies.
Source sample-rate and channel-layout changes are normalized separately from timestamp repair,
so a format change cannot restart the clock resampler and insert elapsed time as silence again.
A decoder-reported corrupt packet or a nonfinite PCM sample stops the run before measurement.

Stream discovery can read the whole file when its container allows tracks to appear later, including
an audio program present only in the middle of an MPEG transport stream. This can add an input scan.
The selected track keeps its offset from the container's start, even when its first sound arrives
much later than the video. Ordinary compressed audio retains its original decoded samples.

| Shared option | Meaning |
|---|---|
| `--cache <PATH>` | Cache root for ADS-B day stores, terrain, gazetteer, map tiles and geoid heights. Default: see [Configuration](#configuration) |
| `--offline` | Never use the network; cached data only |
| `--include-jets` | Experimental: include known jets as potential tonal sources; uses separate certified ADS-B caches and the existing acoustic gates |
| `-q, --quiet` | Less progress output on stderr |

### `fdop locate <MEDIA>`: the full pipeline

If measurement finds fewer than two independent flyovers, and the independent curve search is disabled or the region exceeds its grid limit, `locate` writes a no-location report without loading flight archives or prefetching terrain. The report keeps the audio measurements and identifies the skipped comparison in `extra.flight_search_skipped`. The usual date and publication checks still apply. A narrow, eligible curve search can run even when trace measurement finds no pair.

| Option | Default | Meaning |
|---|---|---|
| `<MEDIA>` | required | Audio or video file, anything ffmpeg reads |
| `--audio-stream <N>` | `0` | Audio track to analyse, counted from 0 among audio streams |
| `--audio-channel <N>` | mono mix | One channel of that audio track, counted from 0; avoids mixing other microphone channels |
| `--offset <SECONDS>` | `0` | Begin analysis this many seconds into the original media; finite and nonnegative, including fractions |
| `--duration <SECONDS>` | to end | Analyze at most this many seconds after `--offset`; finite and positive |
| `--auto-channel` | off | If the selected track's mono mix has fewer than two independent measured aircraft, try its channels in order and select one source before the flight search |
| `--auto-audio` | off | Find one usable audio source across all tracks and their channels before the flight search; incompatible with explicit stream/channel selection |
| `--dates <D>` | required | Local date(s) of the recording: `YYYY-MM-DD` or `YYYY-MM-DD..YYYY-MM-DD` (also `D0 to D1`, `D0,D1`, `YYYY/MM/DD`, `YYYYMMDD`). The year comes first: `09/08/2026` is refused as ambiguous. At most 15 days |
| `--near <REGION>` | required | Coarse US region; see [Region syntax](#region-syntax) |
| `-o, --out <DIR>` | `fdop_runs/<name>_<unix time>` | New or empty output directory |
| `--start <ISO>` | — | Exact recording start if known, e.g. `2026-09-08T19:17:30-04:00`. Without a zone it is read as **UTC**. Finite modern Unix seconds also work. Signed offsets accept `HH`, `HHMM` or `HH:MM`, with hours below 24 and minutes below 60; malformed clocks are errors. `24:00` denotes exactly the following midnight. With it, a high or medium answer from the trace search is also checked at four [decoy clocks](#the-gates), which runs the search four more times without the curve match |
| `--clock-tol <S>` | `120` | Finite, nonnegative clock tolerance (s) around `--start` or the file's `creation_time`. The [curve match](#the-curve-match) can judge only a clock window of 300 s or less: with `--start`, 150 s or less. Before 2026-11-07 the default was 180 s, at which a run with `--start` never could |
| `--ignore-metadata-time` | off | Ignore the container's `creation_time` |
| `--min-confidence low\|medium\|high` | off | Return exit 1 unless the final reported location meets this grade. All report files and the requested stdout are still produced |
| `--no-history` | off | Skip the run ledger for this attempt, including on error |
| `--max-events <N>` | `12` | Maximum events that drive the pair join. Other events can still confirm. Values 0 and 1 disable trace pairing and require the curve match to be enabled |
| `--no-curve-match` | off | Skip the [curve match](#the-curve-match); the answer then comes from the trace search alone |
| `--include-jets` | off | Retain known jets in both searches and their decoy clocks. Stable subsonic tones within the existing analysis band are still required; no field validation is claimed |
| `--json` | off | Print the full result JSON on stdout instead of the summary |

```bash
fdop locate clip.m4a --dates 2026-09-08 --near NY
fdop locate clip.mov --dates 2026-09-07..2026-09-09 --near "Oyster Bay, NY" -o runs/oyster
fdop locate clip.wav --dates 2026-09-08 --near "40.87,-73.52,25" --start 2026-09-08T15:17:30-04:00 --clock-tol 60
fdop locate clip.m4a --dates 2026-09-08 --near CONUS --json > result.json
fdop locate clip.m4a --dates 2026-09-08 --near NY --offline        # cached data only
fdop locate clip.mov --dates 2026-09-08 --near NY --audio-stream 1 --audio-channel 0
fdop locate clip.wav --dates 2026-09-08 --near NY --include-jets
fdop locate clip.mov --dates 2026-09-08 --near NY --audio-stream 1 --auto-channel
fdop locate clip.mov --dates 2026-09-08 --near NY --auto-audio
fdop locate long-recording.mkv --dates 2026-09-08 --near NY --offset 3600 --duration 1200
fdop locate long-recording.mkv --dates 2026-09-08 --near NY --offset 3600 --duration 1200 --auto-audio
```

**Analyze a useful interval of a long recording.** `--offset` and `--duration` limit
decoding, detection, measurement and both location searches to the selected interval.
They work with an explicit audio track/channel, the default first-track mix, or
`--auto-channel` and `--auto-audio` recovery. Every automatic source trial uses the
same requested interval; aircraft outside it do not influence source selection.
A source with no audio in that interval records a failed trial, allowing another
track to be assessed. Leaving both options out retains whole-recording behavior.
A duration extending beyond the available audio is clipped at its end; a window
with no decoded audio in any assessed source returns an error.

Keep `--start` and `--dates` tied to the **original file**, including when the selected
interval crosses midnight. The search shifts that clock by `--offset` and requests
the aircraft coverage needed for the selected audio. Reported `recording_start_utc`
values and the answer's start clock still describe the original file. Event, trace
and plot seconds instead start at zero for the analyzed interval: add `--offset` to
find them in the original media. Raw `search.json` and `curvematch.json` search clocks
describe the interval's start. `analysis_window.json` and `extra.analysis_window`
record this convention, the requested interval and the actual decoded duration.
Fractional offsets are passed to FFmpeg without rounding to milliseconds; decoded
sample boundaries remain subject to the codec and output sample clock.

**Automatic channel recovery is opt-in.** `--auto-channel` addresses aircraft tones canceled
or masked by a track's mono mix. It measures the mix first and keeps it when two independent
aircraft are already available. If the mix cannot be decoded or measured, its failure is recorded
and its known individual channels remain eligible. A corrupt channel can therefore no longer hide
a healthy microphone behind a failed mix. Probing errors on unrelated streams do not prevent this
selected-stream recovery; publication audits retain their separate strict checks.
Otherwise it tries the original channels in order and stops
at the first one with two independent measured aircraft. If none reaches two, it retains a
channel only when its independent count improves on the previous source; ties keep the
earlier source. It stays within the selected `--audio-stream` and conflicts with an explicit
`--audio-channel`. With `--offset` or `--duration`, the mix and every channel use the
same interval, with event seconds measured from that interval's start.

Selection uses the existing acoustic measurement and independence rules before any flight
search. It never pools observations across channels. The chosen source supplies the trace
search, curve match, metadata retries and all decoy clocks, on its original recording
timeline. The report's `extra.media.audio_channel` identifies the choice;
`extra.audio_channel_selection.trials` records each attempted source, its independent-event
count and any decoding or measurement error. A changed source or failed trial adds a warning.
`timings.audio_channel_selection_s` includes all trial measurements and additional decodes;
the later `detect_s` and `measure_s` are zero because those stages reuse the selected
measurements. This can take longer than one explicitly selected channel. Synthetic
regressions cover canceled aircraft, duplicate observations and an already usable downmix;
native tests and reference/field replays for this option have not yet run.

**Automatic audio-track recovery is opt-in.** `--auto-audio` also checks later audio
tracks when the first track cannot supply two independent measured aircraft. It examines
each track's mono mix, then its individual channels when needed, in container order.
The first source with at least two independent aircraft wins. If none reaches two, the
earliest successfully assessed source with the greatest independent count is retained.
Decoding or measurement failures are recorded and the next source remains eligible;
an error is returned if no source can be assessed. Errors from a damaged or unsupported
ancillary track during probing do not prevent trying another usable audio track. Unknown
channel counts are resolved by each source's decode, including when analysis is limited
to a selected interval. Layout inspection observes the decoded source independently of
the mono mix, preserving channels that mixing would hide and leaving decoded samples
and fractional-seek timing unchanged. If a failed mix has already revealed additional
channels, those channels remain available for individual recovery. Publication
audits keep their existing strict discovery and decoding requirements.

This option conflicts with explicit `--audio-stream`, `--audio-channel`, and
`--auto-channel` selections. Observations from different tracks or channels are never
combined. The selected waveform, track metadata, container-relative timing, and measured
events supply the trace search, curve match, metadata retries, and every decoy clock.
`extra.media.audio_stream` and `audio_channel` identify the source.
`extra.audio_source_selection.trials` records each attempt; a failed attempt has a null
independent-event count and an error, while a successfully assessed silent source has zero.
`timings.audio_source_selection_s` includes every trial's decoding and measurement.
Later detection and measurement reuse the selected observations.

Synthetic FFmpeg regressions cover a delayed antiphase aircraft track behind a silent
first track, an already usable first source, duplicate observations, recovery after
an invalid PCM source, a healthy channel beside a corrupt channel, and damaged codec
metadata on either the first or a later track. Core regressions also check unknown source
metadata, discovered channels retained after a failed mix, and rejection of missing or
invalid decoded layouts. Native validation results are recorded in the changelog;
reference/field replays have not been run for this option.

Detection and measurement exclude wholly zero PCM windows from their background statistics,
so a delayed track's silent lead-in does not dilute the normalization of its audible frames.
Empty frames retain their original recording times and contribute zero detector evidence;
template coverage requirements remain in force. The original 30-second fast/weak pair and its exact
five-second zero prefix are covered by a physical two-aircraft regression. This does not
make detection invariant to every change of recording boundaries or STFT alignment. Source
selection still retains one assessed view and cannot invent a pass that fails measurement.
The separate delayed-source test uses two clearly audible ordinary-speed interior passes
to check source identity, exact samples, metadata and container-relative clocks.

**Jet matching is opt-in.** `--include-jets` retains known jets through archive parsing,
cross-feed and cross-day reconciliation, trace hypotheses and confirmation, and the
independent curve match. Its real and decoy clocks use the same aircraft policy. Included
jets are treated as potential tonal sources by the existing unheard-pass evidence too;
this assumption can reject a location when nearby jets do not produce usable tones.
The report warns that this mode has no field validation and records the request in the
additive `extra.include_jets` boolean. The detector band, speed limits, measurement limits
and confidence gates are unchanged. Broadband jet noise and supersonic propagation are
not modelled. Ordinary runs continue to use the existing non-jet catalogues. Unknown
types remain eligible in either mode. The curve match also retains a faster ground track when
its observer-specific weather maps it into the existing still-air template speed allowance;
the physical range and minimum-speed gates still apply.

**The time window.** Without `--start`, recording starts are searched from local midnight on the first date to
local midnight after the last, using every UTC offset the region spans, DST included. If a file's `creation_time` could mark the start or end of the recording within the specified clock
tolerance, the search first tries the overlap with the local-date window. A high or medium trace answer
found there meets the [decoy clocks](#the-gates). Both the trace
search and, when eligible, the independent curve match try that window. A standing curve match with no trace
answer at its place gives a low answer, so it does not keep that window by itself. The metadata window is
retained only if the complete assessment reaches high or medium confidence, including any required decoy-clock
check. Agreement on a nearby place at incompatible recording times cannot confirm a trace answer and keep the
metadata window: the curves must support its actual refined place and recording start. A low or absent answer
retries the full date window when it adds available recording start times, so a
chance candidate at an export timestamp cannot block the rest of the dates. If publication limits leave the
same or a narrower available window, the original grade and failed checks are retained. The audio, detections and
measurements are reused. The curve match
retries too if the wider window is still eligible. A curve test from the earlier narrow window cannot adopt,
confirm or overrule an answer in that wider search. Its original `clock_window` and
`judged_search_window` flag are recorded in `result.json` under `extra.curve_match` when it has a verdict.

Archive availability, track loading and weather follow the window actually being tried. A metadata
attempt can therefore run offline with just its required cached UTC day, even when `--dates` includes
uncached surrounding days. If its archive cannot be loaded, or its answer remains unconfirmed, the
full-date attempt loads its own tracks and weather and rebuilds the wind-dependent speed gates. An
eligible curve match still needs its wider decoy catalogue; weather covers those same decoy times,
including the radiosonde brackets, before adding the normal padding. An evening catalogue that fits
inside one UTC day can use just that day's archive; its rounded day limit does not require an
unrelated following day. If the recording's padded window reaches or crosses UTC midnight, the
next day is still required.

Archive and weather coverage use the actual decoded length of the selected audio stream. A longer
video track therefore does not force the audio search to wait for an unrelated unpublished day.
Decoding happens before publication clipping; weather still overlaps detection and measurement.
For a creation-time hint, a finite container duration is also retained when it is longer, because
the tag may identify the end of the container. Missing or understated duration tags cannot shorten
the decoded timeline. In `result.json`, `extra.media.duration_s` retains the probed container value;
the additive `extra.media.decoded_duration_s` records the audio duration used by the search.

With `--start`, its clock window is intersected with the local dates before checking archive availability or
fetching weather and tracks. Only the UTC days needed by that window, the recording duration and track padding
are fetched; unrelated days in a broader `--dates` range are not required, including in `--offline` mode. A
recording that crosses UTC midnight still needs both days. A supplied clock window outside `--dates` is an
error. If the archive is not published through the requested window, the search clips to the covered starts
with a warning, or errors when none remain; it does not widen past an explicit `--start`.

### `fdop detect <MEDIA>`: flyovers only, no ADS-B

Detects flyovers using the same recording analysis as `locate`: detections are measured strongest
first within each stage until 24 independent aircraft events survive. If ordinary measurement
finds fewer than two independent aircraft, unmeasured detected harmonics of accepted families
or families with a complete but refused primary ridge are measured strongest first: coarse
survey grouping can put separate moving sources in one family. A sibling of a complete refused
ridge must show distinct observed motion on both sides of the closest approach; a cleaner fit
of the same sound or missing overlap cannot overturn that refusal. The original result remains.
The observed ridges decide whether they are independent, and retries stop once two aircraft
survive. True harmonics still count once, including siblings whose fitted closest-approach times
or emitted tones disagree. These extra measurements retain expanded-search provenance and a warning.
If an aircraft is still missing, a bounded half-second survey retries the recording's
true edges and refused detections. Those candidates are measured before a fully supported short
interior scan looks for any still-missing fast pass. Failed earlier candidates retain their slots
and proposal costs but do not hide sound from that later scan. The observed ridges and detected harmonic families
of accepted aircraft are excluded from that recovery. Every recovered candidate must pass the
unchanged measurement and aircraft checks; warnings identify added candidates and any cap.
Initial events are ranked by measured quality and numbered `e1`, `e2`, ... with the same
IDs in `detect` and `locate`. After a complete empty catalogue search, `locate` can append
previously unused detected siblings, then resume unattempted short-window surveys if the
expanded catalogue comparison also finishes empty. It preserves all original measurements
and IDs and spends only the original detector's remaining allowance.
This replaces `detect`'s former detector-order output and event numbering.
If a family's primary lost its
ridge around the closest approach, its detected harmonic siblings are tried strongest first until one passes
the existing quality and aircraft gates. This first attempt supplies one result per family;
the missing-aircraft recovery above may add independently measured siblings. Refused fits, non-aircraft fits and duplicate traces of one
pass do not consume the independent-event allowance. Every selected family result and additional sibling attempt remains in `events.json`,
including duplicates and unrecovered refusals. A warning on stderr says when either cap omits candidates, when the audio
looks high-passed, or when the survey image was raised because its spread was under 0.5. A detection found
only on the contrast image of such a recording has `"from_contrast": true` in `events.json`. The command
writes `events.json`, `survey.png`, and `e<N>.png` plus `e<N>_trace.csv` for every fitted event, using
those final event IDs consistently. The default output directory is `fdop_runs/detect`.
Later audits use `detect-2`, `detect-3`, and so on when the earlier directory is occupied,
so the event list, figures and traces in each directory belong to one recording.
An explicit `-o` directory must be new or empty.

`--audio-stream N` and `--audio-channel N` select the same source as in `locate`. For example,
`fdop detect clip.mov --audio-stream 1 --audio-channel 0` measures the first channel of the second audio track.

Use `fdop detect long-recording.mkv --offset 3600 --duration 1200 --json` to measure
only a selected interval. It uses the same interval and relative-time convention as
`locate`, and adds `analysis_window` to its JSON plus `analysis_window.json` to the
output directory. A partial analysis cannot establish anything about the omitted
audio and cannot be combined with `--all-audio` or `--fail-on-findings`.

For a prepublication check of the whole file, run `fdop detect clip.mov --all-audio --json`. Add `--offline` to restrict every media probe and decode to local inputs.

To use the audit in a publication script, run `fdop detect clip.mov --fail-on-findings --offline --json`.
This checks every audio track and channel and still writes the whole report. Exit 1 means at least one measured
flyover interval, a recognized location tag, a possible GPS telemetry track, GPS captions,
a recognized route attachment, embedded XMP metadata, GPS metadata in cover art, private metadata markers in Motion JPEG frames, or an incomplete audio, subtitle, cover-art or Motion JPEG inspection.
Exit 2 means the audit failed. Exit 0 means none of these checks flagged the file. Visual landmarks, other
metadata, and sounds outside the detector’s coverage can still disclose a recording site. The same decision
is available as `review_required` in whole-file audit JSON, including with ordinary `--all-audio`.
It measures each audio track's mono mix and each individual channel on multichannel tracks, one at a time.
This can reveal a pass on a secondary track or on channels that cancel in the mix. The JSON gives
`audio_stream_count`, the file-wide `location_tag_detected` flag, and one entry in `sources` for each view. A muted video still receives a metadata check. With zero audio tracks the source list is empty. The tag check covers recognized location tags that FFprobe exposes on the container, streams, chapters and programs, including separate GPS latitude and longitude fields. An incomplete stream inventory fails the audit. Each entry has its own pass count,
event IDs, warnings and `events_file` path (relative to the working directory for a relative output path).
Each view's `measured_pass_spans` gives the event ID and the first and last measured trace points in recording seconds. The text summary prints these spans too. Use them to find the sound in an editor and listen on either side. A trace can cover only part of an audible flyover.
Each view also lists `additional_measured_spans` for accepted traces grouped with
another observation of the same flyover. A harmonic can remain measurable after
the representative trace ends. It contributes to the edit boundaries and counts
as part of the same pass. The `tracks` list combines both kinds of spans for
each audio stream. Each
`measured_ranges` entry has a `start_s` (inclusive) and an `end_s` (exclusive) on the
recording clock. The union includes the final observed 4 kHz sample and merges touching
and overlapping spans across the mix and individual channels. The text report prints
the same unpadded intervals. A track with no measured passes has an empty list.

All views share one complete stream inventory. The first decode also checks ordinary stream discovery to preserve decoder priming and late-track timing. Adding channels requires additional decodes but no additional FFprobe runs.
During a whole-file audit, the mix decode also checks for changes in channel count.
`channels_in_stream` includes the widest layout observed for that track. Every channel
present in that layout gets its own view when the track has multiple channels. A channel
that is absent during part of the recording has silence there on the original recording clock.
The same aircraft can appear in several views, so compare their counts individually.
Whole-file audits request embedded XMP from FFprobe, including Adobe UUID packets in MOV and MP4. A packet sets `embedded_xmp_detected` and requires review because it can contain location fields. The audit omits its contents, and `mute` checks the finished export for a remaining packet.
The file-wide `possible_location_telemetry` list identifies data streams whose format can
carry GPS samples. Each entry gives the FFprobe `stream_index` and `codec_tag`. The text
summary warns about the same streams, including on videos with no audio or location tags.
The audit recognizes two formats and reports their presence without reading GPS samples.
The `subtitle_tracks` list reports each embedded subtitle stream. For supported text subtitles the audit scans
all decoded cues for labelled latitude and longitude values, camera `GPS(...)` tuples,
and NMEA GGA, GLL and RMC position sentences. A recognized NMEA position with a damaged
or missing checksum or an invalid fix requires review, since it can still expose a previous
position. The report omits caption text and coordinate values. `--fail-on-findings` flags
recognized pairs and incomplete inspections, including image subtitles. Unlabelled
coordinates and burned-in text require visual review.
See [GoPro GPMF (`gpmd`)](https://github.com/gopro/gpmf-parser) and
[Camera Motion Metadata (`camm`)](https://developers.google.com/streetview/publish/camm-spec).
The `possible_location_attachments` list identifies embedded files declared as GPX, KML,
KMZ, FIT, TCX or GeoJSON by filename extension or MIME type. Each entry contains the stream
index and recognized format. An embedded route file triggers `--fail-on-findings`, including
on silent video. Attachment names, contents and coordinates stay out of the audit report.
For Motion JPEG video, the `mjpeg_streams` list covers every non-cover stream, including alternate tracks on silent recordings. The audit reads the original JPEG packets through the last frame and checks APP1 (EXIF or XMP), APP13 (often Photoshop or IPTC), and JPEG comments. These segments can hold private information. Their presence sets `metadata_detected` even when their contents are benign. An unreadable stream or unchecked decoder configuration requires review. The report contains only the stream index and status.
The `cover_art` list checks JPEG cover images for EXIF location fields exposed by FFprobe. It also follows linked EXIF image directories in the original JPEG packet, including the thumbnail directory. A nonempty GPS directory triggers review even when the decoder omits its fields.
It reports only the stream index, codec and status. A recognized GPS tag, an unreadable
image, or an unsupported cover format such as PNG triggers review. JPEGs with standard
or extended Adobe XMP also require review because the frame tag check can miss location
fields in those packets. A JPEG with Photoshop IPTC, EXIF or XMP resources also requires review. Those resources can carry a city, sublocation or coordinates. An unreadable Photoshop resource chain requires review as well. The original JPEG inspection is limited to 16 MiB per cover;
larger covers require review. A JPEG reported as
`no_recognized_gps_tag` can still show a place in the picture itself.
For a regular local file the audit compares its revision before the first probe and after
the final inspection. If the recording was edited or replaced, the command exits with
an error and withholds the summary. Finish recording before auditing. Whole-file audits withhold their verdict if FFmpeg reports a decoding error or explicitly skips an unreadable HLS segment, even when the command exits successfully and returns audio from the rest of the file. The same rule applies to the finished-audio check during export. A local playlist
can reference separate media files whose revisions this check does not cover.
The complete summary appears on stdout after every view succeeds. A decode or measurement failure exits
with an error and identifies the failed view and partial output directory. Each view has its own artifact
directory under a fresh `fdop_runs/detect-all` (with a numeric suffix when occupied) or a new or empty
`-o` path. Use either `--all-audio` or the individual stream/channel selectors.

The default output prints one line per event. The progress output on stderr identifies the independent aircraft passes after applying the same aircraft checks and duplicate/harmonic grouping as `locate`. Several successful fits can describe one pass.

Use `fdop detect clip.mov --json` for a machine-readable audit. Its stdout includes the selected stream and channel, decoded duration, a flag for a nonblank recognized location tag, independent pass count and event IDs, measured events and warnings. The tag flag covers the container, all streams, chapters and programs. An individual GPS coordinate field or a recording-place tag can trigger it even when no complete coordinate pair is available. The audit omits the tag values. The count applies to the selected audio. A count of zero cannot establish that a recording is safe to publish.


```text
e<N>  t_rec <seconds into file> s  f0 <Hz> Hz  v <m/s> m/s  d <m> m  rms <Hz>  ok | <failed quality gates>
e<N>  no fit: <reasons>
```

```bash
fdop detect clip.m4a -o runs/detect
```

Use `detect` to audit your own recordings (see
[Protecting your own recordings](#protecting-your-own-recordings)).

### `fdop mute <MEDIA> --out <OUTPUT>`

When the soundtrack is optional, make a silent copy before sharing a video:

```bash
fdop mute clip.mov --out silent.mp4
```

To keep narration or music, supply a separate local recording. Only its first audio
track enters the export. For example, to publish a voice-over recorded elsewhere:

```bash
fdop mute clip.mov --soundtrack narration.wav --out narrated.mp4
fdop detect narrated.mp4 --all-audio
```

If an audit finds GPS in cover art, subtitles or copied metadata and you want to keep the
original sound, use `--keep-audio`. For example, this exports the second audio track of
a recording and checks the finished audio for measured flyovers before publishing it.

```bash
fdop mute interviews.mkv --keep-audio --audio-stream 1 --check-audio --out interview.m4a
```

To retain just one microphone, add `--audio-channel N` (zero-based). For example,
`fdop mute interviews.mkv --keep-audio --audio-stream 1 --audio-channel 0 --check-audio --out voice.m4a`
exports the first channel of the second track as mono. Manual cuts apply to that channel. With
`--silence-detected`, the detector measures the retained channel and uses its intervals. The exporter
checks that the encoded output is mono at the source sample rate.

Without channel selection, this mode encodes the whole selected track as ALAC on the recording clock, including
its original channel count, sample rate and leading delay. It works with both M4A
and MP4. The export checks the declared speaker layout and withholds the file if
ALAC changes it. A track with more than two channels needs a declared layout for
`--keep-audio`. In MP4 the first non-cover video track is also retained. The sound itself
can still disclose the site. Omit `--audio-stream` to keep the first audio track.

To keep part of the original sound, give one or more intervals in seconds from the start of the recording.
Use the measured spans from `detect --all-audio` to find passages worth reviewing, then choose edit boundaries after listening.

```bash
fdop mute clip.mov --silence-range 12.5..48 --silence-range 96..140 --out edited.mp4
fdop detect edited.mp4 --all-audio --offline
```

To publish just the passages you have reviewed, use `--keep-range` once per approved interval. For example, this keeps two excerpts from the first audio track on the original recording clock:

```bash
fdop mute interview.mov --keep-range 12.5..24 --keep-range 61..75 --check-audio --out interview.mp4
```

Touching and overlapping intervals are merged. Only whole native samples inside the approved intervals may be audible. The exporter decodes the staged audio and checks for digital silence before the first excerpt, in each gap, and through the end. The selected audio must reach the last approved whole sample. Use `--audio-stream` or `--audio-channel` to select the source and `.m4a` for audio-only output. The approved excerpts themselves can still contain identifying sound.

To mute measured passes directly, use `--silence-detected PADDING_SECONDS`. This
example keeps the second audio track and adds ten seconds on each side of every
measured trace. Choose the padding after listening to your recording.

```bash
fdop mute interviews.mkv --audio-stream 1 --silence-detected 10 --out edited.m4a
fdop detect edited.m4a --all-audio --offline
```

By default, the command measures the selected track's mix and each of its channels locally,
merges overlapping cuts, and silences all retained channels during those intervals.
It also works with an MP4 video destination. Padding that reaches a track boundary
stops at the beginning or continues through the last native audio sample. Enter
`0` for just the measured spans. The command stops before publication if the track is missing, any view fails or reaches a
scan or candidate limit, or the completed audit measures no spans. The command creates no audit directory.
Use a finished local recording and keep it in place during the export.

Add `--check-audio` to audit the encoded output before it can appear at the destination.
It works with a whole retained track, manual cuts, detected cuts and replacement soundtracks. For example:

```bash
fdop mute clip.mp4 --soundtrack narration.wav --check-audio --out narrated.mp4
```

The check measures the finished track's mix and every channel offline. If it finds
a flyover, the error identifies the output view and measured time intervals. If a
view cannot be read, a scan fails, or a detector budget prevents a complete check,
the command withholds the file. The same budget or scan limitation appears as
`audit_limited` in each `detect --json` view. This check adds an analysis of the
finished audio and can take about as long as running `detect --all-audio` on it.

A measured trace may cover only part of a flyover, and the detector can miss one
entirely. Listen to the finished export and audit it again. Use manual ranges for
cuts you choose by ear, or remove the whole soundtrack when the audio is optional.

For a voice memo or field recording, use an `.m4a` destination with the intervals to mute.
This also works on a video when you want to share just its edited audio. The M4A contains
one ALAC track and omits pictures, cover art, alternate tracks, chapters and copied metadata.

```bash
fdop mute field.wav --silence-range 12.5..48 --out edited.m4a
fdop detect edited.m4a --all-audio --offline
```

Range mode keeps one original audio track. It defaults to the first. Use the zero-based
`--audio-stream` index from `detect --all-audio` to retain another track. For example:

```bash
fdop mute interviews.mkv --audio-stream 1 --silence-range 40..64 --out edited.m4a
```

Each cut silences every channel of the chosen track. Other audio tracks are dropped.
Intervals use the recording clock, including any delay before the chosen track starts and gaps in its timestamps.
Ranges include their start and exclude their end, rounded outward to whole samples. Overlapping ranges merge.
The output uses ALAC audio. Before publishing, `fdop` decodes the staged file and verifies digital silence
in every channel throughout the chosen intervals. This check uses the staged file's own
playback clock, including packet gaps and a delayed audio start in the movie.
An interval past the end of the selected audio is an error.
Use range mode with a stable audio format on that track.

`mute` works offline with FFmpeg and FFprobe. Local HLS recordings and replacement soundtracks can use AES-encrypted segments when FFmpeg can read the key and segments offline. Its HLS filename restrictions still apply. Keep the playlist, key and segment files unchanged throughout the export. By default it copies the first video stream that is not
cover art into a new MP4. It drops additional video streams, subtitles, data tracks, attachments and chapters, and disables copying container
and stream metadata. The silent and replacement modes drop every original audio track. With `--soundtrack`, FFmpeg encodes the replacement as AAC, starting
its first sample at the beginning of the export. A short track is padded with silence and
a long one ends with the video. FFprobe verifies the completed file has one non-cover video
track, the requested number of audio tracks (zero or one), zero chapters, no other streams
and no recognized location tags. An occupied output path is an error.
If FFmpeg reports a decoding error or says it skipped an unreadable HLS segment while producing the export, `mute` withholds the destination. This covers the input recording and any replacement soundtrack read during the export, including cases where FFmpeg exits successfully.
The destination directory must already exist. MP4 output requires a video stream that
FFmpeg can copy into the container, or decode for `--mask-video`. M4A output requires an audio track and one of
`--keep-audio`, `--keep-range`, `--silence-range` or `--silence-detected`.

To cover a GPS overlay, an address, or another stationary detail burned into the picture, use `--mask-video X,Y,WIDTH,HEIGHT`. The origin is the upper-left of the decoded picture after rotation, before a player resizes it. Every rectangle must fit completely inside the picture. Repeat the option to cover several areas. For example, this covers a 320-by-52-pixel overlay beginning at pixel (12, 18) and retains the first audio track:

```bash
fdop mute camera.mov --mask-video 12,18,320,52 --keep-audio --out masked.mp4
```

Masking writes an opaque 8-bit RGB picture with solid black rectangles. It composites transparency on black and encodes the result as lossless RGB H.264 using FFmpeg’s `libx264rgb`. Files can be larger than the source, and the player needs H.264 4:4:4 support. Review color on high-bit-depth and HDR recordings. The export strips H.264 SEI. Before publication, it checks every pixel in the rectangles for black and compares every decoded output frame and its relative timestamp with the masked source. A fixed rectangle covers the same pixels throughout the video. Select its bounds to include the detail for the entire clip.

Camera video can carry captions or private user data inside the encoded picture stream
even after its other tracks and container tags have been removed. For H.264 or HEVC
video, add `--strip-video-metadata` to remove supplemental enhancement information (SEI)
while copying the pictures. The original option name `--strip-video-sei` also works.

```bash
fdop mute camera.mp4 --strip-video-metadata --out silent.mp4
```

The option works with silent, replacement-audio and interval-muted MP4 exports.
It also removes SEI used for captions, timing or HDR display information, which can
change playback on some displays. Before publication the exporter checks the staged
video packets and the decoder configuration for remaining SEI and requires a decodable
picture. For HEVC MP4 it also removes SEI arrays from the staged decoder configuration.
This preserves sample offsets and timestamps even when the camera put metadata in the
header.

For Motion JPEG video, the same option removes APP1 (EXIF or XMP), APP13 (Photoshop or IPTC), and comments from every copied picture. Before publishing, `mute` scans the staged packets for surviving markers, then decodes both videos and compares every frame's SHA-256 checksum, order and timing relative to the first frame. If frames are lost, the displayed pictures change, the verification timestamps repeat or go backwards, or the JPEG stream has separate decoder configuration, the export stops. Other JPEG marker types remain outside this check.

Review the visible pictures, other data embedded in the video and any replacement audio
before sharing. The usual video-copy mode preserves in-band captions and SEI.

### `fdop fetch`: pre-download ADS-B

```bash
fdop fetch --dates 2026-09-08 --near NY             # default --pad-km 30
fdop fetch --dates 2026-09-07..2026-09-09 --near "Nassau County, NY" --pad-km 50
fdop fetch --dates 2026-09-08 --near NY --include-jets # expanded aircraft catalogue
```

This caches the ADS-B day stores that `locate` will need, which is useful before going offline or before
several runs. It prints `<legs> legs, <points> points cached under <cache>`. Like `locate`, it fetches only the
published part of the archive. When the dates run into a UTC day adsb.lol has not published yet, it warns
which days are pending and stops before them. If no published day is left, it exits with an error: rerun after
the release. The `locate` footprint keeps the larger of the retained events' upper CPA distance
plus 15 km and the source positions needed to explain their complete observed traces. A long,
fast approach can require flight data more than 100 km from the observer because sound travel
compresses its received-time span. Broad fitted ranges can require much larger footprints.
Prefetch with a sufficiently large `--pad-km`; the default 30 km may not cover every `locate` request.
Use matching aircraft flags for offline work: `fetch --include-jets` primes
`locate --include-jets --offline`, while ordinary `fetch` primes ordinary `locate --offline`.
The two cache populations are separate; neither silently substitutes for the other.

When downloading a release, `fetch` and `locate` check the UTC day, release tag, source path and originating feed in the tar’s own README before saving a new feed checkpoint. If the server returns a different day or feed under the expected filename and byte count, that download fails. A later run can retry the corrected archive.

To use adsb.lol archives already downloaded to disk:

```bash
fdop fetch --dates 2026-09-08 --near NY --archive ./downloads --offline
```

`--archive PATH` accepts a canonical release `.tar`, any member of a split
`.tar.aa`, `.tar.ab`, ... family, or a directory containing those files. A file
selects its matching siblings; a directory selects the families immediately inside
it. Repeat the flag for separate files or directories. The importer streams the
pieces in order without extracting or writing a concatenated copy. It requires a
complete tar, consecutive nonempty parts with consistent sizes, and an embedded
adsb.lol README whose release, UTC date and originating feed match the filenames.
Keep the original filenames and README; renamed, ambiguous or incomplete selected
families fail before they can certify day coverage.

Dates still refer to the recording's local dates, while release filenames name
**UTC days**. For December 31, `fetch` and `locate` look for the tagged release in the following year’s adsb.lol repository, then the calendar-year repository. The archive keeps its original UTC date in the cache. Earlier calendar-year cache entries remain usable offline. Supply every UTC day needed by the padded request, usually two for
one local date. Only matching days and enabled feeds are imported. The importer
selects those days and feeds before checking split parts, copies and revisions,
so incomplete downloads for other days or a disabled MLAT feed can share the same
directory. Malformed archive filenames still fail; every selected family must
remain complete and unambiguous. With
`--offline`, remaining uncached days fail normally and missing MLAT-only coverage
keeps its usual warning. Omit `--offline` to let ordinary fetch download missing
data. Place names and other offline services still need their normal caches;
state abbreviations and numeric regions can be resolved locally.

Imports retain the full padded UTC day and the original filtered raw feed reports,
then use the ordinary altitude, cross-feed and midnight reconciliation. A later
`locate --offline` can use them without the original archives or a cached release
listing. A separate MLAT-only import can upgrade a main-feed cache when its complete
raw main feed is available; MLAT alone never certifies a day. If MLAT is the first release published, online requests check again for a main feed, even after the usual publication delay. Offline requests can reuse that MLAT listing alongside an independently cached main feed. Complete processed
cache hits are reused, with progress explaining that their local archives were
not read. If a previous import recorded unreadable aircraft traces, supplying a corrected archive retries the damaged feed, even when its filename and byte count match the previous copy. The repaired day is published after all its required feeds parse successfully. A failed repair leaves the existing day catalogue available.
Within the same feed set, a fully parsed, release-identified covering cache or verified union of regional caches takes precedence over an exact cache hit with recorded trace parse errors. When only partially parsed data is available, the usable tracks and the missing-member warning remain available. The same `--pad-km` and `--include-jets` considerations above apply.

### Read a saved search result

`fdop report RUN_DIR` reads `RUN_DIR/result.json` and prints the Markdown report. You can also
pass the JSON file directly. The command uses the stored answer, gates, candidates and warnings,
so you can review a run offline after moving the recording or its archive cache. Use `fdop report RUN_DIR --min-confidence medium` in a script to accept only medium or high results. The command prints the Markdown report for every readable result, including refusals. Without a minimum, rendering any valid report exits 0. Relative figure
links still point to the original run’s images. To save a refreshed copy alongside them, run
`fdop report RUN_DIR > RUN_DIR/review.md`.

### `fdop runs`: the run ledger

```bash
fdop runs                 # last 20 locate runs
fdop runs --limit 100 --json
fdop runs --cache DIR     # the ledger of runs made with locate --cache DIR
```

By default, `locate` records each attempt in FrankenSQLite at `<cache>/runs.sqlite`: time, input, dates, region, lat/lon,
radius, confidence, headline, run directory and total time. A run that stops with an error is recorded with
confidence `error`, the error message as its headline, and the run directory if the run wrote anything there
before failing. Without `-o`, the error message also names that directory. If the ledger cannot be written,
`locate` warns and carries on.

Use `locate --no-history` to keep the attempt out of this database. The command still writes its reports
and uses its data cache. On Unix, `locate` and `detect` request owner-only permissions when creating run
directories and missing parent directories. If you supply an existing empty directory, its permissions apply.

### `fdop doctor [--network] [--cache DIR]`

Checks `ffmpeg` and `ffprobe`, that the cache directory is writable, smoke-tests the FFT and k-d tree, and does
a FrankenSQLite write/read round trip (plus a read of `runs.sqlite` if present). An `[info]` line says which
Census gazetteer tables are cached; `--offline` needs them for place, county and ZIP regions and for the report's
place names, and they download on first use. With `--network`, it also GETs the adsb.lol release index, the NGS
geoid API, the Census geocoder and one terrain tile. It prints `[ ok ]` or `[FAIL]` per check and exits 1 if any
check failed.

### `fdop selftest [-o DIR]`

This needs `ffmpeg` but no network. It synthesises a 1,300 s recording at a known place and clock: two audible
turboprops with harmonics, three silent decoy tracks, a 61 Hz ground hum, noise, and a 26 °C atmosphere with
wind. It writes `selftest.wav` and runs the real decode → detect → measure → search path on a flat DEM.
**PASS** requires a refined position within 100 m of the known observer, a finite positive radius from a
resolved contour, a refined clock error under 2 s, and exactly the two audible aircraft among the matches. It writes to `fdop_runs/selftest` by default.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | `locate` found no location, `locate` or `report` fell short of an explicit `--min-confidence`, `selftest` failed, `doctor` had a failed check, or `detect --fail-on-findings` flagged the recording for review |
| 2 | Error (bad input, region not found, fetch failure, ...), printed as `fdop: error: ...`; also clap usage errors |

### Region syntax

`--near` is case-insensitive, with one exception: a two-letter state after a place name with no comma must be
upper case (`Oyster Bay NY`; `oyster bay, ny` also works). Leading words such as "near", "in", "around" and
"somewhere near" are ignored.

| Form | Examples | Search area |
|---|---|---|
| State (abbreviation, name or a single FIPS code), or a list of abbreviations or names | `NY`, `New York`, `36`, `NY, NJ, CT`, `NY and NJ` | union of state bounding boxes |
| Whole country | `CONUS`, `US`, `USA`, `lower 48`, `contiguous US` | 24.4–49.5° N, 125–66.9° W |
| Place | `Oyster Bay, NY`, `Oyster Bay NY`, `Oyster Bay New York` | Census place, radius max(30 km, 3 × its equal-area radius) |
| County | `Nassau County, NY`, `Orleans Parish, LA` | Census county, radius max(25 km, 1.5 × its equal-area radius) |
| ZIP | `11771`, `11771-1234` | Census ZCTA internal point, 25 km |
| DC | `Washington DC`, `District of Columbia` | DC |
| Point | `40.87,-73.52`, `40.87 -73.52`, `40.87N 73.52W` | 30 km radius |
| Point and radius | `40.87,-73.52,20`, `40.87,-73.52,20km` | the given radius, up to 3,000 km |
| Box | `40.6,-73.9,41.1,-73.2` (S,W,N,E) | the box |

A bare place name must be unique in the US; otherwise `fdop` lists the matches and asks for a state.
Use an official descriptor to select a specific Census record. For example, `Oyster Bay town, NY` and
`Oyster Bay CDP, NY` select different centers. The unqualified `Oyster Bay, NY` selects the Census place.
`New York, NY` requests the city and needs its gazetteer record, including offline. `IN + NY` selects both states.

### Outputs

When the curve match supplies the reported location on its own, the Markdown and HTML answer tables show its curve gate and any archive-completeness gate. This includes reports regenerated from saved results.
If it displaced a trace candidate, `extra.discarded_trace` preserves that candidate's coordinates, clock,
grade and gates. The reports label its flights and ranked alternatives as trace-search results. The interactive
map lets you turn on the trace layer to compare them with the published point.

Each `locate` run claims its own output directory. With `-o`, supply a new or empty
directory. A second run targeting an occupied directory exits with an error so the
earlier answer and its figures stay together. With the default directory, simultaneous
runs with the same name use numeric suffixes. A completed run publishes `result.json`
after writing its Markdown, HTML and candidate CSV. If report creation fails, the CLI
returns an error and the directory contains partial outputs.

`locate` checks the input recording before probing, after decoding, and as it publishes the report. If the file is edited, replaced, or a symlink switches targets during the run, the command withholds `result.json` and reports an error. The check tracks the local input file. For a playlist, keep its referenced media segments unchanged throughout the run.

| File | Contents |
|---|---|
| `report.html` | Single-page report with local figures, candidates and the location estimate. Choose **Load online interactive map** to load Leaflet and request tiles covering the estimated area. A refusal shows its reason without offering a map |
| `report.md` | The same report in Markdown: answer, gates, ranked candidates, events, funnel, margin, timings, warnings, data attribution |
| `map.png`, `map.svg` | Static 1024² map on USGS Topo tiles with the final confidence grade, radius ring and runner-up markers |
| `result.json` | Everything: answer and gates, place, top 25 candidates, events, chance-match calibration, atmosphere, funnel, margin, warnings, heat map, figures, timings |
| `candidates.csv` | Up to 25 trace candidates, one row per matched event. The final three columns give the source of the reported answer, its confidence, and whether a recorded budget limit cut the trace comparison short. Older results can have unspecified provenance. |
| `survey.png` | Log-frequency spectrogram of the analyzed audio, with detections and traces marked |
| `analysis_window.json` | Present for partial analyses: original-media offset, requested and decoded duration, and time-origin conventions |
| `e<N>.png`, `e<N>_trace.csv` | Per-event spectrogram with the fitted curve, and the traced points |
| `e<N>_match.png` | Each winning event's trace against the ADS-B prediction |
| `decoy_clock_<shift>h/` | On a high or medium trace answer from a `--start` or `creation_time` window: one run directory per [decoy clock](#the-gates), with its JSON, CSV and report files but no figures or map |
| `curvematch.json` | The curve match, when it ran: its places with every pass's evidence, the best place's twins along the heard flights' tracks (`aliases`), each decoy window's best place and score, the margin over the best decoy and its rank p |
| `detections.json`, `events.json`, `search.json` | Intermediate results. `search.json` keeps the best 10,000 candidates, and `candidates_total` counts them all |

The location summary, interactive and static map labels, and CLI describe what the radius measures.
In `result.json`, `answer.radius_status` is `estimated` for a measured model extent, `lower_bound` when
a sampled trace contour reaches the refinement boundary, `unresolved` when its extent remains unknown,
`nominal` for the 300 m fallback when refinement fails, or `unavailable` for a refusal. A curve match can
widen the displayed circle around a trace answer while its trace extent remains unresolved. The number in
`radius_m` is preserved. Earlier reports without the status are read as `unspecified`. The run history
stores the reported number; open the run's report for its basis.

A retained candidate for the same event–flight assignments can cast doubt on an otherwise resolved trace
radius. Within the existing 5 km local comparison, a site outside the measured contour with equal or better
evidence at a comparable scoring stage prevents a high trace grade. `radius_basis` gives the separation and
the scoring stage. An unrefined alternative might still converge to the winner.

UTC timestamps are rounded to the nearest millisecond, carrying into the next minute or date when
needed. Whole seconds omit the fractional part; rounding never leaves a `:60` seconds field or moves
the reported recording clock back a minute.

---

## Configuration

`fdop` has no config file. It is controlled by flags and these environment variables:

| Variable | Effect |
|---|---|
| `FDOP_CACHE` | Cache root. Precedence: `--cache`, then `FDOP_CACHE`, then `FDOP_CACHE_DIR`, then `$XDG_CACHE_HOME/fdop`, then `~/.cache/fdop` |
| `FDOP_CACHE_DIR` | Alternative name for the cache root |
| `FDOP_PROXY` | Explicit HTTP, HTTPS or SOCKS5 proxy for online requests, including archive streams, redirects and resumes. Unset or blank uses direct connections |
| `GITHUB_TOKEN` | Optional. The adsb.lol archive is listed through the GitHub API, which allows 60 unauthenticated calls per hour. A day costs about 2 calls |
| `FDOP_SURVEY_PNG`, `FDOP_EV_PNG_DIR` | `detect_file` example only: write the survey and per-event images |
| `EXPLAIN_DUMP` | `explain` example only: dump raw ADS-B points near each CPA |

For networks that require a proxy, set `FDOP_PROXY` to an endpoint such as
`http://127.0.0.1:8080`, `https://proxy.example:8443` or `socks5://127.0.0.1:1080`.
Optional `user:password@` credentials are passed literally to proxy authentication;
percent escapes are not decoded. An endpoint may have a trailing slash, but no path,
query or fragment. Invalid settings fail before a client opens a socket, and configured
URLs and userinfo are redacted from request error messages before truncation.
Both the regular client and background archive downloads use this setting. It applies
to every request made by these clients: `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and
`NO_PROXY` are not interpreted.

Cache layout:

```text
~/.cache/fdop/
├── adsb/<YYYY-MM-DD>/<feeds>_<S>_<W>_<N>_<E>.fdtrk   regional track store per UTC day (gzip, magic FDOPTRK1)
├── adsb/<YYYY-MM-DD>/releases.json                   archive release metadata
├── adsb/<YYYY-MM-DD>/releases-main.json              main-only discovery metadata
├── adsb/<YYYY-MM-DD>/releases-staging.json           lazy alternative metadata after a prod failure
├── adsb/<YYYY-MM-DD>/raw/*.fdopraw.gz                completed filtered raw feeds for retry
├── weather/                                          Open-Meteo and radiosonde responses
├── geoid/<lat>_<lon>.txt                             NGS geoid height at a region's centre
├── terrarium/<z>/<x>/<y>.png                         elevation tiles
├── usgs_topo/<z>/<y>/<x>.jpg                         basemap tiles for map.png
├── gazetteer/                                        Census 2024 gazetteer zips
└── runs.sqlite                                       the run ledger (FrankenSQLite)
```

Cached release listings must match the requested UTC day, repository year and feed before
they can select an archive or certify availability. A misplaced full or main listing is a
cache miss. Online discovery can replace it after a successful lookup; offline recovery
can use a valid separate main listing or completed raw checkpoints. An invalid listing
alone cannot establish that the requested day has no aircraft.

Expanded jet-inclusive stores append `+jets` to the feedset, for example
`prod+mlatonly+jets_<S>_<W>_<N>_<E>.fdtrk`. Their metadata must also contain the boolean
`stats.include_jets: true` before an expanded request can reuse them. Renaming an old
store cannot restore jets discarded during its ingestion. This coverage requirement
also applies to offline legacy caches and to partial-feed fallback.

Processed catalogues with release tags must identify the requested UTC day and feed set, including
recognized archive revisions. A conflicting tag disqualifies a catalogue even when its filename
claims full coverage. Verified processed or raw data and available online releases take precedence
over older catalogues that cannot establish their source. When only a usable legacy catalogue is
available, the fetch reports that its feed provenance could not be verified.

Availability checks look up only the main feed (prod, or validated staging when prod is
absent or its release lookup fails).
Fetches with MLAT disabled also skip its release lookup. With MLAT enabled, an optional
MLAT lookup failure keeps the successfully discovered main feed and records the error in
progress and final notes. It can retain a complete processed catalogue for that same main
feed or rebuild the day from verified completed main and MLAT raw checkpoints, including
a main-only processed fallback whose MLAT upgrade was interrupted. The live main identity
remains authoritative, and checkpoint metadata never authorizes a download. If no local
rebuild succeeds, a usable main cache or the advertised main archive still supplies the day.
When the main feed needs downloading, a verified completed MLAT checkpoint can join that
fresh ingest before joint aircraft-type and altitude reconciliation. This optional feed is
loaded locally; a lookup outage never authorizes downloading an archive from checkpoint
metadata. Missing, corrupt or incompatible checkpoints retain the main-only result and
its missing-MLAT warning.
A failed main-feed lookup can also reuse a readable, covering processed main-feed catalogue,
or rebuild one from completed raw feeds and release metadata retained in sidecars or checkpoints. A main-only processed
fallback can be upgraded when verified local checkpoints contain that same main feed plus MLAT.
The report retains its existing missing-feed warnings and adds that newer or additional feeds
could not be checked. Feed preference, aircraft policy, certified jet coverage and midnight
coverage checks still apply. If the prod lookup fails, a separately validated staging release
can supply an online day after compatible processed and raw main-feed caches have been tried.
The report retains the prod error, and staging metadata goes only into `releases-staging.json`;
the outage cannot certify that prod is absent or prevent a later online retry from finding it.
Completed local MLAT remains eligible even when both metadata lookups fail. Without verified
local main-feed data or a valid staging alternative, the original lookup failure remains
fatal, including when missing days would otherwise be allowed.

If discovery succeeds but an advertised fuller or preferred main archive fails during download
or ingestion, a verified processed main-feed catalogue can still supply the day. It must cover
the requested region and time, aircraft policy and required midnight context under the online
cache rules. When no processed catalogue is usable, completed raw feeds can reconstruct the day,
including a staging download whose publication was interrupted before prod became available.
Newly advertised release identities remain authoritative for their own feeds: an old prod
checkpoint cannot substitute for a changed prod archive, while a verified alternate staging
feed remains eligible. Requested MLAT can join the reconstruction from a completed download,
including when its current release lookup failed. The normal joint builder retains aircraft
types, altitude reconciliation, provenance and coverage checks. Recovery never downloads an
archive identified only by a checkpoint.
The report retains failed-feed details and actual missing-feed warnings. A successful new
catalogue keeps priority, and later online runs retry the preferred upgrade while reusing
completed raw feeds. Final catalogue publication failures remain errors.

If the advertised prod archive fails and neither processed nor completed raw main-feed data
can supply the day, an online fetch now discovers and tries staging. It validates that
release's day, repository, feed and archive parts, then uses the same complete-stream
ingestion and day-store publication as the ordinary fetch. Requested completed MLAT
checkpoints join the same build without being downloaded again. The fallback retains the
original prod/MLAT failure details and any missing-feed warning. Staging metadata is cached
separately in `releases-staging.json`, and the resulting catalogue is labelled staging,
so later online runs still retry prod. Offline requests, successful main feeds and usable
local fallbacks do not trigger this additional lookup. A missing or failed staging
alternative cannot turn an incomplete archive into a completed day.
Unadvertised release identities recovered from local raw checkpoints remain local-only:
an unusable prod checkpoint cannot authorize another download of an already selected
staging archive.

If a requested MLAT archive fails during download or ingestion, a completely ingested
and successfully published prod/staging main catalogue can still supply that day. The
result retains the detailed MLAT error and missing-aircraft warning. Without a verified
processed fallback, incomplete main data remains an error under the default policy. Final catalogue
publication failures remain errors under every policy. Online retries still try to add the advertised MLAT feed,
reusing the completed main raw checkpoint; partial MLAT bytes are never published.

An advertised release with incomplete tar assets triggers a check of later tag suffixes. If all published versions are unusable, discovery records a lookup failure and can retry. When online discovery next relies on an older listing that omits a requested feed, it checks that absence again. Offline searches can still use the archives named in the old listing.

Main-only discoveries use `releases-main.json`. They never replace `releases.json` or
certify that MLAT is absent. A later online request for both feeds retries MLAT unless an
existing full listing is reusable under the established publication rules. Offline reconstruction
can combine main-only metadata with an existing MLAT-only listing without rewriting either.

Offline searches and release-lookup outage recovery can also rebuild when release sidecars
are missing, damaged, for another day, or omit a feed. Completed raw checkpoints retain the
release identity needed for local reconstruction. Valid listed feed/asset identities and
main-feed selection keep priority; embedded identities never initiate archive downloads.
Before `locate` or `fetch` clips an unpublished day, it checks whether cached main-feed files cover
the requested footprint and aircraft policy. Compatible regional tiles can cover the area together.
If measured flyovers or weather expand that footprint, `locate` checks availability again before
loading the catalogue. When the larger area changes the usable clock window, the search updates
its weather coverage, metadata fallback and curve comparison to match. Explicit start times and
full decoy windows remain binding. An ordinary request can reuse expanded raw checkpoints. A cache from an unrelated region or an
ordinary cache used for an expanded search cannot establish availability. The rebuild still verifies the
full payload, coverage, time window, aircraft policy and midnight context before reconciling
heights and publishing a store. Reports note recovered metadata; source cache files stay unchanged.

ADS-B day ingest rejects a feed when every trace member fails to parse. A nonempty trace
needs a finite numeric timestamp; missing or malformed timestamps cannot establish an empty
day and follow the same recovery path as unreadable members. Explicitly empty traces, finite
zero or fractional timestamps, and readable feeds with no aircraft in the requested region
and time remain valid. When some trace members are unreadable, the report warns how many
were skipped. Raw checkpoints and processed day catalogues whose saved counts show every
trace failed are skipped while the fetcher looks for another usable copy. This cannot identify
older false-empty caches whose saved counts incorrectly recorded successful parsing.

A processed day with recorded trace parse failures also checks for a fully parsed local repair
before reuse. Complete raw checkpoints for every original feed can rebuild the day
and restore omitted aircraft, including offline. Exact original releases keep priority;
an offline repair can also reuse a complete, validated replacement release for the same
UTC day and feed. Every required feed, including MLAT when present, must be fully parsed
before the processed day is replaced. Recovery keeps the existing time, region,
aircraft-policy, altitude and feed checks. An unavailable or incompatible repair leaves the
usable catalogue and its incomplete-data warning in place. If publishing an optional repair
fails, the existing catalogue remains usable and the report explains the failure.

Online requests can also repair a known-incomplete processed day when the required feeds
have valid local checkpoints or advertised release identities. They reuse fully parsed
raw feeds and retry only missing or partially parsed original feeds, with a warning before
a potentially large download. Each
feed gets one repair attempt in that request. A failed or still-incomplete replacement
keeps the previous usable raw reports; the processed day is replaced only after every
original required feed parses completely. Completed individual raw repairs remain reusable
if another feed fails, while the old day catalogue and its missing-member warning stay
available. Healthy cache hits keep their existing behavior.

A different advertised release can replace an incomplete original feed only for the same
feed and UTC day. A complete original raw checkpoint keeps priority, avoiding an unrelated
download when another feed needs repair. A changed-tag download must parse completely
before it can replace older raw reports. The repaired day records the actual selected
release tags. Completed replacements remain reusable offline and during a later online lookup outage;
local identities authorize reuse only. They never authorize another archive download.

Completed raw feed checkpoints live under `adsb/<YYYY-MM-DD>/raw/` as
`<feed[+jets]>_<S>_<W>_<N>_<E>.fdopraw.gz`. They retain the filtered reports before
cross-feed reconciliation, including both altitude measurements, duplicate reports and
leg-boundary provenance. A later online `locate` or `fetch` can reuse a completed feed
when another feed failed, including an MLAT feed whose main feed failed. The archive stream
is opened when no usable checkpoint exists or an online request retries a checkpoint
with recorded trace parse failures.

When building a day from raw reports, duplicate reconciliation prefers a fresh position over
one readsb marked stale or estimated, including competing reports within one feed. Among
equally fresh reports it prefers a non-MLAT position, then the established feed preference.
Stale reports remain usable when no fresh duplicate is available. Selection stays within
the original duplicate groups and keeps the chosen report's time, position, available motion and
position-source flags. Ground and new-leg events remain available, with the existing gap
thresholds applied to the selected reports' observed times. A lower-priority duplicate can supply a missing
GNSS or barometric altitude only when its exact coordinates and one shared altitude agree,
and it carries a complete, nonstale altitude pair. This retains observed altitude offsets for
the existing leg and regional barometric corrections, with the contributing feed recorded in
leg provenance. The rule applies to fresh ingestion and raw-checkpoint reconstruction; an
existing processed day store must be rebuilt to recover evidence discarded by older ingestion.

Missing groundspeed or heading can likewise use one fresh duplicate's complete observed
motion pair. Its coordinates must match exactly, at least one finite altitude must agree,
and any other heights available in both reports must agree. Every already available horizontal
component stays unchanged and must match that donor; invalid values are not treated as
missing. Donor speeds must be positive and at most nominal sound speed, as in track cleaning.
The same feed preference selects among eligible donors, and raw leg provenance records the contributing
feed. Separate incomplete reports cannot be combined into a new speed/heading pair.

A missing observed climb rate can independently come from a fresh duplicate with the same
matching geometry, even when neither report has a complete horizontal speed/heading pair.
The donor rate must be finite; an existing preferred rate, including zero or an invalid
nonmissing value, is preserved. Raw reconciliation records the contributing feed. Merging
overlapping processed stores also recovers a missing rate when exact coordinates, finite
height and altitude provenance agree. Feed preference, duplicate intervals and leg boundaries
stay unchanged, and track construction keeps its existing motion checks. This retains measured
vertical motion for interpolation instead of forcing it to be reconstructed from sparse heights.

Reuse requires the exact release metadata and ordered assets, time filter,
unknown-aircraft policy and midnight-context version. A fully parsed exact spatial checkpoint
with the requested jet policy takes priority. Otherwise, reuse prefers a fully parsed covering
checkpoint over an exact or smaller covering copy with unreadable trace members. Within the
same completeness tier, ordinary checkpoints keep priority over jet-inclusive copies, then the
smallest covering rectangle wins. Both its filename and embedded coverage must contain the
request; a filename alone is not proof.

An ordinary search can also reuse a completed `--include-jets` raw checkpoint after the
ordinary covering checkpoints in the same completeness tier have been considered. Its embedded identity must certify the
jet-inclusive ingest. Known jets are removed before cross-feed/type reconciliation and
regional altitude correction, and retained-aircraft/point counts are recomputed. This
preserves the ordinary ingestion policy without downloading the completed feeds again.
The reverse reuse is forbidden: an ordinary checkpoint cannot satisfy a jet-inclusive
request. A processed jet-inclusive day store cannot satisfy an ordinary request either,
because its altitude corrections may already incorporate the jets. Source checkpoints
and processed stores remain unchanged.

If no fully parsed exact or single covering checkpoint is usable, two or more compatible,
fully parsed regional checkpoints can supply a wider request together. Their embedded
coverage must jointly cover the entire requested rectangle, with no tolerance for
uncovered strips or holes hidden by rounded filenames. Release, time, midnight
context and aircraft-policy checks still apply to every contributing view; expanded
views lose known jets before an ordinary build. All original observations reach the
existing flight-boundary, duplicate and altitude reconciliation. Archive-wide bytes,
member counts and parse errors count once across these views of the same release;
retained-input counters still describe the combined inputs. Fully parsed exact and
single-covering successes keep priority, including their rounded-name behavior.
If no complete view covers the request, the original partial exact or covering copy remains
usable with its parse warning; otherwise the previous partial-union fallback remains available.
A complete regional union can therefore repair a partial exact hit without mixing damaged
members into the repair. Only one decoded union is held at a time, and a second union pass
is needed only when the complete pass excluded partially parsed components.

All retained raw reports still enter the ordinary altitude and boundary reconciliation
before the final requested-region filter. This also lets an offline retry recover a
narrower region after a larger download completed but its day-store publication was
interrupted. A changed finite geoid reference can
reuse the same checkpoint: finite GNSS heights shift by the old reference minus the new
one before ordinary cross-feed reconciliation and barometric correction. This lets a
retry use a newly available geoid correction without downloading the completed feed again.
Raw barometric heights, missing-altitude values, motion and flight boundaries retain their
original bits. The cached source is unchanged, and identical geoid references bypass the
conversion entirely. All raw floats and boundary times are stored as integer bit patterns,
preserving missing-altitude NaNs and exact timing. A complete empty feed is reusable;
a truncated ingest is never published. This
private cache is written atomically and checked through the gzip footer when loaded.
A missing, incompatible or damaged checkpoint causes a fresh download of that feed.
A checkpoint-write failure warns and keeps the current successful ingest; it does not
change final day-store publication errors.

Complete processed day caches satisfying the requested coverage keep their priority. When
MLAT is requested, a main-only processed fallback no longer hides completed raw feeds:
`--offline` upgrades it when compatible checkpoints can rebuild the same main feed together
with MLAT. Joint raw
reconciliation restores MLAT-only aircraft and retains the shared altitude and aircraft-type
evidence. Missing, damaged or incompatible raw feeds leave the processed fallback usable;
MLAT-disabled requests retain their main-only cache path.

If no processed day cache is usable, `--offline` can also rebuild one from completed raw
checkpoints and cached `releases.json` or `releases-main.json` metadata.
An online request whose main release lookup fails tries the same local reconstruction before
using an available staging alternative. Local reconstruction opens no network request or
archive stream. A successful recovery reports the lookup failure and that newer or additional
feeds could not be checked.
It validates that each release belongs to the requested day and feed, then applies the same
raw identity checks and geoid conversion as an online retry. A usable prod checkpoint takes priority over staging. Available requested
MLAT is reconciled with the main feed; if requested MLAT is unavailable, a main-only result
keeps its missing-feed warning. MLAT alone cannot supply a day. An upgrade that adds MLAT
to an existing processed fallback requires its selected main feed together with MLAT;
a different main feed cannot substitute for the selected one.

The rebuilt day is atomically saved for later searches, so this recovery needs a writable
cache. A final day-store write failure remains an error. No network client or archive
stream is opened in local reconstruction. For recent ended days, the CLI's availability
check recognizes a completed raw main-feed filename paired with valid same-day release
metadata; full checkpoint integrity and query policy are checked during reconstruction.
Metadata alone, temporary files and MLAT-only data do not establish that availability,
and unfinished UTC days remain pending.

These checkpoints add disk usage for the filtered raw reports. They do not save entire
multi-gigabyte archives, resume an unfinished feed across process restarts, or recover
raw information from older processed-only caches. No extra flag is required, and ordinary
completed-day cache hits with sufficient requested coverage still take precedence.

Cached day stores are tried from the smallest covering box to the largest. A store is reused only when it
can be read and its stored box and time interval cover the requested slice of that UTC day. Loading also
verifies the gzip checksum and complete footer and rejects undeclared decompressed data. An unreadable
or incomplete cache is identified in the progress output, and other eligible caches are tried before
downloading again or failing in `--offline` mode. Partial feeds retain their missing-feed warnings.
If no single cache covers the request, compatible completed regional `.fdtrk` stores can supply it
together, including offline without raw checkpoints or release listings. Their recorded rectangles must
cover the entire request, and each store must cover its whole time interval with matching release tags,
feed/jet policy and verified boundary support. Existing merge rules reconcile observations after geoid
adjustment. A flight split into separate visits to one cached region can be reconnected when one
original leg from another region spans the excursion and supplies fresh matching observations at
both endpoints. The visits must retain their clipping markers, compatible aircraft identities and
no eligible ground or new-flight boundary. Several partial donors cannot establish that connection
merely through their combined time span. Unresolved overlapping legs of one aircraft still cause an
error. This reuse does not rewrite the source files. A request without sufficient compatible cached coverage still needs archive data.

Cached day stores are scanned one leg at a time to summarize each aircraft across all requested days,
then rewound on the same open files to retain every leg of aircraft that may intersect the requested
region and time. Combining bounds before selection preserves a flight crossing the region between two
UTC days; keeping the whole aircraft also preserves merge keys, feed preference and interpolation
anchors. Summaries also keep each original leg's first and last report. When separate cached legs
can join across a gap shorter than 30 seconds, their reported-turn envelope remains eligible even
if the turn leaves both separate day boxes. The normal merger decides continuity and recomputes
boundary hints before the final crop; the selector changes no stored report or flight boundary.
This adds two reports per original leg to the summaries, rather than retaining their full point
arrays. Overlapping catalogue legs also retain an envelope for turns whose interior motion
is recovered from a fresh duplicate. It uses observed speeds and the existing sub-30-second
turn bound, checks actual leg spans rather than empty gaps between visits, and does not
compound padding through regional unions. The final merge and crop still decide support. Original day metadata and altitude references remain available even when no aircraft from a
day is selected. This reduces retained track data for selective requests. A cached file containing
selected aircraft is decompressed twice, so broad requests may save little memory and pay for the extra
scan. When the merged catalogue is cropped to the requested window, complete flight legs keep their point buffers and discarded legs release theirs as the crop proceeds. The binary store format is unchanged.

Newly ingested day stores also retain the original reports needed to join a flight across UTC midnight,
even when neither day's separate segment enters the cached region. Boundary support uses the closest
airborne reports within the existing five-minute cross-day join limit, with their interpolation neighbours;
source endpoints in the existing archive padding also keep their interpolation support. Duplicate
candidates at those timestamps remain available for feed preference. This does not retain hours of
worldwide position samples or bound total process memory. Stored flags and compact boundary metadata
preserve cuts made by spatial filtering and ground or restart boundaries, including a marker after
a feed's last airborne report or in a ground-only companion feed. A midnight join
may bridge a filtering cut only when both day stores certify that their boundary support was retained.

Online multi-day requests refresh older day stores without this coverage marker. Before
using such a legacy store offline, the fetcher tries compatible completed raw feeds and
cached release metadata to rebuild verified boundary support. This can restore an aircraft
whose two day fragments enter the requested region only after joining across midnight.
The retry keeps the selected prod or staging feed and cannot drop MLAT already present in
the processed store. A main-only store can gain boundary support even when requested MLAT
is unavailable; its missing-feed warning remains. Complete caches with valid required
coverage keep their fast path; single-day cache reuse is unchanged.

This reconstruction opens neither a network connection nor an archive stream. Missing,
corrupt or incompatible raw evidence leaves the selected legacy store usable with its
midnight-coverage warning. That warning remains in the final report, including when it
comes from the curve matcher's separate real/decoy catalogue. The coverage marker does not
survive spatial/time cropping, which may remove the reports it certifies.

Concurrent searches publish track stores through separate, exclusively created staging files, so one
writer cannot truncate another writer's cache. A load also rejects bytes after its compressed member,
including additional gzip members; a damaged cache goes through the recovery path above.

Weather responses, terrain tiles, geoid heights and file downloads also use private, exclusively
created staging files. Concurrent runs cannot share or truncate one another's in-progress response.
Census gazetteer ZIPs are parsed before reuse; online searches replace an unreadable, malformed or
empty table only after downloading and parsing a valid replacement. A failed download or validation
leaves the published cache intact. Offline searches report the unusable cache path and how to repair
it; a valid cache is reused without any request.

Open-Meteo hourly responses and radiosonde soundings also pass the requested weather checks before
their cached JSON is reused. Online runs refresh an incomplete cached response once through the
existing request/retry policy, and publish the replacement only if it is usable. Offline runs retain
the validation error and normal fallback behavior. A failed refresh leaves the earlier response
intact, including any hours it can still serve. Missing hours or an unusable profile do not create
a failure marker for the whole query; transport and provider errors retain the existing 30-minute
backoff.

A valid live weather response remains usable if its cache cannot be written. The run reports
the persistence failure instead of discarding valid temperature or wind data. This applies to
pressure-level and surface weather, radiosonde station listings and individual soundings;
provisional and final weather profiles retain the warning. A failed write creates no offline
cache, and invalid responses still follow the existing validation and fallback rules.

For uncached multi-day searches, each UTC day is built and atomically cached as soon as all of its
requested feeds finish, while the remaining days continue downloading. Completed raw feeds pass through
a bounded queue instead of accumulating until the last download. If MLAT fails, a completed prod or
staging feed is still cached under its actual partial feedset; an MLAT-only remainder is never published
as a main catalogue. The online request still reports the feed failure. Offline runs can reuse the
surviving main feed with an explicit missing-MLAT warning. An online retry loads matching completed raw
feeds and downloads the missing ones, then rebuilds them together so their raw altitude and aircraft-type
information can be reconciled correctly. Final day-store cache-write failures remain errors, after other
days receive their save attempts. After publication,
a completed day keeps its actual open cache
file, original metadata and aircraft bounds; its point arrays are released while other downloads run.
Fresh bounds come directly from the built reports, and selected fresh files are decoded once when all
days are ready for the final merge. The saved handle stays attached to that day's data if another writer
replaces its public cache pathname. Active ingestion, incomplete days, the day currently being built,
and the final selected tracks still consume memory; this is not a total process-memory bound.

Each cached release listing records whether its lookup began after the publication window closed. Online discovery refreshes provisional listings and older listings that lack that record, even after the cache is copied or restored. Offline runs can still read them. Split-archive
listings are also rechecked before each uncached online download, regardless of age: a contiguous
`.aa`, `.ab`, ... prefix cannot prove that its final piece is present. Existing complete day-store hits
bypass that lookup, and settled whole-tar metadata remains reusable. Archive parts must be one matching
tar or a contiguous split sequence; checksum sidecars are ignored, and missing, duplicate, empty or
unfinished parts are rejected. Offline runs use valid cached listings and retain missing-feed warnings.

A complete archive must also contain at least one recognized aircraft trace member. An empty tar,
a README-only archive or unrelated JSON cannot establish aircraft coverage. A readable trace with no
aircraft selected in the requested region remains valid. A failed prod archive can use the existing
staging recovery instead of publishing a false empty catalogue. Raw and processed caches that explicitly
record zero source trace members are rejected; legacy caches without those counters keep their existing
handling.

An ingested archive is complete only after both tar end blocks and the entire transport have been
read. Each downloaded part must deliver exactly the byte count in the release listing, including
any resumed transfer and zero padding. A size mismatch prevents publication of the raw feed checkpoint
and day store, even when the concatenated byte count matches. Missing end blocks, a late download
failure or nonzero trailing data also prevent publication. This catches a missing final split
part even if every listed part downloaded successfully. Existing day stores cannot reveal whether an
older ingester accepted an incomplete source archive; recovering such missing data requires fresh
ingestion.

A streamed download resumes only when its initial response supplied exactly one valid strong HTTP
ETag. Resumed requests send `If-Range`, and the response must carry the same strong tag before any
further bytes are accepted. Changed, missing, weak, malformed or duplicate tags fail the download,
including a same-length replacement or a full response after the server ignores the range. A final
`416` length probe must also repeat the pinned tag. The already streamed prefix cannot be rewound
safely during archive ingestion; rerun to fetch the current object afresh.

A complete download without a strong ETag still works. If it is interrupted after delivering bytes,
or requires another partial response, it fails explicitly before making an unverifiable resume
request. Weak ETags and `Last-Modified` alone do not establish the byte identity required here.
Retries before any bytes have been delivered can still start afresh.

Day caches retain aircraft with unknown types. For data API callers using
`IngestSpec.keep_unknown = false`, that policy is applied after cross-day legs are merged:
a recognized type on either adjoining day identifies the complete joined flight, preserving
both halves of its geometry. A missing or unrecognized designator can be replaced by a known
one; the first recognized type still takes precedence over a later conflicting known type.
Only flight segments that actually join share this metadata. Separate flights of the same
aircraft and flights whose type remains unknown are still excluded by the strict policy.

Within a day's feed merge, the first recognized aircraft type in feed-preference order takes
precedence over an unrecognized designator from another feed. If no feed recognizes the type,
the first nonempty designator is retained and the usual unknown-type policy applies. This does
not change which feed supplies duplicate positions; boundary-only records cannot supply identity.

Across overlapping cached days, duplicate positions first prefer a fresh report over a stale
or estimated one, then follow the per-position MLAT flags. When both quality flags tie and
both original legs identify one known feed, the existing preference
for prod, then staging, then mlat applies within the original 50 ms duplicate intervals.
The merger keeps those original feed ranks while combining leg-level source labels, so adding
another day to the same merge cannot erase that preference. Mixed or unknown original sources
retain the existing representative. Position flags keep their observed values, and the selection preserves flight
boundaries and join limits. This also works with existing day stores when both reports and
their unambiguous origins remain available; it cannot restore points already discarded within
a cached day. Missing speed or heading can use the same complete-report recovery after the
preferred position is selected, with exact coordinates, finite altitude and altitude-source
agreement. Available motion, duplicate intervals, position flags and boundary ownership stay
unchanged; a previously discarded duplicate must still belong to a surviving original interval.

Malformed scalar entries inside an otherwise valid aircraft trace are skipped individually,
like the existing null and object entries. Valid surrounding reports and ground/new-leg markers
are retained, rather than losing the entire aircraft. Invalid JSON still fails parsing. These
recoveries apply during fresh ingestion; existing day stores are not automatically rebuilt to
restore previously discarded aircraft or improve their cached type metadata.

Missing, malformed or blank aircraft IDs fall back to the ID in each `trace_full_<id>.json`
member name. This keeps independently named aircraft separate during feed merging even when
their metadata IDs contain only whitespace. Nonblank metadata remains authoritative; IDs are
trimmed and lowercased, retaining readsb's `~` prefix. Existing day stores need fresh ingestion
to recover tracks previously merged under a blank ID.

When neighboring track stores overlap, reports within the existing 0.05 s duplicate interval
prefer fresh positions, then non-MLAT positions, even if a lower-quality report arrived slightly
earlier. The merge preserves
the previous flight-leg joins and same-quality choices, including interleaved overlaps from
three or more files. Unjoined legs retain their original point allocation.

Archive ingestion and cached-window slicing retain the original samples bracketing a sparse segment that
crosses the requested region and time window, even when neither sample is inside. The straight chord must
enter both at the same time. They also retain a candidate when the full coordinate rectangle of the
bracketing observations overlaps the region and their time interval overlaps the request: a turn can enter
around a corner during a narrow time window even when the time-clipped chord misses it. The rectangle is
never clipped using the chord's assumed motion. This can retain additional boundary anchors for exact
track scoring; it does not assert that a crossing occurred. Short turns can also leave that rectangle.
Fresh reports with finite subsonic speeds and changing headings now retain a surrounding candidate
envelope over intervals shorter than 30 seconds, using the endpoint Hermite controls' possible reach.
Raw ingestion, cached-aircraft selection and final store cropping use the same envelope. This keeps
original observations for the normal track validation; it does not certify a crossing or bound arbitrary
inferred motion. Before feeds are merged, raw ingestion also retains a candidate supported by one
complete observed endpoint vector when the other endpoint lacks speed or heading. Its additional
reach uses only the available endpoint's observed speed and the same sub-30-second interval. The
missing components remain missing until a fresh, agreeing duplicate actually supplies them; the
unchanged final store crop still requires supported motion. This lets complementary feeds preserve
a turn that each would otherwise discard before reconciliation. Invalid present motion, stale
reports, original flight breaks and longer gaps retain their existing exclusions.
Ingestion does not infer a crossing across a ground report or restart marker;
cached-window slicing does not cross stored flight-leg boundaries. Separate retained sections remain
separate legs, so filtering cannot invent a straight chord through discarded reports. Two neighbouring
samples on each side still anchor interpolation, and the track model's existing gap and geometry checks
still apply. No positions are invented. Older narrow caches that already discarded an aircraft need fresh ingestion to recover it;
the fix can use bracketing
samples in an existing wider cache, but cannot restore samples absent from the stored data.
Raw checkpoints from the older retention policies are no longer reused; fresh ingestion creates version 3
checkpoints. Completed processed stores remain usable, including their existing missing-report limitations.

`locate` and `fetch` reuse the agreed NGS geoid height cached for the region's centre in both online and
`--offline` mode. Offline mode uses the −30 m default only when that height is absent, unreadable or invalid,
and warns when it does. Going offline therefore preserves the altitude reference of a valid cached run.

### Data sources

Weather providers expose conservative sound-speed and wind envelopes from their complete
resampled profiles, including spatial and temporal interpolation and the existing bounded
surface-temperature adjustment. Unknown or numerically uncertifiable providers supply no
envelope; a few sampled locations cannot certify a whole region. Column path averages use
the actual endpoint-cell slopes and the integrated middle, so subtracting large cumulative
values cannot corrupt a short extrapolated path. The one-metre minimum averaging interval
and the existing constant extension outside the height grid remain in place.

Weather profiles retain the original hourly rows that bracket the requested time window. Missing
temperature, pressure or winds in unrelated hours do not discard usable weather for a short recording.
Complete grids with matching selected UTC timestamps keep regular-grid interpolation. Different
leading or trailing rows are aligned by those timestamps. When complete cells have different hourly
phases, each retains its own temporal brackets and the existing inverse-distance-squared spatial
interpolation and harmonic averaging of sound speed combine them. The report identifies that
interpolation choice separately from missing cells; a fully covered grid remains complete for cache reuse.

A pressure-level or ERA5 surface cell with one missing hour can still contribute its other observed hours, alongside
any complete cells. When these observations supply every required hourly bracket on a common time
axis, each hour uses inverse-distance-squared spatial weighting, and adjacent hours interpolate sound
slowness and wind vectors. An incomplete cell's last good sounding never extends through its missing
hours. The same recovery works when no individual cell covers the entire window. If partial cells add
no usable observations or their hourly phases cannot be combined, complete cells retain their existing
interpolation. Without complete cells, an uncovered edge or interior hour or incompatible partial time
axes still invokes the existing fallback sources and warnings. An incorrect location count is refused.

This recovery also accepts omitted hourly rows, including a cell with only one observed hour.
Sparse rows must remain ordered on a whole-hour cadence, and their combined observations must
supply every required interpolation bracket. Complete-column interpolation still requires its
original contiguous axis. Omitting unavailable rows therefore retains the same measured weather
as keeping those rows with missing values, without interpolating across an uncovered hour.

Reports identify the partial hourly grid, its complete-cell count and retained cell-hours. The recovered
profile does not extend beyond its supported times. It also retains certified sound-speed and wind
bounds from every contributing hourly slice, including the rounding allowance for temporal interpolation.
These bounds let the archive selection retain the physical source positions needed by warm-weather
traces and let the search use its existing conservative geometry shortcuts. An invalid or uncertified
slice leaves the whole provider unbounded. Offline runs reuse the same cached response. Online
repair compares complete-cell counts first, then retained cell-hours: a refresh can restore additional
observations without completing another cell. Equal or poorer responses preserve the existing cache;
more complete cells retain priority over a larger collection of partial observations. Recovered surface
hours retain the standard lapse profile and existing surface-wind policy; they do not supply observed
upper-air winds. They can replace the constant fallback atmosphere, or provide the usual hourly
boundary-layer temperature adjustment when usable radiosondes are available.

Pressure-level profiles distinguish missing wind observations from measured calm. A missing or
invalid surface vector uses the nearest observed pressure-level wind through the existing height
extrapolation; missing aloft vectors interpolate between observed levels or extend the nearest
one. A finite zero speed remains calm even when its direction is undefined. Positive speeds
require a finite direction from 0 to 360 degrees, and a profile without any observed aloft wind
is still refused. Reports count surface and aloft recoveries separately, using only retained
cells, hours and levels. Surface-only weather keeps its existing fallback behavior.

An observed pressure-level wind is also retained when its coincident temperature is
missing, provided the pressure lies between retained thermal observations. Its height
is interpolated in log pressure between the existing hypsometric endpoints; temperature
and humidity stay on the original thermal segment. This can recover the only measured
winds aloft without replacing them with surface weather. The profile still needs at
least two observed aloft temperatures, and missing-temperature winds above that support
or below the surface are not extrapolated. Reports count these recovered observations
separately, using only retained cells and hours.

Partial cached grids remain usable offline and still trigger an online repair attempt. When a
refresh fills some hours but loses others, it can recover missing profiles from the earlier reply
for the same cells. Each reused hourly profile must pass the existing parser on its own; temperature,
pressure and winds stay together, and changed coordinates, elevation, units or hourly phase prevent
that cell from being combined. Usable refreshed rows retain priority. The combined response is used
and cached only when it improves coverage over both replies, with a warning retained on offline reuse.
Complete refreshed grids keep their original path. A failed or unimproved refresh preserves the
cached partial response. This counts coverage, not geographic accuracy.
A window ending after 23:00 UTC requests the following midnight; an offline run needs that covering
response cached. Complete-grid descriptions count retained hours rather than every downloaded hour.

Radiosonde station listings are validated before a cache hit or replacement is accepted.
Missing or empty feature lists and listings without usable US station coordinates trigger
an online refresh instead of disabling radiosonde lookup for the 30-day cache lifetime.
An unusable refresh leaves a valid stale listing available. Invalid individual entries are
skipped; a valid catalogue with no stations covering the requested dates remains reusable
for other dates.

The station catalogue also accepts IEM's four-character virtual IDs, such as `_AAA`,
which group historical station aliases. US metadata, valid coordinates and archive-date
checks still apply; existing continental station cache keys are unchanged. If a response
contains several profiles, the first usable sounding through 5 km is retained. An incomplete
earlier alias cannot hide a later usable one, and a warning counts these recoveries. Profiles
are not combined, and a usable first profile, including measured calm, keeps its priority.
This follows the [IEM radiosonde archive's station-ID scheme](https://mesonet.agron.iastate.edu/archive/raob/).

Radiosonde selection first keeps the existing nearby-station blend. If required 00Z/12Z
launches are missing, it tries next-nearest stations within 700 km for those launch times only.
Preferred and recovery attempts share the existing limit of four stations. Complete preferred
coverage keeps its original blend and does not request farther stations. Recovery also works
offline when the alternative profiles are cached.

Whenever contributing stations cover different launch times, the atmosphere combines actual
observations at each launch time, then interpolates sound slowness and wind between those times.
This also applies when nearby preferred stations supply complementary or overlapping coverage:
one station's older sounding cannot dilute another station's current observation. Farther-station
recovery uses the same model.
Progressive weather results use the same temporal model as the final result. The description
names contributing stations and counts requested and usable soundings; warnings identify
different station coverage, recovered launches and still-missing launch times. If recovery remains incomplete, the existing policy
interpolates across missing launches and extends the nearest sounding beyond observed times,
with a warning recording that limitation. Preferred stations with matching observed launch
times retain their existing interpolation exactly, including shared gaps in coverage.
A measured zero-speed radiosonde wind remains calm even without a direction tag, including
wind-only levels between temperature observations. Nonzero winds need a finite direction
from 0 through 360 degrees; missing or malformed vectors remain missing and can only be
filled from usable observations. A sounding with no observed winds aloft is still refused.
Wind-only radiosonde levels inside the observed temperature range inherit both temperature
and relative humidity from the same surrounding thermal observations. Adding a wind layer
therefore preserves the original sound-speed profile while retaining its measured wind.
Thermal observations keep their measured humidity or existing missing-dewpoint fallback;
wind-only levels outside thermal support remain excluded.

If none of a response's profiles qualifies with supplied heights, the radiosonde parser
retries observed wind rows that have pressure but lack height. It places them by log-pressure
interpolation between an unambiguous monotone sequence of measured pressure/height anchors,
within the original temperature support. Supplied heights and measured winds retain priority;
missing-height temperatures are not used. A previously usable profile keeps its existing
selection and atmosphere. Progressive and final warnings count the retained recovered winds.
The recovered heights are not extrapolated; the existing wind interpolation and endpoint
extension still apply after the profile is assembled.

| Data | Source | Notes |
|---|---|---|
| ADS-B and MLAT tracks | [adsb.lol](https://adsb.lol) `globe_history_<year>` GitHub releases | ODbL. One global archive per UTC day (`prod` about 3.6–3.9 GB, `mlatonly` about 0.3 GB), streamed and filtered to the region; `staging` is used when `prod` is missing, or when its release lookup or archive fails and no usable local main catalogue remains |
| Aircraft engine class | `crates/fdop-types/data/icao_engine_class.tsv` | 2,614 ICAO type designators → piston, turboprop, jet, electric or other. Known jets are dropped by default and retained with `--include-jets`; unknown types are kept |
| Weather | [Open-Meteo](https://open-meteo.com) historical forecast (pressure levels) and archive; [Iowa Environmental Mesonet](https://mesonet.agron.iastate.edu) radiosondes | Pressure levels first; only on failure, load radiosondes and surface weather concurrently. A slow service does not discard a usable profile from the other source. Radiosonde stations are selected by archive dates covering the requested sounding brackets, so a station closed today can still serve historical recordings. US country metadata includes Alaska and Hawaii stations; their full identifiers are preserved when requesting soundings, while continental stations retain their existing cache keys. The 15 °C standard atmosphere is used only if no usable profile arrives, with a warning |
| Terrain | [AWS Terrain Tiles](https://registry.opendata.aws/terrain-tiles/) (Terrarium encoding) | z10 for the coarse search, z13 for the fine search. When a requested tile cannot be loaded, use the finest cached parent down to z10, including coarse tiles prefetched for this search. If neither is usable, check the queried position's finer cached tiles through z13, finest first. Recovery never downloads another resolution, and a finer tile supplies only its own footprint inside a missing tile. Warnings distinguish parent resolution loss, distinct finer tiles used and queried positions that actually fell back to 0 m. A prefetch miss alone does not imply a zero-height observer. A pixel below −430 m, lower than any dry land, is seabed or a spike in the tiles: it is left out of the blend, and a cell with nothing left counts as sea level |
| Geoid | [NOAA NGS](https://geodesy.noaa.gov) GEOID API | Converts GNSS heights to MSL. Taken once two reads agree, then kept in the cache; −30 m, with a warning, if the reads fail or never agree, or under `--offline` |
| Regions, places, ZIPs | U.S. Census 2024 Gazetteer files and the Census Geocoder | Online and offline replays reuse cached containment for an exact query. On a cache miss, offline reports use Gazetteer internal points |
| Basemap | [USGS The National Map](https://www.usgs.gov/programs/national-geospatial-program/national-map) Topo tiles; OSM in the HTML report | |

A successful Census containment lookup is saved under `gazetteer/containment/` in the cache root.
Subsequent reports reuse that reply for the same coordinates rounded to six decimal places, endpoint,
benchmark and vintage identifier. The report notes a cache hit and keeps `census-api` as the
containment source. The Census service can update the boundaries behind `Current_Current`. Remove
the saved entry to request current boundaries on the next online lookup.

---

## Architecture

```text
franken_doppler_finder/
├── src/                     fdop binary: cli.rs, pipeline.rs (locate), ledger.rs, doctor.rs, selftest.rs
├── examples/explain.rs      score named (event, flight) pairs at a point; residual diagnostics
├── examples/truth.rs        known place + clock: archived passes near it vs the detected events
└── crates/
    ├── fdop-types/          shared types: geodesy (WGS84, ECEF, ENU), time, atmosphere, .fdtrk store, engine table
    ├── fdop-http/           HTTP/1.1 client on asupersync + rustls: retries, resumable streaming, idle timeout
    ├── fdop-data/           adsb.lol ingest and track-store build, weather, terrain, geoid
    ├── fdop-core/           audio, spectrogram, detection, tracing, fitting, physics, track models, search
    └── fdop-geo/            region parsing, gazetteer, reverse geocoding, static map, reports
```

| Crate | Depends on | Main external crates in use |
|---|---|---|
| `fdop-types` | — | serde, serde_json, flate2 |
| `fdop-http` | — | asupersync (`tls-webpki-roots`), serde_json |
| `fdop-data` | types, http | tar, flate2, png, rayon, serde_json |
| `fdop-core` | types | fsci-fft, fsci-opt, fsci-stats, rayon, png, serde_json |
| `fdop-geo` | types, http | frankenpandas, zip, png, jpeg-decoder |
| `franken_doppler_finder` (`fdop`) | all five | clap, fsqlite, asupersync, rayon, serde_json; fsci-fft and fsci-spatial in `doctor`'s smoke tests |

Design notes:
- **Detection is a template bank, not peak picking.** On a log-frequency axis, changing `f0` only shifts a
  curve vertically, so one template per (speed, distance) scans every (time, pitch). Scoring takes the
  *minimum* of the approach and recede halves, which rejects flat tones and one-sided transients.
- **A compressed survey image is scored at the spread its lines were set at.** A recording loud mostly while
  one pass goes over inflates every row's MAD, so noise and ridge shrink together and the image's robust spread
  falls (0.18–0.4 on short Livermore clips, against 0.57–0.78 on the development and null recordings). Under
  0.5 the image is multiplied up to 0.5, at most ×4, and clamped again; at or above it nothing changes.
- **The search is flight-centric.** It does not grid the whole region. For each event and each flight, every
  moment of the flight is a candidate CPA: the recorder then sits on the perpendicular to the path through that
  point, at a distance that fits the measured CPA distance, and the moment fixes the recording start. A hash join
  on (east, north, recording start) finds the places two events share in O(N) time.
- **Archive coverage includes the fitted trace's approach and departure.** The `locate`
  pipeline retains its largest upper CPA distance, with a 5 km minimum and 15 km of context,
  and expands the footprint when the received trace requires farther emission positions.
  The bound uses the retained trace times, generous distance and CPA-time ranges, and the
  largest speed allowance of either weather outcome. It evaluates both distance endpoints:
  a smaller CPA distance can require a farther approach at the same received-time offset.
  Each attempt selects its atmosphere before cropping the archive. Its certified upper
  sound speed expands fitted distances into physical source distances, including homogeneous
  wind; cold weather never shrinks the previous footprint. Terrain prefetch follows the
  physical CPA range. A missing weather certificate retains the previous footprint with an
  explicit coverage warning. The curve matcher's separate real/decoy catalogue receives the
  same weather-expanded footprint.
  Longer or weakly constrained traces can require substantially more cache and processing work;
  no new spatial cap is imposed. The physical range bound covers homogeneous constant-velocity
  support; it does not establish complete coverage for arbitrary curved tracks, spatially
  varying propagation or the approximate geographic box padding. The archive's 1200 s time
  padding is retained as a minimum. If a fitted trace needs earlier emission positions,
  the source-time window expands using the same fitted range bound, including up to twice
  its fitted sound-travel time for subsonic wind and 300 s of interpolation context. Any
  additional UTC day must be available, and the weather request covers the earlier sources.
- **Candidate geometry and clocks use the observer's propagation medium.** Each candidate
  ground point uses the path-averaged atmosphere at that observer for its speed, distance and
  recording-clock checks, with wind in the observer's frame. A constant local east/north wind
  still rotates in ECEF as the observer moves. The same moving-medium travel model is used by
  exact trace scoring. A different column beneath the aircraft can supply an initial proposal,
  but cannot reject that candidate's supported geometry or shift its implied recording start.
  Uniform calm arithmetic is unchanged. The coarse CPA locus remains approximate; search
  budgets and confidence gates are unchanged.
- **Wind-delayed passes survive the early source-time crop.** The search first keeps its
  existing scan and sampling phase, then also examines the earlier retained track span
  when the atmosphere is windy, varying or unknown. Only an explicitly uniform calm
  medium with the same finite positive sound speed as the search and event fit retains
  the original crop alone. All recovered points still meet the original geometry,
  recording-clock, track-gap and terrain checks and use the same hypothesis budgets.
  This prevents a still-air time estimate from excluding a distant pass before its
  moving-medium travel time is evaluated. It does not replace the approximate spatial
  reach or establish complete terrain coverage. Extra coarse work can be substantial
  for late events on long retained flight tracks; the catalogue's 1200 s pre-padding
  is relative to recording start, not a per-event work limit.
- **Weather-dependent geometry survives the spatial shortcuts.** The coarse search retains
  its original padded region and expands it using the complete provider's certified upper
  sound-speed bound. Physical CPA distance cannot exceed fitted distance times that bound
  divided by the fit's sound speed. A certified wind-magnitude bound also supplies conservative
  speed limits before the observer is known. Without a certificate, the requested box supplies
  the finite cross-track interval. Narrow regions between sampling times remain eligible;
  bounded interval probes also use each observer's actual weather when its permitted range
  falls between regular cross-track samples. These probes must pass the original gates.
  A neighboring coarse sample outside the speed gate still supplies its geometric CPA
  plane, so acceleration cannot erase the bracket around an otherwise valid narrow-region
  crossing. The intervening crossing must satisfy the unchanged speed and other gates.
  Additional-flight confirmation uses the raw fitted-distance shortcut only for an
  explicitly uniform matching still-air medium; otherwise exact CPA, speed, distance,
  clock and trace checks decide. This can recover a flight that the corrected gates
  permit but the uncorrected distance excluded. Full-track closest approaches are reused
  across confirming events at the same candidate observer, with at most 4,096 cached
  tracks and 16,384 retained CPAs. When that storage fills, the original scan continues
  without losing visits. Ordinary calm-air time windows, per-event weather, gates,
  exclusions and trace scoring retain their existing behavior. These changes have no
  measured end-to-end speedup yet. Unknown providers can require more weather queries;
  a finite sampling grid does not guarantee recovery through arbitrary discontinuous weather.
- **Alternative flight assignments can recover another measured aircraft.** A broad optional
  event can take the only flight available to a narrower event even though the broad event
  fits another flight. Confirmation can reassign that optional match and add the missing
  event at the same observer and recording clock. If the best occupied pass cannot be
  reassigned, other qualifying occupied passes remain eligible, in fit order. Those
  alternatives are qualified in one scan, and each physical pass is tried once per event.
  After those one-pass swaps reach their fixed point, a bounded fallback can move two
  optional owners in a chain ending at an unused physical pass. Qualified occupied choices
  and each owner's best unused exit are reused within that fixed candidate state; the
  catalogue is not rescanned for every chain. Every new match must pass every existing
  physical and independent-clock gate; locating pair assignments remain fixed, and a physical
  pass cannot be counted twice. A final check uses the newly selected visits, including returning
  aircraft whose old assignments were distinct. The complete reassignment must preserve or improve both fit
  score and calibrated evidence, including unheard-pass costs. Every eligible candidate within
  the existing confirmation budget gets this opportunity before ranking. Each accepted reassignment
  adds an event from the existing list; this is bounded recovery, not a globally optimal assignment
  search. It adds clock-check work, with no measured end-to-end performance or field-accuracy claim.
  If an optional match instead fails its independent clock, previously selected confirmers
  keep the first retry. Originally unmatched events can then use the physical pass that pruning
  freed, with every existing fit and clock check. This applies only to candidates already
  admitted for confirmation. A different return by the same aircraft is not a freed pass;
  retained matches, their order, observer and shared clock remain unchanged by this recovery.
  Adding a match to a refined candidate records that its fine-grid assignment has changed.
- **Hillside rejections can reach the observer's exact closest approach.** The initial CPA line
  uses terrain beneath the aircraft. A climb or descent over a slope can therefore imply the
  wrong distance or recording start at a candidate observer, even when the real pass fits.
  When observer terrain differs and the aircraft has vertical motion, the coarse clock uses
  the actual source-to-observer vector in the existing propagation calculation. It no longer
  assumes that this sampled position is closest approach merely because a broad clock window
  accepts it; two otherwise valid flyovers can therefore retain a shared recording clock.
  Flat-terrain and zero-vertical-motion calm points keep their existing clock arithmetic.
  If that point
  passes the coarse geometry and region checks but fails the clock check, and the observer's
  terrain differs, the search retries the nearest exact CPA in its existing 150 s window.
  A geometry rejection can use that same retry even when another point or a later visit by
  that track already supplies a hypothesis. Each source-time sample retains its ordinary
  points and successful fallbacks before retrying rejected geometry. The retry also clips the
  approximate cross-track ray to the requested box, so a narrow region can supply a candidate
  even when the approximate distances all fail. Nearby points with different recording-clock
  evidence remain eligible; proximity alone does not make their hypotheses interchangeable.
  The exact pass must still pass the original clock, speed, distance, track-gap, interior-CPA
  and terrain-clearance gates. The clock correction uses the existing sample grid and retry windows;
  recovered points count against the existing hypothesis budgets, and confidence rules are
  unchanged. The extra exact-CPA work can increase search cost. This retry does not replace the
  approximate terrain projection or guarantee complete coverage of a hillside.
  The native `known_clock_hillside_flyovers_reach_the_hypothesis_join` regression now runs
  through search and refinement. Before the retry, grades +0.1, +0.2 and -0.2 produced no
  hypotheses or location; all three now recover both intended core matches within 0.494 m
  and 0.005 s, with no truncation. The flat control, wrong-clock and physical-gate controls
  pass too. These are synthetic search cases; the reference and field recordings have not
  been replayed.
- **Rejected reports cannot hide a separate supported flight segment.** Track cleaning keeps the
  original longest physically consistent chain, then can recover another supported chain wholly
  before or after it. Every retained interval must be separated by more than the existing 180 s
  gap limit and physically reachable from its neighbours under the same speed/vertical limits.
  Each interval becomes a separate model; interpolation never crosses the hole. The original
  model and existing split keys stay intact; additional models use deterministic `#recoveredN`
  suffixes. Overlapping alternatives and a denser ambiguous winning component remain unresolved.
- **Unusable GNSS reports cannot erase separately supported corrected-height flights.** If
  preferring GNSS-height reports removed other points, the builder can retry reports whose
  barometric heights were already corrected to MSL. Each recovered model needs at least three
  retained reports under the existing position, velocity and gap checks. When preferred models
  survive, recovery uses only observations more than the configured gap (180 s by default)
  outside their time coverage. Added models must also be physically reachable from their nearest
  kept neighbours under the same motion limits and position allowances. When corrected-height
  speed reports are missing, retained preferred-model positions can supply the existing checked,
  subsonic motion envelope for this reachability test. A preferred model with reported speeds
  must corroborate every consecutive position triplet and every available horizontal report;
  an accurate report cannot erase otherwise supported coverage. Rejected positions cannot set
  that limit. Accurate telemetry returning on a corrected-height segment also keeps this
  recovery available, after all of that segment's retained triplets and reports agree.
  Its reports cannot enlarge the preferred model's motion envelope. Contradictory, stale
  or invalid telemetry, unidentified support and reported speeds
  on a two-point model retain the previous envelope. Preferred samples, velocities, order and
  keys stay intact; added parts use deterministic `#correctedN` suffixes.
  No spline crosses these gaps, and raw pressure altitudes cannot enter this recovery.
- **Missing speed reports do not impose a 200 m/s aircraft limit.** Finite negative groundspeeds
  are treated as unavailable in the builder's local copies before chain selection and
  corrected-height recovery, matching the existing velocity-interpolation policy. Stored
  reports, nonnegative speeds and infinities remain unchanged. If the established track
  cleaner loses reports and every groundspeed report is missing, three consecutive positions
  can establish a faster motion scale. Their adjacent horizontal velocity vectors must agree
  within the existing 25 m/s tolerance and obey the existing gap and vertical-motion limits.
  The inferred consistency envelope is capped at the nominal sound speed. The same cleaner
  retries with that envelope. If a long slow portion still hides a coherent faster section,
  fresh three-position groups can admit only their supported adjacent chords. Any available
  headings must agree, and invalid nonmissing speed reports cannot request this recovery.
  A usable original winner can only gain reports: the longer replacement
  must retain every report of that winner in order. A few closely spaced valid reports therefore
  cannot suppress recovery of the rest of a fast flyover. Existing supported parts separated
  from the winner keep the original selection; an extension cannot swallow their coverage.
  Complete tracks and displaced supported rivals also keep their treatment.
  Velocities still come from the retained positions; unsupported fast turns remain unresolved.
  This supplies geometry to both searches without changing engine selection or confidence gates.
- **A slow portion cannot erase a separately corroborated faster pass in the same leg.** When
  the original median-speed envelope leaves a chain incomplete, an additional faster chord
  can use its two endpoint speed/heading reports. Each report must independently agree with
  the observed horizontal motion within the existing 25 m/s limit, be positive and no faster
  than the nominal sound speed, and respect the existing vertical and gap bounds. The local
  check also permits a turn when both endpoints independently pass the established arc
  prediction from the opposite heading and the observed displacement. Only that exact report
  pair supplies support, at an interval strictly below 30 s; a report cannot excuse its own
  bad heading. The original direct-chord check remains first, and the global speed
  envelope is unchanged for other chords. The longer chain must retain every original winning
  report and cannot absorb a separately supported part. Complete original chains stay intact.
  After that recovery, an incomplete leg with mixed velocity availability can also recover
  adjacent missing-speed chords supported by three consecutive positions with missing speeds.
  Their horizontal velocities must agree within the same 25 m/s limit and satisfy the existing
  subsonic, vertical and gap limits. This allowance stays local: it cannot cross a finite-speed
  report or an uncorroborated gap, and the longer chain must retain the preceding winner and
  separately supported parts. Entirely reported and entirely missing legs retain their
  established recovery paths. No search-confidence threshold changes.
  If that still leaves the track incomplete, another recovery can cross a valid speed report
  inside an otherwise position-only portion, or the boundary where reports stop. Newly
  permitted chords involving a speed report need mutually consistent fresh positions and
  agreement with every available local speed and heading. The preceding winning chain must
  already contain independently corroborated fresh reported motion. Earlier recovery
  permissions remain available; the new pass can only extend the preceding winner, preserving
  all of its reports and separately supported parts. Complete preceding results stay unchanged,
  and missing velocities remain derived from positions rather than counted as reported measurements.
  The anchored mixed retry also permits a missing heading on a valid speed report, checking
  its magnitude against both adjacent position chords. Those checked edges remain available
  for the headingless retry even before they form a longer chain: a mixed-speed section can then
  connect through a headingless bridge. Available headings, fresh-triplet requirements and
  the preceding winner's independent reported-motion anchor still constrain these new edges.
  A further recovery also permits missing headings when three consecutive fresh positions give
  two agreeing secants and all three valid speed reports agree with their adjacent chords.
  Available headings must still agree as vectors. Only adjacent edges touching a missing
  heading gain this allowance; infinite headings, conflicting speeds and stale positions
  cannot justify it. Earlier recovered edges and every preceding winning report remain
  available. This works even when every heading is missing, without manufacturing reported
  velocity credit or changing the interpolation model.
  Four fresh positions can also retain a faster, steadily turning portion whose valid
  groundspeeds are present but headings are missing. The first three positions predict
  the fourth; all speed reports and available headings must agree with the inferred arc.
  The existing two-sided finite-difference velocity tolerance must also resolve the turn.
  This grants only supported adjacent missing-heading edges, preserves earlier winning
  reports and separate supported parts, and leaves interpolation and report credit unchanged.
  A resolved acceleration can supply the same local support when neither agreeing secants
  nor a steady arc explains it. Three positions determine the acceleration; a fourth must
  independently match its prediction. All four scalar speed reports, every available heading,
  and the interpolation's endpoint and interior velocities must agree within the existing
  25 m/s allowance. Reports must be fresh, subsonic, and less than 30 s apart. This keeps a
  long slow segment from deleting a later supported acceleration or deceleration merely
  because its heading telemetry is missing.
  If speed reports also disappear, a position-based acceleration check can preserve
  the same supported motion. Four fresh positions are required; the first three predict the
  fourth. At a missing speed report, the fitted velocity must agree with both adjacent
  observed chord vectors within the existing 25 m/s allowance. Available speed and heading
  reports still constrain the recovery. Mixed-report tracks require independently supported
  fresh reported motion in the preceding winning chain; wholly missing-speed tracks rely on
  the four-position check. This acceleration retry preserves every earlier winning report and
  separately supported part, grants only local missing-velocity edges, and keeps the existing
  gap, vertical-motion, subsonic, interpolation and reported-velocity-credit rules.
  A final steady-turn retry can retain missing-speed arcs that the secant and acceleration
  checks cannot support. Three fresh positions determine a circle and its angular rate;
  the fourth must independently follow that motion, and every available speed and heading
  remains a constraint. Both endpoint secants and central finite-difference derivatives
  must resolve the inferred arc within the existing 25 m/s allowance. Only locally supported
  adjacent edges gain permission; earlier winning reports and separately supported parts
  retain their protection. Recovered positions do not gain reported-velocity credit.
  Missing interior speed or heading can also use a tangent independently corroborated by
  four fresh positions, with the target observation inside that support. The same turn,
  report, sampling and subsonic checks apply. If those positions independently support
  constant acceleration, the existing central derivative keeps priority; a circular fit's
  positional tolerance cannot disturb an already supported accelerating trajectory.
  Accepted reported velocities, local vertical motion, knot positions and recording times
  remain intact. The added physical regressions compare analytic positions and received
  Doppler, including acceleration-preservation controls; real recordings need replay.
- **Close passes can seed the search between grid lines.** A measured distance interval can fit wholly
  between the default 350 m cross-track samples. When a side has no accepted grid point, the search tries
  an interior point using the terrain height at every probe. A rejected point outside the requested
  region or recording-clock window cannot suppress that attempt. The distance, terrain-clearance,
  region and recording-clock gates apply to every accepted point.
- **Overlapping flyovers are compared by shape.** Close CPA times and a small-integer tone ratio alone do
  not identify one aircraft. Detection compares modelled curve shapes; search compares measured traces at
  the same recording times after fitting their frequency ratio. Distinct shapes can seed separate flight
  matches. Compatible harmonics remain one event whichever is strongest, and insufficient overlapping
  trace support keeps them grouped.
- **Hidden curves get a residual scan before weak detections can mask them.** The first template-bank
  pass accepts strong events. One additional pass searches their remaining evidence, retaining the
  original coverage counts and score normalization. Weak-only recordings keep their ordinary scan,
  then get one final primary-bank retry after every existing detection stage. A second weak curve
  can then win cells previously dominated by the first curve's template. Earlier candidates keep
  priority; the retry retains live ridge ownership, coverage denominators and the remaining
  proposal/detection allowances. Its new scores must stay below the strong line, preserving the
  existing measurement-line gate even when later refinement strengthens a curve.
  Both passes share the existing candidate allowance and detection cap. This lets different curves
  with the same tone and CPA reach measurement; their initial cell winner no longer has the only chance.
- **A pass heard near the start or end gets a short template.** A short transition (1.25 d/v at most
  24 s) is scored by a 24 s template, which needs 8 of its 12 path samples on each side, about 16 s of
  recording before and after the CPA. A nearer CPA cannot be scored however loud the pass, and a clip
  under about 32 s gives the bank no cell at all. After both passes, a 10 s edge template
  (`DetectParams::edge_half_s`) scores exactly the cells its 24 s template cannot cover within 24 s of
  either end. It works on the evidence the accepted curves left, from the silence line, under the passes'
  suppression, residual and marking rules, so every detection the passes accept is the same with or
  without it. `refine` keeps the 10 s half. The stage runs only on the frames near each end, and not at
  all when the passes stop at three times the detection cap.
- **Compressed images also use contrast-first recovery.** The swell that compresses an image also
  shrinks the ridges of the pass that made it. It raises every row together, which inflates each row's MAD
  before the frame contrast can take the swell out. On Livermore's N1387U_R44, a 157 Hz tone 33 dB over its
  neighbours at the CPA had a row z of 1 to 1.5, and nothing in its image scored over 2.88. An image under the 0.5
  floor therefore gets a second one from the same levels, with the frame contrast taken first and each row's
  robust z after it (`LogSpec::contrast`). After the primary and edge stages, the full bank scores it on what the accepted
  curves left, at the strong line, 4.5, since the lines were not set on this image. Its detections follow all
  the others, which keep their order, harmonic grouping and measurement, and carry `from_contrast`. No null
  recording is under the floor, so no null run tests them, and an answer resting on one counts as measured
  past the old line. On swells of noise alone the stage adds nothing up to 30 dB. From 35 dB it adds strong
  curves of its own, and the measurement gates refuse them.
  After every existing stage, including the fast banks, a final contrast-first edge scan can recover
  a pass whose short clip cannot cover a full template. It uses the ordinary edge bank's coverage guard,
  the same residual ownership mask and strong line, and only the remaining candidate budget and
  detection slots. Before acceptance, native survey frames must support one coherent Doppler curve
  inside the seed's original frequency/time cell. The check uses the original sparse sample count, so
  denser sampling cannot raise the score merely by adding correlated observations. It searches exact
  frequency-rounding intervals and bounded subframe clock phases, retaining owned samples as zero.
  Earlier detections retain priority; recovered seeds carry `from_contrast`, preserving
  the existing guard on answers that depend on expanded detection. Four fixed 30-second synthetic
  clips now reach physical measurement where the original stage sequence found no detection (Testing).
- **A supplemental bank covers faster subsonic passes.** After the primary, edge and contrast stages, templates
  continue the original speed spacing above 175 m/s, up to the existing measurement bound of 0.8 times
  sound speed (about 194, 215, 238 and 263 m/s at 343 m/s). Full-length fast templates run first, followed
  by their short edge templates near the recording's ends. The fast edge scan uses the ordinary edge
  bank's coverage guard, so it supplies only cells the corresponding full-length template cannot cover.
  Both fast stages use residual evidence, share the remaining candidate budget and detection slots,
  and must clear the existing strong line. Ordinary edge templates still use the silence line.
  Earlier detections keep their order. Refinement permits these faster seeds inside the same measurement
  bound and preserves an edge seed's short half; legacy seeds keep their original refinement path.
  A faster coarse seed counts as measured past the old line even if refinement lowers its speed.
  A fixed 14-scene synthetic signal-strength sweep establishes one new faint 215 m/s full-length
  recovery with no baseline event; it does not establish recovery of a real field miss. The new
  fast-edge PCM recovery assertion still fails in the native baseline: its early 215 m/s case adds
  no fast-edge seed. The contrast-edge change does not repair or weaken that separate assertion (Testing).
  After the ordinary contrast-edge stage, both fast banks also search the contrast-first image
  when that image exists. Full-length fast contrast paths run before their edge paths, using
  the remaining proposal allowance, detection slots and live ownership mask. A broadband swell
  can therefore reveal a fast curve after background suppression even when the original image
  cannot detect it. Edge paths retain the full-template coverage guard and native-frame ridge
  corroboration. Earlier candidates keep their order and families; every new candidate carries
  `from_contrast`, so its measurement keeps the existing expanded-detection provenance.
- **A shorter survey can supply the missing second aircraft.** A steep fast pass can smear
  across frequency in the ordinary one-second survey. If fewer than two independent aircraft
  survive ordinary measurement, a half-second survey first searches fast edge templates at the
  recording's true ends, using at most 48 seconds of audio from each end. It then retries full
  fast templates around detections that actually failed measurement, within bounded neighborhoods
  using their time scales and the existing ten-second suppression floor. These interior crops
  include complete template support; their seams cannot supply artificial edge detections.
  These earlier recovery candidates are measured before deciding whether a short interior bank
  is needed. Only accepted measurements own evidence between stages: a failed full-template seed
  remains in the detections and spends its original slots and proposals, but cannot hide a
  valid shorter path or make it an unmeasured harmonic child. If fewer than two independent
  aircraft remain, an interior bank uses ten-second halves for fast transitions whose natural
  shortest support fits that interval. After measuring those candidates, another bank tries
  compact paths at the primary speed grid's ordinary speeds, up to 175 m/s, if an independent
  aircraft is still missing. A close ordinary-speed pass can also fade before a full template
  ends. Both short interior banks scan complete paths on the half-second survey, including centers
  with no ordinary seed and neighborhoods the longer bank already tried. Every scored interior
  center has actual STFT support on both sides. Tiles cover at most 120 seconds of centers, with
  at most 141 seconds of working audio under the defaults. After interior measurement, an
  ordinary-speed bank checks the true recording ends, using the same at-most-48-second edge
  crops. It retains the existing full-template coverage guard and partial-edge coverage rule:
  crop seams cannot masquerade as recording ends. It uses the same compact-duration domain and
  strong line, so a short ordinary-speed transition can be proposed near an end without
  relaxing its subsequent eight-second measurement requirements.
  If an independent aircraft is still missing after those four stages, a compact bank
  uses any existing contrast-first image from the short survey. It checks complete ten-second
  paths at ordinary and supported fast speeds, with the same strong line and continuous-ridge
  corroboration used by contrast edges. A broad recording-level swell can hide a short pass
  in the original image while leaving that contrast ridge measurable. Earlier stages retain
  their candidates and priority; this stage uses only the remaining proposals and slots,
  respects accepted observed ridges and marks every added seed `from_contrast`.
  After its measurements, a final compact contrast bank checks the true recording ends in
  the same at-most-48-second crops. Both ordinary and enabled fast templates retain their
  full-template coverage guards and continuous-ridge corroboration. A cropped interior seam
  cannot supply a recording edge. These seeds also need the original eight-second measured
  approach and recede coverage; their provenance, ownership and remaining budgets are shared
  with the earlier stages.
  An accepted aircraft keeps its original measurement and owns its
  observed ridge and detected harmonic family, even when its fitted geometry is inaccurate.
  Ownership interpolates only across traced gaps of at most three seconds and never extrapolates;
  occupied samples contribute zero without shortening the scoring denominator. The retry shares
  the remaining candidate allowance and 60 detection slots, uses the same strong line, and sends
  its seeds through ordinary refinement and family measurement. Original and recovered aircraft
  share the 24-event limit. Every retry event counts as measured past the old line, including one
  whose fitted speed falls. Warnings record added candidates and any cut. Recordings with two
  independent aircraft already measured keep their original path. The short interior bank does
  not need an ordinary detection to identify a retry window, but cannot replenish an exhausted
  budget. If the remaining proposal allowance or detection slots stop short recovery, a separate
  warning reports that complete coverage could not be confirmed; detection cuts remain explicit.
- **STFT working storage stays bounded as recordings grow.** Frames transform into a reusable block of
  at most 256 columns and 4 MiB of frequency values, then copy into the final row-major spectrogram.
  A band wider than that budget still needs one complete column; parallel FFT scratch is separate.
  The final spectrogram still scales with recording length, but a second complete spectrogram and a
  separate allocation for every frame are no longer retained. Frequency bins and frame centres are unchanged.
  Digitally empty windows from delayed tracks, timestamp gaps or silent channels keep their exact
  −200 dB power floor without running an FFT. Partly observed windows, arbitrarily faint samples
  and nonfinite input retain the full transform path; the recording clock and missing-data masks stay intact.
- **Robust fits choose their winner with the robust objective.** Multiple starting geometries
  are solved with soft-L1 loss at a 0.5 Hz transition scale, and now compete using that same loss.
  A few large jumps to an unrelated ridge must not select a different aircraft merely by
  reducing ordinary squared error. The existing outlier trim and final linear fit follow
  selection; uncertainty profiles still use their original linear residual sums. No measurement
  gate or confidence threshold changes with this correction.
- **Linear fits solve emitted tone directly at each trial geometry.** The received curve is
  proportional to its emitted tone, so ordinary least squares can minimize that coordinate
  analytically within the existing 1–20,000 Hz bounds. Final linear refits and range/speed
  profiles therefore search one fewer nonlinear coordinate. Robust soft-L1 multistarts and
  explicitly fixed-tone profiles retain their original objectives. Uncertainty still accounts
  for all fitted parameters, and the observation, physical and measurement gates stay intact.
- **Guided measurement follows the predicted ridge.** It selects the nearest qualified local spectral
  peak within the existing model band, using the existing SNR and robust-z requirements. A brighter
  neighbouring aircraft no longer automatically takes over the trace when both tones enter that band.
  The peak must also stand the SNR requirement above the valley separating it from any stronger bin, so
  ripple on a stronger ridge's top does not qualify, while a separate aircraft's ridge still does.
  Standalone unguided ridge tracing selects the strongest qualified local peak within each
  slope's profile, applying the same in-band vertex, SNR, robust-z and valley-clearance
  requirements. A bright shoulder from a tone outside the band cannot hide an eligible
  aircraft ridge. The original strongest winner stays identical when it qualifies. Across
  slopes, qualifying peaks retain their existing robust-z ranking. If the initial ±25 Hz/s
  scan has no qualified direction, nearby observed peaks can propose a steeper direction:
  frequency motion must agree on both sides of the seed, and the selected direction must
  pass the existing full integration and peak gates, with observed peaks at the integration
  window's endpoints. Qualified original directions stay unchanged.
  If fixed-frequency neighboring profiles also fail, two bounded retries shift their
  centers along the original scan's -25 and +25 Hz/s directions. This can retain a
  fast ridge that moves beyond the seed band between frames; its measured motion
  must still pass the same full-window and endpoint checks. The original recovery
  keeps priority, and neither the point-selection band nor its quality gates widen.
  If recovery fails, the original direction remains available only to initialize a seed,
  never as a measured point. This does not widen the detector's frequency or speed banks.
- **Frequency estimates preserve the spectral peak's shape.** Ordinary and short windows integrate
  along the full Doppler curve. Noise exclusion accounts for the Hann main lobe and chirp smear, so
  narrowing the frequency tolerance does not count the signal as its own noise. Normalized spectra
  still select and qualify peaks. Only after qualification, local frequency interpolation restores
  the removed row background; its slope must not shift the measured tone. Preserve a valid concave
  three-bin interpolation, including a vertex between the selected bin and a neighbouring basin
  boundary; without one, the normalized vertex stands during discovery. A restored vertex stays inside the original
  frequency tolerance, so restoration cannot cross to another ridge or a removed hum, and the original
  SNR/z thresholds stay in force. If that local correction leaves the guide's narrower positional
  tolerance, another already-qualified peak inside the tolerance remains eligible. Raw-only
  calibration also tries those alternatives when the original peak has no local raw vertex,
  even if its normalized frequency stays in the tolerance. Every calibration alternative
  must supply a valid local raw vertex before it can be ranked.
  Short windows use the same separation between spectral-lobe selection and final position
  tolerance: a qualified normalized peak outside the latter can still supply a corrected
  vertex inside it. Conversely, an in-band normalized peak whose corrected vertex lies
  outside the tolerance is rejected or replaced by another qualified peak.
  An eligible original winner keeps its exact selection and interpolation.
  There is no climb toward a raw maximum several bins away: tried,
  it made Livermore distances worse and raised the evidence of wrong-date runs. No extra full
  spectrogram is retained.
- **Accepted aircraft can improve their frequency and geometry without changing discovery.** After
  the ordinary, free-trace or fitted-continuation path supplies a usable aircraft event, an optional refinement uses only
  qualified peaks whose local three-bin raw profile supports the measured vertex. A displaced normalized
  peak with no local raw vertex cannot bias this fit. The candidate must independently pass every
  original quality gate and aircraft bound on its own retained observations; otherwise the original
  accepted measurement stands. A recovered continuation uses its own spectrum and restored row
  background, including any renewed spectral band, and must also retain continuous support on
  both sides of the closest approach. Refused events keep their existing paths.
  A steep accepted pass at the 0.5 s main-window floor can make one further calibration attempt
  when the first raw-only fit fails solely for missing observations, continuous side support or
  central-drop coverage. With an existing shorter companion window, it doubles the main window
  to 1 s over the same PCM, analysis bounds, frequency band and background context. The narrower
  spectral lobe can restore locally supported raw frequencies without extending the three-bin
  correction or changing any qualification, fit or aircraft gate. The full continuous eight-second
  sides must pass before adoption. Solver, fit and geometry failures retain the original path.
  An adopted calibration keeps its own spectrum and `win_s`, and a fit warning records the retry.
  Existing successful calibrations return unchanged; failed retries preserve the original measurement.
  Final coverage, uncertainty and diagnostics use the selected trace and fit together. Ordinary
  calibration uses one fitting budget, with at most one additional budget for this bounded retry;
  real-recording runtime has not been measured.
- **Steep passes get a matched window.** A 0.5 s main window stops holding a chirp at 1/win² = 4 Hz/s. Frames
  steeper than that read a second spectrogram, with the window that matches the latest fit's maximum
  received chirp. That maximum occurs d/c before the heard closest approach and is larger than its CPA
  rate by (1 - (v/c)²)^(-3/2); the public CPA-rate readout keeps its existing meaning. There the
  peak integrates along the model's curve, the band is at least 0.25 s of chirp to allow for detection's error,
  and the noise reference spans four times the ridge's half-width (half a main lobe plus half the chirp's smear),
  as the main window's does. Both windows exclude that signal width from the noise estimate while retaining
  the original final frequency tolerance. A real tone's skirts are wider than a pure tone's; at twice, they filled the
  reference once the band narrowed, and later rounds dropped steep frames whose ridge stood 8–14 dB up.
  After the existing measurement attempts still lack observed ridge coverage, one final bounded retry
  can recover a faint pass from the original main spectrum. This includes a fitted trace with 20–79
  observations that misses the unchanged 80-point event minimum; it must gain qualified observations
  and pass the same final gates. An additional fit, geometry or solver refusal still prevents this retry.
  A short-window refusal may use a locally
  supported raw main-window vertex that passes the main window's original, tighter position band,
  full-curve integration, SNR and robust-z requirements. Successful short-window observations retain
  their exact values. The complete retry must pass every fit and aircraft gate with continuous
  retained support on both sides of closest approach before replacing the original measurement.
  Accepted measurements and failed recoveries retain their original fit and evidence. Solver failures
  and complete ridges refused for fit or geometry do not initiate this observation recovery. It uses
  one ordinary fitting budget and the existing optional raw calibration; field runtime is unmeasured.
- **A fit needs a ridge through its drop.** Two steady tones at different pitches fit a Doppler curve with nothing
  between them, at an excellent RMS. `drop_traversed` in `events.json` is the share of the central 10–90 % of the
  fitted drop that the trace travels: each continuous stretch adds its net fall, and a stretch ends at a time gap
  or where the trace steps more than 2 Hz off the model's own step. Under 15 % the event is refused. It still
  counts as heard, but it does not use an independent-event slot.
- **A short observed ridge or one-sided refusal is traced once more, without the model.** A template of the wrong shape (at the edge
  of the bank, or with speed and distance wrong together) meets the ridge over one stretch and leaves the band
  elsewhere, so the guided trace can be too short to fit or hold only one side of the pass. An initial trace
  with fewer than 20 qualified points can seed the existing free tracer before a fit exists. Empty traces
  and solver failures with 20 or more points do not gain this recovery path. Disabling free reseeding keeps
  the refusal and retains the short observed trace for inspection. When a fit is refused
  and its retained observations cover less than 8 s on either side, the ridge is followed by its own slope from that trace's
  first, strongest and last points, inside the event's analysis window. The free trace is fitted, and the guided
  rounds start again from that fit if it is plausible. The second attempt replaces the first only if every gate
  accepts it; `reseeded` in `events.json` marks it. If the initial guide was too short to
  fit and its merged free trace fails, the same first, strongest and last observed seeds
  can be traced and fitted separately, in their original order, at most three times.
  This can recover an aircraft ridge overwritten by a louder unrelated tone in the merged
  trace. An accepted merged recovery keeps priority; every existing quality and continuous-support
  gate still applies, and failed alternatives leave the original result unchanged. Fitted
  one-sided guides retain their existing recovery path. No additional event or detection is admitted.
  Side coverage uses the continuous stretch of the fitter's
  retained timestamps through the fitted closest approach. Discarded frequency outliers or retained points
  beyond a gap longer than three seconds cannot create apparent side support or block this retry.
  A recovery starting from fewer than 20 points must also retain a continuous ridge through its fitted
  closest approach, with the existing eight seconds on each side and three-second maximum gap.
  A free-trace seed that fails to establish the existing eight-entry slope history in either
  direction can retry a spectrally broadened ridge after every ordinary seed has run. A few
  isolated observations therefore cannot block a supported retry, while a seed with established
  history in either direction keeps its original path. Three observed neighboring peaks and both integration endpoints
  must support the direction; the same peak and evidence gates apply. Recovery also covers chirps
  within the original +/-25 Hz/s slope scan: a long measurement window can
  spread their signal into the ordinary noise reference even when its direction was already scanned.
  The spectral width and observed support determine eligibility, without a separate minimum slope.
  The broader noise exclusion is confined to that supported window until observed history forms,
  and recovery fills only missing
  frames. Existing frequencies and SNR remain intact. This feeds the same fit and measurement gates;
  the synthetic trace regression does not establish a new real-recording location.
  Isolated noise points beyond an unobserved side cannot supply that support. Optional raw-frequency
  calibration must preserve it; otherwise the supported recovered fit remains available.
  Trace SNR and central-drop accounting remain separate quality requirements.
  After enough observed points establish the existing local slope estimate, free tracing can
  also recover through a broadened spectral lobe. If every ordinary local slope fails to
  qualify, it retries those same slopes with the Hann lobe and chirp width excluded from the
  noise estimate. The reference expands on the same frequency-bin lattice. Peak selection
  retains its original frequency band, local maximum, valley-clearance, SNR and robust-z
  gates; seed discovery and subsequent physical fitting retain their existing paths.
  A wrong fit can pass this way too: a climbing pass in a clip that starts mid-drop
  trades speed against distance, and the retry accepts the wrong pair.
- **A fast fitted ridge can regain missing side or central-drop coverage.** When the fitted speed is
  already beyond the primary bank's 175 m/s limit and a steep fitted ridge fails only the required
  approach/recede span or central frequency drop, measurement can continue that same fit. A missing side
  renews its spectral band and window after free tracing fails. A missing central drop preserves the
  original spectrogram and the final narrowed tracing band, so continuation does not restart discovery
  or lose the ridge it was converging on.
  It continues the same ridge for at most twice the ordinary fitting budget, capped at six rounds. After
  completing the ordinary rounds, it stops when all gates pass or coverage stops growing on the missing
  side. Both eight-second sides must belong to the retained ridge through the fitted CPA: a gap longer
  than the existing three-second continuity limit ends that ridge. Isolated retained points cannot stand
  in for a missing approach. The original recording interval, normalization context, detection identity
  and CPA-drift limit remain in force. An accepted continuation retains its actual spectrum and is marked
  `reseeded`; a failed one preserves the original refusal. Existing accepted measurements keep their
  complete output. The short-fast-pass regressions below check recovered geometry and this preservation.
- **A primary that lost its ridge can yield to a usable harmonic.** A bright harmonic may lose its ridge
  through the drop while another tone from the same pass remains measurable. Both `locate` and `detect`
  try the primary first, then its detected siblings in score order only if the primary has no fit, fewer
  than 80 trace points, less than 8 s of continuous retained support on either side of the closest approach, or less than 15 %
  of its frequency drop followed. A primary that was traced but refused for another reason (such as its
  fit RMS) or measured below the aircraft limits keeps its own result: on the recordings
  checked, every sibling chosen over such a primary measured the pass worse. The first usable sibling
  supplies the family's single event. If all refined attempts fail, a changed survey seed that
  lost its ridge can retry from its original detection when free reseeding is enabled. Original
  primary and sibling seeds are tried in their established order, after every ordinary refined
  attempt. Each recovery must pass every aircraft measurement gate; otherwise the original
  primary refusal remains. This can recover a complete aircraft when survey refinement follows
  a brighter interrupted neighboring curve. Accepted refinements and complete physical refusals
  retain their existing path. A recovered original seed is marked `reseeded` with a fit warning.
  The recovered detection retains its `harmonic_of` link and always counts as measured past the
  old line, including when the primary had a strong survey score.
  When a refined sibling succeeds before the primary's original-seed retry, that unused
  primary remains eligible for the existing independent-event recovery. Its result is
  appended without replacing the accepted sibling, and the ordinary observed-motion
  grouping decides whether it supplies a second aircraft. Another harmonic of the same
  aircraft still counts once. The existing score floor, recovery triggers, measurement
  gates and independent-event limits continue to apply.
  If fewer than two independent aircraft remain, an unused sibling of a complete refused
  primary can also be measured as a separate event. It must have distinct two-sided observed
  motion from every complete refused member of that family. The primary remains refused;
  compatible motion or insufficient overlap refuses the sibling too, with its trace and fit
  retained for inspection. All extra attempts retain expanded-measurement provenance.
- **An empty catalogue search can expose a missing measured aircraft.** Two accepted acoustic
  fits do not establish that two catalogued flights explain them. After all ordinary clock
  attempts finish with a complete empty trace search, `locate` can measure remaining detected
  siblings once on the same selected audio source and analysis interval. If their comparison
  also finishes empty, it resumes the remaining short-window survey stages in their original
  order. Stages already attempted and detector proposals already spent stay consumed; all
  accepted observed ridges retain ownership, including aircraft absent from the catalogue.
  Original events and IDs stay intact, and appended observations pass the existing measurement
  and independence gates under the 24-event limit. They retain expanded-search provenance.
  Weather and catalogue coverage are checked again for expanded observations, and detection,
  event and figure outputs include the appended evidence. Earlier work at the same exact clock
  window still consumes the original quick, fine and confirmation allowances, even if an
  intervening publication check searched a different window. Prior comparison cuts remain
  reported. Decoys reuse the finalized observations.
  An incomplete comparison or catalogue, an existing standing answer or a decoy attempt does
  not trigger this recovery.
- **Measurement slots belong to independent aircraft events.** The same measured-curve comparison used by
  the search groups duplicate seeds and harmonics before deciding whether the 24-event allowance is full.
  Fits below the existing aircraft limits (28 m/s or 200 m closest distance) do not fill it either. Later
  detections can therefore supply missing flyovers. Distinct overlapping Doppler shapes still count separately.
  The comparison does not fill long unobserved gaps with interpolated ridge points: those invented
  comparisons could overwhelm the actual overlap and merge different aircraft. Exact observed endpoints
  remain usable, and an allowance derived from the 360-point sampling grid preserves gaps caused by
  thinning. At least eight shared comparisons with support on both sides are still required to establish
  distinct motion; missing evidence alone never creates another aircraft.
  `locate` keeps at most 24 independent events after final grouping, with a warning if a better representative
  changes the grouping enough to exceed that limit. Original detection ranks still determine the measurement-line
  gate; grouping does not give a newly reached weak event the status of an earlier one.
- **Sparse tails cannot waste the trace's observation allowance.** Time-uniform sampling can repeatedly
  select the same endpoint beside a long unobserved gap, leaving a dense observed ridge with only a few
  retained points. The search keeps those original selections and fills unused slots from actual observations
  between them, without exceeding its existing 360-point full-trace limit. The 40-point quick sample
  stays unchanged, and successful quick fits and established full-trace proposals retain priority.
  When all those proposals fail, a bounded full-trace clock scan can retain a supported pair between
  its fitted CPA clocks, interval endpoints and midpoint. It uses the existing quarter-second survey
  with at most 400 intervals. Conservative support bounds and exact finite-prediction counts skip
  clocks that cannot meet the existing five-point and 60% coverage requirements before fitting.
  This adds work only after the preceding quick recovery failed; it does not prove that every
  possible clock basin was found or change the comparison budgets.
  Original timestamp/frequency pairs and endpoints remain intact; no gap receives invented observations.
  Ordinary samples that already fill the allowance retain their exact output. Coverage, residual, clock and
  confidence thresholds are unchanged, and effective information remains capped by the measured fit's
  original estimate. Gapped traces can change scores and chance calibration; real-recording replays remain
  necessary to establish their effect on accuracy and confidence.
- **Hypotheses are compact.** Each is 20 bytes (a `u32` track index and four `f32`). The budgets are sized from
  physical memory: a tenth of RAM, capped at what a 32 GiB machine gets, 172 M hypotheses (3.4 GB). More would
  overflow the comparison budgets below and lower the grade, so every machine from 32 GiB up runs the same search.
  Smaller machines no longer receive a mandatory 4 GB allowance; an 8 GiB machine budgets about 819 MiB. If memory
  cannot be detected, the cap applies. Generation checks the budget while building a track's cloud, and a confirmer-only
  event keeps its exact hypothesis count and chance sample without materialising the full cloud. Vector
  capacity, temporary collections, audio, tracks and pair joins require additional memory. One event may
  take a third of the total, so a 16 GiB machine gets 86 M hypotheses and 29 M per event, and a 32 GiB machine
  172 M and 57 M. With less than a run needs, the events built last drop to confirmer-only, with a warning, so
  below 32 GiB the answer can depend on RAM. All three archived reference runs completed on the 32 GiB
  machine. In the three-day reference search, two events exceeded their hypothesis budgets.
  The busy osprey-cam search demoted four events and two other field searches one each.
  The comparison budgets default to 20 M joined points, 2 M fine cells and 2 M confirmations, above the largest
  searches estimated from real runs (about 11 M and 1 M). A pair-join, fine-stage or confirmation-budget cut is
  reported in `funnel.truncated` and the warnings. The joined-point allowance includes rejected seeds and
  is enforced within each event pair; even a partial final pair is an incomplete comparison.
  No flag changes these budgets, and they do not scale with RAM:
  the largest runs here peak at about 10 GiB on a 32 GiB machine, and smaller machines have not been tried. An
  event that exceeds its hypothesis budget, or falls beyond `--max-events`, drops to confirmer-only, which
  `funnel.hypotheses` shows;
  a budget demotion also produces a warning. If storage prevented an event from seeding a possible pair,
  `funnel.truncated` identifies the omitted event, the trace margin is provisional, and a decoy clock
  with that cut cannot count as a complete control. An event with no eligible flight hypotheses is reported with a zero
  count and does not consume a driver slot: later matchable flyovers can still seed the search.
- **Fast tracks retain the normal sampling cadence outside the reach box.** The previous fixed
  ten-second skip could jump across a small region and miss an entire close flyover. Both inside
  and outside the box now use the existing distance/velocity timestep, before the same speed,
  distance, terrain and gap checks. This adds samples on outside segments; its runtime and
  real-recording effects have not been measured.
- **A narrow region can lie between cross-track grid samples.** When a side has no accepted
  hypothesis after the regular grid and its distance fallback, clip the cross-track ray to the
  requested box and probe that interval. Every added point still passes the terrain, distance,
  region and clock checks. This recovers an in-box strip without changing the regular grid;
  inclusive interval endpoints remain eligible when the interior probes fail. This is not an
  exhaustive search of disconnected terrain pockets.
- **A narrow region can also lie between sampled moments of a flight.** If consecutive
  closest-approach lines pass on opposite sides of the entire requested box, the search finds
  an intervening line through it, re-evaluating the track and terrain during the search. The
  final partial time interval is included. This retains the regular sampling phase and sends
  every added point through the same speed, gap, terrain, distance and recording-clock gates
  and hypothesis budgets; it does not reduce the timestep across the whole flight catalogue.
- **Terrain is checked across the full cross-track reach.** A hillside can bring a later observer point back
  inside the slant-distance gate after a valley falls outside it. One failed point no longer cuts off that side.
- **A location still needs two events after clock checks.** A candidate pruned to one flyover is removed.
  Newly promoted leaders receive the same clock checks before the winner is chosen, even when many higher
  scoring coincidences fail first. Separate passes by the same aircraft remain supported.
- **Returning aircraft keep distinct physical passes.** A hypothesis's emission time selects the
  nearest interior local closest approach in time, so a closer return elsewhere in the window does not
  replace its pass during pair scoring, clock checks or refinement. Confirmation considers each local
  approach inside its propagation window, extending that window when the event's profiled CPA-time
  uncertainty reaches farther. Both the catalogue query and the local approach scan retain those
  times, with enough scan support to distinguish a true approach from an artificial window edge.
  Existing intervals and sampling stay when they already contain that support. The same timing,
  geometry and trace-fit gates apply.
  It excludes an already assigned physical pass rather than its entire track, using the pair join's
  existing 30 s emission-CPA separation. Another pass by that aircraft can therefore provide a match.
  An aircraft already heard once is also checked for later, much closer passes with no detection;
  the half-distance and 25 s hearing rules apply to those passes too.
- **Repeated flight pairs keep their alternative recording clocks.** Quick-check survivors retain the
  pair join's 20 s clock cells when they merge into 1 km spatial cells. Two aircraft repeating their routes
  can therefore reach fine scoring at both plausible recording times, where another event can distinguish
  them. Each flight pair still gets its best cell scored before its next; the comparison budgets, truncation
  warnings and confidence gates are unchanged.
- **Fine terrain can recover a missing two-flight search.** If ordinary coarse-terrain allocation
  leaves fewer than two nonempty hypothesis clouds, the search retries empty clouds using the fine
  terrain and remaining driver and hypothesis capacity. Recovered clouds use fine-ground chance
  calibration; any pair involving one uses a common fine-ground observer for quick scoring.
  Deferred raw-join recovery retains the same terrain choice. Memory overflows remain explicit
  comparison cuts. When two or more ordinary clouds exist, a later pass can recover still-empty
  clouds after the ordinary comparisons finish, including when an ordinary fine candidate survives.
  A plausible alternative therefore cannot by itself hide a supported low-altitude pair whose
  coarse terrain was wrong. Existing candidates and comparisons retain their priority; the recovery
  uses only remaining driver, hypothesis, quick and fine capacity, and any unfinished comparison is
  reported. Ordinary event calibration remains unchanged, while recovered clouds use fine-ground
  calibration. If every ordinary and empty-cloud comparison finishes without a fine survivor,
  a final pass also retries admitted nonempty coarse clouds against fine terrain. These events
  reuse their existing driver slots and replace their retained hypothesis allowances and chance
  calibration only when fine-ground hypotheses exist. The pass uses the remaining quick/fine
  budgets and reports incomplete comparisons. An existing fine survivor keeps this final pass
  disabled; omissions within its nonempty coarse clouds remain outside the recovery. Admitting
  another supported pair enables rival comparison; it does not resolve an otherwise ambiguous scene.
- **Parallel, and repeatable up to exact ties.** rayon runs the STFT frames, the template bank, tracing and
  every search stage. Each FFT is pinned to one worker so it does not nest inside rayon. Null sampling uses a
  fixed hash. Candidates with exactly equal scores can come out in a different order from run to run.
- **Sparse turns retain valid reported velocities.** If a reported tangent disagrees with the finite
  difference of nearby positions, the track builder also checks the position chords against the circular arc
  implied by neighbouring headings. Both checks use the same 25 m/s residual limit; a turn does not disable
  checks for incorrect ground speed, heading or vertical rate. Negative ground speed is never
  accepted as reported motion, including when all neighbours are at least 30 s away. The
  positions remain eligible and the existing component recovery can retain a supported climb
  or descent rate while deriving horizontal motion from those positions. Valid sparse reports
  keep their existing treatment; no vertical-rate cutoff is added.
- **Dense bad-position bursts do not hide valid predecessors.** Track cleaning searches every possible
  predecessor within its allowed time gap. The former 48-report lookback could discard usable sections or
  choose the corrupt positions merely because bad reports arrived more frequently. Exact chain-length
  bounds keep clean trajectories fast without imposing a sample-count cutoff; the physical speed,
  vertical-rate and time-gap limits are unchanged.

---

## Performance

Historical runs of the reference case on one machine, an Apple M4 with 4 performance and 6 efficiency cores and 32 GiB of
RAM, one after another with nothing else running. Treat them as an order of magnitude, not a benchmark.

| Stage | `r_nassau_clean`: county, 1 day (s) | `r_ny_clean`: NY, 1 day (s) | `r_md_clean`: NY, 3 days (s) |
|---|---|---|---|
| decode (1 h of audio → 4 kHz mono) | 1.6 | 1.6 | 1.5 |
| detect | 8.7 | 8.8 | 8.7 |
| measure (24 events) | 16.7 | 17.2 | 17.2 |
| ADS-B (UTC days cached) | 0.9 | 0.7 | 1.3 |
| tracks and terrain | 0.0 | 0.1 | 0.1 |
| search | 6.5 | 89.1 | 326.0 |
| answer, geocode, map, report | 0.7 | 0.7 | 0.4 |
| **total** | **35.8** | **118.8** | **356.1** |
| fine cells scored | 755 | 12,119 | 50,751 |
| peak memory (GiB) | 3.1 | 3.9 | 8.2 |

The state-wide run searched 10,542 track models. All three had the ADS-B days already cached. A first run adds the
archive download (about 4 GB per UTC day) and the store build. One local date usually spans two UTC days. Stored
hypothesis payload is budgeted to a tenth of RAM, capped at 3.4 GB; temporary collections and the rest of the
pipeline add to process memory.

These runs search only 3 of the recording's events, because the others do not pass the quality gates, so they are
not typical of a busy recording. Search time follows the fine cells, at 50–70 ms of CPU each. On that machine, with
a second replay running and so not a clean timing, a 3 h osprey-cam recording searched across its state scored
893,697 cells in 9,602 s (45,474 CPU-seconds, 8.8 GiB). It took 584 s when the fine stage stopped at 4,000 cells.

Audio decoding now converts FFmpeg's output incrementally with a 64 KiB conversion buffer and a
bounded diagnostic buffer. It no longer retains a second full recording as raw PCM bytes while
constructing the final sample vector: that byte copy alone was 57.6 MB per hour at 4 kHz mono.
Detection still retains the decoded sample vector, whose allocation can have spare capacity.
The decoded samples are checked byte-for-byte against the previous path; total peak memory and
real-recording runtime have not been remeasured.

Detector scoring now reuses one row of scratch per worker instead of full temporary spectrograms for every
template. Scalar-oracle and before/after synthetic comparisons preserve the scores and detections. The real
recording timings above predate this optimization; they have not been remeasured.
Search clock scans also reuse trace-fit and result buffers, preserving the original clock grid and all
candidate comparisons. Before/after synthetic comparisons check complete point scores and chosen clocks
bit-for-bit; the size of the end-to-end speedup has not yet been measured on a real recording.

Confirmation queries also use spatial bounds when an atmosphere certifies zero wind but
its sound speed varies with place, time or height, or differs from the measurement fit.
The search computes that atmosphere's maximum sound speed once and rounds each event's
physical distance bound outward before checking complete interpolated flight paths.
The original matching still-air path keeps its arithmetic. Windy, unknown or invalid
atmosphere bounds retain the full scan. Exact candidate gates, time windows, scores and
search budgets are unchanged; no end-to-end timing improvement has been measured.

Nearest-pass searches now visit the original two-second lattice outward from the proposed emission
time. After finding an interior closest approach, a direction stops only when every remaining
refinement bracket is strictly farther away in time. The lattice, refinement, tie order and boundary
preference stay unchanged, with constant scratch space. The native track suite passes 36 tests,
including 3,087 comparisons of every result bit against the exhaustive calculation.
`nearest_cpa_benchmark` runs 20,000 queries with a 150 s half-window in each of six alternating-order
trials: exhaustive 256-422 ms, outward 43-107 ms, median paired speedup **5.27x** (range 3.02-6.31x).
This uses the pinned nightly at optimization level 1 on a shared AMD EPYC 9V74 Linux x86-64 host. It is a
closest-approach component measurement; no whole-recording speedup is claimed.

The initial pair join discards duplicate flight/place/clock seeds as they are generated, using bounded
batches of 4,096 input hypotheses and ordered worker chunks. Previously it held every compatible
raw pair before deduplicating: a dense bucket could exhaust memory before the quick-check budget
was considered. The hash index, deduplication keys, active worker chunks and quick survivors still
consume memory; this is not a fixed total-memory bound. The original first representative, candidate
order, and spatial and clock cells are retained up to the configured comparison allowance.

Complete representatives now reach the quick trace check in groups of at most 4,096 seeds while
their event pair is still being joined. Rejected seeds therefore do not accumulate until the end
of even one large pair. This bounds the completed-output buffer, rather than the complete search:
the join's deduplication keys and active worker chunks still grow with the data. The joined-seed
budget counts rejected seeds and stops before an event pair exceeds the remaining global allowance.
If another distinct seed remains, the report identifies the incomplete pair and the margin gate
fails, including when this is the only or final pair. Finishing exactly at the allowance does not
by itself imply a cut. This limits quick trace checks, not total runtime: the hash index and the
last prepared worker batch still require work. Hypothesis clouds are released before fine scoring,
and fine-grid input seeds before confirmation and refinement. Already checked survivors remain
eligible for later stages, with an incomplete-comparison warning when the join was cut.

If the quick trace has too few supported observations to score any recording clock, the search
checks each distinct clock implied by the assigned aircraft's closest approach against the
full retained traces. This recovers dense observed ridges whose sparse tails dominate the quick
time-uniform sample. If those exact clocks also fail or fall outside the admitted recording
window, the search checks that window's endpoints and midpoint against the full traces.
An uncertain fitted closest-approach time can therefore leave a supported pair eligible even
when neither exact estimate fits the tighter recording clock.

Every recovered pair must pass the existing fine trace and 60% coverage gates before entering
the fine stage. Successful quick scans and exact closest-approach recoveries keep their original
result. The final fallback adds at most three distinct clock checks, followed by restoring the
winning trace fits; it skips clocks already checked on the full traces. It neither widens the
recording window nor adds a broad scan. Uneven coverage and valid clocks between these bounded
probes can still be missed. Its additional runtime has not been measured.

A rejected representative no longer discards its entire 600 m / 20 s flight-pair cell. After
all original event-pair passes finish without a cut, a recovery pass tries
other compatible seeds in rejected cells. Successful first representatives keep their cells;
each recovered cell stops at its first passing alternative. The same geometry, clock and
trace gates apply. Additional comparisons consume only the remaining global quick-check
allowance and are included in the joined-seed count. If a real alternative remains when that
allowance runs out, the funnel records the cut and the margin gate fails. Recovery streams
at most 4,096 pending seeds, without collecting raw pairs; its hash keys and accepted cells
still grow with the input. Hypothesis clouds are released after both passes.

After the established fine-stage attempts complete without truncation, the search also
revisits raw joins for aircraft assignments whose quick checks passed but whose fine grids all
failed. A fine survivor for different aircraft, including different flights matched to the same
two measured events, no longer suppresses that recovery. Existing candidates stay in the normal
confirmation, refinement and margin comparison. Successful assignments are excluded before
recovery spends either budget. Only affected event pairs regenerate their clouds, at most two
clouds at once, and unique assignment keys are released before confirmation. A retried cell closes
only after the unchanged exact fine scorer accepts a location. Remaining quick/fine limits and
truncation warnings still apply. This does not exhaust other places or CPA visits for an
assignment that already has a fine solution. Additional generation, scoring and assignment-set
memory have not been benchmarked on real recordings.

A fine-stage cell (1 km in position and 20 s in clock) retains its other quick-passing
seeds. Every original representative runs first, followed by the established failed-cell
recovery: failed cells take turns until each finds its first successful grid. Then any
remaining budget can search alternatives whose centres lie outside those successful grids'
actual local extents, or whose source-time guesses select distinct closest-approach visits.
Original candidates and the earlier recovery priorities are preserved.

A final pass also searches the uncovered edges of alternatives whose centres are already
inside a successful grid. A covered centre does not establish that the whole alternative
grid was searched. This pass evaluates only points outside earlier successful full grids
with the same closest-approach assignments at that point, within the requested region.
Both spatial polishing paths obey that same restriction and every existing geometry,
shared-clock, trace-fit and coverage gate. Recovered candidates are added alongside the
original successes.

Additional grids consume only the remaining `max_fine` allowance and count in
`funnel.fine_scored`. A deferred grid with no eligible uncovered nodes consumes no budget.
`funnel.confirmed` counts candidates admitted to full confirmation, including candidates
later removed by the independent-clock check. Retries at the same exact recording-start
window retain these consumed quick, fine and confirmation counts and any earlier cuts.
Untested alternatives at budget exhaustion produce a warning and a truncation that fails
the existing margin gate. Exact duplicate seeds are tried once. The extent check uses the
actual rounded local grid, not the larger grouping cell. It does not resample shifted grid
phases inside an already searched extent. Later peripheral grids may repeat some work:
a partially searched grid is not treated as proof that its entire extent was evaluated.
Retaining and evaluating alternatives can add memory and runtime, bounded by the existing
input and comparison budgets; no speedup or field-accuracy claim is made.

The fine grid selects the lowest-loss location where both seeding aircraft pass the
existing per-event trace-fit and coverage gates. A lower combined loss at a point that
fails one aircraft no longer discards a nearby valid pair. Eligible points retain the
original strict loss comparison and traversal-order ties; grid spacing, search budgets,
acceptance thresholds and confidence calibration are unchanged.

At each fine-grid point, the original shared-clock fit is retained exactly when both
aircraft pass those same gates. If that minimum fails an event, the fitter keeps the
best eligible clock it already examined and polishes only its neighboring scan interval.
A failed local polish cannot erase that retained clock, and the returned trace fits are
recomputed at the returned clock. If no sampled clock qualifies in a positive-width window,
the fitter also tries the recording start implied by each aircraft's exact closest approach.
This includes narrow windows: the overlap in two partially covered tracks can lie between
nominal 0.25 s samples even when both tracks meet the existing coverage gate at one clock.
Zero-width and invalid intervals retain their original behavior.
Each seed must lie inside the original joint clock window. Seeds that already explain both
aircraft retain priority, including the seed itself when local polishing misses it. If every
original scan and eligible-seed recovery fails, the fitter also searches the original scan-cell
neighborhood of each finite rejected seed: uncertain fitted closest-approach times can lie on
opposite sides of the correct shared clock. These local retries keep the same trace and coverage
gates, and stay inside the original joint window. An unsuccessful retry restores the original
rejected fit for spatial recovery. Each distinct rejected seed can add one bounded local scan;
this does not search every possible interval in a broad clock window.

Position refinement also checks these physical timing seeds when the clock scan is
widened by its cap. It uses the same unconstrained, fixed-weight trace objective as the
confidence contour: every finite seed can propose a better clock in its neighboring
interval, even when the uncertain fitted centre itself scores worse than the original
minimum. Only a strict improvement replaces that minimum. The original result wins ties,
and the returned trace fits are recomputed at the selected clock. No fine-grid
trace-acceptance gate is added to the
contour. Each distinct finite seed can require a local scan, so cost grows with the
number of assigned events. Quick screening and narrow clock windows retain their
original evaluation sequence; this targeted recovery does not exhaustively search
every possible clock interval.

If no sampled fine-grid location passes, a geometrically eligible node can now supply its
already computed rejected trace fit as the starting point for the existing bounded spatial
polisher. Probes stay inside that grid's original extent and the requested region. Every
retained point must pass the original geometry, gap, shared-clock, coverage and per-event
trace gates; a rejected fit itself never becomes a candidate. A grid that already succeeds
keeps its original result exactly and skips this fallback. Each attempted grid still consumes
the same `max_fine` allowance. Failed grids can require up to 64 eight-direction polishing
iterations, so this recovery can add runtime; no real-recording timing improvement is claimed.

If the grid and rejected-fit polishing still find no valid location, a final fallback
can instead start at the original joined location inside the existing 12% quick-check
geometry envelope. The bounded polisher keeps that envelope during exploration and applies
the original zero-slack intervals before retaining any candidate. Interior CPA, track-gap,
shared-clock, coverage, trace, region and grid-extent checks remain in force. Original grid
successes and successful trace-fit recovery retain their behavior. A rejected fit in a
separate range intersection cannot suppress this retry toward a valid location nearer the
joined seed. This adds at most one
bounded polish per failed grid, under the same fine-seed budget.

If the fine terrain also rejects the joined centre's relaxed geometry, the same recovery
checks the grid's existing nodes for a usable starting point. It chooses the lowest-loss
supported node, with the original traversal order breaking ties, and runs the same bounded
polisher. A coarse sea-level seed therefore need not discard a valid nearby hillside observer
when its centre's fine elevation is unsuitable. Successful centre recovery is unchanged;
accepted points still need the exact distance, speed, clock, coverage and trace gates.
The fallback adds at most one scan of the existing grid and one bounded polish, with no
additional search area or fine-seed allowance.

**Pair-join component measurement, 2026-11-07.** The
`dense_pair_join_with_one_million_raw_matches` workload has 1,024 hypotheses on each side,
1,048,576 compatible raw pairs and one retained seed. Exact original and updated join source
ran with the pinned nightly, Rayon 1.12.0, four workers and an optimized test build (level 2,
no debug information) on a shared AMD EPYC 9V74 Linux host. All three alternating before/after
pairs passed the same assertion; per-child kernel peak RSS and monotonic elapsed time gave:

| Median over three runs | Original join | Bounded join |
|---|---:|---:|
| Peak process RSS | 70,360 KiB | 9,472 KiB |
| Elapsed time | 0.680 s | 0.148 s |

That is 86.5% lower measured peak RSS on this duplicate-heavy component fixture. Scheduling
was shared, and these are not whole-recording timings or total `fdop` memory measurements.
The updated `dense_pair_join_keeps_one_seed_without_raw_pair_storage` regression also passed
with 16,777,216 compatible pairs and 9,344 KiB peak RSS; its original-version counterpart was
not run under the shared 8 GiB memory limit. No end-to-end memory reduction is claimed from
the additional per-pair quick-scoring and early-release changes. These measurements also predate
streaming completed outputs into the quick check; that follow-up has native ordered-output,
bounded-delivery, budget and positive-localization regressions, but no new recording measurement.

The exact-curve scorer now builds one conservative ECEF box per shortlisted trajectory and reuses it
across candidate locations, clock alternatives, refinement and decoy windows. The box encloses the full
Hermite curves, including turns outside the reported points. A trajectory proven farther away than the
existing reach limit skips the repeated closest-approach scan; uncertain geometry keeps the original
path. This does not change the reach limit, score formulas, candidate order or confidence thresholds.
The geometry and complete exact-score equivalence regressions now pass in a native core build.
Whole-recording runtime measurements remain pending; no end-to-end speedup is claimed.

Ridge tracing prepares each integration frame's time interpolation once and reuses it across the
frequency profile. Frequency interpolation, summation order, peak qualification and the three-bin
raw-background correction remain unchanged. In the native `ridge_profile_validation` component run,
384 original/current full-profile cases returned identical frequency, SNR and z-score bits, including
fractional timestamps, clipped edges and restored backgrounds. Seven alternating-order trials of
2,400 calls each gave a median paired speedup of **1.69x** (range 1.56-1.79x): original 204-292 ms,
prepared-time 117-164 ms. This used the pinned nightly with optimization level 3, one codegen unit,
real dependencies and the complete original/current trace modules on a shared AMD EPYC 9V74 Linux
host. It measures synthetic ridge-profile calls, not an end-to-end recording or its accuracy.

**Component measurements, 2026-11-04.** Optimized Rust builds on a shared AMD EPYC 9V74 host, with
alternating old/new execution order. The detector uses four Rayon workers; other probes are serial.
These medians compare the actual old and new functions, with unchanged supporting physics for the
detector and search probes. Competing builds caused substantial scheduling noise, especially in the
three-hour detector case, so these are indicative component measurements, not `fdop locate` timings.

| Component and synthetic workload | Old median (s) | New median (s) | Ratio, old/new |
|---|---:|---:|---:|
| Full detector, 240 rows × 3,600 frames, 3 trials | 22.566 | 6.317 | 3.57× |
| Full detector, 240 rows × 10,800 frames, 3 trials | 93.303 | 10.766 | 8.67× |
| Complete point scoring, clean two-event traces, 375 evaluations × 7 trials | 0.227 | 0.194 | 1.17× |
| Complete point scoring, changing-tone traces, 125 evaluations × 7 trials | 0.262 | 0.257 | 1.02× |
| Quick point scoring, 750 evaluations × 7 trials | 0.0748 | 0.0752 | 0.99× |
| Constant-velocity frequency kernel, 16,777,216 predictions × 7 trials | 0.438 | 0.246 | 1.78× |

All six detector comparisons produced identical serialized detections and cap results. Paired detector
ratios ranged from 3.3–3.8× for 3,600 frames and 5.3–11.2× for 10,800 frames. Search equivalence checks
cover 2,178 trace/clock fits and 75 complete point evaluations, bit-for-bit. Changing-tone and quick
timings show no material improvement in these probes; the clean-pair result does not imply a uniform
search speedup. The direct frequency kernel is algebraically equivalent, with worst observed relative
error below 6e-15 against the previous formula in the numerical sweep.

Candidate deduplication now indexes large groups by spherical position and clock while retaining the
same 300 m / 5 s test, match sets, greedy representatives and ordering. The saved
`benchmark_dedupe_large_clouds` compared 16,000 synthetic candidates against the previous algorithm on
a shared AMD EPYC 9V74 host, using the pinned nightly and optimized standalone Rust: 300.2 ms to 27.3 ms
at 100 m spacing (1,370 retained), and 3.885 s to 62.2 ms at 1 km spacing (16,000 retained).
Both outputs matched exactly. These are single-trial deduplication measurements, not total search
timings; real-recording runtime has not been remeasured.

The independent curve match now has 221 default speed/distance shapes (13 speeds across 17 distances) and
279 received-frequency rows at 4 kHz input. The previous counts were 187 paths and 238 rows.
Supporting faster and higher received tones therefore adds bank work and retained image storage.
Its per-tone boundary handling reuses scratch buffers, adds each clipped coverage interval in constant
time, and keeps the original scalar normalization when every tone fits. Runtime and peak memory have
not been remeasured. Additional bank rows also change the tone-prior histogram, so field grades need
replay even though real and decoy searches share the scorer and the acceptance thresholds are unchanged.
Windy runs additionally retain coarse surfaces for the frequency offsets actually used by
their stamped passes. They share the evaluated frequency rows for each shape, and each pass
still occupies eight bytes. Score and peak storage grow with the distinct shape/offset pairs;
runtime and peak memory for this recovery have not been measured on real recordings.

Weather retrieval overlaps audio analysis. Before choosing the ADS-B footprint, the pipeline waits up to 190 s for weather:
the preferred source's 40 s request allowance plus the previous 150 s allowance for fallbacks. Usable hourly
surface weather or radiosonde profiles are retained as they arrive; updates do not restart that deadline.
Each usable radiosonde response publishes an immutable upper-air profile before requests for later
soundings or other stations finish. These provisional profiles explicitly warn that retrieval is still
in progress and include only the accepted soundings; invalid responses publish nothing.
As soon as hourly surface observations and any usable soundings are available, the published
profile combines them with the final model's 1,500 m boundary-layer adjustment. Later sounding
updates retain those surface observations, and publication is ordered so an older unadjusted
profile cannot replace the combination. This works in either arrival order while further
sounding requests remain unfinished. If both fallback sources finish, their final combined
profile is used. If retrieval times out or stops early,
the best received profile survives, with winds aloft preferred over surface-only data and warnings describing
what is missing. The 15 °C standard atmosphere is used only when no usable profile has arrived.
An unfinished fetch keeps `weather_fetch_s` unavailable even when a provisional profile is usable.
After the ADS-B load, an unfinished weather job is checked once more without waiting. A later
usable profile replaces the earlier one only when the retained catalogue covers its footprint,
or after a successful expanded fetch. If that expansion fails, the earlier atmosphere and
catalogue remain usable and a warning explains why the update was not adopted. This adds no
second weather wait; a larger footprint can require another archive download.

---

## Testing

### Recover an aircraft pass freed by clock pruning

`clock_pruning_releases_a_pass_for_an_unmatched_independent_aircraft` starts with a greedy
match that fails its own clock and blocks another measured event. It checks recovery at local
and Unix clocks, with and without an alternative for the rejected event, through both the
recovery helper and the actual confirmation phase. Retained matches, observer and shared clock
must stay identical; repeated recovery must be stable, and refined assignments are marked changed.
`freed_pass_recovery_keeps_admission_locating_and_independent_clock_limits` covers rejected
admission, locating roles, incompatible clocks and the absence of a freed pass.
`freed_pass_filter_does_not_admit_another_visit_by_the_same_aircraft` uses a circular track
to distinguish the freed visit from a later valid return. Native execution of these three
regressions remains pending. Independent source review, complete-file Rust syntax parsing
and diff checks pass; no native-test, reference/field-accuracy or timing result is claimed.

### Recover a second weak aircraft from residual evidence

`weak_primary_residual_recovers_a_distinct_pass_within_existing_limits` uses analytic images
of two physical Doppler curves with the same tone and closest-approach time but different
ranges. The original template ranking accepts one curve; the new final residual retry must
recover the other at the unchanged weak threshold. It checks original candidate preservation,
one remaining proposal, exhausted proposals, a full detection cap and repeated ownership.
`weak_primary_residual_preserves_single_sources_and_weak_provenance` covers individual
sources, silence and negative owned evidence that could otherwise promote a residual score
above the strong line. `weak_primary_residual_preserves_the_complete_established_stage_sequence`
compares the same input with and without this final retry, including a stronger contrast image
and a full detection cap; all established candidate fields and ordering must remain identical.
Earlier stage-comparison tests isolate those stages before the final weak retry and retain
their original assertions. All three new tests are added but native execution remains pending. Independent
scalar scoring/masking checks, Rust syntax parsing and diff checks pass; they do not establish
passing Rust tests, PCM measurement accuracy or real-recording performance. The release selftest,
reference configurations, wrong dates and field recordings have not been replayed.

### Resume unused surveys and retain raw-frequency calibration

`unused_short_survey_supplies_a_catalogued_pair` synthesizes an 83 Hz fast pass, a quiet
catalogued 450 Hz pass and an uncatalogued 650 Hz pass. Ordinary measurement accepts the
450/650 Hz events, with no usable fast detection; sibling recovery adds nothing and the
catalogue comparison completes empty. Resuming the remaining surveys must recover both
catalogued flights within 30 m and 0.1 s, each with chi below 1 and complete trace coverage.
Original serialized observations and detections remain unchanged. The test also checks
proposal exhaustion, event/detection caps, wrong-clock refusal, recurring exact clock
windows, cumulative quick/fine/confirmation allowances and persistent truncation.

The same unchanged waveform exposed a displaced normalized receding ridge. Direct raw
spectral evidence identified the correct frequency, but the original raw-only calibration
retained only 5.98 s of continuous receding support. The bounded longer-window retry restores
9.93 s, clears the existing eight-second gate and lowers the fast match's chi from 1.146 to
0.252. The final regression requires the adopted 1 s spectrum and its single fit warning.
These are synthetic checks, not field-accuracy or performance measurements.

All three exact-helper component regressions pass with the actual core/types libraries and
pinned compiler/dependencies: the new case, existing deferred-sibling case and ordinary
short-window control. Four actual `fdop-core` unit tests also pass:
`deferred_diagnostics_match_eager_refinement`,
`failed_later_round_retains_successful_trace_and_fit`,
`continued_aircraft_use_raw_frequencies_from_their_own_spectrum` and
`main_window_retry_preserves_successful_measurements_and_failed_recoveries`.
The full core unit-test target compiles. The broader `confirmer_cap_is_reported` run was
interrupted without a verdict after several minutes; its added counter assertions are not
claimed as passed. The new physical component does exercise spent confirmation budgets.

Full `locate` orchestration, selected-source re-decoding, weather/catalogue expansion,
decoy dispatch and report writes remain outside the completed runtime checks. A full
workspace check was stopped under memory pressure in upstream `asupersync 0.5.0`; complete
workspace checks, release selftest and reference/field replays remain unverified. Workspace
format checking reports differences in existing files; focused syntax and diff checks pass.

### Repair incomplete days through replacement release identities

`advertised_replacement_tags_restore_aircraft_and_preserve_complete_original_feeds` and
`replacement_feed_progress_survives_failure_and_missing_live_metadata` exercise actual
gzip/tar reports and persisted day/raw stores. They require restoration of omitted
aircraft, truthful selected tags, unchanged unaffected feeds, preservation of usable
bytes after failed or partial replacement, and reuse of completed replacement progress.
Controls cover both suffix directions, invalid day/feed/assets, offline and healthy
caches, exact-original live priority and local-only identities without download authority.

The identical advertised-replacement regression fails with the previous helper in a
native component using the pinned compiler and dependencies. All five current repair
component tests pass, including the two replacement tests and existing original-feed,
partial-raw and durable-progress controls. The component uses exact production repair,
ingest, raw-cache, build and publication helpers with the actual `fdop-types` crate.
Independent production/test/excerpt review and diff checks pass. HTTP discovery and
the full public fetch coordinator are outside this component; full workspace checks
and reference/field replays remain unverified.

### Recover a catalogued pair from unused detected siblings

`unused_detected_sibling_supplies_a_catalogued_pair` synthesizes three independent
Doppler sources. Ordinary measurement retains a 200 Hz source absent from the supplied
catalogue and a catalogued 650 Hz source, while a catalogued 400 Hz sibling remains
unmeasured. The regression requires the ordinary search to complete empty before the
deferred measurement restores both catalogued flights within 30 m and 0.1 s. Original
serialized event values and IDs remain unchanged; added observations retain their provenance.
The same test checks complete trace coverage, the 24-event limit, cumulative quick/fine
allowances, exhausted-budget truncation and refusal at a clock shifted by 30 s.

The native component test passes with exact production measurement/recovery helpers,
the actual `fdop-core` and `fdop-types` libraries and pinned compiler/dependencies.
`offline_empty_search_recovers_an_unused_detected_sibling` adds a public `locate` test
with a real synthesized WAV and cached tracks; it is explicitly ignored unless requested
and remains unrun. Selected-source decoding, weather/catalogue expansion, curve
checkpoints, decoy dispatch and report writes therefore remain outside the completed
runtime checks. The synthetic result does not establish field accuracy or performance.

Complete-file syntax parsing and independent review pass. Two one-job full library
checks, including a reduced-optimization retry, were killed while compiling
`asupersync 0.5.0`, before reaching the pipeline. Full workspace checks, release selftest
and reference/field replays remain unverified.

### Restore aircraft missing from partially parsed cached days

`online_partial_catalogue_retries_restore_observed_aircraft_without_erasing_cache` and
`partial_online_repairs_keep_completed_feeds_until_the_whole_day_is_ready` exercise
online repair across prod, staging and MLAT feeds, failed or incomplete replacements,
missing checkpoints, release identities, offline reuse and durable per-feed progress.
They require the recovered aircraft's actual observations and preserve the exact old
cache bytes whenever a replacement is unusable.

Three native component tests pass using the pinned compiler and dependencies, exact
production repair helpers, real gzip/tar ingestion, raw checkpoints, day-store publication
and `fdop-types`. The same raw-recovery assertion fails with the previous helper. The
component excludes HTTP, release discovery and the full fetch coordinator, so the two
repository coordinator regressions remain unrun. Independent source/excerpt review,
complete-file syntax parsing and diff checks pass. Full workspace checks, release
selftest and reference/field replays remain unverified; this establishes cache recovery,
not field accuracy.

### Recover a low flyover pair hidden by nonempty coarse hypotheses

`fine_terrain_recovers_a_low_pair_hidden_by_nonempty_coarse_clouds` constructs two low
flyovers above 200 m of local terrain and catalogue alternatives that populate their coarse
clouds but fail the actual-ground fit. The regression requires the fine-terrain retry to
retain the original pair within 10 m and 0.1 s at both local and Unix epochs. Its controls
cover an already recovered event, driver and hypothesis limits, exhausted quick/fine
allowances, appropriate fine-ground calibration and preservation of ordinary successes.

The identical physical regression fails on the previous search and passes with recovery
in a native component using the pinned compiler and dependencies. Four existing terrain
regressions also pass. A fifth existing control now computes its original coarse calibration
and comparison allowances directly: its former fully failed reference search legitimately
enters the new fine-terrain retry. Exact calibration, refusal and budget assertions remain.
That corrected control compiles and passes independent source review, but its final run
was interrupted when the executor went offline.

The component uses the actual search, track, physics and `fdop-types` implementations;
it omits four unused measured-event adapters and unrelated audio/fitting modules. Full
workspace checks, release selftest, UBS and reference/wrong-date/field replays remain
unverified after dependency compiler kills and executor failures. These synthetic cases
do not establish field accuracy or runtime improvement.

### Recover observed radiosonde winds with missing heights

`pressure_positioned_radiosonde_winds_restore_a_usable_profile` constructs a thermal
column whose aloft winds have pressure but no height. It requires the fallback to recover
the same path-averaged atmosphere as the complete-height control and exercises the public
offline cache path, both sounding brackets, recovery warnings and certified bounds.
Two companion regressions cover alias priority, measured-wind precedence, duplicate or
conflicting anchors, invalid fields, calm, exact pressure anchors and bounded support.

The identical computational regression fails on the previous parser because the sounding
is discarded and passes with recovery. All three native component tests pass with the
pinned compiler, exact production parser/helper bodies and the real `fdop-types` atmosphere.
The component excludes HTTP and public weather assembly: the authored offline cache,
bracket and warning assertions have not run. Independent source review, complete-file
Rust syntax parsing and diff checks pass. Full workspace checks, release selftest and
recording replays remain unverified after dependency compiler kills and executor failures.
No field-accuracy or performance improvement is claimed.

### Wind-shifted curve tones and progressive weather

Both new curve regressions passed in a native build of the actual curve matcher, trajectory,
physics and spectrogram modules with pinned dependencies and unrelated tests disabled.
The physical PCM case retains two source tones near the supported frequency boundaries
that produced no coarse candidate before wind correction. It reaches the same exact
two-pass evidence and pass details at a known observer, preserves calm behavior and image
resolution handling, and still refuses to assert confidence without enough decoys.
The sweep regression checks clipped bands, empty frames and unchanged original calibration.
This establishes candidate recovery, not independent spatial accuracy or field performance.

All nine related weather coordinator tests also passed with unchanged source/test bodies
and the real atmosphere implementation. They include both source arrival orders, held
sounding completion, later updates, certified bounds, preferred-source and failure controls.
Full data/HTTP integration, workspace checks, release selftest and recording replays remain
outstanding; the complete core test harness exceeded the shared host's resources.

### Retain turns restored by overlapping cached telemetry

`overlapping_cached_days_recover_turns_from_interior_duplicate_motion` constructs a
physical 90 m/s turn whose interior report lacks speed or heading, or is stale. A second
catalogue supplies the fresh duplicate. The regression compares selective published,
scanned, reversed-order and offline cache paths with the full merge and crop, including
stale-donor and distant-region controls. Additional regressions cover polar/dateline
bounds, nested regional summaries, separate visits and the duplicate-time threshold.

Independent source review and changed-hunk formatting passed. These new native tests
have not run: compiler processes were killed and the executor repeatedly disconnected.
No field-accuracy or runtime improvement is claimed.

### Recover another location or clock for the same two aircraft

A fine-grid success closes only its original joined place/clock cell when deciding
whether to recover discarded raw seeds. The same two flights may support a different
place or recording clock whose quick representative passed but whose fine grid failed.
Those unresolved cells now remain eligible after the established assignment recovery,
using the remaining quick/fine budgets. Additional bookkeeping is bounded by the existing
fine-stage limit. Scoring, fit thresholds and confidence gates are unchanged.

`fine_search_recovers_a_raw_join_hidden_by_a_quick_success` exercises the actual quick,
fine and raw-join scorers on physical Doppler observations. The same perpendicular
tracks have another supported intersection about 2.8 km away at a clock ten seconds
later; retaining that alternative must not suppress recovery near the original observer.
Controls cover reflected geometry, local/Unix epochs, reversed join order and exhausted
budgets. This is a physical component regression, not a full pipeline replay.

Independent source review, changed-hunk formatting and diff checks passed. The physical
regression also passed in a pinned native build retaining all production modules and
fixtures while disabling unrelated test entry points. Earlier full test-harness builds
were killed by the shared host's resource limit. The workspace format check reports
existing differences; Clippy, the full workspace suite, release selftest and
reference/wrong-date/field replays remain outstanding.

### Recover a supported recording clock between the quick search's proposals

`quick_clock_retains_dense_physical_ridges_with_sparse_tails` now also covers a broader
recording prior with uncertain fitted CPA centres, at local and Unix epochs. Its unchanged
physical observations support an exact two-flight fit, while the previous full-trace
endpoints, midpoint and CPA proposals miss its clock. The additional scan must retain that
pair through the fine stage; insufficient archive coverage must still be refused.
Two focused helper regressions check unchanged successful evaluation sequences, no extra
full fits for unsupported clocks, invalid intervals and restoration of the returned clock.

Independent source review and a JavaScript translation of the profiler's control flow passed
eleven checks. These are not native Rust or end-to-end test results. The pinned single-job
`cargo test -p fdop-core --lib --no-run --locked` build was killed with SIGKILL in unchanged
dependency `cc 1.11.0`, and the executor then became unavailable before project compilation.
The new native regressions, workspace checks, release selftest and reference, wrong-date and
field replays remain unrun. No field-accuracy or runtime improvement is claimed.

### Keep turning aircraft when cached UTC days join

`cached_midnight_turns_keep_the_cross_day_motion_envelope` compares selective cache loading
with the existing full merge and crop for a physical turn split across midnight. It exercises
published and scanned cache summaries, both day orders, virtual regional unions, other visits
in archive padding, the public offline fetch path, and unchanged source-cache bytes. Short
boundary hints follow the merger's existing policy; stale or incomplete motion, unsupported
speeds and gaps of 30 seconds or more retain their existing refusal.

The geometric reproduction ran in JavaScript: the 28-second central Hermite segment extends
about 406 m beyond its endpoints, while each separate day's two-second envelope adds only
60 m. A separate numerical translation of the boundary-pair selection agreed with exhaustive
pairing in 2,000 deterministic cases. These are numerical checks, not native Rust results.
The new Rust regression, workspace checks, release selftest and recording replays remain unrun
because the execution environment went offline. No field-accuracy or runtime gain is claimed.

### Recover a complete aircraft lost during survey refinement

`original_seed_recovers_a_complete_aircraft_after_survey_refinement_loses_its_ridge`
uses deterministic PCM with a 300 Hz, 90 m/s pass at 900 m and a louder, interrupted
neighboring tone. It covers recovery from the original detection, unchanged accepted
refinement, absence of the true aircraft, established harmonic priority, independent
sibling measurement and disabled free reseeding. Existing measurement gates remain intact.

The native defect reproduction retained 805 points from the original detection, with
0.006533 Hz fit RMS; the refined detection failed the existing eight-second coverage gate.
After the executor recovered, the final measurement source introduced at `b34bf48`
compiled with the pinned toolchain and passed the full four-case physical regression
(246.82 s). Both `harmonic_family_preserves_a_usable_primary_unchanged` and
`harmonic_family_preserves_refusal_when_its_siblings_fail` also passed (146.97 s combined).
These runs include the final refined-sibling priority and the later faint-ridge count recovery.
The test binary also contained an unpublished curve-matching experiment; these results apply
to the three named measurement tests, not the entire core suite. The experiment was excluded
from the published changes. Pinned rustfmt parsed the merged measurement source. Workspace
checks, release selftest and recording replays remain outstanding; these synthetic checks
do not establish field accuracy.

### Restore aircraft omitted by an incomplete processed cache

`completed_raw_repairs_restore_aircraft_hidden_by_a_partially_parsed_day` exercises real
synthetic tar ingestion, raw checkpoints, processed stores and the public offline fetch path.
Its 62 scenarios cover prod/staging with optional MLAT, restoration of the missing aircraft,
unavailable or incompatible repairs, unchanged complete caches, and preservation of the original
catalogue when optional publication fails. The additional cases put a partial exact or covering
raw hit ahead of a complete wider copy, a certified regional union or an expanded-aircraft copy.
Gapped and partially parsed unions must preserve the old usable catalogue. Successful repairs
are compared with a fresh complete build, and the source raw files must remain byte-identical.
Pinned rustfmt parsing, diff checks and independent source review completed. Native execution
of this expanded data regression remains blocked: both the normal test build and a metadata-only
`cargo check -p fdop-data --tests` attempt stopped when the compiler for unchanged dependency
`asupersync 0.6.2` was killed with SIGKILL. Neither reached `fdop-data` or emitted a source
diagnostic. The 62 scenarios have not run, and full workspace checks remain outstanding.

### Recover a two-flight location hidden by the first coarse join

`fine_search_recovers_a_raw_join_hidden_by_a_quick_success` reproduces a coarse seed
that passes the quick check but whose fine grid misses the observer. The real emission model
and exact scorers recover the two aircraft through another raw join in the same cell, with
relative and Unix clocks, reflected geometry, both budget limits and an incompatible-curve
control. This is a physical search regression with constructed eligible hypotheses.

At `66bff30`, the pinned-toolchain core test binary compiled, and the original version of
this regression, both join-recovery controls, the exhausted-pair-budget control and
`two_synthetic_flyovers_locate_the_observer` passed natively with an unoptimized test profile.
The existing full-search control reported about 0.2 m of synthetic position error, a 75 m radius
and no truncation.

The regression now also constructs a parallel-flight assignment with a competing mirror location
for those same two observed curves. It requires that candidate to remain unchanged while the
crossing-flight assignment recovers the synthetic observer, including reversed event/track
orientation and zero-budget exclusion controls. This extension uses the actual quick/fine
scorers and recovery helpers; it does not execute the whole `run()` regeneration route.
At `bf43aac`, the extended native regression, both join-recovery controls, the exhausted-pair-
budget control and `two_synthetic_flyovers_locate_the_observer` passed with the pinned compiler.
The full-search control again reported about 0.2 m synthetic position error, a 75 m radius and
no truncation. These five passes validate that assignment-recovery version; they precede the
later fine-terrain recovery and do not validate it. Workspace checks, `fdop selftest` and
recording replays remain unrun.

### Recover acceleration and turns at the edges of a flight track

When an endpoint lacks speed or heading telemetry, four fresh, mutually consistent
positions can supply its horizontal tangent. This prevents a one-sided position
secant from bending the first or last Hermite interval of a resolved accelerating
flight. The correction uses the existing motion limits, checks the recovered tangent
against available endpoint reports, and preserves accepted complete velocities,
interior derivatives and supported vertical motion.

When that acceleration recovery declines, a separately supported steady turn can
supply its circular tangent. The first three positions must resolve a direction change
and independently predict the fourth. Existing timing, stale-report, vertical,
subsonic and velocity-consistency limits still apply. The recovered endpoint remains
within the existing velocity tolerance of the observed secant and any remaining speed
or heading report. It retains its supported vertical velocity and gains no reported-
velocity credit.

`missing_endpoint_motion_recovers_accelerating_track_edges` and
`missing_endpoint_motion_recovers_turning_track_edges` compare positions and received
frequencies with analytic sources across both edges, directions, sampling grids and
clock epochs. The turn regression includes climbing and descending flight and checks
that accepted interior reports remain unchanged. Negative controls retain the old
fallback for unsupported motion and conflicting telemetry. The new turn tests have
not run natively; these synthetic interpolation checks do not establish real-recording
accuracy or confidence.

### Preserve direct curve matching through digital silence

The curve matcher had a separate missing-background problem from the detector's
digital-silence correction below. On an unchanged 900-second physical two-aircraft
recording, adding 900 seconds of silence before and after the sound reduced two heard
flights to zero: their evidence fell to 6.15 and 5.98 nats under the existing 6.9 line.
Whitening only the observed PCM windows restored the flights, but the empty arrival
centres still distorted the empirical null and chance-tone prior. Both stages now use
the same exact support, with no amplitude cutoff, time cropping or threshold change.

`digital_silence_keeps_curve_images_empty_and_physical_passes_heard` retains both known
flight identities, source tones and emission times after 64, 180 and 900 seconds of
padding. It checks correctly shifted recording times, nonempty partial windows, zero
evidence in wholly empty windows, and unpadded/padded noise and steady-tone controls.
The 180- and 900-second pads both contain every bank path; their null quantiles, tail
scales and chance-tone priors must be bitwise identical. This does not require identical
scores after changing short-boundary coverage, analysis phase or internal gaps.
`observed_curve_whitening_preserves_original_arithmetic` compares the unmasked path
bitwise with the preceding algorithm. `digital_silence_keeps_the_physical_curve_location`
uses the existing coarse search, exact scoring and refinement to require both physical
flights and the original 200 m synthetic location bound through the long padding.
All three native tests pass. The complete curve search recovers both known flights
35.43 m from the synthetic observer and retains the supplied shifted recording clock.
An entirely silent recording supplies zero comb evidence and no heard aircraft. These
results establish synthetic recovery and background consistency, not field accuracy or
a calibrated confidence rate.

The existing comb/scalar-equivalence, fast physical bank-path and clipped-coverage tests
also pass. With both the curve and track corrections, the unchanged production selftest
module passes on a freshly built normal development core: 1,300 seconds of synthesized
audio through WAV/FFmpeg decoding, measurement and a +/-6-hour clock search/refinement,
both expected flights, 1.52067 m position error inside its 75 m radius, and +0.014271 s
clock error. This is actual-source integration, not a release-CLI run. An optional long
legacy noise-versus-decoy test was interrupted and is not counted as passing. Full-workspace
and release-CLI checks remain blocked or incomplete in this environment as recorded below;
reference, wrong-date and field recordings have not been replayed for these changes.

### Keep corrected-height flight coverage when accurate speed telemetry returns

`accurate_retained_speed_cannot_erase_supported_corrected_height_segments` reproduces a
track-assembly failure: adding one accurate speed report to an already supported preferred
segment reduced three physical models to one. Discarded slow reports regained control of
the final reachability envelope and removed the separately supported approach and departure.

The corrected path corroborates every consecutive triplet and available horizontal report
before allowing mixed preferred telemetry to supply the existing subsonic envelope. The
native regression passes for 215, 245 and 270 m/s, three retained report positions and both
local and Unix timestamps. It preserves the preferred model and both restored flank models,
with analytic received-time error below 1 ms and Doppler error below 0.0001 Hz. Wrong speeds,
wrong or invalid headings and stale reports retain the refusal. All three existing
`corrected_` controls and the discarded-speed regression also pass, including unknown and
two-point support, invalid speeds and unreachable segments. No threshold, interpolation,
confidence rule or corrected-source eligibility changes. These are synthetic native track
results; the shared production-module selftest above also passes. Release-CLI selftest and
reference/field validation have not been rerun for this change.

The follow-up `accurate_corrected_speed_preserves_supported_flight_segments` exercises
accurate telemetry returning on either corrected-height flank. It fails on its parent
with one model instead of three, then passes at 215/245/270 m/s, local and Unix clocks,
and the first, middle and last report positions. The new retained-report/order controls
and nine existing corrected-height tests also pass. These eleven tests compile the actual
track and physics modules against the actual `fdop-types` library with the pinned compiler;
they do not constitute a full-core, workspace or release-CLI selftest run. No reference or
field replay is claimed for the follow-up.

### Keep aircraft evidence when a recording contains digital silence

A native reproduction isolated the loss of the fast 83 Hz pass in a 30-second synthetic
two-aircraft recording. Adding exactly five seconds of zero PCM lowered its short-survey
template score from 4.689313 to 3.684540, below the unchanged 4.5 recovery line. Both template
halves still had all five samples, and the original seed, shifted by five seconds, passed
the real measurement gates. The loss came from background normalization, not decoding,
recording-clock handling or insufficient physical support.

Survey normalization now computes its row medians, row spreads and image scale from STFT
windows containing PCM. Main, short and renewed measurement spectra use the same supported
background rule while retaining their raw offsets for peak calibration. Wholly empty survey
windows stay at zero evidence without disappearing from the time grid or template denominators.
Fully supported and entirely silent recordings retain the previous normalization arithmetic;
there is no amplitude cutoff or new detector bank.

The same fixture exposed a second defect: one retained noise point, separated from the ridge
by 14.5 seconds, supplied a false fit's apparent approach. Ordinary measurement now checks
the continuous retained stretch through the fitted closest approach, using the existing
three-second gap rule and eight-second requirement on each side. A detached point cannot
turn an observed tail into a complete aircraft pass or block recovery of the real ridge.
The existing bounded fast-ridge continuation remains available when the side and central-drop
checks both expose that incomplete ridge. A missing drop keeps the original spectrum and
narrowed band; every final quality requirement still applies. The existing long-tail physical
regression passes with continuous support on both sides and its original accuracy bounds.

Three detector regressions cover exact PCM-window support, aligned leading/trailing/interior
silence under both normalization orders, and empty/noise/steady-tone controls. A measurement
regression preserves refusal of the actual partial-tail seed before and after padding. An
actual-solver regression rejects isolated retained points on either side while preserving
complete ridges and short dropouts. A pipeline regression uses the unchanged fast/weak samples
and requires two independent aircraft,
their known frequencies, speeds and distances, their shifted arrival times, recovery
provenance and an untruncated measurement. These new tests pass in normal core Cargo tests
and a native source harness for the pipeline; its existing noise/steady/reversed controls
also pass. The actual measurement/search/refinement path on the padded pair matches both
known flights, with 1.82585 m position error and -0.006578 s recording-start error and no
audit or search truncation.

Compatibility checks also preserve the correct early 215 m/s pass at 3 dB attenuation
and the four existing positive recoveries at 0/6/9/12 dB. The late 245 m/s recordings at
3 and 6 dB now belong to the refusal controls: their 61-71 Hz, 80-149 m/s tail fits have
only 0.93-1.27 seconds of continuous approach. Every original waveform is retained, with
explicit physical bounds for the positive case and full continuation-off/on equality.
All six automatic audio-track and three automatic-channel FFmpeg integration tests pass.

The unchanged selftest module also passes against the normal optimized development core
library. It synthesizes and decodes 1,300 seconds of audio, searches a wide area and a
clock window spanning six hours on either side, and matches both expected flights with 1.52067 m
position error inside the 75 m radius and +0.014271 s clock error. This is production-module
validation. Full-workspace Clippy is killed with SIGKILL while compiling metadata for the
pinned `asupersync 0.5.0` dependency, before reaching workspace crates; workspace tests and
release-CLI validation remain incomplete. A separate core-only Clippy attempt stops on the
existing `manual_range_contains` lint in `fdop-types/src/atmo.rs` before checking the core.
Reference, wrong-date and field-recording results have not been remeasured.

### Keep a qualifying confirming flight after the first choice fails its clock check

A candidate could lose an additional measured aircraft when the flight with the lowest
shared-clock trace loss failed the independent clock check, even though another flight
passed both checks. After the original pruning leaves at least two distinct matched events,
the search now retries only previously selected confirmers that were removed. It keeps the
best remaining fit that also passes the existing independent-clock limit.

The retry uses the same catalogue, pass exclusions, physical gates, trace coverage and
scoring. It keeps the surviving candidate's position and recording clock fixed and cannot
restore a candidate reduced to one event. Candidates outside the confirmation budget do
not gain a new catalogue search, and successful original assignments keep their path.

Three synthetic regressions cover a physical competing-flight case at local and Unix
timestamps, unchanged successful and unconfirmed candidates, collapsed locating pairs,
and rejected speed, range, coverage and clock alternatives. They also require the retained
locating matches to remain unchanged and the successful retry to be stable on another
finalization. All three new regressions and eight existing confirmer controls pass in native
Rust. The release selftest and reference/field replays have not been run for this change.

### Retain supported fast flights despite discarded speed reports

A speed attached to a rejected GNSS position could prevent separately supported, corrected-height
approach and departure segments from entering the search. Missing-speed recovery checks all
retained preferred samples instead. The initial correction retained the original reported
envelope whenever any retained speed was present; the corroborated mixed-telemetry extension
above now also preserves coverage when those reports agree with every retained position triplet.
Inferred speed uses the same checked positions and reachability limits.

`rejected_speed_reports_do_not_erase_supported_corrected_height_tracks` exercises 215, 245 and
270 m/s synthetic flights at local and Unix timestamps with one or many discarded reports. It checks
unchanged retained geometry, restoration of both supported segments, analytic received Doppler and
controls with contradictory, zero or infinite speeds on retained samples. Accurate speeds are
covered by the physical positive above.
`corrected_speed_recovery_checks_every_retained_model` keeps the reported guard when a later
two-knot model has speed reports or its original samples cannot be identified. Existing physical-reach
tests continue to require rejection of unreachable segments and insufficient support. Both new native
regressions and both existing `corrected_fast_*` controls pass. The release selftest remains unrun;
reference, wrong-date and field-recording accuracy have not been remeasured.

### Skip impossible clocks during chance-match calibration

Calibration keeps its quarter-second clock scan and its existing five-prediction and 60% trace
coverage requirements. It now omits full trace fits where the aircraft prediction cannot possibly
cover enough observations. Internal gaps remain conservatively included for exact scoring;
hypothesis samples, retained scores and confidence thresholds are unchanged.

Three `calibration_support_filter_*` regressions cover exact and adjacent floating-point
boundaries, repeated observations, missing predictions, invalid grids and trace ordering. A physical
comparison replays the old and filtered loops over complete, partial and gapped tracks at three
observers and two timestamp origins, requiring bitwise-identical eligible scores. All three native
regressions pass. The physical partial-track fixture reduces full trace evaluations from 17,304 to
2,018 while retaining identical eligible scores. This work-count reduction does not establish an
end-to-end runtime improvement; performance timings, the release selftest and real-recording replays
remain unrun.

### Keep valid live weather when its cache cannot be published

`fetched_weather_survives_cache_publication_failure` sends synthetic pressure-level and surface
responses through the real loopback HTTP, parsing and atmosphere-selection paths. A regular file
where the cache directory belongs forces a deterministic write failure. Valid responses remain
the selected atmosphere, with a warning; unusable responses and uncached offline requests still
fail. `radiosonde_cache_failures_keep_valid_station_and_sounding_data` covers station discovery,
sounding retrieval and warning propagation through provisional and final weather selection.
Both tests preserve the existing blocking file's bytes. These checks use synthetic weather;
they do not measure location accuracy on real recordings.

### Keep dense observed ridges eligible when quick samples miss their flight support

`quick_clock_retains_dense_physical_ridges_with_sparse_tails` synthesizes two flight trajectories
at local and Unix epochs. Each observed trace has 81 central points and 40 sparse tail points.
The retained ADS-B segments support more than 60% of the full trace, but the quick sample keeps
only four supported points and cannot fit a tone. The regression follows recovery through the
quick check, exact trace scoring and a two-aircraft fine candidate, and rejects a control with
insufficient full-trace coverage. Additional cases bias the fitted closest-approach centres by
two seconds while keeping every observed time and frequency unchanged. Their admitted uncertainty
contains the true clock even though both exact estimates lie outside the tight recording window.
The bounded full-trace probes must retain the pair and its unchanged fine-stage acceptance.

`quick_clock_recovery_preserves_successes_and_bounds_full_trace_work` checks unchanged successful
scans and exact-seed priority. `quick_clock_retries_bounded_full_ridges_after_uncertain_seeds_fail`
covers duplicate and nonfinite seeds, invalid and zero-width intervals, the additional work bound
and restoration of the accepted clock's fits. The new regressions have not run because the
execution environment is unavailable. Native compilation, selftest, and reference, wrong-date
and field-recording replays remain unrun for this extension.

### Keep weather-supported fast passes in the curve match

The curve match's upper speed allowance comes from its still-air template bank. A ground
track above that allowance can still produce a represented Doppler curve in warm air or a
tailwind. Previously both coarse voting and exact rescoring rejected it before considering
the observer's atmosphere. They now retain such a pass only when its equivalent still-air
speed lies within the existing allowance and its propagation is subsonic. Previously admitted
passes retain their scoring path, including nulls and coverage normalization.

For example, a 290 m/s ground track in 343 m/s sound speed and a 50 m/s tailwind has a
263.158 m/s equivalent bank speed, below the unchanged 287.098 m/s allowance. This follows
independently from its approach/recession Doppler asymptotes; the old ground-speed test rejects it.
Added regressions exercise coarse stamps under tailwind and warm calm air, invalid and
unsupported media, the original speed/range limits, and a synthetic PCM pass reaching both
recording-clock votes and exact tone scoring. Native execution of these new tests, full
workspace checks, release selftest and reference/field replays remain unrun after the execution
host became unavailable. Source review and independent numerical checks support the change;
they do not establish native test success, field accuracy or confidence calibration.

### Preserve recording clocks across audio format changes

Separate linked FFmpeg filtergraphs normalize source format changes and repair timestamps.
The timestamp resampler keeps its state when the input rate or channel layout changes;
true packet gaps and overlaps still receive the existing fill/trim treatment. Timestamp shifts
precede normalization so compressed decoder priming remains intact. This requires FFmpeg 7.1+.

A native component built from the exact production audio and time modules passes 18 ordinary
tests and all 10 opt-in FFmpeg tests on the pinned compiler. The new regression covers rate
and mono/stereo transitions, continuous timestamps, 40 ms gaps and overlaps, a nonzero epoch,
default downmix and selected-channel decoding: 12 whole recordings and 12 seek windows.
Whole-recording durations match decoded frame timestamps within two samples at 4 kHz;
both tones survive, real gaps remain silent, and each seek window has the requested duration.
The preceding decoder fails this regression: a 5.022367-second recording becomes 7.67675 seconds.
Existing compressed priming, stream/channel selection, delayed audio, gap/overlap, corruption
and silent-export tests also pass. Changed-line formatting and whitespace checks pass.
Full workspace tests, Clippy, release selftest and reference/field replays remain unrun;
these synthetic checks do not establish field accuracy or performance improvement.

### Preserve short packet gaps without changing continuous audio

The decoder uses the selected stream's timestamp resolution and the input/output sample
periods to distinguish packet gaps and overlaps from timestamp quantization. It only tightens
the existing 100 ms hard-correction threshold when those clocks support it. Gap filling and
overlap trimming retain `async=1`; audio is not stretched.

Direct synthetic FFmpeg 7.1.5 checks recover the full 48,000 samples of a six-second, 8 kHz
recording with 2, 10, 40 and 90 ms gaps, plus a 40 ms gap at a nonzero container epoch.
Every surviving sample and all 14 tested seek/gap-only slices match the reference.
The preceding filter collapses these gaps. A 40 ms overlap produces exactly the reference
with its 320 duplicate samples removed. Eight uninterrupted MP3/AAC cases, including
44.1/48 kHz input decoded at 4 kHz and millisecond-quantized Matroska timestamps, retain
byte-identical PCM.

The Rust regressions cover selected-stream timing precision, invalid/coarse metadata,
short gaps and overlaps, seek intervals and compressed decoder priming. Whitespace checks pass. Pinned formatting, native Rust and workspace validation
remain incomplete after repeated build-host disconnections;
these direct FFmpeg checks do not establish end-to-end or field accuracy.

### Recover clocks beside unsupported timing seeds

After the normal clock scan, exact CPA seeds and finite-loss seed neighborhoods all fail,
the search also checks the original scan-cell neighborhood of a finite seed whose joint
trace loss is positive infinity. Missing archive support at that one clock cannot rule out
nearby supported clocks. Earlier successful paths, geometry and trace gates retain priority;
NaN and negative-infinity losses do not request this retry, and failed retries restore the
original final trace state.

All 16 tests in a native, dependency-free component containing the exact production clock
profilers and selected direct-profile tests pass on the pinned nightly. The new recovery
regression fails against the preceding profiler. Changed lines pass pinned formatting and
whitespace checks. The tests cover recovery
at relative and Unix times, preservation of earlier successes, duplicate/invalid seeds,
bounded all-infinite retries and callback state. This validates the clock helper, not a full
physical pair search or location. Workspace checks, release selftest and reference/field
replays remain incomplete after the build host filled and disconnected.

### Skip impossible detector coverage without changing scores

The matched-filter bank computes each template's time-only coverage bounds once,
then skips centres that cannot meet the existing approach/recede coverage rules
in any frequency row. Templates used only to guard the edge fallback no longer
sum unused evidence. Eligible cells retain the original sample addition order,
actual frequency-clipped counts, residual-mask accounting and earliest-template ties.

The expanded `template_bank_matches_scalar_with_edges_and_residuals` and
`edge_bank_matches_scalar` tests pass in a native component runner using the exact
production items, unchanged oracle calculations and genuine Rayon dependencies.
They cover short and long clips, all 239 frequency rows, residual masks, ties,
overlapping/clamped windows and the existing one-/three-thread comparisons.
Eight separate native old/new kernel comparisons also match every score bit and
winning template index.

On an Intel Xeon Platinum 8573C under shared load, a single-thread component
benchmark using 239 rows, the default 326-template primary bank, in-memory
synthetic evidence and the median of three alternating runs measured 0.306074 s
to 0.099591 s for 120 frames, 0.659314 s to 0.534350 s for 300 frames, and
6.168426 s to 4.539564 s for 3,600 frames. Each frame represents one second.
The four corresponding 156-template edge-bank cases also improved. The 30-frame
primary case has no eligible centre and is skipped entirely. These are component
timings, not end-to-end `locate` measurements. Full core/workspace tests, release
selftest and reference/field replays remain unverified; no accuracy improvement
or change to detection thresholds, caps or confidence gates is claimed.

### Recover staging when the prod release lookup fails

A prod metadata outage now permits a separately validated staging alternative after usable
local main-feed data has been tried. Discovery regressions cover requested optional feeds,
invalid or unavailable alternatives, unchanged full/main manifest bytes and timestamps,
repeat prod attempts, reuse of the separate staging listing and later prod recovery.

A synthetic archive regression follows truncated staging through refusal and retry, retaining
completed MLAT bytes, then compares the published catalogue with a fresh joint build. It also
checks offline reuse and later prod upgrades for ordinary and jet-inclusive requests.
Existing processed/raw recovery and fresh-main MLAT regressions now cover simultaneous prod
and MLAT metadata failures: compatible local prod retains priority, while cached MLAT can
still join a newly downloaded staging archive.

Source review, pinned changed-line formatting and whitespace checks pass. The native
`fdop-data` test build was attempted with one compiler job, but rustc was killed by
SIGKILL in the unchanged `zerocopy` dependency before the crate or its tests compiled.
The workspace formatting check reports pre-existing drift. Native tests, Clippy, the
release selftest and reference/field replays remain unverified for this change; no
field-accuracy or performance improvement is claimed.

### Recover resolved turns through missing speed telemetry

Three new track regressions exercise turns after a slow reported segment, wholly
position-only turns above the default 200 m/s envelope, and invalid or insufficient
four-position support. The fixtures vary turn direction, time reversal, clock epoch,
available speed/heading reports and sample density. They require retention of the
supported positions, the existing spline and Doppler predictions, and unchanged
reported-velocity credit. The sparse positive fixtures also assert that the preceding
secant and acceleration checks reject their geometry.

All three new regressions pass in a native component run of the production track
and physics modules: 95 tests passed, none failed, and the existing timing benchmark
was ignored. The external runner uses the pinned compiler and genuine Cargo-built
dependencies. It excludes only `missing_speed_acceleration_restores_two_aircraft_location`,
an existing search integration test; all remaining assertions and production code are
unchanged. The full core build was killed twice by SIGKILL in the unchanged
`fsci-stats` dependency. Changed-line formatting and whitespace checks pass; the
workspace formatting check reports pre-existing drift. Full core/workspace tests,
Clippy, the release selftest and reference/field replays remain unverified. These
synthetic component results do not establish real-recording accuracy.

### Retain physical flight support under the selected weather

The archive footprint previously used fitted still-air distances before the atmosphere was
selected. `physical_catalogue_radius_encloses_calm_and_windy_emission_positions` now checks
physical source positions against a certified sound-speed expansion, with received times
computed independently by bisection of the moving-medium wavefront. A separate pipeline
regression constructs a physical warm-air flight and exercises `TrackStore::filtered`: its
required approach and departure reports fall outside the earlier crop, beyond even its
interpolation neighbours, and inside the expanded footprint. Controls preserve matching,
cold and unknown-weather coverage and scale each event before selecting the largest extent.
Adjacent channel tests cover weather arriving during archive work and preserve already
available winds over a later surface-only update.

An independent Python translation of the physical-support fixture enclosed 2,345 sampled
emission positions, including 53 samples in the centre-tolerance fringe; six warm-air positions
lay beyond the earlier fitted bound. A separate 3,500-case wavefront calculation checked
31,500 emission positions with calm and oblique winds. These are synthetic geometry checks,
not Rust test execution or evidence of improved accuracy on recordings.

The Rust regressions have been source-reviewed but remain **unrun**: this session has a
checkout and shell, but no Rust toolchain, RCH or dsr. Native formatting, Clippy, workspace
tests, the release selftest and reference/field replays remain unavailable. No field-accuracy
or runtime improvement is claimed.

### Recover cached MLAT aircraft during an optional release lookup outage

An online fetch previously returned its main-only processed fallback when the optional
MLAT release lookup failed, even if completed raw main and MLAT feeds could rebuild the
full catalogue. The same local data was recoverable offline. The optional-outage path now
attempts that existing joint reconstruction and can also retain a complete same-main
staging catalogue. If the main feed must be downloaded first, the completed MLAT checkpoint
can join it before the normal joint build. A successful live prod lookup still takes
priority over cached staging, and only advertised archive identities can be downloaded.

Four adjacent regressions exercise the real synthetic archive parser, raw checkpoints,
joint altitude/type reconciliation, publication and offline reuse. They cover prod and
staging, ordinary and jet-inclusive policies, unchanged behavior when discovery succeeds
without MLAT, missing or corrupt raw data, fresh-main assembly with exactly one advertised
main download, and fresh prod ingestion when only staging is cached.
The assertions compare recovered tracks, provenance and persisted statistics with a fresh
joint build; source checkpoints and partial catalogues must remain unchanged.

These regressions have been source-reviewed but have **not run natively** in this session:
no build computer was attached. A small control-flow model exercised eight branch cases;
it does not validate Rust compilation, archive decoding or the full pipeline. Workspace
formatting, Clippy, tests, release selftest and reference/field replays remain unrun.
No field-accuracy or runtime improvement is claimed.

### Recover steep observed ridges beyond the initial slope scan

`free_trace_recovers_a_steep_physical_seed_from_observed_nearby_peaks` independently
solves emission time for a 700 Hz tone on a 200 m/s pass at 3,500 m closest approach.
At its seed the received ridge falls at 43.497433 Hz/s, outside the initial ±25 Hz/s
scan. The preceding tracer returns no points. The repair returns 1,201 observed
points across 0–120 s with 0.293742 Hz RMS frequency error, below one 0.5 Hz bin.
This is analytic spectral evidence, not a PCM/STFT or localization result.

Neighboring spectral motion alone can lend a false direction to repeating short
descents. The selected full-integration direction therefore also needs qualified
observed peaks at the existing integration window's endpoints. Tests retain the
original directions for stationary tones, jumps, resets, isolated bursts, blank
input, off-target seeds and boundary seeds; a short moving packet still fails full
integration support. Existing qualified seed choices and their gates stay intact.

`free_trace_recovers_a_fast_in_band_ridge_with_shifted_seed_profiles` adds a
350 Hz, 230 m/s pass at 2,000 m with every received frequency inside the ordinary
35–1,100 Hz survey. Its ridge moves more than 6 Hz between adjacent 0.1 s frames,
so fixed-frequency neighboring profiles miss it. The regression requires at least
40 observed points over four seconds with less than 1.5 Hz RMS error. This restores
support for the existing free-reseed fit; it does not establish a complete measured
aircraft or a location. A companion regression checks that short bursts and
repeating resets still need full integration and independent endpoint support in
both frequency directions.

All 19 tests in the complete production trace module pass in a focused native
component with the pinned compiler, exact production spectrogram sampling and
median code, and genuine dependencies. FFT extraction, downstream fitting, full
workspace checks, CLI selftest and reference/field replays remain unverified.
The workspace formatting check still reports pre-existing differences; changed
lines pass pinned formatting and whitespace checks. These synthetic component
results do not establish a complete aircraft recovery or real-recording accuracy.

### Use cached fine terrain when the coarse tile is missing

`cached_children_supply_only_their_own_ground_to_missing_coarse_tiles` exercises two
different synthetic z13 terrain planes inside one absent z10 tile. Actual PNG decoding
and bilinear sampling recover both planes at interior and edge pixels, including their
shared longitude boundary. An uncovered sibling still returns the configured fallback.
Concurrent reads count each finer tile and each requested tile with a fallback once;
prefetching a missing tile alone claims neither full coverage nor a zero-height observer.

`finer_cache_recovery_preserves_existing_resolution_and_skips_corrupt_tiles` checks
requested-tile and cached-parent precedence, the finest available child, corrupt z13 and
z12 recovery, a corrupt requested tile, and the z13 lookup limit. No recovery downloads
another resolution or changes a valid requested/parent result.

All nine native offline terrain tests pass through genuine RCH with the pinned compiler
and the repository's locked PNG, Rayon and shared-type dependencies. The preceding
implementation passes the seven original tests and fails both new physical cache
regressions. The component build omits HTTP setup and the unused download branch; it
exercises real PNG files, filesystem caching, interpolation and concurrent reads, not
network fetching. Full crate/workspace gates, CLI selftest and reference/field replays
remain unverified. No end-to-end localization or runtime improvement is claimed.

### Retain supported clocks during weighted refinement

Weighted refinement now gives a positive-infinity timing seed the same bounded
neighborhood retry available to fine scoring, after the existing finite-seed paths
fail to improve. Missing archive support at the fitted centre no longer rules out
a supported clock beside it. Successful earlier recoveries retain priority, and
the returned trace fits still belong to the returned clock.

The added `ungated_clock_recovers_unsupported_seeds_after_finite_recovery_fails`
regression covers relative and Unix clocks, finite and unsupported coarse scans,
bounded work and callback restoration. The physical
`weighted_refinement_keeps_clocks_recovered_beside_unsupported_cpa_centres`
regression keeps both observed ridges and shortens only the archived flight spans.
Its clock window is deliberately broader than a typical fitted short ridge, so it
is public-API/component coverage, not evidence of a new real-recording location.
The exact four production clock helpers and 17 focused tests pass natively with
`nightly-2026-08-31`. Against the preceding helpers, the new recovery test and the
expanded unsupported-objective control fail. Independent source review and changed-line
format checks also pass. The physical integration regression, full workspace, release
selftest and reference/field replays remain unrun; no field-accuracy improvement is claimed.

### Keep uncertain timing seeds eligible during weighted refinement

`ungated_clock_profiles_near_a_seed_that_is_worse_than_the_original` isolates a
clock-profile failure: the original scan returns clock 0 with loss 0.5, and a worse
seed at 100.39 hides the lower minimum at 100.1 inside its own scan cell. The repaired
solver checks that interval and reaches the minimum within 0.01 s. It retains the
same bounds, duplicate/nonfinite filtering, strict loss comparison and returned
callback state. This is a control-flow fixture, not simulated audio.

The exact four production clock helpers and 14 focused tests pass natively through
genuine RCH with the pinned compiler; the preceding implementation passes 13 and fails
the new case. Narrow scans retain their exact evaluation sequence. Finite worse or
tied seeds may add bounded work but cannot replace the original result without a
strict improvement; nonfinite seeds retain their previous evaluation sequence.

The new `weighted_clock_refinement_recovers_between_uncertain_cpa_seeds` regression
uses unchanged received-frequency traces and uncertain fitted timing centres in both
relative and Unix time, with and without fixed event weights. Its exact-source native
component run uses the production track, propagation, trace-scoring and point-evaluation
code with genuine dependencies. The preceding clock helper misses the unweighted,
relative-time fixture's known clock by 551.2477538483614 s; the repair passes all four
combinations within 0.05 s, with full trace coverage and the same weighted objective.

The existing spatial-refinement regression also gains those uncertain-centre cases,
but that expanded regression and the full workspace/release-selftest/reference gates
remain pending after resource-limited full-core builds. No field-accuracy or runtime
improvement is claimed.

### Preserve sound speed when radiosondes add wind-only layers

`wind_only_radiosondes_preserve_observed_thermal_profiles` keeps six observed thermal
levels fixed while adding wind-only shear and calm layers. It checks two temperature
profiles, six propagation paths, unchanged observations, analytic wind averages and
rejection of wind knots outside thermal support. On the preceding parser, the 100–1,300 m
path's sound speed changes from 348.0073733631496 to 347.4827678626465 m/s merely because
wind observations were added. Interpolating humidity with temperature preserves each
path's sound speed within 1e-10 m/s while retaining the observed wind changes.

The exact-source native component suite passes 22 tests through genuine RCH and the
pinned compiler; its baseline passed 21 and failed this new invariant. It uses the actual
parser helpers, complete atmosphere and geodesy modules, and genuine locked serialization
dependencies. Focused formatting and whitespace checks pass. The existing cached-fetch
regression also gains a saturated-air invariant, but that full data-pipeline test has not
run. Workspace checks, release selftest and field replays remain incomplete after the
shared build host exhausted resources and disconnected; these results establish the
synthetic propagation invariant, not improved recording accuracy.

### Retain a shared clock through partial aircraft coverage

`narrow_clock_seeds_retain_partially_covered_physical_flyovers` observes two complete
physical ridges, then clips the first aircraft's archived track after closest approach
and the second before it. Their shared coverage interval falls between the regular
clock samples. The original profile rejects the pair; the physical-seed retry recovers
both matches at the known observer, each covering 49 of 81 observations, within 0.05 s
of the recording clock in both relative and Unix time. The existing coverage, geometry
and trace-fit gates remain unchanged.

All 20 tests in the focused native component pass: 15 actual clock/point-evaluation
tests and five existing physics tests, using exact production helpers, complete
track/propagation code and genuine dependencies under the pinned compiler. Controls
retain the exact evaluation sequence of successful scans and zero-width failures,
filter unusable seeds, and restore failed narrow retries' original callback state.
Changed-line formatting and whitespace checks pass. Full search/workspace tests,
CLI selftest and reference/field replays remain unverified; this is not an end-to-end
location or field-accuracy result.

### Recover a shared clock between uncertain closest-approach estimates

`broad_clock_profiles_recover_between_uncertain_cpa_seeds` keeps two physical flight tracks
and their received-frequency observations fixed, while offsetting their fitted timing centers
by -3 and +6 seconds inside their existing 1,200-second uncertainty intervals. On the preceding
code, the shared-clock solver returns no eligible pair. The recovery retains both aircraft
at the known observer in relative and Unix time, with less than 0.05 seconds of clock error,
complete coverage and each trace's normalized loss below 0.1.

The companion controls preserve original successful scans and exact-seed recoveries, bound
new evaluations to the rejected seeds' original scan-cell neighborhoods, filter duplicate and
nonfinite seeds, and restore the original rejected fit when every retry fails. The selected
native suite passes 109 tests, with no failures and one ignored timing benchmark, through
genuine RCH and the pinned compiler. It uses exact production search/refinement helpers,
complete production track and physics code, and genuine locked dependencies. This is synthetic
component evidence; full-workspace checks, release selftest and reference/field replays remain
incomplete for this change.

### Recover an unavailable prod archive through staging

`failed_prod_archive_fetches_uncached_staging_then_retries_prod` starts with discovery
advertising only prod and MLAT, a truncated prod tar, and an available staging tar. The
preceding fetch fails; the repaired path produces the same complete legs and source tags
as fresh staging-plus-MLAT ingestion for both ordinary and jet-inclusive policies. Each
archive is attempted once, offline reuse works, and the next online run upgrades to prod
without another staging lookup or MLAT download. Three companion regressions cover
release identity, split-archive metadata, failed/incomplete alternatives, publication
errors, offline mode and optional MLAT behavior. The selected-staging control also covers
a complete unadvertised prod checkpoint with an incompatible jet policy: its recoverable
metadata must not trigger another staging lookup or archive attempt. That control fails
before capturing the advertised main-feed choice separately from local recovery metadata.

All four new regressions pass. The selected data component suite passes 133 tests and
fails the existing `offline_raw_recovery_requires_main_and_preserves_processed_cache_priority`
assertion; the identical failure reproduces with the unchanged fetch implementation.
These runs compile the exact production fetch, discovery, ingestion, build and cache
modules with real locked dependencies in a scratch-only offline harness. HTTP entry
points panic rather than simulate successful responses. Native data builds were killed
in unchanged `asupersync 0.6.2` before project tests compiled, including an optimization-
level-zero retry. This establishes the archive/cache state machine, not the production
HTTP runtime or live-service behavior.

### Native core validation after the search and ridge repairs

The complete search module passes 149 tests with three ignored timing/resource checks. The complete
measurement module passes 48 tests and fails the existing
`refused_coarse_family_keeps_a_distinct_aircraft_eligible` fixture premise. Its exact
pre-change source produces the same failure and identical detection and fit values;
the assertion remains unchanged.

The actual, unchanged `src/selftest.rs`, invoked through a minimal scratch entrypoint
linked to the complete current core and genuine locked dependencies, passes its 1,300 s
synthetic-audio decode, detection, measurement, search and refinement chain. It recovers
ACE391 and A1DFEB with 1.520666 m position error, a 75 m radius and +0.014271 s clock error.
This uses the pinned compiler through RCH with the repository's development optimization
profile; it does not establish the full release CLI/workspace gate or reference/field
accuracy. The full core suite was stopped during long-running unrelated curve-match
tests; its affected-module results above are complete.
The full-workspace formatting check still fails on existing drift: every remaining
formatter replacement matches the baseline, and none intersects these changed lines.
`cargo clippy --workspace --all-targets --locked -- -D warnings`, also run through RCH,
could not complete: the pinned compiler was killed by SIGKILL while checking unchanged
`asupersync 0.5.0` dependency metadata, before any repository lint diagnostics appeared.

### Keep admissible steep-pass frequencies after raw correction

`steep_measurement_checks_position_after_local_raw_frequency_correction` checks analytic
short-window lobes in both frequency directions, including inward and outward raw-vertex
corrections, insufficient signal and the unchanged timing bound. The preceding code loses
all 41 admissible points in its first case; the repaired path keeps them.
`steep_raw_calibration_keeps_admissible_physical_pcm_frames` synthesizes received audio
from independent emission-time physics, geometric spreading and fixed-seed noise, then
uses the real STFT, row normalization and guided tracing. It recovers previously lost
vertices within one spectral bin of the physical curve and preserves accepted raw-calibrated
vertices exactly. Both regressions and 15 related tracing/measurement tests pass in the
complete native core test executable. These checks do not establish field accuracy.

### A wider region retains a recoverable fine-grid location

`rejected_range_island_cannot_hide_a_valid_subcell_pair` starts with physical traces
from two aircraft and a seed that already succeeds in a small region. Widening the
region adds a separate range intersection that fails the traces; on the preceding
code, that rejected alternative erases the valid answer. The repaired fine stage
recovers both intended flights within 0.001077 m in relative-clock and reflected
Unix-clock cases. All 17 focused native search tests pass, including original-success
equality and the physical, coverage, clock, terrain and budget controls. These are
synthetic search checks; they do not establish field accuracy or confidence calibration.

### Recover a location after flight velocity reports disappear

`missing_speed_acceleration_restores_two_aircraft_location` uses physical received-time
traces from an independently retained accelerating ramp and a perpendicular steady flight.
With a fixed clock and a 200 m observer region, the preceding `7a1a7ce` cleaner discards the
late accelerating segment, leaving no two-event pair or location candidate. The new recovery
retains it, and the native search matches both intended flights and locates the synthetic
observer with about 0.21 m error and no budget truncation. The companion regressions cover 24 combinations
of telemetry, epoch, direction and acceleration/deceleration, plus position-only motion and
invalid-support controls. The complete track and physics modules pass 93 native tests, with
one existing timing benchmark ignored. These are synthetic coverage checks, not field-accuracy measurements.

### Recover fast flight tracks from finite negative speed telemetry

Three `negative_groundspeed_keeps_*` regressions extend the existing slow-track negative-speed
check through chain selection and separated corrected-height recovery. They compare the complete
models with identical positions carrying missing-speed telemetry, covering 100, 245 and 270 m/s,
relative and Unix clocks, heading availability, mixed reports, a slow-to-fast cruise in both
directions, and negative reports on either altitude source. The tests also check stored-report
bits, analytic position/velocity and received Doppler, with unsupported-extension and impossible-
motion controls. Two old negative-speed refusal cases become explicit recovery assertions;
their zero, infinite and conflicting-positive controls remain, with negative zero added.

Independent source review and inverse-patch scope verification completed. Native formatting,
compilation and these tests remain unrun because the execution environment is unavailable.
Workspace checks, release selftest and reference/field replays have no result for this change;
no recording-accuracy or confidence-grade improvement is claimed.

### Retain measured calm layers in radiosonde weather

The offline cached-weather regression `cached_radiosondes_keep_measured_calm_without_a_direction`
covers two sounding times, all-calm profiles, calm layers surrounded by wind, and unchanged
ordinary winds through the public atmosphere fetch path. Its temperature and path-mean wind
expectations are analytic. The companion parser regression keeps missing/malformed wind
vectors and surface-only observations ineligible, and retains a wind-only calm level with
interpolated temperature. Independent source review completed; the execution environment
became unavailable before native validation. These new tests have not compiled or run.
No workspace, release-selftest, live-weather or field-accuracy result is claimed.

### Retain alternative clocks around an eligible coarse location

`successful_centres_retain_alternative_clocks_in_their_discs` adds a catalogued aircraft
that can explain one tone at a coarse hillside location while the three synthesised sources
agree at a nearby lower observer and a different recording clock. It checks the eligible
wrong-clock centre, the three intended flight identities after refinement, and an equivalent
shifted decoy window. The original spatial shortlist and refinement-slot count are retained;
examining additional clocks inside those slots can increase search time.

On `d423b65`, this regression passes in the actual `fdop-core` crate on the pinned toolchain.
The exact previous production matcher with the identical regression passes the eligible-centre
setup but fails the true-clock assertion, selecting a clock 600 seconds early. The existing
`rejected_centres_retain_alternative_clocks_in_their_discs` regression also passes on that commit.
These are synthetic known-answer and shifted-decoy checks. Reference/field replays remain
incomplete; this does not establish a field-accuracy, confidence-calibration or end-to-end
performance improvement.

### Keep accepted upper-air profiles while later weather requests are pending

`accepted_soundings_publish_before_later_profiles_are_requested` exercises the public
offline weather path using the real radiosonde parser and cache. Its second sounding is
created only by the callback for the first accepted sounding, so a callback delayed until
all requests finish cannot pass. The regression checks immutable earlier snapshots and
the final two-sounding atmosphere at three times and two height intervals, plus final
description/warning stability. `invalid_cached_soundings_do_not_publish_partial_weather`
requires unusable cached soundings to produce no provisional profile.

These deterministic regressions use no network, sockets or timing sleeps. They are authored
and independently source-reviewed, but have not run because the execution environment
disconnected. Native formatting, compilation, Clippy, workspace tests, release CLI selftest
and reference/field replays remain unrun; no native or field-accuracy improvement is claimed.

### Reuse completed jet-inclusive downloads for ordinary searches

`certified_jet_checkpoint_recovers_ordinary_reports_without_changing_priority`
checks one-way policy reuse, embedded identity, ordinary-cache priority, geoid
conversion, unchanged source bytes, incompatible time windows and truncated gzip data.
`offline_ordinary_search_rebuilds_jet_raw_feeds_like_fresh_ingestion` exercises prod
and staging with MLAT, aircraft-type reconciliation and regional altitude correction.
It requires recovered ordinary tracks and retained statistics to match fresh ordinary
ingestion, refuses processed-only jet-inclusive reuse, preserves the original caches,
and verifies reuse of the newly built ordinary day store.

These regressions are authored and independently source-reviewed; they have not run.
A local whitespace check passed before the execution environment disconnected.
Native formatting, compilation, Clippy, workspace tests, release CLI selftest and
reference/field replays remain unrun. No native test pass or field improvement is claimed.

### Preserve faster flyovers through combined speed and heading gaps

The existing `headingless_speeds_preserve_a_supported_faster_pass` regression now covers
64 trajectory/telemetry combinations, including 40 added mixed-speed cases: both alternating
phases and all three missing/present/present phases, two time origins, both chronological
directions and two flight axes. They require all 38 physical reports, the original position,
velocity and Doppler tolerances, and no reported-velocity credit for missing telemetry.
The refusal matrix adds combined missing-speed cases, stale anchors and one-chord controls.
Validated mixed edges must remain available until the headingless retry can connect them;
neither retry alone has to provide the complete extension.

These additions are source-reviewed but have not run natively. Independent numerical
exploration of the chain selection supports the intended recovery; it is not execution of
the Rust tests. The earlier native evidence below covers the original 24 configurations.
Native formatting, compilation, Clippy, workspace tests, release CLI selftest and
reference/field replays remain unrun after the execution environment disconnected.


### Recover usable sparse flight geometry from negative speed reports

`negative_groundspeed_recovers_position_supported_sparse_motion` covers 48 synthetic
configurations: level flight, cubic climbs and descents, isolated/repeated negative
ground speeds, and 10, 29.999, 30 and 60 s sampling. It requires the same retained
positions and recovered velocities as missing-speed telemetry, preserves accepted
reports, and checks the interpolated position and retarded Doppler curve against
the analytic trajectory. The existing bitwise sparse-report controls remain intact.

This regression was added during an execution-environment disconnect and has not
run. Formatting, Clippy, workspace tests, release CLI selftest and reference/field
replays also remain unexecuted for this change; no native pass or field improvement
is claimed.

### Recover calibration beside an unusable nearer spectral peak

`raw_calibration_recovers_a_physical_ridge_beside_an_unusable_nearer_vertex` uses the
existing independently solved received aircraft frequencies. Its nearest qualified normalized
peak is inside the guide tolerance but has no raw vertex in its three-bin neighborhood.
The regression asks calibration to retain a farther qualified physical ridge at 21 frames
in each frequency-direction mirror, refuse absent and below-SNR alternatives, and preserve
eligible original frequency/SNR/z tuples exactly. This prevents a rejected first choice from
discarding usable calibration evidence; the caller still retains its previous accepted
measurement if calibration cannot complete.

This regression is authored and independently source-reviewed. Native formatting, compilation,
Clippy, tests, release CLI selftest and reference/field replays did not run because the execution
environment disconnected. Separate numerical fixture exploration is not a native test pass,
and no whole-recording accuracy improvement is claimed.

### Restore missing midnight flight support from completed raw feeds

`completed_raw_feeds_restore_legacy_midnight_crossings_without_losing_feeds`
exercises 68 offline scenarios using compressed synthetic archives, persisted raw
checkpoints and legacy processed stores that each omit the same cross-midnight aircraft.
The matrix covers prod/staging, ordinary/jet-inclusive policy and requested/existing MLAT.
Its 16 recovery cases require the six-point joined flight to match a fresh boundary-aware
build and verify subsequent processed-cache reuse. The remaining 52 cases require a warned
legacy fallback for missing main data, missing previously retained MLAT, incompatible
boundary context, corruption or a different main feed. Archive-opening callbacks reject
any attempt to open an archive during the local cache checks.

All 68 scenarios pass in a native offline runner using the pinned toolchain and real locked
dependencies. It compiles the complete production data crate; only HTTP transport is
replaced with panic-on-use calls, retaining the original atomic-write implementation.
No transport call is reached. The identical regression on the preceding fetch code fails
with zero recovered legs rather than one.
The existing processed-cache MLAT recovery regression and both repeated-timestamp merge
regressions also pass in this runner: four targeted test functions in total.

This does not establish a full-package, workspace or live-HTTP pass. Full package compilation
and workspace Clippy were killed in unchanged dependencies; release CLI selftest and
reference/field replays remain incomplete. No field-accuracy improvement is claimed.

### Retain qualified ridges after local frequency calibration

`guided_measurement_retains_an_in_band_ridge_after_raw_frequency_correction` and
`corrected_frequency_bounds_preserve_a_physical_trace_and_reject_outside_only_evidence`
both fail on the preceding production code: their static profile loses all 3 points,
and their independently generated retarded Doppler ridge loses all 401. The correction
retains every point in both mirrored directions, during discovery and raw-only calibration.
Outside-only evidence remains refused, and eligible original measurements retain their
exact frequency and SNR bits. A three-peak control checks that an alternative without
a valid raw vertex cannot hide a farther valid raw vertex during calibration.

All 24 tests pass in a native component using the pinned toolchain and real dependencies.
It compiles the complete production physics, spectrogram and trace modules plus the
verbatim guided-measurement functions and regression bodies. Full-core compilation,
workspace checks, release CLI selftest and reference/field replays are separate validation
requirements; this component result does not establish them or a field-accuracy change.

### Recover a faster cruise when every speed report is missing

`position_only_variable_speed_retains_the_supported_cruise` checks a long 45 m/s
section, a gradual acceleration and a 245 m/s cruise with no speed telemetry. All 12
combinations of two timestamp origins, both directions in time, two orientations and
optional valid headings retain all 51 positions. The maximum sampled errors are
0.000061 m in position, 0.0000026 m/s in velocity and 0.0000021 Hz in received tone.
No missing velocity is counted as a reported measurement.
The same native regression against the preceding track module fails with only 39 of
51 reports, ending at 780 s and losing the cruise instead of retaining the full 1000 s.

`position_only_variable_speed_requires_fresh_independent_motion` checks stale positions,
contradictory headings, height jumps, supersonic motion, invalid speed values and an
isolated fast chord. All 80 active tests in the complete production track and physics
modules pass natively with the pinned toolchain and real dependencies; one pre-existing
timing benchmark is ignored. The full core build was killed during unchanged
`fsci-stats` code generation. These are synthetic component results; full workspace,
release CLI selftest and reference/field validation are not established by this run.

### Carry admissible short-arc geometry through the terminal profile probe

Speed and distance uncertainty sweeps evaluate their intended terminal probe, clipped to
the existing relative exploration and physical limits. A geometric step that overshoots
the limit no longer stops at its preceding accepted point. The endpoint must pass the same
likelihood cutoff; otherwise the existing bisection locates the crossing. Point estimates,
physical domains and acceptance thresholds are unchanged. A genuine closed crossing can
remove a formerly false open-range warning and its generic generous-floor multiplier.

The existing `short_two_sided_trace_retains_accepted_profile_geometry` regression now checks
independently prescribed 28, 32, 36 and 40 m/s alternatives against the same physical
24-second trace and likelihood criterion. `long_arc_geometry_profiles_remain_closed_and_constrained`
checks a 300-second trace, including likelihood tests just inside and outside its bounds.
Source review and independent numerical exploration support the change; these Rust
assertions, formatting, compilation, Clippy, workspace tests, release CLI selftest and
reference/field replays have not run because the execution environment disconnected.

### Keep overlapping flight catalogues from hanging on repeated timestamps

Processed ADS-B stores can contain stale and fresh reports at the same instant. Duplicate
selection now finishes before discarded timestamps are mapped to the surviving report.
This prevents circular boundary mappings while retaining the existing position/feed
preference, motion recovery, duplicate intervals and real flight-leg breaks.

`processed_duplicate_remaps_point_directly_to_final_survivors` covers successive winner
changes, repeated timestamps, separate duplicate groups, relative/Unix times and ground
boundaries. `repeated_duplicate_times_keep_cross_store_leg_boundaries` exercises three
overlapping stores in both input orders, checking the selected points, the two-leg split
and aircraft metadata. Both regressions now pass in the native offline data runner described
above. Full-package/workspace checks, CLI selftest and reference/field replays remain incomplete.

### Recover completed MLAT data hidden by a main-only processed cache

`complete_raw_pair_recovers_aircraft_hidden_by_a_processed_main_cache` uses real compressed
synthetic archives and persisted raw checkpoints for prod and staging, with ordinary and
jet-inclusive policy. The main-only processed file selected by the former early return
contains one unknown aircraft with raw barometric heights. The verified joint reconstruction
contains two aircraft, including a second flight available only in MLAT, and recovers the
first aircraft's type and altitude calibration. Serialized output matches a fresh joint
raw build after normalizing only its creation timestamp; the original partial cache remains intact.

A separate native check compiles the complete current production track module with real
pinned types. In all four feed/policy cases, it builds one model from the old serialized
main-only store and two from the upgraded store. The newly available MLAT aircraft survives
ordinary track cleaning, with at least 75 seconds of support and subsonic motion.

All 66 native builder, ingest and raw-cache component tests pass with real pinned dependencies.
The three new tests cover the four positive feed/policy combinations, nine incompatible or
incomplete input cases, and preservation of ordinary main-only reconstruction and MLAT-disabled
behavior. Fetch integration regressions cover offline and release-lookup-outage routing,
publication, subsequent processed-cache reuse and fallback preservation. Those integration
regressions are authored and source-reviewed but have not run in the complete data package.
Full workspace, release CLI selftest and reference/field validation remain incomplete.

### Retain observed climb rates through duplicate reconciliation

`raw_daily_duplicates_retain_observed_climb_rates` and
`processed_duplicates_retain_observed_climb_rates` exercise 192 compressed-ingest and
store-roundtrip cases. Independent cubic climbs and descents cover regular and uneven
report spacing, staging and MLAT donors, complete and missing horizontal telemetry,
duplicate times on either side of the preferred report, and both input orders. Recovered
stores preserve the complete-observation reference's point bits and contributing feed.
The original raw builder and processed merger both fail their positive recovery regressions.
Two further regressions keep stale or incompatible donors out, preserve existing rates,
and retain feed preference, duplicate intervals and real leg boundaries. All 63 native
builder, ingest and raw-cache component tests pass with the real pinned dependencies.

An eight-case native data-to-core check compiles the complete current production track
module with real pinned types and reads serialized stores with all horizontal telemetry
absent. Losing the observed climb rates produces maximum trajectory errors of 38.25-47.87 m and received-tone errors
of 1.036-2.233 Hz. Recovered raw and processed stores match the complete-observation model
bit for bit, reducing those errors to less than 0.036 m and 0.0054 Hz. The same current
track model confirms that stores produced by the original builder retain the missing-rate
errors. Finite but inconsistent donated rates are rejected by the existing nearby-motion checks and give
exactly the missing-rate model in these cases.

These are synthetic ingestion, interpolation and Doppler results. The native component
uses the complete production builder, ingest and raw-cache modules with real dependencies;
it does not execute the network fetcher or the complete data package. Full workspace,
release CLI selftest and reference/field validation remain incomplete.

### Retain the flight positions needed by a long received trace

`catalogue_radius_restores_long_trace_scoring_after_store_crop` constructs independent
15 km CPA traces at 200 and 250 m/s, runs the real fitter and measured-event adapter, then
filters a real `TrackStore` before track construction and exact scoring. The former
33.75 km footprint leaves 57.22% coverage in both cases and fails the unchanged 60% gate.
The derived footprints, 165.64 km and 277.05 km, restore complete coverage and the same
normalized chi as the full catalogue, approximately 0.02433.

Two further native regressions compare the radius with independently generated emission
positions throughout the admitted parameter box, including near-sonic speeds and the
lower-distance approach extremum. They preserve short-trace footprints and relative/Unix
timestamp behavior, and reject 17 malformed or unbounded input cases without producing an
invalid radius. All three new tests and nine existing tone, robust-scoring, measured-wind and
two-flyover controls pass in the full core executable using the pinned nightly's official
Cranelift backend and real dependencies. The pipeline wiring regression is authored
and source-reviewed but has not run in the root executable. These are fitted-trace and
catalogue-support results, not PCM detection or field geolocation evidence; full workspace
checks, CLI selftest and reference/field replays remain incomplete.

### Follow an aircraft ridge beside an out-of-band interfering tone

`free_trace_keeps_a_physical_ridge_beside_an_out_of_band_shoulder` combines an independently
calculated received-Doppler spectrum with a transient broad tone whose peak is outside the
search band. The preceding tracer follows the interference, retaining 40 points over 4.4 s
with 25.854807 Hz RMS frequency error. Qualified local-peak selection recovers 401 points over
the full 40 s with 0.032980 Hz RMS error, below the fixture's 0.25 Hz spectral bin.

`an_out_of_band_shoulder_can_seed_a_direction_but_never_a_point` verifies that a shoulder
with high SNR and robust z can preserve the original seed direction but cannot produce an
accepted point or trace. All 12 native trace tests pass, including eligible-winner, weak and
blank evidence, guided-peak and raw-frequency controls, in a component compiling the complete
production modules with real pinned dependencies.

All six new regressions across tracking, curve matching and tracing also pass in the complete
native `fdop-core` test executable, built with the pinned nightly's official Cranelift backend
and real dependencies. This includes the concurrent source-tone search changes. The ordinary
LLVM build was SIGKILLed during unchanged dependency code generation; full core production
and test source passes LLVM metadata checking. Component all-target Clippy passes with warnings
denied except dead code from omitted callers. Workspace Clippy was SIGKILLed in unchanged
`asupersync` before reaching repository crates. Full workspace tests, release CLI selftest and
reference/field replays remain incomplete. The tracing fixture is analytic spectral evidence,
not a PCM or field-accuracy result.

### Carry fitted tone uncertainty through exact search

`accepted_tone_profiles_reach_exact_search_and_confirmation` generates an independent
112 Hz physical pass with fixed frequency scatter, runs the real constant-velocity fitter,
and preserves its actual model flags. A 24-second observed arc admits both 106 Hz and
118 Hz alternatives under the existing profile cutoff. The regression compares the old
point-estimate allowance with the corrected measured-event conversion at relative and
Unix timestamps, through exact confirmation and fine-point scoring. The long-arc control
`constrained_tone_profile_keeps_the_existing_search_tolerance` requires bit-identical
allowance when the profile fits inside the existing minimum.

All nine focused core tests pass in the full native `fdop-core` test executable built with
the pinned nightly's official Cranelift backend and real dependencies: both new regressions,
two source-tone controls, two robust-tone controls, the measured windy pair search, and
two existing two-flyover tests. All four new short-arc cases have full coverage and exact
chi below 0.55; the old allowance refuses each one. The long-arc control preserves the
tolerance bits. The executable predates the independent `6c7891e` curve-match change;
the tested search, fitting, tracking and propagation sources and dependency pins were
verified unchanged when that commit was integrated.

The ordinary LLVM test build was SIGKILLed during native code generation. The new
regressions are search-level trace fixtures, not detection from audio, end-to-end
geolocation or field-accuracy evidence. Full workspace checks, CLI selftest and
reference/field replays remain incomplete.

### Recover a supported location around a rejected coarse centre

`rejected_center_disc_recovers_two_physical_passes` synthesizes harmonic PCM from two
perpendicular 70 m/s aircraft passes. Fine and coarse terrain differ, so the selected
coarse centre has no eligible exact pass even though its retained disc contains the
observer. The preceding implementation returns no modes while the observer's two passes
already exceed the unchanged hearing threshold. The new search recovers both passes
55.813 m from the synthesized observer, with a -0.5 s clock error.

The same native test keeps disabled refinement, clipped regions, wholly unsupported
terrain and blank PCM empty, and checks identical recovery at a shifted decoy clock.
`alternative_clock_peaks_recover_the_three_flight_recording` also passes its existing
three-flight, 200 m location and clock requirements. The historical negative control in
`refinement_climbs_from_a_start_beyond_one_move_per_scale` fails identically on the changed
and pristine preceding source: the older single-move method already reaches 106.196 m
there. Its actual recovery assertions pass; no assertion was weakened. These tests use
complete production modules and real pinned dependencies in the native component.
Full workspace checks, CLI selftest and reference/field replays remain incomplete.

### Reuse completed regional archives for a wider search

`spatial_union_rebuilds_crossing_flight_with_raw_altitude_evidence` ingests a real
synthetic tar archive into two adjacent regional checkpoints. The western view has
only barometric heights; the eastern view supplies GNSS calibration. Loading their
verified union and rebuilding the day preserves all 15 processed flight points,
including the corrected western altitude, exactly as full-region ingestion does.
Archive parse diagnostics count once and source checkpoint bytes remain unchanged.

The companion regressions reject uncovered strips, a one-ULP gap hidden by rounded
filenames, incompatible identities, corrupt gzip and wholly unreadable feeds. They
cover both jet policies, exact/single-cache priority, rounded-name identity misses,
and zero-width or zero-height requests. All 76 tests in the complete production
raw-cache, ingestion and build modules pass in the pinned native component with
genuine dependencies. Changed-line formatting and whitespace checks pass. The full
HTTP/fetch graph, workspace gates, CLI selftest and reference/field replays remain
outside that component result.

### Reuse a completed raw feed after narrowing the search region

The raw-checkpoint regressions require exact-hit priority, deterministic selection of the
smallest usable covering cache, unchanged raw observations and boundary bits, and the
existing geoid conversion. Fourteen incompatible identity or embedded-coverage cases
remain misses. Damaged exact and covering files cannot hide a later usable checkpoint;
an incomplete gzip footer never supplies data.

A production-fetch regression reconstructs narrower prod/staging+MLAT catalogues with
both jet policies and a changed geoid, requires zero archive opens, compares the reports
against reuse of a complete larger catalogue, and checks subsequent processed-cache reuse.
The online ingest helper has the same no-archive-open control. These tests were authored
and reviewed. All 59 tests passed in a native component compiling the complete production
raw-cache, build and ingest modules with the real pinned dependencies, including all nine
raw-cache tests and the three new covering-cache regressions. The complete fetch integration
test has not run; neither field-accuracy nor full-workspace success is claimed here.
Compiling the same new tests against the preceding raw loader reproduces both positive
recovery failures; the incompatible-identity refusal control continues to pass.

### Preserve a faster pass when speed reports lack headings

`headingless_speeds_preserve_a_supported_faster_pass` supplies a physical flight that accelerates
from 45 to 145 m/s after a long slow segment. Before the change, the first missing-heading
case retains only 25 of 38 reports and loses the later flyover. All 24 combinations of two
timestamp origins, two directions in time, two flight headings, and three heading-availability
patterns now retain all 38. Reconstructed cruise positions and velocities remain within
0.001 m and 0.001 m/s of the independent trajectory, and received tones within 0.001 Hz.
The reported-velocity fraction counts only the reports that actually carry headings.

`headingless_extension_preserves_recovered_missing_speed_edges` checks that recovering
one incomplete motion component cannot undo an earlier recovery of the other.
`headingless_speeds_require_fresh_independent_position_support` refuses stale reports,
conflicting or invalid motion, height jumps, incompatible secants, and a lone fast chord.
All 73 active native track tests pass, with one timing benchmark ignored, in a component
that compiles the complete production modules with their real pinned dependencies. The
full core build was stopped by a SIGKILL in unchanged `fsci-linalg`; full workspace checks,
CLI selftest and reference/field replays remain incomplete. This is synthetic trajectory
and propagation evidence, not a measured change in field accuracy.

### Bound confirmation work under certified calm weather

Two new regressions cover malformed or windy certificates, outward-rounded distance gates,
and physical Doppler traces through the height-dependent standard atmosphere. They compare
complete serialized matches and refusals with the unpruned path at relative and Unix clocks,
check that 64 distant tracks can be excluded before CPA scans, and require one certificate
lookup across repeated queries. Independent source and mathematical review supports the calm-only
bound. Native tests and timings remain unverified because the execution environment is unavailable.

### Recover radiosonde lookup from an unusable station-index cache

The station-index regressions exercise the production cache path with temporary files and
the existing local HTTP fixture: damaged-cache refresh, preservation of a valid stale index
after a malformed refresh, online/offline reuse, historical empty selections, and valid
stations alongside malformed entries. They have not run: the execution environment became
unavailable before native validation. No field-accuracy or full-workspace pass is claimed.

### Retain accepted fit geometry in the exported search bounds

`short_two_sided_trace_retains_accepted_profile_geometry` independently generates a
112 Hz, 100 m/s pass at 7 km, with propagation delay and fixed 0.2 Hz frequency scatter
over a 24-second emission interval. All 121 observations remain inliers, with more than
11 seconds of approach and recede and 0.141 Hz fitted RMS. An independently prescribed
40 m/s alternative optimizes to 1,068.32 m with residual sum 2.895687, below the unchanged
24.673421 profile cutoff. The original exported distance interval starts at 2,551.21 m
and excludes that accepted alternative; the native regression fails before the correction
and passes after it, checking both the profile and generous search ranges.

A read-only diagnostic on the same trace finds 53 of 122 accepted parameter vectors outside
the original exported geometry and none outside the corrected geometry. A well-supported
300-second control retains the same point estimate, ranges, floors and warnings. The fix
unions already accepted solutions into speed and distance bounds, with no new optimizations.
This preserves an admitted alternative; it does not claim recovery of the generating observer.

All 16 active fit-module tests pass in the actual native core package; one existing timing
benchmark remains ignored. Existing tone, clock, robust-fit, one-sided and support controls
pass, and the final core package passes all-targets Clippy with warnings denied and dependency
linting excluded. Pinned formatting and diff checks pass. Full-workspace, CLI selftest and
reference/field validation remain incomplete.

### Keep observed turn velocities when a preferred duplicate omits them

`raw_duplicates_retain_observed_turn_velocities` and
`processed_duplicates_retain_observed_turn_velocities` ingest compressed synthetic archives
for a 145 m/s turning flight. Across 72 cases, the preferred prod reports omit speed, heading
or both while staging or MLAT duplicates retain complete motion. Both archive orders and
duplicate timestamps on either side of the preferred report are covered. The original raw
builder and processed-store merger each fail their native regression by keeping missing
motion. Recovery preserves every reference position, timestamp, altitude, flag and observed
motion value, including after processed-store round trips.

All 38 builder tests pass natively. Thirty refusal cases cover incompatible positions/heights,
stale or incomplete donors, invalid speeds/headings, conflicts with known components and
separate incomplete donors. Additional controls preserve complete preferred reports, exact
known-component bits, feed precedence and the original duplicate intervals.

Validation uses the complete production builder, ingest and raw-cache modules with verbatim
shared definitions and real pinned archive/serialization/store dependencies in an offline
component. The full data-package build was blocked by compiler memory kills in unchanged
`asupersync 0.6.2`; network fetching, the complete workspace, CLI selftest and reference/field
replays remain unverified. This establishes catalogue-content recovery, not localization accuracy.

### Recover a real engine-tone change after a burst of stray ridge points

`clustered_ridge_noise_preserves_the_real_rpm_change` uses physical retarded-time
frequency observations with a 121/131 Hz source-tone change and 24 of 360 samples
on a stray ridge. Its rising/falling and relative/Unix-time cases all recover the
true change time and tones with chi about 1.67327. Raw RMS remains above 4.5 Hz,
so the contamination remains visible in the diagnostics.

`two_flyovers_locate_despite_a_clustered_ridge_jump` keeps both intended core
aircraft at 0.122365571 m from the synthetic observer with zero clock error,
refinement and no comparison truncation in both directions of tone change.
The bounds, missing-coverage and wrong-curve controls also pass. All three tests
ran in the actual core crate on the pinned nightly with optimization disabled,
including after integration with the newer fitter and flyover-identity changes.
These are synthetic trace results; they do not establish real-recording accuracy,
calibrated confidence or end-to-end performance. Full workspace and release-CLI
validation remain incomplete.

### Recover qualifying ridges hidden by weak high-z interference

`free_trace_recovers_a_qualified_ridge_beside_a_weak_high_z_tone` independently solves the
received frequency of a 100 Hz, 100 m/s flyover at 1500 m, then constructs spectral evidence
with a weaker steady interferer. The original maximum-z candidate fails the unchanged SNR
gate even though another slope qualifies; native execution returns no trace. Eligibility-aware
selection now follows 401 points across 40 seconds, with RMS frequency error below one
0.25 Hz spectral bin. This is analytic spectral evidence, not a PCM or localization result.

All 10 native trace tests pass, including exact preservation of eligible winning slopes,
the original nonzero seed when no slope qualifies, and refusal of weak-only and blank input.
The production fix also compiles and passes its physical regression in the actual `fdop-core`
crate with the pinned numerical dependencies; the final complete trace module was checked
in an exact-source native component. Full workspace checks, CLI selftest and reference/field
replays remain incomplete. No quality gate, calibration, slope grid or search budget changes.

### Preserve flyovers across intermittent speed reports

A valid speed report can interrupt an otherwise position-supported cruise, and the transition
from reported to missing speeds can lose the rest of a real flyover.
`mixed_triplets_preserve_a_supported_faster_pass` covers 32 physical combinations of
accelerating/decelerating flight, two headings, relative/Unix clocks, and four report
patterns: a late missing-speed boundary, an isolated accurate report, an interrupted
missing stretch, and alternating reported/missing speeds. They check retained samples,
off-knot position and velocity, received Doppler frequency, and the fraction of velocities
that were actually reported. Eight further cases in
`mixed_triplet_extension_preserves_existing_lone_report_recovery` retain the already
accepted all-missing-triplet recovery. Refusal controls cover unsupported new bridges.

Independent motion and chain calculations show why this matters: a 38-report trajectory
can lose everything after 480 s, or after 620 s when an accurate isolated speed report
interrupts recovery, although its real flyover continues through 740 s. The added local
permission retains all 38 in that calculation. This is arithmetic evidence, not a native
Rust or localization result. The execution host disconnected during dependency compilation;
the new Rust regressions, post-change formatting, Clippy, workspace tests, selftest, UBS,
and reference/field replays remain unverified for this change. No field-accuracy or runtime
gain is claimed.

### Recover valid closest approaches hidden by an ineligible sampled speed

`coarse_speed_recovery_uses_the_actual_cpa_within_the_sample_bracket` covers two mirrored
headings at each speed boundary. The approximate closest approach has a speed below 15 m/s
or above the unchanged bank limit, while an independently calculated closest approach inside
the neighboring sample interval passes both speed and range gates. The original native code
produces zero votes in all four cases. The corrected code emits one vote per case with the
expected arrival time and template. No sampling grid, speed limit or evidence threshold changes.

`coarse_speed_recovery_preserves_accepted_votes_and_physical_limits` verifies bit-identical
timestamps for already accepted votes, rejection of genuinely out-of-range or out-of-speed
passes, and clipped-window limits. All 16 focused curve tests pass, covering these cases and
existing coarse sampling, wind, range, gap and pixel-ownership behavior. All 68 active track
tests also pass; one existing timing benchmark is ignored.

The existing `grazing_passes_are_heard_across_exact_clock_seeds` test still fails at its
audibility prerequisite: 6.2907996 nats against the unchanged 6.9-nat hearing line. An immutable
copy of upstream `051a168` produces the identical score and failure; the within-range pass
already reaches exact scoring. Its fixture and calibration remain unchanged.

Validation compiles the complete production curve, track, physics and spectrogram modules
with the real pinned dependencies in an external component. Component Clippy passes with
warnings denied except unused declarations whose callers are outside that component. Full
workspace checks, CLI selftest and reference/field replays remain incomplete. These synthetic
geometry results do not establish field accuracy; existing repository-wide formatting
differences remain, while the new code follows the pinned formatter.

### Preserve supported fast turns after a slower flight segment

`changing_speed_reports_preserve_a_supported_faster_turn` follows a 45 m/s segment,
acceleration to 145 m/s, and a 2-degree-per-second turn with reports every 20 seconds.
The original cleaner retained only 29 of 38 reports, bridging across missing turn geometry.
Independent endpoint arc checks retain all 38 in both turn directions and reversed flight
chronology. Against the analytic trajectory, maximum position error is 2.549027 m and
maximum received-frequency error is 0.350646 Hz for a 200 Hz emitted tone.

All 68 active native track tests pass; one existing timing benchmark remains ignored.
The new controls reject missing or wrong motion reports, excessive speeds, position/height
jumps and intervals outside the existing arc-support window, preserving the earlier supported
prefix. Validation uses the complete production track, curve, physics and spectrogram modules
with real pinned dependencies. Full workspace checks, the CLI selftest and reference/field
replays remain incomplete; these are synthetic track-reconstruction results. The added code
introduces no new differences under the pinned formatter; older formatting differences remain.

### Recover faster flyovers from mixed velocity reports

`mixed_speed_reports_recover_the_unreported_faster_flyover` builds a physical
45-to-145 m/s track whose slow portion reports velocity and whose faster portion does not.
Its eight cases cover two headings, accelerated/decelerated ordering, and relative/Unix
timestamps. They require all 38 reports and check reconstructed positions and received
frequencies against analytic states. Refusal controls cover insufficient local support,
position/height jumps, finite zero and infinite speed reports; the separated-support
regression also exercises the mixed-report retry.

An independent scalar-motion arithmetic check keeps only 25 of 38 reports under the old
chain rules and admits all 38 with the new local allowance, in both time directions.
Subsequent native component validation passes all eight physical cases and the refusal
controls. The two-report control's final sample was moved from 1520 s to 1540 s because
the original sample was already reachable through the slow prefix and won a legacy tie;
the same failure was reproduced on untouched upstream code. Its expected 1500 s endpoint
is unchanged, and prerequisites now verify that the last sample needs additional support.
Full workspace checks, selftest, UBS and reference/field replays remain incomplete;
these are synthetic reconstruction results, not a field-accuracy claim.

### Keep distinct curve matches at recording and frequency boundaries

`edge_passes_do_not_share_unrecorded_curve_pixels` uses physical 250 m passes at
40 and 60 m/s with their closest approaches at either 8 s or 112 s of a 120 s recording.
Both retain the scorer's existing 25% weighted support on each half. Independent
JavaScript arithmetic finds theoretical sharing of 25/61 and 27/61 central frames,
above the 40% duplicate threshold, but recorded sharing of only 11/46 and 12/46.
The new ownership check uses the recorded pixels.

The accompanying boundary test covers first/last pixels, invalid fundamental rows,
harmonic intersections beyond the image, and empty or unsolved paths. Genuine duplicate
claims and completely visible sharing retain their original decisions. These arithmetic
checks are separate from native validation: Rust tests, formatting, Clippy, selftest,
UBS and reference/field replays remain **unrun** after the executor outage. No end-to-end
localization or field-accuracy result is claimed.

### Preserve fresh flight positions beside stale duplicates

The new `raw_fresh_duplicates_recover_observed_geometry` and
`cross_store_fresh_duplicates_recover_observed_geometry` regressions exercise real
compressed-archive ingestion, raw checkpoints and processed-store round trips. They
place stale reports away from a known synthetic trajectory and require the selected
fresh reports to retain their exact coordinates, motion and flags, across feed order,
position-source type and duplicate-time offsets. Additional controls preserve the
50 ms duplicate groups, ground/new-leg boundaries around the existing 30 s gap rule,
and the previous tie behavior when every report is stale.

**Validation pending:** the execution host became unavailable during dependency
compilation, before these tests ran. Source review is complete; native tests, Clippy,
UBS, the full workspace checks and real-recording replays are not completed for this
change. These fixtures are not measured recovery or field-accuracy results.

### Recover a pair when exact distance intervals meet between fine nodes

`fine_geometry_between_grid_nodes_retains_the_physical_pair` extends the existing
physical short-pass fixture to a joined seed 75 m toward both aircraft. The only
in-region 100 m fine node lies just below the ordinary distance intervals, inside
the existing quick-check slack. The test requires both actual flights within 2 m and
0.05 s, at relative and reflected Unix epochs. The existing refusal controls now
exercise both the 60 m and 75 m seeds, including an impossible distance interval.

These new checks have **not run**: the shared build disk filled and the execution
environment then disconnected. Formatting, Clippy, workspace tests, the native selftest,
UBS and reference/field replays remain unrun for this change. The prior measured
results below belong to their recorded versions, not this extension.

### Locate a short flyover pair between the fine grid's samples

`compact_flyovers_survive_between_fine_grid_points` uses two physical tracks at 88 and
95 m/s, approximately 292 m closest range, and twenty seconds of retarded-frequency
observations per pass, with the recording start supplied. Each ridge has at least eighty
samples and more than eight seconds
on either side; the ordinary 0.2% tone-error floor and all original gates remain in force.
The requested 120 m region contains the observer, but its eligible short-pass intersection
lies between the default 100 m fine-grid samples.

The previous search generates both hypotheses, joins the pair and passes the quick check,
then loses it at the fine stage with zero survivors and no comparison truncation. The bounded
spatial fallback recovers both actual aircraft as core matches, keeps refinement, and locates
the synthetic observer within 0.203810 m. A Unix-epoch case with reflected headings recovers
within 0.204260 m. Both retain zero clock error and no truncation.

All 118 active native search tests pass, including the three new tests and the existing
physical fine-alternative regression; three annotated benchmark/resource tests are ignored.
Controls retain an original successful grid bit for bit, refuse incompatible clocks, speeds,
track gaps, missing coverage and reversed curves, stay inside the region and grid extent,
and preserve the zero-fine-budget cut and failed margin gate. Core Clippy passes with warnings
denied. The unchanged native engine selftest retains its previous result: 1.520666 m error,
75 m radius, +0.014271 s clock error, four measured events and both intended aircraft.
UBS reports no critical findings; changed formatting adds no differences to the existing
baseline. These are synthetic search and native-engine results; reference/field replays and
full workspace/release-CLI validation remain incomplete.

### Keep a supported faster flyover after a long slow flight segment

`changing_speed_reports_preserve_a_supported_faster_pass` supplies accurate positions and
motion reports at 20 s intervals. The aircraft flies at 45 m/s for 420 s, accelerates at
1 m/s² to 145 m/s, then supplies the faster pass. The original cleaner's leg-wide median
envelope keeps only 25 of 38 reports in the accelerating baseline, ending coverage at
480 s and losing the later flyover. The corrected cleaner retains all 38 reports through
740 s in four cases: acceleration and deceleration along two headings.

Maximum reconstructed position error is 0.0000599 m and maximum received-frequency error
is 0.00000792 Hz against the analytic trajectories. The new controls retain the earlier
supported portion while refusing extensions based on one usable speed report,
wrong headings, supersonic reports or an excessive height jump. Missing headings now have
the separately corroborated recovery described above. Independently supported
parts retain their original selection in both time directions.

All 62 active native track tests pass; one timing benchmark is intentionally ignored.
Core Clippy passes with warnings denied. The unchanged native engine selftest also passes
at 1.520666 m location error, 75 m radius, +0.014271 s clock error and both intended aircraft.
These are synthetic trajectory and native-engine checks; they do not establish field
accuracy or a full workspace/release-CLI build. Reference and field recordings remain unreplayed.

### Recover short contrast flyovers at both recording boundaries

`compact_contrast_edges_recover_short_physical_passes` uses a 120 s PCM recording with a
450 Hz source moving at 88 m/s, closest range 250 m, and a heard centre at either 9.13 s
or 110.87 s. Exact retarded phase, inverse-range amplitude, fixed-seed noise and the same
20 dB source-and-noise level swell as the interior contrast regression supply the evidence.
Main detection and all five earlier recovery stages find no aircraft at source amplitude
0.16. The new final stage clears the existing sparse and continuous-ridge strong checks.

Ordinary refinement and measurement recover the beginning pass at 450.000956 Hz,
87.998246 m/s, 250.046937 m and 9.129908 s, with 0.013971 Hz RMS. The ending pass is
450.003195 Hz, 88.002021 m/s, 250.072481 m and 110.870035 s, with 0.026874 Hz RMS.
Both retain more than eight seconds of measured support on the clipped side and pass
every original quality gate. An accepted ridge still counts once on a repeated scan.

All three new detector tests, six related detector checks and five exact-source recording-
measurement checks pass. Controls cover noise, steady tones, one-sided and reversed passes,
crop seams, ownership, the fast-template opt-out and remaining limits. The new recording
integration assertion fails with zero measurements against the previous pipeline and passes
at both ends after the added stage. Core and recording-component Clippy pass with warnings
denied. The unchanged native engine selftest passes at 1.520666 m error, 75 m radius,
+0.014271 s clock error and both intended aircraft; its standalone entry point is not a
full release CLI build.

The earlier no-swell tail-test failure has a different cause: it requires an added event,
while diagnostics show the original detector already measures all five attenuation cases
accurately. That assertion remains unchanged; the level-swell scenes above demonstrate the
new capability independently.

These are synthetic PCM recovery results, not measured field accuracy. Reference and
field recordings have not been replayed; full workspace and release-CLI validation remain
incomplete.

### Recover a short flyover from the short survey's unused contrast image

`compact_contrast_recovers_a_short_pass_in_a_broadband_swell` synthesizes a 120 s recording
with a 450 Hz source moving at 88 m/s, closest range 250 m and heard centre 60.13 s. Its
emitted phase is propagated through the retarded-time equation with inverse-range amplitude.
A 20 dB Gaussian level envelope multiplies source and noise together, leaving their ratio
unchanged. Main detection and all four earlier recovery stages produce no aircraft.

The final compact contrast stage clears the existing sparse and continuous-ridge strong
checks, then ordinary refinement and measurement recover 450.009987 Hz, 88.016016 m/s,
250.227703 m and 60.129611 s, with 0.051412 Hz RMS and 340 trace points. The same recording
also passes through the actual `measure_recording` pipeline; its byte-identical integration
test fails with zero aircraft against the previous four-stage implementation.

All three new native detector tests and twelve related recovery/contrast controls pass.
Controls keep a weaker ridge without enough
continuous support, swell noise, steady tones and reversed passes out. Reusing the accepted
ridge still counts one aircraft. Zero remaining allowances retain the incomplete-coverage
warning, while spending the last proposal on a genuinely complete scan does not invent a cut.
The original detection/event caps and expanded-search confidence rules remain in force.

The exact-source recording-measurement component passes 10 of its 11 integration tests,
including the new recovery, existing two-aircraft location cases, nulls, ownership and
provenance controls. The existing ordinary-edge fixture still fails its requirement to
find an added ordinary-speed event at 110.87 s. The identical assertion also fails with
the previous four-stage pipeline and identical native libraries; it has not been weakened.
Core Clippy and Clippy on the exact-source recording-measurement component both pass with
warnings denied. Whole-workspace and release-CLI validation remain incomplete. This is
synthetic PCM recovery; reference and field recordings have not been replayed.

### Recover a location through a contaminated engine-tone change

`contaminated_rpm_change_keeps_the_physical_confirmer` and
`two_flyovers_locate_through_a_contaminated_rpm_change` use two physical aircraft paths
and retarded-time frequency observations. One source changes between 121 and 131 Hz,
with 6.7% of traced samples on a stray ridge. The fixture uses the ordinary 0.2% noise
floor and the original physical and match gates.

On the preceding scorer, the actual changing-tone aircraft cannot confirm at the known
observer. The full rising-tone search moves 142.548307 m away, has a -1.0 s clock error
and retains zero core matches. Robustly refitting the existing split recovers both real
core matches within 0.122366 m, with zero clock error, in both rising and falling cases.
Both retain refinement with no comparison truncation. The direct match has chi
1.673273494 and full coverage; its raw RMS still exposes the stray samples.

All 115 native search tests pass; three annotated benchmark/resource tests remain ignored.
The controls include the exact-bit clean-fit oracle, source-tone conversion, wrong-curve
rejection, original tone bounds and missing-coverage penalties. Core Clippy passes with
`--all-targets --no-deps -- -D warnings` on the pinned nightly and locked dependencies.

The unchanged native `src/selftest.rs` also passes the synthetic-audio decode, detection,
measurement, search and refinement chain: 1.520666 m error, 75 m radius, +0.014271 s clock
error, four measured events and both intended aircraft. Its standalone entry point does
not establish the full release CLI build. The new RPM regressions use frequency traces;
neither these tests nor the selftest establish field accuracy or confidence calibration.

### Recover ADS-B positions before a day store discards them

`raw_position_quality_recovers_adsb_geometry_before_day_publication` sends physical
90 m/s trajectories through real gzip/tar ingestion, day construction and, in half the
cases, a saved raw-checkpoint round trip. On the preceding builder, a correctly labeled
MLAT duplicate wins over the available ADS-B observation and leaves a point 1118.0 m
from the known trajectory. The correction passes all 48 feed/timestamp/order/cache
combinations, requiring every point within 0.01 m of truth and exact equality with the
canonical ADS-B sequence.

Three further regressions preserve rank-driven duplicate membership, prevent a quality
replacement from swallowing the next report, retain coherent altitude donations and
check ground/new-leg events on both sides of the unchanged 30 s gap rule. A subsequent
store merge agrees with the day builder's selected observation times and boundaries.
All 49 native build/ingest/raw-cache component tests pass with the original production
modules and lockfile-verified dependencies. The full data package and HTTP/fetch path
remain outside this component; its earlier `asupersync` build was SIGKILLed. These are
synthetic trajectory results. Existing processed day stores need rebuilding from raw
reports to recover positions they previously discarded.

### Recover preferred-feed positions across cached days

`cross_day_feed_priority_recovers_unlabelled_geometry` sends synthetic gzip/tar traces
through the real ingester, store builder and multi-store merger. The preceding merger
retains a duplicate position 1118.0 m from the known trajectory when the optional position
source is absent. The correction passes all 36 source/feed/timestamp/order combinations,
requiring every retained point within 0.01 m of truth and exactly the canonical point sequence.
Controls preserve explicit position-source precedence, ambiguous origins, duplicate intervals
and the five-minute join limit.

All 45 tests in the native build/ingest/raw-cache component pass with the original full
modules and tests and dependencies verified against the repository lockfile. The complete
`fdop-data` build was SIGKILLed while compiling `asupersync`; HTTP, fetch integration and
full-package Clippy remain unvalidated. These tests establish synthetic trajectory recovery,
not location accuracy on a recording.

### Recover a hillside pair when the recording clock is uncertain

`a_wider_clock_window_keeps_hillside_flyovers_joinable` runs twelve physical two-aircraft
searches: known and ±60 s clocks at relative and Unix epochs, with flat-terrain and
level-flight controls. The tracks remain airborne and within the default vertical-speed
limit. On the preceding source, the climbing/descending hillside case has six hypotheses
per aircraft but zero joined pairs at the wider clock, while its known-clock search locates
the observer within 1.159 m. Correcting the coarse fitted-curve centre recovers both intended
core matches within 1.159 m and 0.003 s at the wider clock, with no truncation. All twelve
cases pass natively; the control results are unchanged. This is synthetic search evidence,
not a reference-recording or field-accuracy result.

The final source also passes all 112 search and 59 track tests on the pinned nightly with
locked dependencies. Four explicitly annotated benchmark/resource tests remain ignored.
The unchanged `src/selftest.rs`, compiled against the actual native core and type libraries,
passes its synthetic-audio decode → detect → measure → search → refine chain: 1.520666 m
error, a 75 m radius, +0.014271 s clock error and both intended aircraft. This establishes the
engine integration; the standalone entry point does not validate a full release CLI build.

### Fine grids can recover from a misleading quick representative

The new fine-stage regressions exercise the production grid scorer and retry scheduler.
The physical case uses two perpendicular 200 m/s tracks, with 1,000 m horizontal offsets
and a 1,200 m local height near a synthetic observer. A coherent competing curve contaminates
the points selected by the quick trace subset, while most full-trace observations retain the
actual passes. Both seeds pass the quick check. The misleading seed wins that ranking but
its 500 m half-width grid stops short of the observer; an alternative in the same merged cell
can explain both aircraft. The test requires recovery with two grid attempts and an explicit
cut when only the failed representative can be tried. It uses generated frequency traces,
not PCM, and does not exercise detection or fitting.

Scheduling controls cover deterministic representative priority, successful-cell preservation,
round-robin retry order, exact duplicate removal, clock-cell separation, the 4,096-seed delivery
boundary, and exact completion versus budget exhaustion. The grids, physical gates, trace
thresholds and confidence rules are unchanged.

All eight fine-stage selection, ranking and recovery tests pass on the pinned
nightly-2026-08-31 toolchain with locked dependencies, including the four new regressions.
They ran through RCH with one build job, development debug symbols disabled and the
command-line override `--config 'profile.dev.package.fsci-special.opt-level=0'`. The
standard-profile attempt was killed while compiling that dependency, before tests ran;
the retry retains its exact source and version. These synthetic frequency-trace checks
do not establish real-recording recovery or whole-recording performance.

### A rejected join midpoint can retain a valid two-aircraft location

`close_flyovers_survive_rejected_join_representatives` covers two perpendicular aircraft
at 150 and 95 m/s, each passing 200 m horizontally from the observer at 200 m altitude.
The actual closest range exceeds the detector's 250 m domain minimum. The synthetic event
gates use the fitter's ordinary speed/range floors, the pipeline's wind allowance and a
0.2% tone uncertainty. Search grids, refinement and comparison budgets remain at defaults;
the supplied region is narrow and the recording start is known.

Each event supplies two compatible hypotheses. The original join keeps one midpoint,
whose physical check fails, and drops a later passing point in the same cell. The regression
requires the complete search to recover both intended aircraft as core matches, with no
budget cut, at zero and epoch clocks with swapped flight axes. A separate three-aircraft
case verifies that retries cannot spend a later original event pair's budget. Controls also
cover successful-cell ownership, rejected attempts, exact completion versus exhaustion,
duplicate hypotheses and midpoints, and the 4,096-seed output bound.

The byte-identical positive test fails against the previous committed search: two hypotheses
per event become one rejected representative and no location. With recovery, the relative-clock
case locates at 0.165999 m error and the epoch/swapped-axis case at 0.165252 m; both retain the
correct recording clock and both core aircraft. Each adds exactly one quick comparison, with
two joined points, one quick survivor, one fine candidate and no truncation.

The native search component passes 95 tests, with 3 existing ignored benchmarks. This
includes the four new regression groups and the original exact join-order, bounded-buffer,
weather, terrain, refinement and budget controls. Four tests that require the actual curve
fitter remain excluded because their dependencies are unavailable. The compiled production
source and all component source hashes match the final implementation.

These use analytic measured-event traces and the actual search/physics/track code. They do
not run the production FFT or curve fitter, or establish recovery rates on field recordings.

### Fast passes can use the background-suppressed survey

The fast full-length and edge template banks now also run on the contrast-first image after
all earlier stages. Six regression groups cover physical received-frequency ridges in the
interior and at both true recording ends, preservation of earlier candidates, shared limits,
live ownership, disabled banks, negative signals, continuous edge support and harmonic families.

The positive inputs are analytic log-frequency images, with received frequencies independently
solved from the emission-time equation. They represent a 263 m/s, 118 Hz aircraft at 1500 m,
with a heard centre at 60.5 s in a 120 s image or 10.5/19.5 s in a 30 s image. The previous
detector finds no candidate in each; the fast bank's previously unused contrast scores exceed
the unchanged 4.5 strong line. The new path recovers a single fast contrast candidate in each
case, with the correct coarse tone, speed, range and centre. Eighteen selected native detector
and physics component tests pass, including all six new groups and existing scalar-bank,
coverage, ownership and harmonic controls, using genuine pinned Rust and dependencies.

This checks the actual detector and contrast recovery from supplied log images. It does not
execute the production FFT, ridge measurement or complete audio-to-location pipeline; those
dependencies and genuine RCH remain unavailable. Reference/field replays and recovery rates
on real audio remain unverified. The existing PCM fast-edge regression is unchanged.

### Retain aircraft supported by the observer's actual weather

`spatial_weather_keeps_speed_and_range_supported_aircraft` runs twelve complete synthetic
two-aircraft searches: three weather/geometry cases, relative and Unix clocks, and providers
with and without certified bounds. All recover both intended core matches; location errors
are below 0.4 m and recording-clock errors below 0.005 s. The unchanged regression against
the preceding search implementation fails because the second aircraft gets zero hypotheses.

The cases isolate an incorrect aircraft-column speed rejection, an incorrect range/reach
rejection, and a 215 m/s pass in 60 m/s wind using the fitter's actual uncertainty floors
and the pipeline's additional wind allowance. The latter retains the default fine grid.
The deliberately much narrower direct-API range fixture uses a 2 m fine grid to resolve its
6–12 m intersection; it does not represent a range interval the ordinary fitter produces.
Wrong observer weather still rejects the match, and exhausting hypothesis storage preserves
the same candidate counts. Uniform calm clouds retain their exact count and stored bits.

The available native search component passes 91 tests with no failures and three intentionally
ignored benchmarks, using the full production search implementation and genuine pinned Rust,
serde, serde_json, Rayon and Crossbeam. Four existing tests requiring
unavailable numerical fitting dependencies are excluded from this component route. This
does not establish a full core/workspace pass or real-recording recovery rate. Existing
workspace formatting differences, release selftest and reference/field replays remain
unresolved; search budgets and confidence thresholds are unchanged.

### Stable path averages and conservative weather envelopes

Seven new atmosphere regressions cover ordinary-height agreement with the former calculation,
close and extrapolated paths, exact grid boundaries, grid and station interpolation, both
signs of the clamped surface-temperature adjustment, invalid providers and a nearly cancelled adjustment
denominator. Roundoff-dominated adjustments return no envelope rather than an unsafe bound.
The actual atmosphere, track, propagation and geodesy component passes 82 tests with no
failures and one ignored timing benchmark using the pinned nightly compiler and genuine
pinned serde. The shared weather wrapper's unchanged forwarding regression also passes
natively as an exact production-source component.

These are component checks, not a complete `fdop-core` or `fdop-data` test run. The whole
atmosphere file passes pinned rustfmt; changed weather-wrapper lines are formatted, while
older unrelated formatting differences remain. Workspace tests/Clippy, release selftest
and reference/field replays remain incomplete because genuine RCH and the pinned numerical
dependencies are unavailable. No field-accuracy or whole-recording timing claim is made.

### Extend compact ordinary-speed recovery to true recording edges

A final ordinary-speed stage now checks short transitions at the recording's real beginning
and end after all earlier recovery stages have been measured. It shares their candidate and
detection budgets, uses accepted observed ridges as owners, and keeps recovered events marked
as measurements past the old line. Interior tiling and the earlier fast recovery paths are
unchanged.

New core regressions use the existing 450 Hz / 88 m/s / 250 m synthetic source at 9.13 s and
110.87 s in a 120-second recording, over the fixed 0–12 dB attenuation ladder. The positive
test requires at least one previously unmeasured accurate recovery at each end and checks
that earlier detections and measurements remain intact. Noise, steady tones, missing approach
or recede, reversed motion, repeated ownership and exhausted shared limits supply controls.
A root pipeline regression checks recovered geometry, original detection preservation and
expanded-measurement provenance.

These assertions have not executed: the restored host still lacks the pinned numerical
dependencies needed by detection and measurement. Source review and added-line whitespace
checks are the available checks, not native recovery evidence.
Core/workspace tests, formatting of the new Rust, Clippy, release selftest and real-recording
replays remain unverified. No measured gain in recovery rate, runtime or field accuracy is claimed.

### Preserve fast-track coverage when valid reports become denser

Position-based fast-track recovery now also extends an incomplete usable chain, provided the
longer chain retains every report in the original winner. Previously, one genuine report
between a pair of widely spaced samples could leave a short fragment under the default
speed envelope and disable recovery of the rest of the same flyover.

Three new regressions cover added report times, two headings, relative and Unix clocks,
preservation of competing and separated supported chains, and full reconstructed position,
velocity and received-frequency geometry at 215, 245 and 270 m/s. The existing finite-speed, impossible
jump and unsupported-turn controls remain in place. No threshold or confidence gate changes.

An independent JavaScript numerical reproduction, using WGS84 projection and both chain
selection algorithms, restores all reports in the twelve speed/heading/epoch combinations:
2 to 8 reports at 215 m/s, 3 to 20 at 245 m/s, and 2 to 6 at 270 m/s. It also preserves the
four displaced-rival controls. Twenty additional cases add a report near either end or at
three interior times; both time directions of the separated-support fixture retain their
original chains. This is an arithmetic cross-check, not execution of the Rust.

The restored host now passes these Rust regressions in a native component run of the complete
production track, propagation, atmosphere and geodesy modules: 75 tests pass, none fail, and
one timing benchmark is ignored at `50b7152`. The pinned compiler and genuine pinned serde
are used; store data declarations are extracted unchanged. Replacing only the chain-selection
code with the parent of `f96c1de` makes the denser-report regression fail natively (2 retained
reports where the test requires all 20), while the separated-support control still passes.
This is component validation. Workspace tests, Clippy, release selftest and reference/field
replays remain incomplete, and workspace formatting has pre-existing differences.

### Keep fast corrected-height segments when speed reports are missing

The track cleaner can establish fast motion from agreeing positions when groundspeed is
missing. The final check between separated preferred and corrected-height models previously
fell back to 200 m/s, discarding independently usable fast portions. It now reuses the existing
position-supported envelope from the original preferred models' retained samples.

Inference requires at least three samples, agreeing horizontal secants and the existing
vertical/gap checks; its envelope remains capped at nominal sound speed. Missing values on
both sides allow the retry, including finite negative groundspeeds normalized by the builder
in its local copies. Nonnegative finite speeds and infinities retain the former envelope.
Rejected positions and newly appended portions cannot raise the limit. Original
preferred geometry, separate model identities and unobserved gaps remain intact.

Two regression groups cover 100, 215, 245 and 270 m/s physical trajectories, both earlier and
later corrected portions, exact preservation of preferred and independently built corrected
models, and reconstructed Doppler. Controls exercise unreachable but internally coherent
portions, rejected fast rivals, insufficient two-point support, and non-missing reports on
either side independently.

Independent WGS84 arithmetic confirms the 245 m/s example: the earlier portion travels
about 89.09 km over a 363.75 s gap, beyond the former 73.00 km allowance but within the
125.02 km supported allowance. The later portion has the same old-reject/new-accept result;
the ordinary-speed control keeps the 200 m/s envelope. This verifies the gate arithmetic,
not native model construction or the added Doppler assertions.

Both regression groups now pass in the native 75-test component run at `50b7152`
described above, including their reconstructed Doppler and preservation assertions.
Pinned rustfmt parses the source; unrelated existing formatting differences remain.
Workspace tests/Clippy, release selftest and reference/field replays remain incomplete.
No field-accuracy or timing gain is claimed.

### Calm-air curve votes follow the observer's propagation path

The raw-spectrogram matcher already queried each candidate observer's atmosphere, but a
zero-wind result left its regional reference sound speed in use. That reference averages
the column at the region centre between 10 m and 1500 m. It can differ from the actual
source-to-microphone path in space, time or height. The coarse vote now uses the observer
path average for both equivalent bank speed/range and arrival time, consistent with the
medium used by exact trajectory scoring. Wind mapping, physical reach/speed limits,
amplitude weights, nulls and confidence gates keep their existing behavior.

The new regression places a synthetic observer at 700 m elevation and a 175 m/s aircraft
about 6 km away. The regional column returns 343 m/s while actual observer paths return
about 311 m/s. It checks each atmosphere query's position and path heights, compares
arrival times with physical wave travel and template selection with the equivalent
fitted geometry, and exercises relative and Unix clocks. The constant-medium control
retains the earlier bit-comparison across straight, turning and boundary tracks.
The former compatibility expectation for varying calm paths is replaced by these
observer-path checks.

Independent WGS84 and retarded-frequency arithmetic reproduces about 1.7–2.0 s of
regional-clock bias in this fixture and agrees with the corrected equivalent curve.
This is numerical evidence, not native execution. Rustfmt parsed the changed files;
formatting differences on new lines were fixed while unrelated existing differences
remain. The new Rust regressions, workspace checks, release selftest and recording
replays remain unrun or incomplete after dependency compilation was interrupted.
No field-accuracy or performance improvement is established.

### Candidate clocks follow the observer's calm-air weather

The calm hypothesis path previously looked up the candidate observer's medium but divided
distance by the sound speed sampled beneath the aircraft. Exact trace scoring already used
the observer's medium. With spatially varying weather, that discrepancy could reject a
physically supported flight before the two-event join.

The new physical regression uses two perpendicular tracks about 30 km and 27 km from an
observer at the published reference location, with a 330 m/s observer path average and
343 m/s columns beneath the aircraft. Their implied clocks differ by about 3.45 s and 3.10 s under
the former calculation, beyond the existing one-second event tolerance. The test retains
ordinary speed/range gates, first checks uniform-weather hypotheses, then requires both
spatial-weather flight clouds and the paired search result at relative and Unix-epoch clocks.

An independent numerical reproduction of the geodesy and coarse clock calculation confirms
that the former calculation rejects the sampled in-region points, while the observer-medium
calculation restores eligible candidates through the unchanged clock gate. This is arithmetic
evidence, not native Rust execution. The new native regression remains unrun at this snapshot
after the execution host repeatedly interrupted dependency compilation.
Workspace checks, release selftest and reference/field replays remain incomplete; no field
accuracy or runtime improvement is established by these synthetic expectations.

### Recover brief ordinary-speed passes through physical measurement

A close pass at an ordinary aircraft speed can have a steep transition and fade before the
full template ends. The half-second recovery survey now has a final compact bank at the
primary speeds, up to 175 m/s, after the existing fast recovery stages have been measured.
It runs only while the recording lacks two independent aircraft. It uses ten-second halves,
complete observed support, the existing strong line, accepted-ridge ownership and the
remaining proposal/detection budgets. Its measurements retain the expanded-detection
provenance used by the confidence gates.

The actual-core regression synthesizes a 450 Hz source moving at 88 m/s, 250 m from the
observer, with received CPA 60.13 s in a two-minute recording. All earlier measured stages
find zero independent aircraft; the final bank supplies one within the unchanged frequency,
speed, distance and CPA tolerances. In a mixed recording with a supported 118 Hz / 90 m/s /
900 m pass, those earlier stages retain exactly one aircraft and the final bank supplies the
second. Earlier detections and measurements remain unchanged.

All **7 focused detector/recovery tests pass** on pinned `nightly-2026-08-31` with the official
Cranelift backend and unoptimized profiles. They include both physical recoveries, repeated
accepted-ridge ownership, noise/hum, steady-tone, missing-transition and reversed-pass
controls, exhausted shared limits, and existing fast-stage/harmonic/ownership compatibility.
No detection, measurement or confidence threshold was lowered.

The root pipeline has an added integration/provenance regression, but it has not run at this
snapshot. Whole-workspace formatting reports existing differences; workspace Clippy/tests,
release selftest and reference/field replays remain incomplete. An adjacent search run
passed 53 tests and ignored 3 timing benchmarks before being interrupted to prioritize this
change; it is not a completed suite. These synthetic PCM/measurement results establish
recovered events, not field localization accuracy or a runtime improvement.

### Recover distant corrected-height portions beside a valid GNSS segment

A surviving preferred GNSS segment previously disabled corrected-height recovery for the
entire flight leg. The builder now preserves that segment while admitting independently
supported, separated and physically reachable corrected-height portions before or after it.
Near or overlapping observations cannot modify the preferred geometry.

Two new regressions exercise an 18-minute physical 100 m/s trajectory with a valid 40 s GNSS
segment. They require both distant corrected-height portions to survive, check their positions
and Doppler motion against the known trajectory, and compare every preferred-model field and
floating-point bit with the original result. Controls cover raw altitude, two-point fragments,
nearby support and internally coherent portions displaced 500 km away.

The before-fix native regression returned one model instead of the expected three; its
restriction controls already passed. At that earlier recovery snapshot, both new regressions
passed. The complete track module passed **54 tests, with 1 ignored timing benchmark and no failures**, using the
actual `fdop-core` test crate, pinned `nightly-2026-08-31`, the official Cranelift backend and
unoptimized build profiles. Preferred-model preservation and every existing GNSS/track gate
test pass with them.

Workspace checks, release selftest and reference/field replays have not completed at this
validation snapshot. These are synthetic track and Doppler results; no field-accuracy or
runtime improvement is claimed here.

### Wind changes fitted speed and distance by different amounts

The search now uses the exact homogeneous-wavefront geometry when comparing a physical
aircraft with the speed and distance fitted in still air. For an independent synthetic example
with sound speed 320 m/s, aircraft ground speed 180 m/s, headwind 80 m/s and closest distance
3000 m, the equivalent fit at 343 m/s has speed 242.117647 m/s and distance 3321.083220 m.
The former shared factor places the ordinary speed gate's lower bound at 182.0065 m/s,
excluding the true aircraft. Separate conversions retain the original measured intervals.

Three new track regressions check independent moving-wavefront observations, coordinate
rotations and reference shifts, conservative CPA-direction bounds, calm controls and invalid
inputs. Independent numerical reproduction passed 450 waveform observations (maximum
frequency discrepancy 4.843e-7 Hz) and 4332 direction-bound cases. These are arithmetic checks,
separate from the native Rust validation below.

A search regression supplies propagated traces to the actual constant-velocity fitter and
measured-event adapter, then exercises the pair search, confirmation and final reevaluation
at relative and Unix-epoch clocks. It retains ordinary uncertainty intervals and includes
wrong-speed, wrong-distance and wrong-clock controls. Two earlier synthetic fixtures now
use physically fitted geometry instead of the old approximation; their original recovery
assertions and tolerances remain in place.

Native validation resumed successfully after the execution host recovered. With the pinned
`nightly-2026-08-31` LLVM toolchain, all six focused regressions pass, and the complete track
and search modules pass **145 tests, with 4 ignored and no failures**. The actual-fitter
regression recovers both intended aircraft at relative and Unix-epoch clocks, with observer
errors **0.182087 m and 0.182078 m**, zero clock error to six decimal places, and no search
truncation. Wrong-speed, wrong-distance and wrong-clock controls pass too.

That regression's first received sample needs an emission before its original synthetic track
boundary. Extending the generated source track from -100 s to -300 s supplies that observation;
the 90 s half-window, gates and recovery assertions are unchanged. Native validation also
corrected a GNSS-gap fixture that had accidentally relabelled missing corrected reports as
dense GNSS support. It now checks its preferred-only and corrected-only prerequisites before
testing recovery, under the unchanged production rules.

The broader core run encountered the already documented
`curvematch::tests::grazing_passes_are_heard_across_exact_clock_seeds` failure and was interrupted;
it is not a passing full-suite result. At this validation snapshot, workspace Clippy/tests,
release selftest and reference/field replays had not completed. These synthetic trace cases
cover fitting through final search reevaluation; they do not establish real-recording accuracy
or an end-to-end runtime improvement.

### Recover the physical pass when a trace jumps to another ridge

The new `fit::tests::robust_multistart_recovers_a_pass_after_a_terminal_ridge_jump` regression
uses 121 synthetic frequency observations of a 200 Hz source moving at 50 m/s, 3 km from
the observer, with deterministic 0.08 Hz scatter. Its last six observations jump down by
120 Hz. The expected result retains the original pass and rejects those six observations.
A second regression covers clean joint, approach-only and recede-only fits. Existing profile
and uncertainty tests are unchanged.

An independent SciPy reproduction of the solve/trim/refit sequence found the previous
selection returning a false 199.8 m/s pass at 255 m, while robust-objective selection
returned 49.997 m/s at 2999.6 m and retained the 115 uncontaminated observations. These
are numerical reproduction results, not execution of the Rust fitter or a recording replay.
The pinned native build lost its execution host during dependency compilation; the new
Rust regressions, full workspace checks, release selftest and field/reference replays
remain unverified. No real-recording accuracy improvement is claimed.

### Aircraft hidden inside coarse harmonic families

The sibling scan also includes complete primary ridges refused by the aircraft or fit checks.
New regressions synthesize a slow tonal source beside an aircraft and require the aircraft to
remain eligible only when their measured motion differs. A true-harmonic control, including
misleading fitted metadata, must remain refused; missing or one-sided overlap cannot establish
independence. These new regressions have not run: both native compiler backends were killed in
pinned `fsci-stats` before the core test binary was built, then the execution host disconnected.
Their expected recovery is not a measured native or real-recording result.

The survey's coarse harmonic grouping can put two independent aircraft in one family.
When measurement leaves fewer than two independent passes, the shared `detect`/`locate`
path now measures that family's unused detected siblings before scanning for new fast
passes. It retains the original measurements and stops when two aircraft are available.
Extra attempts use the existing quality gates, detection budget and expanded-measurement
provenance; no detection or confidence threshold is lowered.

`observed_siblings_recover_aircraft_hidden_by_coarse_harmonic_grouping` synthesizes
200 and 400 Hz passes at 88 and 100 m/s, both 1,492.442 m away at closest approach.
At source amplitudes 0.075 and 0.05 against the same seeded noise, the ordinary family
path supplies one aircraft; independent sibling measurement supplies two. With the
recording start supplied, the actual search and refinement recover the synthetic observer
within 0.2951 m and 0.3064 m, respectively, with both intended core flights and no
search truncation. These are synthetic results, not field-accuracy measurements.

True harmonics must still count once. Known family members are compared using their
observed ridges even if fitted closest-approach times or frequencies differ. An alternate
seed retains the family links of measurements it duplicates, so changing the strongest
representative cannot create an extra aircraft. Those links permit an observed comparison;
distinct measured motion still remains independent. Controls cover uneven sampling,
partial coverage, displaced fit metadata, alternate seeds and multiple linked families.

On the recovery build before merging the concurrent wind/weather commits, all eight
focused core measurement and family-selection tests passed. Another 45 physics, track
and two-flight search tests passed in the actual core test binary; one existing timing
benchmark was ignored. The exact shared pipeline source, linked to the real core in a
temporary native runner, passed the quiet/loud recovery test. Substituting only the
pre-change `measure_recording` from `1bdb123` made that same test fail with one aircraft
instead of two. The original harmonic pipeline control retained one independent aircraft
and its original measurement, then failed an obsolete whole-record-vector equality:
the feature deliberately retains inspected sibling records. Its replacement checks exact
primary/spectrum preservation, known siblings and provenance, but has not been rerun.

After incorporating `e5cca91`, the combined core test harness compiled successfully.
The normal library rebuild was killed, and the execution host disconnected before the
nine combined family/wind test results or the null-audio result could be read. The earlier
unchanged-source native selftest passed at 1.674 m position error, 75 m radius and 0.020 s
clock error; the final combined selftest remains unrun. Full root compilation was killed
in locked `asupersync 0.5.0`. Workspace Clippy/tests, release CLI selftest and reference/field
replays remain incomplete; the native runners are not a full application-build pass.
The subsequent track/ingest commits through `d1e4014` are preserved, but the final
combined tree has not been run.
Changed Rust ranges passed formatting and whitespace checks before publication; the
workspace-wide formatter still reported existing unrelated differences.

### Fast tracks with missing groundspeed reports

`missing_speed_reports_do_not_erase_a_supported_fast_flyover` covers 215, 245 and 270 m/s
position-only tracks sampled every 30, 10 and 45 seconds, respectively, at two headings
and at zero and Unix epochs. All twelve cases retain their genuine positions, reproduce
position and velocity within 0.001 m and 0.001 m/s, and match received Doppler within
0.001 Hz for a 100 Hz tone. Disabling only the new recovery makes the first case produce
no model. `position_only_fast_recovery_requires_coherent_subsonic_support` covers isolated
corrupt reports, persistent impossible jumps, inconsistent directions, finite speed
reports and preservation of an already-supported competing chain.

All 43 active tests in the actual `physics.rs` and `track.rs` modules passed through a
temporary native runner linked to the real `fdop-types`; one existing timing benchmark
was ignored. This used the configured nightly and Cranelift with optimization disabled.
Whole-core builds using LLVM and Cranelift were killed in the `fsci-linalg` dependency
before project tests. This module validation is not a workspace or release-selftest pass,
and reference/field recordings have not been replayed for this change.

### Failed recovery seeds leave shorter physical curves eligible

`short_recovery_after_refused_legacy_measurement_finds_physical_pass` uses fixed 180-second
synthetic PCM with a 350 Hz pass at 215 m/s and 900 m, heard closest at 80.13 seconds,
at amplitude `0.32 * 10^(-3/20)`, with seeded noise and a steady 250 Hz interferer.
Ordinary measurement supplies no aircraft. The former combined recovery returns a
24-second-half seed whose measurement is one-sided, traverses none of the central drop
and fails the speed gate. Its predicted ridge used to mask the later short bank.

The staged recovery measures that earlier seed before forming the short bank's owners,
retains its detection and proposal costs, and supplies a ten-second-half seed for ordinary
physical measurement. The matching pipeline regression,
`short_window_recovery_releases_refused_legacy_evidence`, requires the refused candidate
to remain counted and reported, the successful short candidate to retain expanded-measurement
provenance, and exactly one independent aircraft. Accepted observed ridges still own their
sound; original proposal, detection and event limits and all measurement gates remain.

The native core regression passes with 350.00314 Hz, 214.99825 m/s, 900.00779 m and
80.12993 seconds, at 0.03317 Hz fit RMSE. Its accepted-ridge control yields no duplicate
candidate, and the budget/coverage checks pass. The exact `measure_recording` function,
its real helper items and the new pipeline test also pass in a temporary native
test binary linked to the same core. Replacing only that function with its pre-change
body fails the same assertion with zero independent aircraft. This tests the actual
measurement orchestration; it is not a full root-crate build or release CLI run.

Four existing pipeline controls also pass in that same native binary: noise, steady tones
and reversed audio produce no aircraft; accepted harmonic families and partial ridges
retain their measurements without duplication; all four missing-second-aircraft cases
pass. Their three search/refinement subcases, with the recording start supplied, recover
the synthetic observer within 1.77001 m, 0.23455 m and 0.05090 m, with both correct core
flights and no truncation. The fixed tests retain their original assertions.

The unchanged `src/selftest.rs` module also passes again against this core in a native
runner: its original 1300-second audio, ffmpeg decode and +/-6-hour clock search recover
the synthetic observer within 1.674 m, with a 75 m radius, 0.020 s clock error and both
intended flights. That selftest uses its own measurement path rather than the recovery
orchestration tested above.

Core all-targets clippy and changed-file formatting pass. The full native workspace build
was again killed with `SIGKILL` in pinned `asupersync` before root compilation, and the
workspace formatting check still finds unrelated pre-existing differences. These are
synthetic results, not evidence of field accuracy.

### Brief interior fast passes can reach physical measurement

`short_interior_fast_recovery_finds_physical_passes` compares the complete earlier recovery
path with the new short interior bank on the same 180-second synthetic PCM. A physical
83 Hz pass at 245 m/s and 700 m, heard closest at 79.37 seconds, produces only refused
ordinary measurements, and the earlier edge/refused-seed recovery produces no usable aircraft.
The ten-second interior template supplies a seed that ordinary family measurement fits at
83.0066 Hz, 244.9895 m/s, 699.9509 m and 79.3696 seconds, with 300 traced points and 91.5%
of the central frequency drop traversed. This is a native synthetic recovery, not a real
recording or a claim of broader field accuracy.

`short_interior_fast_recovery_supplies_a_second_independent_aircraft` adds a separate 450 Hz,
90 m/s pass at amplitude 0.04. Ordinary measurement supplies one independent aircraft, and
the complete earlier recovery path supplies no second one. The new bank supplies the missing
fast pass. With the recording start supplied, actual pair search and refinement recover the
synthetic observer within 0.051 m, with both correct flights as core matches and no funnel cut.
The harmonic PCM control still yields exactly one aircraft. Existing observed-owner,
central-drop-removed, reversed-audio, noise-plus-hum and exhausted-limit controls also pass.

The pipeline retains the existing detection and measurement budgets, records recovered events
as measured past the old line, and requires the same quality and confidence gates. Its matching
two-aircraft bookkeeping regression now passes through the exact-source native orchestration
described above. Full root-crate checks remain blocked: compilation stopped with `SIGKILL`
in pinned `asupersync`. Core all-targets clippy,
the focused native regressions, and formatting of the changed Rust files pass. The workspace
formatting check still reports pre-existing differences in other files.

The unchanged `src/selftest.rs` module separately passed its original 1300-second WAV, ffmpeg
decode, ordinary detection/measurement, wide region and +/-6-hour clock search: 1.674 m error,
75 m radius and 0.020 s clock error, with both intended flights. A temporary runner linked the
actual module against the pinned nightly's unoptimized Cranelift build; this was not the release
CLI or the recovery orchestration. Its snapshot precedes the concurrent `5fb4a17` jet-policy
filter. Subsequent combined-source checks pass the jet-policy regression, all three CPA-time
regressions, the unchanged narrow-clock fingerprints and recovery-limit tests. Full workspace
tests, the release CLI selftest and real-recording replays have not completed.

### Opt-in jet catalogues and complete search wiring

The new regressions exercise compressed jet traces, cross-feed type reconciliation,
certified cache coverage, and adjoining-day geometry whose aircraft type arrives from
another day. An ordinary cache, a renamed old cache, a false marker and a string marker
must all fail an expanded offline request. Certified expanded main-only caches retain
the existing missing-MLAT warning.

The search regression requires synthetic jet-labelled tracks to yield no hypotheses
under the default policy, then recover the known observer within 60 m and its clock
within 1 s when enabled. It also puts an excluded jet before eligible propeller tracks
to verify that filtering preserves original track indices. Pipeline regressions carry
the flag through actual offline cache loading, synthetic audio decoding and measurement,
trace localization, saved result metadata, all four trace decoys, and all 48 curve-match
decoy windows. These use synthesized harmonic tones, not a jet-specific noise model.

**Validation is incomplete.** On the pinned nightly, the two-job LLVM build was killed
with SIGKILL in `fsci-special` and `fsci-stats`; a single-job retry was also killed in
`fsci-special`, before any project test ran. The execution environment then disconnected.
Source review and recovered GitHub content checks completed, and the workspace formatting
baseline already failed on existing files. Those were the validation limits at `5fb4a17`.
The subsequent core jet-policy regression and core all-targets clippy passed as recorded
above; the archive/pipeline regressions, full workspace and release CLI checks, and
reference/field replays remain incomplete. No real-recording accuracy improvement is claimed.

### Broad CPA-time profiles remain eligible for confirmation

`uncertain_cpa_times_keep_physical_confirmers` checks the search-event uncertainty contract with
an unchanged physical trace and recording clock. A third aircraft whose nominal CPA estimate
is early or late must reach exact scoring, remain a core confirmer after actual search/refinement,
and retain the existing wrong-trace, wrong-clock and same-pass exclusions. It runs at zero and
Unix epochs. This is a direct search-input regression, not a claim that measurement produced
the deliberately displaced estimates.

`uncertain_cpa_window_covers_both_observed_sides` separately uses a 560-second physical trace
with both displaced estimates inside its observed support. Its stored flight already survives
the catalogue query; the old local closest-approach window alone excludes the true pass.
`uncertain_cpa_time_boundary_keeps_close_pass_interior` checks a nearby aircraft just inside
the exact time gate, where the scan needs a small margin to recognize an interior approach;
moving it outside the time gate still refuses it. The change retains the existing propagation
approximation and does not establish completeness for arbitrary wind delays. All three
regressions pass. The first two fail against the old windows, and the close-range case fails
without the extra scan support;
the three-flight search recovers the synthetic observer within 0.56 m and its clock within
0.005 s. Five neighboring narrow-window, wind and repeated-pass controls also pass, along
with core all-targets clippy. Native runs use the pinned nightly's Cranelift backend; full
workspace checks, release selftest and real-recording replays have not completed.

### Resume raw ADS-B recovery after the geoid correction changes

Raw-cache regressions cover conversion in both directions, exact reuse at the original
reference, preservation of missing-altitude bits and all unrelated report fields, and
rejection of invalid references or incompatible release/filter policies. An offline
fetch regression rebuilds main plus MLAT feeds from existing checkpoints after a geoid
change and compares the result with fresh ingestion at the new reference. It also checks
that the original checkpoint bytes stay unchanged, preventing cumulative corrections
on later retries. The comparison uses exactly representable reference shifts; arbitrary
shifts retain the raw format's existing f32 altitude precision.

These Rust regressions were authored during an execution-host outage and have not run.
Source review and independent height-reference arithmetic checks completed; workspace
checks, live archive recovery and real-recording validation remain unverified.

### Rebuild interrupted day catalogues offline

Seven focused regressions call the real offline `fetch_window` entry point with cached
synthetic raw feeds and release metadata. Reconstructed results must equal a fresh joint
build, including the main feed's barometric corrections and an initially unknown type
resolved from MLAT. The cases cover prod and staging, ordinary and jet-inclusive policy,
repeat processed-cache hits, existing partial-cache priority, absent/disabled MLAT,
corrupt-prod staging fallback, MLAT-only refusal, mismatched metadata and identities,
and fatal final-publication failures even when missing days are otherwise permitted.

The recent-day regression also calls `published_until`, as both CLI entry points do,
before reconstruction. Complete main checkpoints with same-day metadata reach the offline
fetch for an ended day; metadata alone, MLAT-only data, unfinished temporary files and
wrong-day listings do not. An unfinished day stays pending even with a raw main checkpoint.

Pinned-nightly formatting of all changed Rust files and `git diff --check` pass.
Independent bounded source review found no blocker. A one-job, unoptimized
`cargo clippy -p fdop-data --all-targets --locked -- -D warnings` attempt exited 255
while compiling `synstructure 0.13.2`, before checking `fdop-data`; its log contains
no Rust diagnostic explaining that exit. These new data regressions have not executed.
Full workspace checks, release selftest, live-download timings and field replays remain
unverified for this change.

### Resume incomplete archive days from completed raw feeds

Six new regressions cover the raw checkpoint format and its use by the archive worker.
The retry test uses real synthetic tar ingestion, the shared cache-aware worker path,
the existing day collector, atomic day publication and the normal offline fetch entry point.
Across prod/staging, either failed feed and both jet policies, it requires the completed feed
to be opened once and the failed feed twice. Rebuilt flight data and statistics must equal
a fresh joint ingest exactly, including type resolution and barometric altitude corrections
supplied by the other feed. Truncating an archive must leave no checkpoint for that feed.

The module tests cover exact point/boundary float bits, empty successful feeds, every
release/filter/context identity field, renamed jet-policy files, old versions, CRC damage,
truncation, trailing garbage and replacement while an earlier reader remains open.
A worker regression covers corrupt-cache refetch and repair, then a raw-checkpoint write
failure that still permits the successful feed to become a readable day store.

**Native validation is pending.** At `16f56eb`, source review and GitHub checkpoint
verification had completed, but host loss prevented data checks from starting. Subsequent
pinned formatting passed; the data-crate Clippy attempt described above stopped in dependency
compilation before checking the crate. These codec and retry regressions remain unexecuted.
No live-download timing, full-workspace pass, selftest or field-accuracy improvement is claimed.

### Completed main feeds survive a failed MLAT download

The archive regressions now cover both prod and staging, either completion order, actual atomic
cache publication, default online and offline reuse with warnings, rejection of MLAT-only
remnants, and partial caches failing full-feedset lookups. A source-injected fetch regression
uses real tar archives and a truncated MLAT archive through the production ingest, checkpoint,
build, merge and filter path. It requires the original main tracks and detailed failure notes,
then a complete online MLAT upgrade that reuses the main checkpoint. Both jet policies are
covered. Another missing main day and final catalogue publication errors retain their
existing failure policy; optional-feed recovery cannot excuse them.

Source review and changed-hunk formatting checks pass. The pinned native data test attempt
was killed while compiling unchanged `asupersync 0.6.2`, before this crate or its tests ran.
These new regressions remain unexecuted; no live-outage or field-accuracy result is claimed.

### Archive coverage for wide distance gates

`archive_catalogue_keeps_wide_distance_gates_and_track_support` exercises offline day-cache
loading and real track interpolation for flights within 31.25 km and 43.75 km fitted gates
that the old 30 km footprint excludes. It also checks a distant negative control and
unchanged smaller footprints. The regression is authored but has not run: the execution
host is unavailable. Native formatting, compilation, selftest and reference replays remain
unverified for this change.

### Partial weather grids: recovery implemented, native validation pending

`partial_model_grids_recover_complete_columns_without_changing_full_grids` checks
complete-grid equality against the original interpolation, independently calculated partial-grid
wind/slowness weights, missing required endpoints, one-cell recovery, total failure and warning
propagation through preferred, provisional and combined sources. A second test uses an actual
loopback HTTP server to check partial-cache repair, preservation after an unusable replacement
or failure cooldown, and caching for offline reuse. These tests are authored but have not run.

The exact pinned native data build was terminated by SIGKILL in `asupersync 0.6.2`
before compiling `fdop-data`. A subsequent metadata-only Clippy attempt failed on shared
disk exhaustion before project code, then the executor disconnected. Changed-range formatting,
whitespace checks and source review completed. No native weather, real-service, location-accuracy
or full-workspace pass is claimed.

### An interior fast pass supplies the second aircraft needed for a location

`interior_fast_recovery_supplies_a_second_independent_aircraft` synthesizes 180 seconds
of PCM containing a 450 Hz, 90 m/s flyover and a separate 118 Hz, 215 m/s flyover. Ordinary
measurement accepts only the slower aircraft. The shorter targeted retry recovers the
fast pass while honoring the accepted aircraft's observed ridge. Actual flight association,
search and refinement then recover both core flights, with **0.234547 m** position error,
zero clock error, a 75 m reported radius and no truncation. The recovered fast fit is
118.000989 Hz, 214.994167 m/s and 899.983993 m against 118 Hz, 215 m/s and 900 m.

This native core regression and a separate ten-row physical-PCM ladder pass on the pinned
nightly. The ladder restores one previously refused 215 m/s row and checks every new accepted
fit and the one-aircraft-per-source limit. Its five 245 m/s rows remain unrecovered. These
are synthetic capability checks, not real-recording accuracy or confidence calibration.

The separate owner/null/budget control was interrupted after six minutes without an assertion
failure; it is not a pass. A narrower version keeps the physically refused seeds fixed while
removing or reversing their sound, preserving the original refusal and ownership assertions.
That version and the extended root-pipeline integration test remain unrun after executor loss.
The standalone and release selftests, full workspace checks, and reference/field replays
were not completed in this continuation. Production detector code did not change after
the two positive regressions passed. Separated retry windows can repeat surrounding FFT
work, and no end-to-end runtime improvement is claimed.

### Wind-scaled ranges and early source times: native search recovery

**Archived fixture results.** The native results below used the former approximate gate
metadata. The current fixtures use equivalent fitted geometry: the reach case uses a
410 m/s synthetic sound speed and 80 m/s east wind, while the omitted-time-window case
uses 90 m/s crosswind. Their recovery assertions are unchanged; those updated fixtures
have not run natively after the execution-host outage.

`wind_scaled_distances_reach_the_pair_join_and_confirmers` places a 230 m/s flight
12 km laterally from the observer in a synthetic 120 m/s east wind. Its then-used approximate
gates pass, but both preceding raw-distance shortcuts exclude it. The preceding code fails
the first hypothesis assertion. The repair recovers both intended core flights at zero and
Unix epochs within 0.163 m and 0.2 s, with no truncation. Direct confirmation also passes;
wrong distance, wrong clock and an already-used pass remain refused. An undeclared provider
gives the same confirmer score. Both complete still-air result fingerprints are unchanged.

The new regression, the still-air controls and seven adjacent wind, terrain, track-bound and
confirmation regressions pass on the pinned nightly. The edited search file passes rustfmt
and whitespace checks. These synthetic tests do not establish real-recording accuracy or
the runtime cost of admitting more weather-dependent CPA evaluations.

The source-time recovery regression constructs two physical flight traces, including a
20 km lateral pass in 75 m/s wind whose valid closest approach lies before the previous
still-air crop. It requires the existing search/refinement helpers to recover both core
flights with chi below 1, position error below 75 m and clock error below 0.2 s, at both
zero and Unix epochs. It repeats the search with an undeclared custom atmosphere and
checks that a zero hypothesis-storage budget retains the exact count while storing no cloud.
A separate 12-flight control compares every retained calm hypothesis bit for bit, counts
additional atmosphere evaluations, and checks that differing fitting sound speeds disable
the still-air shortcut. A types regression checks the exact uniform-medium declaration.

The source-time assertions now pass natively: the four declared/undeclared-medium runs
recover within 3.918 m and 0.042 s. The twelve-flight cloud comparison and all 30 shared-type
tests pass too. Earlier dependency builds and one subsequent core rebuild received SIGKILL;
a sequential retry completed on the exact pinned toolchain. The radiosonde test, Clippy,
selftest and reference/field replays remain pending at this search commit.

### Hillside recovery survives other valid visits by the same track

`hillside_recovery_survives_other_ordinary_visits` extends two climbing/descending trajectories
with later level returns at incompatible recording clocks. The earlier hillside passes still
explain the same observed curves, but the preceding whole-track guard keeps only the returns:
there are no joined seeds and no location. Retrying rejected geometry per source sample retains
both visits and recovers the synthetic observer within 0.547703 m, with a -0.005003 s clock error
and no truncation. A separate wider-region control keeps the valid hillside point when an
ordinary point lies farther across the same sampling slice.

All three hillside regressions and six neighboring budget/region controls pass natively on the
pinned nightly. Two existing scenes now correctly retain two hypotheses instead of one: the
points lie within 50 m and remain separate samples. Their stored clocks now also have to agree
with the actual CPAs to the stored offsets' `f32` precision. The tests require the explicit
counts, exact zero-slack physical validity of every point, the original location and clock bounds, and
the existing wrong-clock, gap, clearance, speed and range refusals. Zero, one and exactly enough
storage budgets report the same total count. This is synthetic search validation; additional
exact evaluations may increase search cost, and no reference or field replay is claimed.

The unchanged production `src/selftest.rs`, compiled against the combined rebuilt core and
type libraries, also passes its real FFmpeg decode → detect → measure → search → refine chain:
1.673779 m error, 75 m radius, +0.019586 s clock error, four measured events and both intended
flights. This validates the engine integration; the full release CLI build is not established
by that standalone entry point.

### A terrain distance rejection no longer hides an otherwise valid pair

The following records the earlier empty-cloud-only retry. The mixed-cloud repair above adds
valid hypotheses in two of its positive scenes; the cloud-preservation and timing comparisons
below describe that earlier version.

`hillside_cpa_survives_an_approximate_distance_rejection` uses two crossing flights about 6 km
above the observer, climbing and descending at 15 m/s, with the normal three-second timing
tolerance and 25% multiplicative distance floor. The actual range lies near the gate's upper
edge. On a 40% planar hillside the preceding source rejects both approximate ranges and never
reaches the valid exact CPAs; both event clouds are empty and there is no location. The bounded
second geometry pass recovers one matching hypothesis per event and, for the 6,650 m lateral
case, locates within 0.351176 m at exactly the known recording clock.

The new native regression passes twelve full-search scenes across three grid phases and four
terrain slopes, including wrong-clock, gap, clearance, speed, range and zero-cap accounting controls.
Fourteen neighboring regressions and test-root Clippy with warnings denied also pass. A separate
comparison with the immutable preceding source preserves every ordered hypothesis field bit
for all 33 originally positive scene pairs; exactly three previously empty slope cases recover.
Flat, +20% and -40% full-search locations and clocks retain their previous values.

Three alternating native timing trials measured each two-event/two-track workload 100 times.
Accepted 20 km scenes measured 0.655 ms versus 0.657 ms before on flat terrain, and 2.171 ms
versus 2.080 ms before on a slope. The newly recovered 50 m slope case takes 0.572 ms versus
0.309 ms before. Deliberately incompatible short-range flights in a 20 km sloping box still
produce no hypotheses but take 1.318 ms versus 0.168 ms before: exact retries cost about 1.15 ms
there. These are component measurements, not whole-search performance claims. Recovery remains
bounded and retains every physical gate; it does not guarantee complete hillside coverage.
The combined production engine selftest retains its prior result. Reference, wrong-date and
field recordings have not been replayed.

### Wind-supported curves reach exact scoring

`wind_bank_stamps_recover_two_supported_pcm_passes` uses a fixed 900-second physical PCM recording,
two orthogonal 190 m/s flights, and wind components of 35 m/s east and north. It keeps the full
221-template production bank and a 400 m-wide region containing 25 active observer cells. The
unchanged exact scorer already hears both aircraft at the true observer, but the preceding coarse
matcher selects shapes with no recording-clock votes anywhere in that region. Replaying the actual
old module confirms zero coarse candidates, zero exact starts and no mode.

Mapping the wind-distorted frequency curve into the existing bank now produces one mode at the
correct synthetic observer cell with both intended aircraft, exactly the known recording clock,
and evidence 8.606058 nats. The separate wrong-clock and pure-noise controls return no modes.
The fixture deliberately omits decoys to isolate foreground reachability and asserts that it
cannot stand as a confident answer without them; this is not a new confidence-calibration result.

At the wind-mapping snapshot, five further native regressions compared the mapping with actual
retarded propagation, rejected invalid/relative-supersonic media, preserved the former calm stamps
bit for bit, and checked prior-clock independence and observer-specific atmosphere coordinates/heights.
All six passed, as did component Clippy with warnings denied. The later calm observer-path correction
above changes that compatibility expectation and has not completed its native regressions. The combined actual production engine selftest retains its prior
four-event, two-flight result through real FFmpeg. These checks use synthetic recordings; reference,
wrong-date and field recordings have not been replayed. The mapping is exact for the frequency
shape under its local model, not for the bank's amplitude weighting or curved/changing-medium paths.

### Calibrating the frequency of recovered fast passes

Accepted fitted continuations now receive the same local raw-vertex calibration as ordinary
accepted aircraft. `continued_aircraft_use_raw_frequencies_from_their_own_spectrum` synthesizes
phase using an independent numerical emission-time solve, then runs detection, refinement and
measurement on an early 30-second pass and a late 180-second pass. The early pass renews its
spectrum; the late pass continues on its original spectrum. Both must retain the original
aircraft gates and continuous approach/recede observations.

| Synthetic pass | Tone truth / measured | Speed truth / measured | Distance truth / measured | CPA truth / measured |
|---|---|---|---|---|
| Early, 30 s recording | 118 / 117.994546 Hz | 215 / 215.024854 m/s | 900 / 900.708249 m | 10.13 / 10.130923 s |
| Late, 180 s recording | 83 / 82.998994 Hz | 245 / 245.000374 m/s | 700 / 700.376658 m | 169.37 / 169.370471 s |

With only the continuation calibration disabled, the unchanged test fails on the early pass's
117.855916 Hz tone, outside its 0.05 Hz requirement. The corrected path passes on pinned-nightly
x86-64 Linux. These are synthetic parameter-recovery results, not new field-accuracy evidence.

### Following a detected fast pass through its missing central drop

The fixed 180-second tail recording now reaches an accepted measurement from its actual detected
seed. Previously three guided rounds followed only 11% of the central drop and correctly refused
the event. `fitted_continuation_recovers_a_long_tail_with_a_missing_central_drop` continues that
same fit and narrowed band for three further rounds, without redoing the first three. It observes
91.56% of the drop and retains a continuous ridge through the CPA with at least eight seconds on
each side. All original physical and quality gates remain required.

The following measurements were recorded before the raw-vertex continuation calibration above.

| Quantity | Synthetic truth | Recovered at that change |
|---|---:|---:|
| Emitted tone | 83 Hz | 83.084086 Hz |
| Speed | 245 m/s | 244.897978 m/s |
| Closest distance | 700 m | 698.011988 m |
| Received CPA | 169.37 s | 169.360513 s |

The exact previous core fails the updated tail regression with zero independent aircraft; the
changed core recovers one. Missing central audio, a missing approach and steady asymptotes retain
their original refused results. Existing accepted measurements, including the known inaccurate
short-pass fits, retain identical events and spectra. Short-edge recovery, crop boundaries,
noise/steady/reversed refusals and the faint-drop sensitivity refusal also pass. Core test Clippy
passes with warnings denied. The combined production engine selftest also retains both intended
flights, four events, 1.673779 m error, a 75 m radius and +0.019586 s clock error through real FFmpeg.
These are native synthetic recording/measurement checks; no new
field-accuracy or confidence-calibration result is claimed.

### The recording audit shares the location search's recovered events

The native `detect_uses_locates_recovered_aircraft_and_event_ids` regression exercises the exact
production `detect` path with real FFmpeg/FFprobe and fixed synthetic float WAV files. The original
command misses the accepted aircraft in the 30-second fast-pass case; the shared analysis and
updated command recover it within the existing tone, speed, distance and CPA tolerances. Saved
events must exactly match `locate`'s recording analysis, with consistent survey/event figures and
trace filenames. A noise-only control remains empty. The new command path passes; the original
arm fails the same assertion. Changed-component Clippy also passes with warnings denied.

This is native component validation against the complete production core and locked dependencies.
Full application execution remains blocked by compilation of the unchanged transitive
`asupersync 0.5.0` dependency. No new field-accuracy result is claimed. Like the other media tests,
this regression is opt-in because it requires FFmpeg and FFprobe.

### Recovering the second aircraft needed for a location (2026-11-09)

`short_window_recovery_supplies_a_missing_second_aircraft` combines a 450 Hz, 90 m/s, 900 m
pass with a separate 83 Hz, 245 m/s, 700 m pass in fixed 30-second PCM. At both tested strengths,
the previous recording routine accepts only the slower aircraft. Recovery now supplies two
independent aircraft while retaining the original detections, measurements and spectra exactly
(apart from the established final quality-based event numbering). The fast fit is 245.024776 m/s,
701.63047 m and 19.376120 s received CPA against the 19.37 s truth.

The stronger mixture also passes through actual flight association, search and refinement with
orthogonal synthetic tracks and a known recording start: both intended core matches, **2.315639 m**
position error, **+0.004065 s** clock error, a 75 m radius and no truncation. The exact preceding
recording routine fails the same test because it supplies only one independent aircraft.

Two single-pass controls whose ordinary fits have incorrect geometry remain one aircraft with
unchanged detections and serialized measurements. A genuine 150/300 Hz harmonic-family control
also remains one aircraft with identical events and spectra. The earlier empty-result recoveries
still pass; noise, steady tone and reversed audio remain empty. Recovery retains the original
physical gates, shared candidate/detection limits, 24-independent-event limit and expanded-search
provenance. These native checks execute the complete production recording routine against actual
core modules and locked dependencies. They establish synthetic recovery, not field accuracy.

The combined production engine selftest also passes through real FFmpeg decoding and the original
1300-second synthetic scene: four events, both `ACE391` and `A1DFEB`, 1.673779 m error, 75 m radius
and +0.019586 s clock error, unchanged from the preceding baseline. Full application/workspace
execution remains blocked by the unchanged `asupersync` dependency compilation; reference,
wrong-date and field recordings have not been replayed.

### Earlier fast edge recovery after empty recording measurement (2026-11-09)

Five native checks execute the complete production recording-measurement routine against the
fresh, complete core and locked numerical dependencies. Two fixed 30-second PCM recordings have
zero aircraft on the original routine and exactly one independent aircraft after the shorter
edge survey, with the original one-second image still used for refinement and measurement:

| Synthetic truth: 83 Hz, 245 m/s, 700 m | Recovered tone (Hz) | Speed (m/s) | Distance (m) | Received CPA (s) |
|---|---:|---:|---:|---:|
| CPA 19.37 s | 82.986035 | 245.024777 | 701.630478 | 19.376120 |
| CPA 19.75 s | 83.002345 | 244.998950 | 700.216656 | 19.750013 |

Noise, a steady tone and reversed audio remain at zero detections and zero aircraft in the full
routine. Two already accepted recordings retain byte-identical detections, events, provenance and
warnings against the immutable prior routine. That includes the known inaccurate single-source
fit which a naive supplemental scan had turned into two independent aircraft. The new guard leaves
that existing measurement unchanged; it does not repair its inaccurate geometry. Recovery warnings,
family links, event renumbering, expanded-search provenance and both output caps are checked.

Six focused native core checks also pass, covering recovery, candidate accounting, crop seams,
absolute tail times, and preservation of the existing fast stages and cap. At that stage, the
180-second control returned the local edge crop's coarse detections translated into recording
time but still failed physical measurement. The later central-drop continuation described above
now recovers it from that detected seed. The production engine
selftest retains both intended flights, four events, 1.673779 m error, a 75 m radius and +0.019586 s
clock error, identical to its prior baseline. Core library/test Clippy passes with warnings denied.

These are native audio-analysis component results, including the exact production function and its
repository tests, with no replacement algorithms. They do not establish a new two-flight location,
faint-pass recovery or field accuracy. Full application/workspace validation remains blocked in
unchanged `asupersync`; reference, wrong-date and field recordings were not replayed.

### Local raw vertices improve accepted-aircraft measurements (2026-11-08)

Both documented PCM accuracy failures now pass their unchanged tolerances. Discovery retains its
normalized-ridge fallback, while an optional fit of an already accepted aircraft uses only locally
supported raw vertices. It neither restores the removed raw-peak climb nor changes detection,
quality or aircraft-selection thresholds. Invalid or ineligible refinements retain the original
accepted measurement.

Absolute errors on the existing fixed synthetic fixtures, before → after:

| Fixture | Tone (Hz) | Speed (m/s) | Closest distance (m) | Received CPA time (s) |
|---|---:|---:|---:|---:|
| Harmonic recovery: 118 Hz, 120 m/s, 1500 m, 110 s | 1.321376 → 0.000648 | 2.007916 → 0.000042 | 73.789775 → 0.062019 | 0.538345 → 0.000289 |
| Fast pass: 83 Hz, 245 m/s, 3600 m, 85.61 s | 0.376272 → 0.002579 | 0.764535 → 0.004208 | 46.928168 → 0.536758 | 0.104248 → 0.001233 |

All 36 ordinary measurement cases and all eight trace cases pass in native component execution.
This includes accepted/refused short-pass controls, wrong-seed recovery, noise and reversal refusals,
retained-support gates, and exact eager/deferred trace and full-fit comparisons. The interrupted-fit
reference now explicitly fails the optional refinement and proves the original accepted trace/fit
survives; its existing interruption comparisons remain exact.

With the committed detector correction included, all four contrast-edge tests and the original
747 Hz false-addition regression pass, including real PCM measurement and negative controls.
The unchanged production engine selftest runs through real ffmpeg decoding, detection, measurement,
association, search and refinement: both `ACE391` and `A1DFEB`, four measured events, 1.673779 m
location error inside a 75 m radius, and 0.019586 s clock error.

Execution used all actual core modules and pinned FFT/optimizer dependencies. To fit this executor,
the F-distribution path was compiled from 46 verbatim upstream source items and the unchanged
`bratio.rs`/`types.rs` numerical modules, without substitute numerics. Separately, the complete core
test source passes type checking and native Clippy with `-D warnings` against the original complete
dependency metadata. New code introduces no formatting differences; existing formatting discrepancies
remain. These are component results: full Cargo workspace/CLI execution was blocked by filesystem
exhaustion and dependency compiler kills. Reference, wrong-date and field recordings were not replayed.

### Short contrast-edge curves need continuous physical support (2026-11-08)

The final contrast-edge stage now corroborates each sparse candidate on native survey frames.
One frequency offset inside the original half-row cell and one CPA offset inside the original
half-hop cell must explain both halves. Each half's mean residual evidence is scaled by the
square root of its original sparse sample count; the strong line remains 4.5. This prevents an
increased sampling rate from supplying extra score by itself. Frequency intervals are swept
exactly, with 17 bounded clock phases and O(N log N) work per phase. Candidate ranking, reported
scores, earlier-stage priority, ownership masks and shared caps retain their original rules.

Eight native detector component checks pass with the pinned compiler and actual production
FFT/spectrogram/detector code. The unchanged
`contrast_stage_keeps_every_detection_of_the_survey_image` fails before this repair at 35.5 s,
747.510 Hz and score 4.87718; that false short curve is now refused. The new regression at both
0.5 s and 1 s survey hops retains continuous and fractional-cell ridges while rejecting support
only at sparse sample times and alternating neighbouring peaks that no single curve can follow.

The four existing 30-second cropped PCM fixtures retain byte-identical coarse and refined
detection catalogues. Existing short-edge recovery, hidden-pass recovery, earlier-stage ordering,
negative controls and cap checks also pass. These component checks do not execute measurement
or search, and do not replace the full workspace/CLI checks or real reference/wrong-date replays.
Full core test-source type checking and native Clippy with `-D warnings` also pass against the
original complete dependency metadata. The separate early 215 m/s fast-edge miss remains unresolved.

### Full workspace suite at `c2c7578` (2026-11-08): seven red core tests and their causes

Every test target of the workspace at `c2c7578` was built with the pinned nightly on x86-64 Linux
(`cargo build --locked --workspace --tests`, through RCH), and each test executable was run from its
crate's directory. Doc tests were not run. `fdop-core`: 231 passed, 7 failed, 7 ignored. Every other
target passed: `fdop-data` 75, `fdop-types` 27, `fdop-geo` 26, `fdop-http` 16 and the application
library 32 (the binary target has no tests). On `8be452d` the same run had eight core failures;
`79414aa` fixed `coarse_stamps_feed_a_short_circuit_and_crossing_flight_into_the_match`. `fdop-core`
does not depend on `asupersync`, so `cargo test -p fdop-core --lib` needs no application build; it
took 145 s on four threads.

On `0dae249` (2026-11-09, `cargo test --release --workspace --no-fail-fast` through RCH on x86-64
Linux), four of the seven still fail and every other target passes. `fdop-core`: 266 passed, 4 failed,
8 ignored. The four are the first four rows below: `three_flights_locate_the_observer_and_beat_every_decoy`
now at a margin of 4.979, the refinement control, the grazing pass and the fast edge pass. With the
null-tail limit added (none of the four calls `trace_nats`) they fail with the same values on x86-64
Linux and on macOS arm64, the platform the benchmark binaries are built for: not platform effects.

The curve-match and measurement causes were measured: the earlier behaviour was put back behind a
test-only switch in a scratch tree outside this repository, and the unchanged test was run again.
The contrast row's cause follows from the failing detection, which only `c7c1206`'s stage can
produce. The grazing and fast-edge tests were added with their code unrun and fail on every commit
run here (`0abfbe9`, `a0795de`, `8be452d`, `c2c7578`).

| Red test | Fails on | Cause |
|---|---|---|
| `curvematch::three_flights_locate_the_observer_and_beat_every_decoy` | decoy margin 4.961 nats; needs more than 5 | `83e8796`, then `79414aa` (below) |
| `curvematch::refinement_climbs_from_a_start_beyond_one_move_per_scale` | its control: one move per scale now ends 106 m off with 11.242 nats, above the observer's 11.208 | `83e8796` |
| `curvematch::grazing_passes_are_heard_across_exact_clock_seeds` | the grazing pass has 6.29 nats; needs 6.9 | added by `7bc5b48`; never seen passing |
| `detect::fast_edge_passes_reach_measurement_at_both_recording_ends` | no pass found at 215 m/s, 10.13 s | added by `459079e`; never seen passing |
| `detect::contrast_stage_keeps_every_detection_of_the_survey_image` | an added detection with a 10 s half path | `c7c1206`; passed on `a0795de` (below) |
| `measure::harmonic_sibling_recovers_a_refused_primary_as_one_aircraft_event` | 119.32 Hz and 1,426 m, against 118 Hz and 1,500 m | `c0204f6` (below) |
| `measure::fast_passes_survive_detection_refinement_and_measurement` | the 245 m/s pass at 83.376 Hz; bound 83 ± 0.3 Hz | `c0204f6` (below) |

**The interpolated null (`83e8796`).** With the nearest-node null put back on `162e248`,
`three_flights_locate_the_observer_and_beat_every_decoy`,
`refinement_climbs_from_a_start_beyond_one_move_per_scale` and
`coarse_stamps_feed_a_short_circuit_and_crossing_flight_into_the_match` pass, and only
`alternative_clock_peaks_recover_the_three_flight_recording` fails: the 213 m case `83e8796` was
written for. The interpolated null changes with the observer's place, and that change can outweigh
the data. In the three-flight scene the best point of a 50 m grid is 206 m from the observer. Between
the two, flight AAA's raw score falls from 211.5 to 205.1, but its null's median and tail scale fall
from 14.26 and 22.26 to 13.22 and 20.28, so its nats rise from 9.55 to 10.15. A scratch variant on
`162e248` compared nearby places under one calibration and recalibrated at each accepted point. It
put the three-flight answer 78 m off, the circuit and crossing 141 m off and the clock-alias case 56 m
off. But the three-flight margin fell from 5.13 to 4.967: the best decoy kept its 6.278 nats while the
real window's best place lost the 0.16 nats the null's pull had given it. Its 600 m climb also ended
at 11.193 nats, under the observer's 11.208. `79414aa`, a different fix of the same effect, gives a
4.961 margin here. A place counts as right within 1 km (5 km on some sets) and the margin is one of
the grade gates, so a more exact place that lowers margins can cost asserted answers. The scratch
variant is not proposed.

**The contrast edge stage (`c7c1206`).** The 48 s scene with a 35 dB swell has one tone, a 300 Hz pass
at 22 s. The new stage adds an edge seed there at 35.5 s and 747.5 Hz, with score 4.88 against the
4.5 line: a false detection. The test requires every contrast-stage addition to come from the full
bank. Running the stage only on clips with no frame a full half path from both ends would not exclude
this scene: its frames span less than 48 s, two 24 s half paths.

**The removed climb (`c0204f6`).** With `82f26a9`'s climb put back on `c2c7578`, both measure tests
pass, and four tests added since by `8be452d` and `c2c7578` fail:
`fitted_continuation_preserves_accepted_short_events`,
`fitted_continuation_preserves_refused_late_fast_passes`,
`quality_support_uses_only_times_retained_by_the_actual_solver` and
`short_fast_passes_recover_the_same_detected_ridge_after_refusal`. On `162e248` the climb gives
118.0001 Hz and 1,500.07 m for the sibling, and 82.999 Hz for the 245 m/s pass. `c0204f6` removed it
on set D's evidence (34 of 40 right at 25/50 %, against 33). Its record says both tests fail on
`0abfbe9` with and without the climb. On x86-64 both pass on `0abfbe9`, so that record holds only on
the machine it was measured on. These are synthetic checks on one platform, not field results.

### Curve localization on fixed observations

The original circuit-and-crossing fixture contains three visits by a circling aircraft and a
separate crossing flight. All four were heard, but the score preferred a displaced observer even
when given the true point. Moving farther from the circuit increased the amount of audio scored;
the crossing flight also gained calibrated evidence despite a poorer raw match.

The new local geometry fit compares each candidate mode's locations on the same observations,
then recomputes the existing evidence at the fitted point. The unchanged known-answer regression
`coarse_stamps_feed_a_short_circuit_and_crossing_flight_into_the_match` now passes:

| Synthetic result | Before physical fitting | Final guarded fit |
|---|---:|---:|
| Observer error | 340.026957 m | 35.336527 m |
| Recording-clock error | -2.500 s | -0.500 s |
| Independently heard visits | 4 | 4 |

The original requirements remain under 150 m position error, under 2 s clock error, the crossing
flight and at least two distinct circuit visits. A separate multiple-mode test covers a limited
evidence-refinement budget; it passed before the placement change and is coverage, not a red/green claim.

Extending the existing overlapping-flight PCM fixture through physical fitting caught a source
reassignment: final rescoring swapped two tones. The final implementation preserves the original
mode if its fitted source visits cannot all retain their independent identities and original tone
neighbourhoods. The distinct-tone, absent-source and same-tone variants now pass, alongside all
their original acoustic-assignment assertions.

All ten focused native checks pass on the integrated core through genuine RCH: those three tests,
real/decoy symmetry, alternative clocks, fast crossings and their refusal controls, duplicate-event
protection, per-flight timestamp errors, simultaneous distinct tones, and noise versus decoys.
Core all-target Clippy also passes with warnings denied on the integrated source.
The existing empirical calibration, hearing threshold, confidence gates and radius rules remain
unchanged. These are synthetic curve-matching results; field/reference/wrong-date replays and a
complete CLI/workspace result are not established. The separate grazing-pass hearing failure remains.

### Short fast passes: fitted-ridge recovery

`short_fast_passes_recover_the_same_detected_ridge_after_refusal` runs fixed 30-second PCM
through survey, detection, refinement, family measurement and independent-event selection.
For a 118 Hz, 215 m/s pass at 900 m, the 0, 6, 9 and 12 dB attenuation cases previously supplied
no usable event: the ordinary seed masked the supplemental fast seed, then measurement retained
only about two seconds of approach. A bounded continuation now recovers one independent event
from that original detection in each case, with 8.39–9.89 seconds of retained approach and at
least 19.41 seconds of recede support. Across the four, maximum absolute errors are 0.145 Hz,
0.206 m/s, 3.44 m and 0.0108 s for emitted tone, speed, distance and arrival time. The 0 dB case requires trace
points above the old spectrum's upper frequency limit, proving that the cropped approach returned.

All four new end-to-end measurement regressions pass through genuine RCH on the pinned nightly.
`fitted_continuation_preserves_accepted_short_events` compares complete event output and spectra
for the already successful early 3 dB case and the previously accepted late 3 and 6 dB cases.
`fitted_continuation_preserves_refused_late_fast_passes` retains the late 0, 9 and 12 dB refusals,
including their complete output and spectra. Together with the four recoveries, these checks cover
all ten fixed early/late attenuation scenes.
`fitted_continuation_refuses_noise_tones_and_reversed_passes` checks noise/hum, a steady tone,
and both reversed edge passes through the actual measurement path. The late accepted fits still
have incorrect geometry; preserving them establishes the scope of this recovery, not their accuracy.
The detector and its ownership masks remain unchanged. These synthetic results do not establish
real-recording accuracy or confidence calibration.

The complete early/late attenuation diagnostic caught a new wrong acceptance when continuation
was initially allowed on ordinary-speed fitted curves: a late 245 m/s source was mismeasured at
159 m/s. Recovery is therefore scoped to fits already beyond the existing primary-bank speed
limit, with that late refusal retained as a permanent regression. The four accurate new early
recoveries already satisfy this domain requirement; no accuracy assertion or quality gate is loosened.

Continuing the same fixed scenes also caught a premature acceptance at 9 dB: one isolated retained
point made a fit appear to cover both sides while its continuous ridge began too late. Completing
the ordinary fitting rounds and requiring continuous retained support restores the correct geometry
at both 9 and 12 dB. The continuity and side-span limits remain the existing three and eight seconds;
no fixture-specific threshold or relaxed physical-accuracy bound was introduced.

If a continuation loses its ridge before those rounds finish, it refuses rather than accepting
the preceding fit. `continuation_refuses_a_lost_trace_before_ordinary_rounds_complete` isolates
that exit with injected loss of replacement-window observations after an actual successful fit;
the original non-continuation behavior remains unchanged. This is a failure-path unit check,
separate from the four PCM pipeline tests above.

All five focused checks pass on the final native core, as does core all-target Clippy with
warnings denied. The unchanged production selftest module, freshly linked to the actual
core/types libraries and using FFmpeg, recovers the correct two flights from four events:
1.312094 m position error within a 75 m radius and +0.014154 s recording-clock error.
These results do not establish release-CLI or full-workspace integration. Full application
compilation remains memory-blocked in unchanged `asupersync`; the workspace formatting check
also reports remaining differences. Reference, wrong-date and field recordings were not replayed.

Two existing measurement accuracy failures remain. The harmonic-family fixture still returns
119.32138 Hz and arrival 109.46166 s against 118 Hz and 110 s. In the longer 245 m/s fixture,
independent-event selection still chooses 83.37627 Hz against 83 Hz, outside its unchanged
0.3 Hz bound. Direct continuation-off/on comparisons reproduce both selected results; the
selected events and spectra compare exactly. The longer-pass continuation also recovers an
accurate alternative at 83.03463 Hz, but that alternative does not displace the existing winner.
These are unresolved measurement/selection defects, not passing accuracy checks.

### Fast-pass measurement (2026-11-08): recovery and sensitivity limits

The PCM oracle independently solves the light-time equation for emission phase and 1/r amplitude;
it does not synthesize from the production frequency model. The two geometries have maximum
received chirps of 7.24975 and 10.6545 Hz/s, although their heard-CPA rates are only 3.88727 and
2.95627 Hz/s. The latter values had omitted the short spectrogram needed near the steepest drop.
Selecting the correct window alone was insufficient: its noise estimate also needed to exclude
the full signal lobe, as the ordinary window already does.

Both final native regressions pass: `fast_passes_recover_physical_parameters_from_emission_phase`
and `faint_fast_pass_from_emission_phase_preserves_ridge_refusal`. Every fixed PCM/noise/seed row
retains the same 0.5% tone, 3% speed, 5% distance and 0.5 s arrival-time bounds:

| Synthetic pass | True distance | Before | Matched windows | Acceptance |
|---|---:|---:|---:|---|
| 200 m/s, faint | 3,000 m | 3,171.26 m | 2,993.37 m | Accepted in both; now within the distance bound |
| 200 m/s, strong | 3,000 m | 2,996.37 m | 2,991.20 m | Accepted in both |
| 260 m/s, faint | 10,000 m | 10,445.33 m | 10,058.03 m | Refused in both for insufficient central-ridge support |
| 260 m/s, strong | 10,000 m | 10,000.63 m | 9,996.76 m | Accepted in both |

The initial exploratory requirement that all four rows be accepted failed. Even guidance by the
exact physical curve follows only 13.6963% of the faint 260 m/s pass's central drop, below the
unchanged 15% gate. Its final fitted parameters satisfy all four physical bounds, but the permanent
control requires refusal for that specific missing-ridge reason. It also requires nontrivial exact-guide
support on both sides, so an empty or wholly lost trace cannot satisfy the control. This is a real
faint-signal sensitivity limit, not a claim of four accepted recoveries.

The earlier clean 367 Hz/135 m/s/1,758 m wrong-seed case now recovers directly: 367.01306 Hz,
135.01227 m/s, 1,758.32291 m and arrival 119.99774 s against 120 s. Its old expectation of a
one-sided first refusal is therefore obsolete. The revised route check retains every original
recording, seed, physical bound and negative control: a qualifying first result must be identical
with retry enabled, while a refused first result must still be one-sided and recover through retry.

The original receding-seed case exposed a separate support-accounting defect during validation:
discarded frequency points made a fitted tail appear to have 30.6302 s of approach support when
the robust fitter retained only 7.0302 s. Reusing those original inlier timestamps at all three
quality decisions restores the unchanged 8 s gate and existing free retry. The unchanged PCM
then recovers 249.99170 Hz, 109.95228 m/s, 898.55909 m and arrival 120.00093 s against the known
250 Hz, 110 m/s, 900 m and 120 s. Neither the robust trim nor the retry condition was widened.
An actual-solver regression verifies the rejected-point/retained-support contract on that same
recording and preserves a clean, two-sided control. Short-window noise exclusion is also separate
from peak-selection and raw-interpolation bounds; a dedicated profile regression protects both.

The final native core checks pass for both new emission-phase tests, retained-fit support,
noise-exclusion bounds, the complete original one-sided recovery/refusal matrix, the no-ridge
and stepped-tone matrix, the actual slow-source refusal, nearby-ridge and steep-skirt controls,
and all three short-clip contrast-edge regressions. Core Clippy passes for all targets with
warnings denied. Running the unchanged production `selftest::run` module against the final real
core/types libraries and FFmpeg recovers the correct two flights from four events, with 1.3121 m
position error inside its 75 m radius and +0.01415 s clock error.

That module run does not establish release-CLI, ledger, network or full-workspace integration.
The serialized full application build still hits the 8 GiB memory limit in unchanged
`asupersync` compilation; workspace formatting also retains pre-existing differences. No field,
reference or wrong-date recording replay was available. These synthetic checks establish the
specific recovery and refusal contracts above, not field accuracy or confidence calibration.

### Distinct tones survive overlapping-flight ownership

A fixed 900-second PCM scene contains two simultaneous, similar Doppler paths at 90 and 114.5 Hz,
plus a separate crossing flight at 150 Hz. The original exact scorer credits only two aircraft:
both simultaneous paths select the brighter 90 Hz tone before pixel ownership rejects one.
Recovery finds the other real peak and credits all three, using the same 6.9-nat threshold.
The regression failed with two heard passes before the production change. Controls with the
second source absent or on the same tone still require exactly two heard passes, including
harmonic ownership. An initial implementation exposed a false extra tone on the bright peak's
shoulder; requiring a peak in the complete tone profile fixes that case without changing its test.

A separate physical PCM control checks that a rejected duplicate cannot take a weaker original
flight's evidence. It establishes that the competing tone is recoverable when its real owner is
omitted, then requires the complete previous pass output and evidence to remain identical when
that owner is present. The existing noncolliding-output oracle also compares every reported
floating-point bit and metadata field with recovery disabled. These checks concern acoustic
assignment; they do not resolve parallel-flight position/clock ambiguity or establish field
confidence calibration.

All three focused native core regressions pass together on the pinned nightly through genuine
RCH: independent-tone recovery with absent/same-tone controls, exact original-owner protection,
and the complete noncolliding-output oracle. The ownership check uses individual retained
frequency rows: deleting a whole comb sample also deleted valid independent partials and failed
the unchanged positive test. Per-harmonic subtraction preserves that recovery while refusing
the duplicate. Manual `CombImage` values without `whitened` rows keep the original assignment
and cannot receive additional tone credit.

After integrating the concurrent retarded-time bank-weight correction, the same three recovery
regressions and both physical bank-weight tests pass together in the native core binary (five
tests). This checks the weaker recovered tone against the corrected empirical calibration.
Integrated core all-target Clippy also passes with warnings denied through genuine RCH.
Independent source review, focused formatting, whitespace checks and staged bug-scan review
found no new production issue; existing whole-file formatting differences remain outside this change.

The unchanged `src/selftest.rs` also passed in a native component linked to the actual core,
types and Rayon libraries on the pinned nightly through genuine RCH. Its 1,300-second synthetic
recording went through WAV generation, FFmpeg decode, detection, measurement, search and refinement.
It selected `ACE391` and `A1DFEB`, with 2.365 m position error inside a 75 m radius and 0.0249 s
clock error. This validates the selftest component and the committed detector path; it does not
exercise curve matching or replace a full CLI/workspace build or real-recording replay.

### Retarded curve-bank weights (2026-11-08): physical scoring agreement

The actual pinned-nightly core crate passes both new regressions through genuine RCH:
`bank_path_weights_match_retarded_track_geometry` compares every frequency row and range weight
against the trajectory solver in 24 speed/range/time/position cases, and
`bank_path_scores_match_the_exact_fast_pcm_curve` recovers the same emitted tone and raw score
from a 263 m/s harmonic PCM pass. These are straight trajectories in still air at 343 m/s.

Both tests fail before the repair. The first geometry mismatch is already present at 28 m/s;
the fast PCM gives a bank score of 94.35496 against the physical trajectory's 81.89703 at the
same emitted-tone row. After the repair, the raw scores agree within the unchanged 0.001
tolerance. The existing fast-crossing test also passes: both correct flights, observer within
200 m, clock within 2 s, a standing decoy verdict, and refusal of reversed/steady-tone controls.

That bank-weight correction did not resolve the spatial-evidence bias. The grazing test still
fails its unchanged 6.9-nat hearing requirement:
6.2908 nats after the repair versus 6.3341 before. The short-circuit/crossing-flight regression
selected a point 340.027 m away and clock 2.5 s early while hearing all four passes on that build;
the fixed-observation geometry fit described above now repairs this separate regression.
No complete core/workspace suite, release
CLI selftest, reference/wrong-date replay or field-accuracy improvement is established here.

### Contrast-first recovery for short recordings

The final contrast-edge stage is checked against the complete previous detector stage sequence,
with recovery disabled only in the test oracle. Four fixed 30-second PCM clips combine a faint
300 Hz, 90 m/s pass at 900 m with 20 or 25 dB broadband swells, near either recording edge.
The previous detector finds no seed; the new path must produce one independent aircraft-like
measurement and recover tone, speed, distance and arrival time within fixed physical tolerances.
The regression failed on the old production path before adding the stage.

Additional regressions compare every original detection field and harmonic prefix across 16
physical scenes at caps of 1 and 60, require new seeds to clear the strong threshold, and preserve
the cap and original ordering. Fourteen controls exercise reversed passes, steady tones and
noise swells through survey, detection, refinement, measurement and independent-event selection.
These controls must yield no aircraft-like event. They do not establish field accuracy or
confidence calibration; no reference or wrong-date recording replay is available in this checkout.

All three new tests pass in the actual `fdop-core` test binary on the pinned nightly through
genuine RCH. On `c7c1206`, the four recovered clips' largest absolute errors were 1.79 m in distance,
0.114 m/s in speed and 0.0092 s in arrival time. The matched-window follow-up repeats all three
tests with unchanged assertions; its largest errors are 3.74 m, 0.213 m/s and 0.0164 s respectively.
The same recovery test failed before the
production change. Staged bug-scan findings were reviewed; new warnings concern test assertions
and fixture allocations. The changed lines meet formatting checks; three existing formatting
differences in the separate fast-edge tests remain. This is a focused core result, not a full
workspace or CLI selftest pass.

The separate detector fast-edge regression remains unresolved. Before fitted-ridge continuation,
a native diagnostic measured all
ten fixed early/late fast-pass scenes, including the original seeds that the old regression skipped.
Legacy measurement correctly recovers one scene. Two further early 215 m/s scenes recover only
when the fast bank is run without earlier ownership: all five receding-side samples of their useful
seed are already masked by an ordinary candidate whose measurement fails. The late 245 m/s scenes
remain unrecovered by that diagnostic; some ordinary fits pass quality gates with incorrect geometry.
The fitted-ridge continuation described above now recovers four additional early scenes from the
ordinary detections, preserving the already successful one. Its regression checks physical parameters
as well as acceptance. No ownership threshold, stage priority or existing assertion was changed.

### Midnight flight coverage: native data validation

All 27 tests in the actual production `ingest.rs` and `build.rs` modules pass in a native component
using the real `fdop-types`, pinned nightly and locked dependencies through genuine RCH. Seven new
regressions cover raw two-day tar ingestion through cache save/load, merging and final filtering;
one-report-per-day crossings; ground-only feeds and interleaved boundary reports; natural feed handoffs;
retained filtering cuts; preferred-position duplicates; bounded seam support; and compact ground
events under the unchanged 30-second boundary rule. Both separate legacy ingests drop the positive
crossing fixture, while the new day-cache path retains its complete two- or four-report flight.
The related full `fdop-types` suite passes all 27 tests, and its all-target Clippy check is clean.

The new actual offline-fetch cache-policy test and curve-catalogue warning integration test remain
**unrun**. Full HTTP/data/application compilation was blocked by SIGKILL in unchanged `asupersync 0.6.2`,
both during native code generation and during a separate metadata-only check on the shared 8 GiB
machine. The native component does not contain `fetch.rs`, network adapters or the application pipeline.
Its separate Clippy attempt stopped on unused entry points whose callers are outside the component;
no full-data Clippy pass is claimed.
Changed source files pass focused formatting and whitespace checks; whole-workspace formatting still
reports differences in eight untouched files. Full workspace tests/Clippy, CLI release selftest and
recording replays remain unconfirmed. These data-geometry tests do not establish recording accuracy.

### Confirmation and silent-pass bounds: native output equivalence

The trace search now builds conservative spatial bounds alongside its time index. Confirmation
and unheard-close-pass checks skip a track only when its complete Hermite path cannot reach the
observer under the existing distance gate. This avoids repeated closest-approach scans of distant
flights at every candidate and refined location. The bounds include between-knot excursions;
invalid bounds or query geometry retain the original exact check. Time order, scores, pass
selection, budgets and confidence thresholds are unchanged. The index belongs to one immutable
track catalogue and must be rebuilt after geometry or ordering changes.

All six focused search tests pass in the actual pinned-nightly core binary through RCH:

- `spatial_bounds_keep_grazing_and_unknown_tracks`: grazing boundaries, temporal exclusion,
  malformed bounds and nonfinite query values preserve the required candidates.
- `spatial_bounds_preserve_confirmers_and_unheard_passes`: complete serialized outputs equal
  the same scorer with spatial bounds disabled, with 1,024 distant flights, still and windy air,
  a returning aircraft, a Hermite excursion outside its knot box, shifted observers/clocks,
  same-pass exclusions and heard/silent close passes.
- Existing narrow-circuit confirmation, same-pass exclusion and streamed pair-join regressions
  pass. The existing closer-return test also passes after rebuilding its index following its
  test-only trajectory mutation. It retains every prior assertion and additionally compares
  the full silent-pass list against the bounds-disabled path.

Together with the ridge, spectrogram, trajectory-bound and track-recovery checks in this section, 55
distinct focused core tests passed during this continuation. This is not a complete 228-test
core-suite or workspace pass. Core all-target Clippy also passes with warnings denied:
`cargo clippy -p fdop-core --all-targets --locked -- -D warnings`, through the same pinned-toolchain
RCH configuration. Focused formatting and staged bug scans passed review; whole-workspace
formatting already reported 60 pre-existing diff sections on the untouched checkout.
No whole-recording speedup or accuracy change is claimed, and
CLI selftest plus reference/wrong-date/field replays remain unrun.

### Recover supported motion when another report component is unusable

Track construction now recovers independently supported horizontal or vertical motion after the
existing full-vector report check fails or horizontal metadata is absent. A corrupt climb rate
can no longer automatically discard a valid turn tangent; a missing speed or heading can no
longer automatically discard a supported climb rate. Unsupported components retain the existing
position-derived finite differences. Recovery still requires position support at the same
25 m/s tolerance, including across samples at least 30 s apart, and retains the close-neighbour
requirements for turn support. When both components individually pass but the original joint
check fails, the original fallback remains. Previously accepted full vectors and their
`reported_vel_frac` credit are unchanged; partial recovery adds no credit.

The actual pinned-nightly core crate ran the same 34 track tests before and after the production
change through RCH: **30 passed / 4 failed before; 34 passed / 0 failed after**. The analytic
oracles exercise raw `FlightLeg` construction, Hermite interpolation, emission-time solving and
received Doppler against independently calculated circle and cubic-climb trajectories:

- `sparse_turns_recover_horizontal_motion_despite_bad_climb_rates` covers both turn directions
  and uneven samples. Maximum position error stays below 30 m, versus more than 100 m for the
  old finite-difference fallback. Maximum 200 Hz Doppler error is below one quarter of the old
  error. The first failing original-code case measured 288.23 m and 27.75 Hz.
- `climbing_tracks_keep_vertical_reports_without_horizontal_metadata` covers missing speed,
  missing heading and both, in climbs and descents. Maximum error stays below 0.1 m and 0.01 Hz,
  versus more than 20 m and 0.2 Hz for the old fallback.
- `partial_velocity_recovery_requires_position_support_and_keeps_joint_limit` and
  `accepted_velocity_reports_remain_bitwise_unchanged` protect the joint tolerance, sparse-sample
  support, report credit and previously accepted vectors. Existing corrupt-speed/heading/rate
  tests still reject the corrupt component while requiring preservation of the supported one.

These are synthetic trajectory results, not measured recording accuracy. Independent source
review passed. The CLI selftest and reference/wrong-date/field replays were not run, and no
matching recording/cache was available in this workspace. The selftest also constructs models
directly, so it would not replace the raw-report recovery oracles above.

### Ridge-profile interpolation: native equivalence and component timing

Both `spectro::tests::prepared_time_*` regressions pass against the unchanged scalar bilinear sampler,
covering non-dyadic grids, large timestamp origins, boundaries, invalid coordinates and nonfinite
samples. All six existing trace tests and both existing spectrogram tests also pass. The native
`ridge_profile_validation` run compares full original/current profile outputs bit for bit in 384
cases and in each timed trial; the measured workload and limits are in [Performance](#performance).
The actual core crate compiled with the pinned nightly and locked dependencies through RCH, using
one build job, no debug information and dependency optimization disabled to fit shared memory.
These focused checks do not establish a workspace, CLI selftest or real-recording replay pass.

### Search working set (2026-11-07): focused native integration passes

The pinned `nightly-2026-08-31` full-core test binary passed these three checks on the recorded
2026-11-07 build, in addition to the pair-join component measurements in Performance:

- `pair_join_preserves_every_ordered_representative_across_batches`: complete ordered seed equality,
  including multiple batches, worker counts, clock/spatial boundaries and repeated-flight exclusions.
- `quick_pair_budget_counts_rejected_seeds_before_starting_another_pair`: rejected quick seeds still
  consume the joined budget and record the same complete-pair truncation.
- `two_synthetic_flyovers_locate_the_observer`: correct A/B identities, less than 60 m position error,
  less than 1 s clock error, successful refinement and coherent candidate/margin reporting.

The current budget regression is `quick_pair_budget_bounds_rejected_seeds_inside_one_pair`;
it requires the exact allowance and an explicit cut within even the final pair. Its native run,
and the new ordered-prefix budget checks, remain unverified after the build-host outage.

The broader core run was stopped after 32 passes, two failures and four declared audio-test ignores
to reproduce the failures individually. Both exact reruns fail without changing their assertions:

- `coarse_stamps_feed_a_short_circuit_and_crossing_flight_into_the_match` hears the crossing flight
  and all three circuit visits, but its selected location is 340.027 m off and its clock is 2.5 s
  early, outside the test's 150 m and 2 s requirements.
- `grazing_passes_are_heard_across_exact_clock_seeds` recovers the within-range trajectory at
  7,999.5 m. Its aligned-seed audibility prerequisite fails at 6.334 nats against the unchanged
  6.9-nat hearing line, before the remaining clock phases run. This does not show geometric loss.

The full data-crate test build, a serial retry and workspace Clippy ended with dependency-compiler
SIGKILLs (`asupersync 0.6.2` for the data tests and `0.5.0` for Clippy). The shared environment
reached its 8 GiB cap during validation; these builds used one job and reduced compiler memory
settings. Thus the new full offline-fetch regression has not run. `cargo fmt --all -- --check`
still fails on files outside these search/data
changes; the three edited Rust files pass focused formatting and whitespace checks. Full workspace
tests, release CLI selftest and reference/field replays were not completed. No full-core, workspace,
release or new recording-accuracy pass is claimed.

### Complete archive ingestion (2026-11-07): native reader component verified

New regressions require both tar end blocks, surface errors reported after the marker, accept zero
padding and short reads across split boundaries, and reject nonzero trailing data. These archive-reader
regressions pass as part of 20 production build/ingest tests in a native component using the unchanged
modules, real `fdop-types`, pinned nightly and exact locked dependencies. The component also verifies
recognized-type precedence across joined days. It does not include the fetch or release-discovery
modules: their offline-cache, sidecar, contiguous-part, unfinished-upload and listing-refresh tests
remain blocked by the full data-crate build. This is not an end-to-end archive replay or workspace pass.

### Conservative trajectory bounds (2026-11-07): native regressions verified

Added geometry regressions for between-knot Hermite excursions, signed ECEF coordinates, grazing
faces/edges/corners and malformed input. The exact-score regression adds 1,024 distant tracks to the
existing synthetic three-flight PCM fixture and compares all returned float bits, counts and serialized
pass metadata against the original unpruned path at three observer/clock combinations. It includes
unchanged silence and chance-calibration handling; it does not assert a speedup.

Independent JavaScript double-precision arithmetic checks covered 38,514 translated/grazing cases and
confirmed the fixture's distant tracks lie outside every tested observer's reach. These are auxiliary
geometry checks. The geometry/fail-open tests and the complete exact-score equivalence regression
now pass in the actual native core test binary with the pinned nightly and locked dependencies.
Workspace checks, CLI selftest and real-recording replays are not established by these focused tests.

### Shared cache recovery (2026-11-07): native validation pending

New regression tests cover simultaneous downloads to one cache path, validating each writer's own
response, preserving the published file after transport or validation failures, concurrent byte-cache
writers, and repairing damaged Census ZIP/table contents before offline reuse. Network cases use
loopback HTTP servers and generated payloads; no live Census request is used.

The pinned-toolchain workspace build through RCH ended with exit 137 during dependency compilation.
A single-job retry was interrupted to prioritize focused checks, then the execution environment
became unavailable before any new test result could be observed. Untouched-head formatting already
reported 66 differences. These changes have source review, but no new native test, Clippy, formatting,
selftest or real-recording pass is claimed.

### Default clock tolerance (2026-11-07)

The `--clock-tol` default change and its follow-up (CHANGELOG) were checked through real RCH with the
pinned nightly. These are focused checks, not a suite pass.

- **On `c5545ca` with the change, on one worker with two build jobs:** the application's `cli::tests::` and
  `pipeline::tests::` passed, 31 of 31, including `the_default_clock_tolerance_lets_the_curve_match_judge`
  and `a_curve_match_short_of_decoys_says_why_and_what_would_judge`. In `fdop-core`,
  `curvematch::tests::the_widest_judged_window_is_where_the_decoys_run_out` and
  `decoys_fill_from_the_side_the_catalogue_covers` passed. Workspace all-target Clippy passed with
  warnings denied. rustfmt reports nothing in the lines this change adds; it reports 10 differences elsewhere
  in `src/pipeline.rs` and `crates/fdop-core/src/curvematch.rs`, the same 10 as without the change.
- **On `e925900` with the change, all 39 `curvematch::tests::`:** 38 passed, including the new one, and
  `alternative_clock_peaks_recover_the_three_flight_recording` (added in `e925900`) **failed**. It found the
  true clock (error +0.000 s) and all three heard flights, but placed the observer 213 m from the truth, over
  its 200 m bound. This change does not touch that search, and the test was not re-run on the curve-match
  changes that followed `e925900`.
- **On `0abfbe9` with the follow-up** (the short-of-decoys warning names the window it ran on and rounds its
  advice inside the line): the application's `cli::tests::` and `pipeline::tests::` passed, 31 of 31,
  including `a_curve_match_short_of_decoys_says_why_and_what_would_judge` with its new cases, and the same
  two `fdop-core` tests passed, on one worker with two build jobs. Workspace all-target Clippy passed with
  warnings denied, on another worker with one. rustfmt reports the same 4 differences in `src/pipeline.rs`
  as without the follow-up, none in its lines. The same three checks passed again on `80b8241` with the
  follow-up, the tree it was committed on, which adds ten upstream commits that do not touch
  `src/pipeline.rs`.
- **Not run:** the full core and workspace suites, `fdop selftest`, and any recording. No recording was
  re-run with the new default, so no change in accuracy is claimed.

### Recovery changes (2026-11-07): validation incomplete

**Fast passes in the independent curve matcher.** Five new regressions cover per-tone frequency
clipping, a simple independent coverage/score oracle, production-speed coarse votes, two crossing
215/263 m/s synthetic passes with 52 decoy windows and reversed/steady-tone controls, and a 300 Hz
emitted tone received near 1.2 kHz beyond the former image crop. Only these new PCM fixtures suppress
harmonics above the usable sample band; earlier fixtures remain unchanged.

Independent f32 arithmetic checks matched all 624 deterministic oracle cases. Another 2,000 weighted
cases matched coverage and winning tone, with a maximum score difference of about 3.8e-6. These are
arithmetic models, not Rust or PCM execution. Source review completed; native regressions, formatting,
workspace checks, release selftest and reference/field replays remain unrun while the executor is
unavailable. No new recording recovery or confidence result is claimed.

**Separated track-segment recovery.** Six new regressions preserve the original model bit for bit
while recovering either side of a coverage gap hidden by sparse false reports. Controls retain an
ambiguous denser winner, reject overlapping and unreachable alternatives, keep later split IDs stable,
and enforce the existing two-report minimum. An independent planar arithmetic model checked ten
cases and exposed why unlimited predecessor lookback would admit a mixed false path; the implemented
recovery keeps the original bounded predecessor search. Independent source review completed, but
native tests, formatting, release selftest and recording replays remain unrun during the outage.

**Fresh-day publication handoff.** Completed days now release their built point arrays after atomic
publication and retain the same opened cache inode for later selective loading. New regressions cover
three retained generations across cache replacement, concurrent writers reading their own published
files, and full-merge equivalence after every fresh cache pathname is replaced. The existing bounded
channel test now uses this handoff and reloads its published days. Independent source review found no
blocker; the new native tests, formatting and Clippy remain unrun after another executor disconnection.
No peak-RSS or runtime improvement has been measured.

**Cached-track memory and incremental ADS-B day publication at `a48f935` (before the fresh-day handoff).** All 31 offline component tests passed
using the complete, unchanged production `fetch.rs`, `ingest.rs`, `build.rs` and `geoid.rs` files, the
real `fdop-types` crate and the pinned parsing/compression/parallelism dependencies. The harness replaces
only HTTP, release discovery and download adapters with panic-on-use adapters; none were called. It
exercises the actual offline `fetch_window`, including streamed day publication, feed and cache-write
failures, full-versus-selected cross-day results, exact flight keys and points, metadata and geoid
preservation, partial feeds, malformed-cache recovery, and dateline/rounded-endpoint cases. These checks
cover all eight merge regressions as well.

The exact streaming reader passed all 24 `fdop-types` library tests. Focused formatting checks passed
for both changed data files. The full `cargo test -p fdop-data --lib --locked --offline` attempt stopped
when rustc compiling upstream `asupersync 0.6.2` was killed by SIGKILL, before `fdop-http` or `fdop-data`
compiled. The component results therefore do not establish full HTTP integration. The corrected
pipeline flight-ID assertions, workspace gates, release selftest and recording replays remain unrun.
No live-download runtime, peak-RSS reduction or overall speedup measurement is claimed.

**Checks before the final boundary correction (through `51d9bb0`).** Real RCH with the pinned nightly
ran six guided-ridge/background-restoration tests and the harmonic-family recovery PCM case together.
All three harmonic-family cases, five local-approach/search regressions, three coarse curve-stamping
regressions, four fast-bank tests and the STFT bitwise-reference test also passed. Core/shared-type
all-target Clippy passed with warnings denied, and workspace formatting passed. These used one build
job, two Rayon workers, optimization level 1 for workspace crates, unoptimized dependencies and no
debug information.

**Follow-up checks and the reported recovery failure.** On `697eb4a`, all seven guided-ridge tests
passed through real RCH, including the previously unrun basin-boundary regression. The focused
`a_one_sided_refusal_is_measured_from_a_free_trace_of_its_ridge_and_tones_are_not` test completed its
three original recovery cases, their physical accuracy checks, direct-seed equality checks and all
reversed-audio, steady-tone and noise controls. It then failed at the final fixture's obsolete
assertion that the guided-only trace still covered both sides.

That unchanged 250 Hz, 110 m/s, 900 m PCM fixture now has zero approach support and 61.11 s of recede
support on its first attempt. The existing retry correctly runs, and its result passes the quality
gates with `reseeded=true`. The retried fit's complete parameter values were not printed, so this run
does not establish its newly added accuracy assertions. The test now keeps that same PCM and seed,
requires a one-sided initial refusal and successful recovery, and applies the same 0.5% tone,
3% speed, 5% distance and 0.5 s timing bounds used by the original positive cases. A separate real
6 m/s PCM source checks accurate two-sided measurement, refusal specifically by the unchanged speed
gate, no reseeding, and identical complete results with retry enabled and disabled.

Those revised assertions and the new slow-source control received independent source review but
remain **unrun**. A subsequent core test build was killed by SIGKILL before the new clock-alternative
regression could execute, then the executor disconnected. Across the earlier focused and partial
broader runs, 128 distinct core tests passed; no complete current-core or workspace suite pass is
claimed. Production acceptance gates, the original PCM fixtures and accuracy tolerances were not
relaxed.

Before the basin-boundary correction, the actual `src/selftest.rs`, compiled unchanged through an external entry point
against fresh core libraries, passed the real decode/detect/measure/search chain: both intended flights,
2.365 m position error, 0.0249 s clock error and the existing 75 m radius. The complete application build
and workspace Clippy were killed by SIGKILL in upstream `asupersync`, including a retry with one compiler
frontend and backend job. The metadata/offline pipeline tests, full workspace gates, CLI release
selftest and reference-recording replay therefore remain unconfirmed; the external selftest does
not replace them.

**Clock-alternative execution on `e925900`.** All three selector regressions passed through real
RCH on the pinned nightly. The 400-second PCM case recovered the correct recording clock and all
three true flight identities, but **failed** its unchanged 200 m position assertion at about
213.6 m. Its known observer had higher raw acoustic scores for two flights but lower evidence:
the displaced point crossed the nearest-null bank boundary at about 858.53 m slant range.
For one pass the true point scored 158.404 / 9.641 nats, versus 147.723 / 15.230 nats at the
displaced point. The diagnostic rerun confirmed this; it is not a passing location regression.

The null-interpolation repair replaces that discontinuous lookup with interpolation of the fitted
quantiles. Model checks cover exact bank nodes, clamping, singleton axes, quantile arithmetic and
continuity at the former cell boundaries. Independent source review and JavaScript f32 arithmetic
checks passed. The original PCM, bank, frequency resolution and 200 m assertion remain unchanged.
The new Rust implementation, its model tests and the PCM recovery assertion remain **unrun**
after the executor disconnected. No corrected position or field-accuracy improvement is claimed.

The clock coverage guard tracks timestamps, not equivalence of physical pass reconstruction from
different seeds. More clock peaks can add work; progress logs expose candidate counts and initial
exact starts separately from refinement and diagnostic probes. Full workspace checks, formatting,
the CLI release selftest, field replays and runtime effects of the new changes remain unverified.

The grazing-range repair adds straight/turning sampled-track cases, an actual Hermite-path
fallback case, and a PCM test spanning several exact-clock seeds. The old coarse regression
executed and lost a valid 7,999.5 m pass at sampling phase 2, as predicted. The first 400-second
PCM fixture failed its aligned-seed audibility prerequisite at 3.055 nats, before checking the
other seeds. Its revised 900-second recording supplies more off-pass background for the empirical
null, with the same geometry, amplitude and physical assertions. That revision, the production
fix and the Hermite regression remain unrun; source review and independent geometry checks
passed. The final reach and heard thresholds are unchanged.

The historical-radiosonde repair adds lifetime-boundary checks and an offline cached-profile
regression, including a closed station with usable historical winds and a station opening at
the following sounding bracket. The provider date contract and production/parser paths were
reviewed independently; the new Rust regressions and formatting remain unrun.

The fast-edge extension adds 30-second PCM cases for early and late fast flyovers, through
survey, detection, refinement, measurement and independent-event selection, plus reversed,
steady-tone and noise/hum controls. The old implementation failed the early 215 m/s case:
all five fixed attenuations supplied no fast-edge candidate. Production source review checked
the reused speed ladder, coverage guard, residual mask, stage order and shared budgets. The
new implementation and recovery/control assertions remain unrun after the executor disconnected.

The US radiosonde-prefix repair adds an offline cached-profile regression for Alaska-style,
Hawaii-style, continental and legacy station identifiers. It requires both sounding brackets
and the expected interpolated wind and sound speed through the public weather fetch. The IEM
provider code confirms the identifier and country-metadata contract. The new Rust tests and
formatting did not run before the executor disconnected again.

The selected-audio coverage repair adds an offline known-location case with 1,300 seconds of
audio inside a longer video. A fixed publication clock makes the container request reach an
unpublished day while the audio fits its cached day. It also checks missing/nonfinite duration
metadata and the container-end tag convention. The two location cases were reported failing at
`missing A1DFEB`; those assertions compared direct-selftest names with canonical cached flight-leg IDs.
They now require `a1dfeb_20260908_0` and `ace391_20260908_0`, retaining both aircraft and all physical
accuracy checks. The corrected Rust/FFmpeg cases have not been rerun.
The region-clipping follow-up adds eight boundary cases covering both interval endpoints in four
directions; independent arithmetic checks support them, with Rust execution still unconfirmed.

The cross-track region-clipping repair adds two geometry regressions and a two-flight full-search
case where the observer's box lies between the 350 m samples. Independent source review and
JavaScript arithmetic checks cover the clipped ray and range bracketing, including terrain jumps.
A current-core Cargo build was killed in upstream `fsci-linalg` before compiling the core crate;
the Rust regressions, formatting and recording replays remain unrun after another executor outage.

The outside-region sampling repair adds a full-search regression with two close synthetic passes
at 250 and 263 m/s. Independent geometry checks confirm that every old ten-second probe misses
the padded reach boxes and that the normal cadence enters both. The actual Rust regression,
formatting and real-recording replays remain unrun because the executor is unavailable; source
review and arithmetic do not substitute for those checks.

The overlapping-store merge repair adds regressions for MLAT timestamp offsets, duplicate
boundaries, interleaved three-store reports, reintroduced timestamps and unchanged leg joins.
Source review and independent JavaScript models check representative selection and legacy
grouping; the Rust regressions, formatting, workspace gates and recording replays remain unrun
while the executor is unavailable.

**Earlier recovery checks.**

The integrated `fdop-types` crate passed all 22 library tests on the pinned nightly, including all seven
store tests for footer validation, trailing members, staging collisions and concurrent writers.
`cargo clippy -p fdop-types --all-targets --locked --offline -- -D warnings` also passed. These ran directly
with one build job and unoptimized profiles because RCH is unavailable in this environment.

The indexed-deduplication regressions and timing benchmark passed in an optimized standalone Rust
harness extracted from the actual production functions, candidate fields, geodesy and saved tests.
A focused `fdop-core` Cargo build then stopped in upstream `fsci-linalg` when rustc was killed by SIGKILL,
before compiling the core crate. The standalone checks do not replace the complete crate or pipeline tests.

The weather-deadline helpers and their repository tests now pass all 13 component checks, including
the seven new regressions for partial results and source completion, compiled with the pinned nightly
and the real shared types. Formatting of the weather and pipeline files passes. This component build
does not compile the whole data crate or exercise the network and CLI pipeline.

The complete audio module passes all eight tests in a standalone build against the pinned nightly
and real shared-type/serde dependencies: four ordinary tests and all four opt-in FFmpeg/FFprobe
integrations. The integrations cover channel selection, timestamp preservation, byte-for-byte
streamed-versus-buffered PCM and decoder failure reporting; formatting also passes. These checks
do not replace the workspace gates, release selftest or real-recording replays.

A fresh unoptimized Cargo build of the core crate also completed at `51d9bb0`. Its suite was stopped
after ten passes and three ignored tests to prioritize focused checks as shared resources filled;
the unfinished run is not a full-suite pass.

The harmonic-family, nearby-return and bounded-STFT patches were recovered through GitHub after
the outage; their focused regressions have now run as described above. These changes make no claim
of improved real-recording accuracy or calibrated confidence. See [CHANGELOG.md](CHANGELOG.md)
for the exact scope and validation record; results below belong to the earlier builds identified there.

### Previous checks (2026-11-06)

These cover `c1cfa61`, the budget cap on `main`'s tip. They ran on its code: a `git archive` of an unpushed commit with the
same code and older docs, built with the pinned `nightly-2026-08-31` toolchain and direct cargo on the benchmark machine, an
Apple M4 with 32 GiB.

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Passed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Passed |
| `cargo test --workspace --locked --no-fail-fast` | 234 passed, 0 failed, 2 ignored |
| `cargo build --release --locked -p franken_doppler_finder --bin fdop`, then `fdop selftest` | PASS: error 2.4 m, radius 75 m, clock error +0.02 s, 4 events |

The reference recording's five configurations and both feeder runs were replayed on this code (AGENTS, reference case).

### Correction checks (2026-11-05)

These results cover the cache-recovery, comparable-rival and curve-match corrections, merged with `32d4e1a` and the
geoid fix, on one exact tree (`a032bf8`, extracted from `git archive`), using the pinned `nightly-2026-08-31` toolchain.
They ran with direct cargo on the benchmark machine, an Apple M4 with 32 GiB, because `rch`'s clean-overlay sync failed
on two workers. They are the first complete compile and test run of those corrections: the host they were written on
ran out of memory and then disk.

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Passed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Passed |
| `cargo test --workspace --locked --no-fail-fast` | 229 passed, 0 failed, 2 ignored |
| `cargo build --release --locked -p franken_doppler_finder --bin fdop`, then `fdop selftest` | PASS: error 2.4 m, radius 75 m, clock error +0.02 s, 4 events |

The reference and field recordings have not been replayed on this tree. The historical results below do not validate
these corrections.

### Earlier recorded checks

These checks predate the comparable-rival, cache-recovery and curve-match corrections. They ran on the earlier probe
commit with `a827820`'s docs, each from a clean snapshot (`rch exec --base <sha> --clean-overlay --no-overlay`)
on a remote worker; they are historical evidence, not test results for the current tree.

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --workspace --all-targets --locked -j 2 -- -D warnings` | exit 0 |
| `cargo test --workspace --locked -j 2` | 179 passed, 0 failed, 2 ignored (the opt-in FFmpeg tests); the tree holds 181 `#[test]` items |
| `cargo run --release --locked -j 2 -- selftest` | PASS: 2.4 m error, 75 m radius, +0.02 s clock error, 4 events, both intended aircraft |

A selftest does not show that real recordings work: the archived replays are in [Honest status](#honest-status).

### Refinement and the margin

`refinement_reaches_rivals_hidden_by_earlier_gains` covers a third explanation hidden by the first two
candidates' refinement gains. Fine-grid scores of 30, 29.8 and 29.7 become 35, 30 and an unrefined 29.7.
The third candidate must receive an attempt: if it cannot be refined, the reported margin is 0.3 rather than
5 nats; if it rises to 36, it becomes the winner with its own position, clock and radius. This is a synthetic
comparison regression; it does not establish real-recording accuracy.

`margin_compares_the_leader_and_its_rival_at_the_same_polish` is metamorphic: a gain only one side could have cannot
move the margin, whatever the gain is. It also covers a refused rival, a refused leader, a rival that overtakes, a leader
only by refusal, and a rival that falls and yields to the next. Two mutants of the search code ran against the same tests on `42677a4`: crediting the leader alone fails it and `refinement_reranks_promoted_leaders_without_mixing_candidate_state` (88 passed, 2 failed), and taking the margin from the reported scores fails it at the refined leader's refused rival, `margin_nats` 2.5 for a gain of 0.5 (89 passed, 1 failed).
`refinement_survives_a_gate_bound_just_inside_its_minimum` tightens a bound to just inside the refined minimum and
requires the same observer within 10 m. `refinement_fits_the_clock_at_the_point_it_reports` starts seconds off the true
clock and requires under 60 m and under 0.5 s; the searches here could not tell the clock fitted at the refined point
from the grid centre's before it.

### Calibration validation at `a827820`

The final pinned-nightly run passes **97 core tests and 13 shared-type tests: 110 total**, with zero failures
or ignored tests, including both FFmpeg/FFprobe integration tests. It includes eight added regressions for
robust tone fitting, fractional prediction accuracy, close-pass refinement and independently checked profile
intervals. The command is
`cargo test -p fdop-core -p fdop-types --locked -- --include-ignored --test-threads=2`, using one build job,
two Rayon workers, workspace optimization level 1, the existing level 2 dependency profile and no debug info.
`cargo clippy -p fdop-core -p fdop-types --all-targets --locked -- -D warnings` and workspace formatting pass. That is the run this subsection reports; [Current checks](#current-checks) has the workspace-wide ones.

The unchanged 1,300 s `src/selftest.rs`, linked through the external entry point to fresh core libraries,
passes the full synthesis → FFmpeg decode → detection → measurement → search → refinement path with
**2.365 m** position error, **75 m** radius and **+0.0249 s** clock error, four events and both intended
aircraft. These agree with the preceding `b8c0819` core run; this fixture shows no position or clock gain
from the new changes. It does not verify the release CLI, ledger or report integration. Earlier workspace-wide
Clippy attempts stopped while checking the unchanged `asupersync 0.6.2` dependency with host out-of-memory
kills; full-workspace tests and the normal release CLI selftest remain unverified here.

### Direct tone and received-time profiles

The three new fit regressions use independent emitted-wave traces and independently optimized nuisance
fits to test interval membership. They cover two-sided and one-sided recordings, original physical bounds,
and timestamp shifts of ±10,000.25 s. The five existing fit tests also pass.

For the 80 Hz, 60 m/s, 8 km fixture in
`reported_tone_and_heard_time_ranges_profile_their_own_coordinates`, the old timing interval was
1022.542478–1024.586037 s; the corrected interval is 1018.326404–1028.824827 s. Independently refitted
clocks four seconds before and after the best time have costs 3.590266 and 3.529333, both below the unchanged
3.785475 threshold. The original generous timing interval excluded both; the corrected profile retains them.
The emitted-tone interval changes from 79.886360–80.068367 Hz to 79.499727–80.460123 Hz. Points 2% beyond
every corrected endpoint exceed the same threshold, so the change follows the fitted model's accepted region
rather than a larger uncertainty floor. This is conditional profile calibration, not empirical 95% coverage.

### Trace scoring and prediction interpolation

All **43 search tests pass**, including the existing exact trace-buffer oracle, tone-change regression,
candidate/refinement coherence, negative controls and the still-air/wind localization cases.

`robust_tone_recovers_doppler_curve_despite_masked_contaminants` puts stray emitted tones in 15% of a
synthetic Doppler trace. The original tone fit gives chi 7.596113 and a 0.372711 Hz tone error; the additional
robust candidate recovers the known tone and gives chi 3.75 under the unchanged residual cap. The core-fit
limit remains chi 4. Negative controls retain wrong-curve rejection, tone bounds and missing-data penalties;
raw RMS continues to expose the contaminated samples.

`ratio_grid_interpolation_resolves_close_passes_between_samples` checks fractional queries against an
independent retarded-time/radial-velocity oracle, across six speed/range/tone combinations, three sample
phases, two timestamp origins and both prediction-grid spacings. Maximum frequency error falls from
3.352338 to 0.228055 Hz on the 0.2 s full grid, and from 20.252859 to 6.355502 Hz on the 0.5 s quick grid.
Support and local-extremum tests check the fallback beside gaps, at boundaries and around reversals.
`close_pass_refinement_is_stable_across_prediction_grid_phases` follows two close, fast passes through the
actual position/clock refinement; its three phases recover the synthetic observer within 0.212 m while
retaining the 75 m radius floor. Its linear-interpolation baseline has the same maximum position error:
that test checks integration stability, while the fractional-query test establishes the frequency improvement.
These are conditional numerical calibration cases, not field accuracy or
empirical confidence coverage. The first reference and wrong-date replays of these changes are in the [CHANGELOG](CHANGELOG.md), paired with the build before them: on 09-07 they raised a wrong date's margin from 2.18 to 2.95, and right-date margins fell.

### Prior spatial and frequency calibration (`b8c0819`)

The combined pinned-nightly run passes **88 core tests and 13 shared-type tests: 101 total**, with
zero failures or ignored tests. This includes the two FFmpeg/FFprobe integration tests. The new coverage
checks missing-data information counts, weighted recording clocks, grid-phase-independent position
refinement, rotated positional ambiguity, consistent reported evidence, spectral curvature, background
normalization and actual audio range recovery. The commands use one build job, two Rayon workers,
optimization level 1 for workspace crates, the repository's level 2 dependency profile, and no debug info.
Core/shared-type Clippy passes for all targets with warnings denied, and workspace formatting passes.
The combined test command was
`cargo test -p fdop-core -p fdop-types --locked -- --include-ignored --test-threads=2`.

`subgrid_polish_recovers_analytic_observers_across_grid_phases` covers nine independent observer cases
with a maximum grid-only error of 68.809 m and a maximum polished error of 0.265 m.
`curved_integration_limits_distance_bias_across_audio_phases` covers six physical emission-phase audio
cases meeting the unchanged 0.5% closest-distance,
0.5 m/s speed and 0.1 s CPA-time bounds; their maximum errors are 2.339 m (0.2924%), 0.0270 m/s and
0.00721 s. These isolate numerical and measurement errors under known synthetic assumptions.

The unchanged `src/selftest.rs`, linked through an external entry point to fresh core libraries, also
passes the complete 1,300 s synthesis → FFmpeg decode → detection → measurement → search → refinement
path: **2.365 m** position error, **75 m** radius, **+0.0249 s** clock error, four events, and both intended
aircraft. The archived prior run below reported 0.417 m position error and +0.192 s clock error; the current
run improves its clock error but has a larger position error on that one fixture. The grid-phase and audio
calibrations are not a claim that every recording improves. This entry-point run exercises the actual core
pipeline, without substituting for a full CLI release build or validating ledger/report integration.

### Prior detector, search and propagation validation (`b26c059`)

The detector oracle compares every score bit and template index across edges, partial residual masks,
duplicate templates and one versus three workers. Trace-buffer reuse is checked against golden outputs
from the allocating Rust implementation, including alternating trace sizes, outliers, tone changes,
missing coverage and early returns.

The constant-velocity frequency regressions compare 53,970 cases against retarded-time/radial-velocity
reconstruction and 675 independent emitted-pulse pairs against their received spacing. Moving-medium
tests check the advected wavefront with an independent bisection solver, one-dimensional pulse speeds,
the reception-time derivative, rotation invariance, near-sonic cancellation, and 72 cold/warm emission
solves. Invalid media cannot return an emission-time match. These checks establish the model's numerical
consistency. The reference recording and its wrong dates have since been replayed with the corrected wind model
(`*_r5`, [Honest status](#honest-status)), and the field rows finished so far are in the [CHANGELOG](CHANGELOG.md).

The pinned-nightly core suite passes **70 tests**, with zero failures and two opt-in media tests
ignored; all **13 shared-type tests** also pass. Core/shared-type Clippy passes for all targets with warnings denied, and workspace formatting
passes. The full workspace test build was attempted with two jobs,
then one job and `profile.dev.package.asupersync.opt-level=0` / `debug=0`; both were killed by SIGKILL
while compiling the unchanged `asupersync 0.6.2` dependency on the shared host. Those workspace attempts
did not reach test execution.

The unchanged `src/selftest.rs`, linked through an external launcher to a fresh optimized build of
the current core, passes its full 1,300 s synthesis → FFmpeg decode → detection → measurement → search
→ refinement path: **0.417 m** position error, **75 m** radius, **+0.192 s** clock error, four events,
and both intended aircraft (`ACE391`, `A1DFEB`). This verifies the synthetic core pipeline; it does
not replace a full CLI release build or exercise ledger/reporting integration.

### Earlier validation

The ridge tests send synthetic passes through `measure()`. Eight passes with chirps up to 76 Hz/s keep more than 40
% of their drop and are accepted; the same curves with a silent crossing, at two tone strengths, fall under the 15 %
line and are refused. A pass that detection rates half as steep as it is still gets followed, and a full
detect-then-measure run follows a 100 Hz, 140 m/s, 300 m pass. Each of nine mutations of the new code fails at least
one of these tests. These are synthetic fixtures: real ridges steeper than 4 Hz/s exist in the recordings, but no
event in them follows one.

The actual-audio overlap regressions recover two same-tone, simultaneous passes at 1 km and 7 km,
including when the nearer aircraft is louder. Both measured curves satisfy the existing known-answer
tolerances: CPA within 0.3 s, tone within 0.3 Hz, speed within 4 m/s and distance within 8%. Each aircraft
alone still counts as one independent event after measured-curve filtering. The guided-peak tests check
qualified local maxima, below-threshold neighbouring noise, a strong shoulder outside the model band and
ripple on a stronger ridge; the detection-cap test also verifies weak-only recordings retain their detections. These are synthetic
fixtures, not evidence of reference-recording accuracy.

The dense-burst track regression failed on the previous cleaner: 49 corrupt reports removed half of a
160-sample genuine flight despite a permitted 21 s coverage gap. The corrected cleaner passes all five
track tests, retaining the entire genuine trajectory with 2, 49 or 97 corrupt reports and interpolating
through that gap within 1 m of the synthetic truth. This is synthetic evidence, not a real-recording replay.

Both margin-completeness tests also pass. The adversarial regression uses the production evidence function:
a partially evaluated rival trails by 8.79 nats, but its two unchecked confirming events reverse the winner
and leave only a 0.0245-nat separation. The old gate incorrectly certified that incomplete numerical margin.
The existing 3/6-nat boundaries still apply when no comparison cut is recorded.

Both actual media integration tests pass. The timestamp regression failed on the previous decoder,
which returned 4 s of PCM from a 6 s timeline with a 2 s packet gap. The corrected decoder preserves the
gap, four seek intervals (including one wholly inside the gap), a 123 s container origin, audio delayed
behind video and a 16 s MPEG-TS gap. Surviving unresampled PCM samples match a continuous reference exactly.
The first-audio-stream regression also remains green. These fixtures are synthesized with FFmpeg.

The per-pass aircraft regressions cover a continuous circuit track, duplicate tones and a silent close
return. With only two search drivers, a third event from the returning aircraft is retained as a core
confirmer; the synthetic observer is recovered within 60 m and the clock within 1 s. Duplicate matches
from one pass remain excluded in still air and wind. A closer return with no detection counts against
the candidate, while the original explained passes and a detected return do not.

Windy matches retain their geometric closest-approach emission time internally. Confirmation,
clock locking, refinement and event-plot weather lookup use that physical pass identity;
subtracting a calm-air `d/c` delay from a wind-adjusted arrival can identify the wrong moment.
The returning-pass regression also covers a 40 km, 80 m/s crosswind search case at relative
and Unix clocks: the old time seed excludes the returning aircraft, while the retained CPA
recovers its separate visit and still excludes duplicate use of the original pass. Calm
arithmetic and serialized report fields stay compatible. This checks the search model's
supported domain, not audibility or an end-to-end recording at that range.

Together, the targeted and integrated runs pass all **49 default `fdop-core` tests**, all **13
`fdop-types` tests** and **both opt-in media integration tests**: 64 test cases, with no failures.
The long same-tone audio and detection-cap regressions ran separately; the remaining tests then ran
together, including the actual FFmpeg/FFprobe checks. Coverage includes close-pass geometry, independent
overlapping flyovers, harmonic grouping, returning aircraft, incomplete numerical margins, confidence-grid
expansion, hillside coverage, bounded hypothesis accumulation and clock-pruning recovery. Core and
shared-type Clippy passed for all targets with warnings denied, and workspace formatting passed. These
checks use the pinned nightly, one build job, two Rayon workers and unoptimised dependencies with debug
information disabled to fit the shared host's memory limit.

The unchanged `src/selftest.rs` was rebuilt and rerun against these final core libraries: **0.4 m**
synthetic position error, **75 m** radius, **+0.20 s** clock error and both intended aircraft matched. A small external entry
point invoked `selftest::run` directly, exercising the real FFmpeg decode, detection, measurement, search
and refinement on the full 1,300 s generated recording. This run covers the core path.

Eight tests of the exact clock helpers and time module also passed in an earlier isolated Rust build.
The three new HTTP byte-extent tests passed in an isolated build of the exact production helpers, and
standalone Clippy passed with warnings denied. Three loopback regressions for successive capped ranges,
ignored-Range recovery and range overruns remain unrun in the current workspace. The recovered HTTP source
matches its pre-disconnection Git blob byte-for-byte.
The margin-policy regression also passed earlier in an isolated Rust build of the production helper and
data fields using the pinned `serde_json` dependency. Formatting of both newly changed Rust files passed,
and targeted UBS found no critical issues; the combined core integration is covered by the current core tests above.
The weather-deadline scheduling regression passed in an isolated Rust build of the exact test and constants;
it fails with the former 150 s wait. The full workspace test build was attempted with the same memory
settings, but rustc received SIGKILL while compiling `asupersync 0.6.2`, before the tests ran. A subsequent
workspace-wide all-target Clippy attempt also received SIGKILL while checking `asupersync 0.5.0` metadata,
before reaching the project crates.

Those builds have since completed on remote workers. On `7e5cf3e`, whose code is that of `4b88d7c`, `cargo test
--workspace --locked -j 2` passed 139 tests with 0 failed and 2 ignored, and `cargo clippy --workspace --all-targets
--locked -j 2 -- -D warnings` passed. A release build of the same code passed `fdop selftest`: 0.4 m error, 75 m
radius, +0.20 s clock error and 4 events. A selftest does not show that real recordings work; the reference and
field reruns are in [Honest status](#honest-status).

```bash
cargo test --workspace --locked                               # unit tests, no network
cargo test -p fdop-core audio::tests -- --ignored              # media integration, needs ffmpeg/ffprobe
cargo run --release -- selftest                               # end-to-end known answer, needs ffmpeg
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings  # warnings are errors
```

The project has no GitHub Actions CI. The maintainer runs these four checks through
[dsr](https://github.com/Dicklesworthstone/doodlestein_self_releaser) (`dsr quality franken_doppler_finder`)
before a push or a release.

The unit tests check:
- emission-time physics against the light-time equation;
- detection: it finds a pass and ignores a flat tone, and noise stays below threshold;
- detect → measure recovery of `f0`, `v`, `d` and `t0r`;
- same-tone overlapping aircraft survive actual detection, refinement and measurement in both tested
  strength cases; one-aircraft controls still supply one independent event, and guided peak selection
  rejects unqualified noise, non-peak shoulders and ripple on a stronger ridge;
- deferred fit diagnostics match eager refinement, and failed refinement keeps its trace and fit consistent;
- fit recovery and range coverage;
- physical emission-phase audio at six geometry/phase combinations, recovering closest distance within
  0.5%, speed within 0.5 m/s and heard CPA time within 0.1 s; analytic curved ridges and normalization
  slope/offset invariance, with the original peak-rejection controls still enforced;
- gap-aware effective information, including duplicate/density invariance and unchanged support across
  longer silent gaps; a weighted shared-clock oracle and a noisy third-pass regression with nonnegative
  confidence deltas;
- independent analytic observers at nine grid-spacing/phase combinations, narrow contours requiring
  resampling, rotated parallel-flight ambiguity, and fixed-clock regeneration of reported fits and vetoes;
- Hermite track models against closed forms;
- sparse turning tracks, including unequal sample spacing and heading wraparound, against an analytic circle;
- a turn cannot excuse a wrong reported heading, speed or vertical rate, and a turn starting or ending between
  samples keeps its correct reports;
- a two-flyover search, with and without wind, that locates the observer within 60 m and the clock within 1 s;
- two close flyovers whose distance gates fall between cross-track grid lines, recovering the synthetic
  observer within 60 m and the recording clock within 1 s;
- simultaneous independent flyovers with harmonic tone ratios, and true harmonic families in either
  strength order, including unequal trace sampling, noise, fit offsets and limited overlap;
- a stronger unmatched flyover does not prevent two archived flyovers from seeding a search with two driver slots;
- a returning aircraft supplies a third confirming event with only two driver slots, while duplicate
  matches of one pass are rejected and an unheard, closer return is still counted;
- hillside observers are retained after a valley leaves the slant-distance gate;
- rejected grid points outside the requested region cannot hide valid interior hypotheses, including a
  shared central point and observers on either side of the flight;
- single-event survivors and a long queue of clock-incompatible candidates do not hide a valid pair;
- absent or numerical margins cannot certify confidence after recorded comparison cuts, including a
  rival whose untested confirming events reverse the apparent winner;
- hypothesis storage respects small-host budgets while preserving exact counts and chance samples;
- junk positions inside an ADS-B leg are dropped before track models are built, including dense bursts
  between genuine sections whose elapsed gap remains within the configured limit;
- a point without GNSS height that GNSS-height points bracket within 60 s is dropped, and on a sustained
  3°/s turn that costs less than the noise it removes up to 60 s and more by 90 s;
- the curve match finds three synthetic flights' observer and clock, beats every decoy there and not in noise
  alone, gives a decoy window the same search as the real one, lets one audio event credit one flight only,
  and moves only its clock when every flight moves in time;
- one heard flight's curve scores the same at the observer and along its track with the clock moved to match, a
  crossing flight breaks that tie and a parallel one, the same way at the same speed, does not; a curve match on
  fewer than two heard passes does not stand;
- the curve match's refinement, started 600 m from the synthetic observer, ends within 200 m of it with at
  least the observer's own evidence, which one 5 × 5 move per scale does not;
- the curve match takes a long heard range when the synthetic flights pass 2.8 to 4.6 km out, and beats the
  decoys there by more than one fixed 2 km range does; no default range expects to hear much past the reach;
- a steep pass keeps its ridge through the CPA, a fit with no ridge there is refused, and the ratio-grid time
  sweep matches independent solves, including over a hole in the samples and past both ends of a track;
- each weather fallback reports its warnings and whether winds aloft are modelled;
- every lesser ADS-B feedset a day can fall back to produces a warning;
- trailing UTC days that adsb.lol has not published yet are recognised;
- the store format, ADS-B parsing and leg building, weather payloads, terrain decoding, region parsing,
  gazetteer and geocoder payloads, reports and maps.

Developer examples (`cargo run --release -p <package> --example <name> -- ...`; the root package is
`franken_doppler_finder`):

| Example | Crate | What it does |
|---|---|---|
| `detect_file <media> [sr]` | fdop-core | Detection and measurement with timings; optional survey and event PNGs |
| `explain <run_dir> <stores> <lat> <lon> <t_start> <event:icao>...` | franken_doppler_finder | Scores named (event, flight) pairs at a point; residuals over a grid of sound speeds. `t_start` is unix seconds; `stores` is a comma-separated list of `.fdtrk` files |
| `truth <run_dir> <stores> <lat> <lon> <t_start> [elev_m] [max_km] [dump=<icao>]` | franken_doppler_finder | For a recording whose place and clock are known: lists the archived passes near that place while it recorded and pairs them with the detected events. `t_start` is ISO 8601 or unix seconds. Without `events.json` in `run_dir` it lists the 24 h after `t_start`, which helps pick test windows. `dump=<icao>` also prints that aircraft's archived points near the place and each track model's closest approach, which is what the unheard-pass gate sees |
| `probe [MiB]` | fdop-http | Streams part of an adsb.lol archive and reports throughput |
| `ingest_ny [icao_prefix...]`, `check_oracle`, `store_stats <file.fdtrk>` | fdop-data | Reference-case ingest (New York, 2026-09-08 to 2026-09-10, about 12 GB of download), oracle position checks, store summaries |
| `live_check <out_dir>` | fdop-geo | Live region parsing, geocoding, map and report rendering |

---

## Protecting your own recordings

The video's lesson is that this leak is easy to miss: the curves are usually inaudible. Before you publish
audio or video recorded somewhere sensitive:

If you can publish the video without sound, `fdop mute your_file.mp4 --out silent.mp4`
removes all audio tracks, including commentary and alternate microphones. It verifies
the new file before reporting success. To keep music or narration, add
`--soundtrack narration.wav` using audio recorded away from the sensitive site.
Use `--mask-video X,Y,WIDTH,HEIGHT` for a fixed overlay burned into the picture, and review the visual content before sharing.

1. **Audit it:** `fdop detect your_file.mp4 --all-audio`. Check the independent aircraft pass count,
   location-tag warning and possible telemetry tracks. Two
   independent passes with the time between them intact are high risk. One pass together with a known
   recording time is also high risk. Check each track and channel in the summary before publishing.
2. **What the source video found does not work:**
   - high-pass filtering (the 80–500 Hz band overlaps speech, and the curve came back after a boost). `fdop detect`
     warns on such audio and may list fewer flyovers, but a lower count there does not make the file safe;
   - talking over it;
   - phone-call compression and noise suppression;
   - uniformly pitch-shifting or time-stretching the whole file. This last one is derived, not tested:
     `f0` is a free parameter, so `v` and `d` survive a uniform shift.
3. **What works:**
   - silencing the minutes around each flyover, harmonics included, with repeatable `fdop mute --silence-range START..END` intervals;
   - cutting or reordering the stretches between flyovers so their time gaps mean nothing;
   - spectral noise reduction tuned on the curve.

   To apply padded intervals from the retained track’s channel measurements, use
   `fdop mute your_file.mp4 --silence-detected 10 --out edited.mp4`, choosing the padding in seconds.
   Then run `fdop detect` again on the **final exported file**.

---

## Troubleshooting

| Symptom | Cause | Fix |
|---|---|---|
| `ffprobe not runnable (...); install ffmpeg` (or `ffmpeg not runnable`) | ffmpeg is not on `PATH` | Install ffmpeg; check with `fdop doctor` |
| Audio is audible in the player but the survey is silent, or the selected track contains commentary | The first track or its mono mix lacks the useful ambient sound; opposite-polarity stereo can cancel | Select the ambient track with `--audio-stream N`, or a microphone channel with `--audio-channel N`; both indices start at 0 |
| `GitHub API refused ... limited to 60/hour, set GITHUB_TOKEN` | Unauthenticated GitHub API quota | `export GITHUB_TOKEN=$(gh auth token)` or any read-only token |
| `no location: no location found: N usable flyover events; need at least two clear propeller flyovers` | Fewer than two usable passes | Look at `survey.png` for faint falling curves the detector missed. One flyover cannot be located; a longer recording may hold more |
| `no location: ...; the configured search found no ADS-B flight pair explaining two events at one place and clock (...)` | Wrong date or region, or the aircraft had no ADS-B | Check `--dates` (local dates) and widen `--near`; try `--ignore-metadata-time` if the file's `creation_time` is wrong |
| `no location: ...; the trace comparison stopped at a search budget (...)` | A possible flight pair went unchecked | Read `funnel.truncated` for the omitted comparisons. A smaller region or date range may fit the available budget |
| `ambiguous location: 'Springfield' matches places in K states` | Bare place name | Add the state: `"Springfield, IL"` |
| `date range ... spans more than 15 days; narrow it` | Range too long | Split it into several runs |
| `unrecognised date '09/08/2026': put the four-digit year first` | The year is not first. `09/08/2026` is 8 September in the US and 9 August in most other countries | Write it year first: `2026-09-08` |
| Warning `detection kept the 60 strongest of N candidate curves` or `measured the K strongest of N flyover detections, reaching the limit of 24 independent aircraft events` | A long or busy recording hit a fixed cap (see [Known issues](#known-issues)) | Nothing to change: the remaining flyovers are not used |
| Warning `the audio has little energy below 100 Hz (45-95 Hz is N dB below 150-600 Hz)` | A high-pass filter does this, removing the fundamentals of slower propellers and weakening those near the cut. Speech-heavy audio can also read low | Use the unfiltered recording if you have one. Otherwise expect fewer usable flyovers, and do not read a failed search as evidence about the place |
| Warning `the answer lies in CT, outside the searched state NY` (or `appears to lie in`, when the state is a gazetteer estimate) | A state search covers the state's bounding box, which takes in parts of its neighbours | If you know the recording was made in the searched state, distrust the answer whatever its grade, unless its radius reaches back across the border. A narrower `--near`, such as a county, takes in less of the neighbours |
| `needs network or a cached file: Census gazetteer ...` | No usable cached table: it is absent, unreadable, malformed or empty | Run once without `--offline` to fetch and validate a replacement, or use a state, point or box region |
| `ADS-B fetch: ...` | Network failure or a missing archive day | Rerun; finished days and completed raw feeds are cached when their writes succeed. Online retries reuse matching raw feeds and download missing ones. A verified saved main day can be reused offline or after a failed online archive upgrade, with failure and missing-feed warnings. A day without any main-feed data cannot be searched |
| A download pauses for a minute, then carries on | The server stopped sending with the connection still open. After 60 s with no data, `fdop` reconnects and resumes with an HTTP `Range` request | Nothing. Resumed `206` responses are checked for their byte offset, range boundary and total length before new bytes are accepted. Capped ranges continue until the full object is proved complete; a range's body length is never treated as the archive length. After repeated failures with no new bytes it stops |
| Warning `the ADS-B archive for UTC day(s) ... is not published yet ...: only recording starts up to ... were searched` | The local date runs into a UTC day that adsb.lol has not published yet. Each day appears some hours after it ends | Rerun after the release to search the rest of the date. A recording that ended before the cut was searched in full. With no published part at all, `locate` stops with `no published day covers ...: rerun later` |
| Answer graded **low** | One or more gates failed | Read the gates in `report.html`. A margin marked `provisional, comparison truncated` failed because a comparison was cut: an unchecked rival could still win, so the answer is unconfirmed, not refuted. Otherwise, a small margin means other flights explain the curves almost as well, possibly at nearly the same place: `margin.next_distinct_km` in `result.json` says how far away |
| Margin gate reads `both at their fine-grid cells, because one could not be refined` | Refining the answer or its best rival moved a locating match out of its gates, so the margin compares the two scores from before refinement. A warning gives the refused position | Nothing to change. `margin_top_score` and `margin_rival_score` in `result.json` hold the pair compared; `top_score` is still the answer's refined score |
| An event reads `trace follows only N % of the central frequency drop: no ridge through the CPA` | The fit joins two steady tones with nothing between them, or the pass is too faint to trace through its steepest part | Nothing to change: the event can neither drive nor confirm an answer, though it still counts as heard |
| A search runs for an hour or more | A busy recording and a wide region: every rival is compared, at 50–70 ms of CPU per fine cell, and `fine grid N/M` on stderr shows how far it has got | Narrow `--near` to a county, a point or a box |
| Warning `completed N of M event-pair joins before the quick-check budget (...)`, `N quick-check survivors > 2000000; scoring the best 2000000` or `confirmation budget: checking 2000000 of N fine candidates; rival comparison is incomplete` | The search outgrew a comparison budget | The margin gate fails and the answer grades **low**; a numerical margin is labelled provisional. Narrow the region or the dates and rerun |
| Warning `ADS-B <day>: no mlatonly data in this catalogue, so aircraft located only by multilateration ... are missing` (or `prod release unavailable, using staging`) | The cache lacks a feed because its release was unavailable or its download failed | Rerun online to obtain any now-available feeds. Aircraft missing from the data can neither match nor count as unheard passes |
| Disk filling up | Many cached regions and days | Delete old `adsb/<date>/` folders under the cache root |

---

## Limitations

- **The US in practice.** Region parsing, place names, ZIP codes, time zones, radiosondes and the geoid are
  US-specific. ADS-B coverage is global, so a `lat,lon` or box region elsewhere runs, but the place report and
  time-zone handling assume US data.
- **At least two tonal aircraft flyovers**, propeller/rotor sources by default, each heard on both sides of its closest approach, from aircraft that
  broadcast ADS-B or were seen by MLAT. Aircraft without transponders, or outside adsb.lol's feeder coverage,
  cannot be matched.
- **A stationary recorder, and simple passes.**
  - Detection and fitting assume a straight, constant-speed, constant-pitch pass. A likely manoeuvre raises
    a warning and widens the ranges. A model misfit, or approach and recede halves that disagree, also
    halves the event's weight in the search. In practice a fit is a model misfit when its RMS is over 0.3 Hz:
    the test divides by the trace's local scatter, which is 0 on most traces, so its 0.03 Hz floor decides.
    That flagged 92 of the 123 events that passed the quality gates on six of the recordings the development
    rows and nulls use, and 62 of 92 on set D.
  - The search follows each aircraft's real ADS-B path. For misfit events it also allows one change of tone,
    such as an RPM or power change.
- **Detection envelope:** 35–1100 Hz and 250 m–12 km, with the decode at 4 kHz. The primary speed bank
  spans 40–175 m/s; a final strong-only bank adds faster subsonic templates, about 194–263 m/s at the
  default sound speed. Earlier detections can still mask a faster curve before that final bank runs.
  With fewer than two measured aircraft and budget remaining, a shorter survey revisits refused
  detections' neighborhoods and scans complete ten-second fast paths through the interior.
  An ordinary seed is no longer required for that short bank. Passes that do not clear its
  strong line and measurement gates, or for which no detection budget remains, are still lost.
- **Atmosphere:** a straight-ray, height-averaged speed of sound with horizontal wind only. No refraction.
- **Data volume:** each new UTC day costs about 4 GB of download, and adsb.lol archives cannot be fetched
  partially. adsb.lol has gaps on some days.
- **Opening the HTML report works offline.** It shows the local `map.png` when available. Activating the optional interactive map contacts unpkg and the selected tile provider.
- **High grades at one site only.** The reference recording, and a public osprey cam at the same
  site on a different day with different flights, have both produced high grades. The reference recording's
  grade depends on the search configuration; see the archived results in [Honest status](#honest-status).
  Eight further field recordings were graded low or gave no location on
  those earlier builds: two from the same cam on other days, four from sites with sparse light-aircraft
  traffic, and two from busier sites with poor audio (a high-pass filter under road noise, and a
  wind-saturated microphone). One of those, at Duke Farms, NJ, was low but a real match, in the right township with its clock
  within 6.4 s of the stream's. One later build graded the bird-feeder answer medium, and it was wrong. See [Honest status](#honest-status).

### Known issues

- **On `c2c7578` a wrong date graded high; the decoy-clock gate now grades it low.** Of the 33 development runs
  with no right answer (R2 inputs with a start), the osprey cam's 11-02 recording searched on 10-31 graded high,
  34 km off, with a 6.34-nat margin (`n33_c2c7578`). `8be452d`'s factor for the peak received chirp tipped it
  (`bis_o02_1031`). The factor is correct: the steepest received chirp is steeper than the chirp at the heard
  closest approach by (1 − (v/c)²)^−1.5, and `physics.rs` tests it. Taking it out puts the same recording, searched
  at a wrong place, at high instead (`np_o02_p3`, `n33_gnochirp`). Both wrong answers rest on the same two strong
  passes, so the fault is the high grade, which let chance fits to them through. The
  [decoy-clock gate](#the-gates) lowers this run: at four decoy clocks the same search reaches 17.34 nats against
  its 18.41 (`n1_dec1`). 17 more wrong dates on `c2c7578`, from the cached days, assert nothing (`f17_c2c7578`), so
  they test nothing about the gate. Its line and its decoys were fixed after seeing this one wrong answer, and only
  a sealed set can show what it is worth.
- **Jet matching is experimental.** Known jets are excluded by default; `--include-jets` retains them
  as potential tonal sources throughout both searches. It does not add a jet-specific acoustic model,
  extend the existing frequency/speed envelope, or establish accuracy on real jet recordings.
  The same unheard-pass assumptions apply to included jets, even when their noise is not tonal.
- **The curve match's decoy test checks the clock, not the place.** On the right date the real window holds real
  aircraft tones, so a wrong place can beat every decoy clock. On set M, `b8abf86` and `11313ba` put Washington Square
  5.9 km off at medium from the curve match alone: 21.4 nats, 0.2 over the best of 48 decoy clocks, with six passes
  heard ([bench/SET_M.md](bench/SET_M.md)). The lead over the best decoy does not tell a right place from a wrong one.
  On the benchmark, 25 `fdop` runs so far had a curve match ahead of every decoy, several of them builds of one case.
  The wrong places led by 0.2, 1.9 and 4.1 nats, and the right ones by 1.1 to 44.8: Olympia (set E) by 2.5 and 2.9
  and Winter Park (set I) by 2.0, both medium and right. `9087ec4`'s two right answers on set K came from the curve
  match alone, so dropping that path would cost right answers too. Since `8d672af` was merged, such an answer is
  reported at low, not dropped: on `11313ba`'s runs on record it had been wrong once and never right, and set N,
  registered to test the trade, found no case ([bench/SET_N.md](bench/SET_N.md)). `9087ec4` is older code.
- Two heard passes do not by themselves establish a unique place. Parallel flights at the same
  speed can retain an along-track place/clock trade, and collinear paths can retain a cross-track
  mirror even with a fixed clock and opposite flight directions. Explicit along-track and mirror
  probes now include these tested alternatives in the tied-place radius. These bounded probes
  do not establish that every ambiguity was found, particularly for curved or repeating paths,
  terrain-dependent solutions, or alternatives between the sampled along-track points.
- The curve match can judge only a clock window of 300 s or less: its 40 decoy windows of the same width,
  each the width plus 60 s apart, must fit within about ±2 h (`curvematch::max_judged_window_s`). With
  `--start` that is a `--clock-tol` of 150 s or less. A `creation_time` window spans the recording's length
  plus the tolerance either side, so at the default it is too wide for any clip longer than a minute. Up to
  30 min the curve match still runs there, as a diagnostic that can neither stand nor change a grade, and a
  warning says so.
  Drawing decoys from further away would bring in hours with other traffic, and the decoy test's rate of
  about 1 in 41 has not been checked against that.
- Detection and measurement are capped: at most 60 candidate curves; flyovers measured strongest first, from the
  silence line (detection score 3.5) up, until 24 independent aircraft events survive; and 12 of those driving the pair join
  (`--max-events`). Before this change only primaries scoring 4.5 or more were measured, and only the strongest 24
  of them, so a refused detection used up a place. The reference recording hits the detection cap (82 curves;
  before this change also the measurement cap, 32 strong flyovers), and a 3 h recording loses most of its
  flyovers. Each cut is a report warning.
  Raising the caps does not simply help. A working-tree build that scaled them with duration (180 curves, 72
  measured) was tried on a 3 h osprey-cam recording. Its answer went from wrong and **low** to wrong and
  **medium**, 103 km off, and rested on two weak events that the old cap never measured. The medium grade does
  not allow for how many events were searched. Measurement now goes further down the list only because a medium
  answer resting on an event past the old line needs the curve match to have judged it (Grades above). The
  detection cap and the 24 are unchanged. On one recording, measuring all
  detections instead of the strongest 24 moved a wrong low answer (365 km) to the right place (0.61 km, still low):
  `f_osprey_1102b_s7b` against a throwaway build, `f_osprey_1102b_cap60`. Its missing event was a 568 m pass at
  detection rank 45. On the reference recording the same build keeps all three answers and grades (margins 12.77 to
  11.06, 5.01 to 4.72 and 2.92 to 1.91, the last against a nearer rival, 52 km instead of 138 km), and both wrong
  dates stay low (2.37 to 0.25 and 5.49 to 1.89), for 43–85 % more time and up to 52 % more memory. Its one new usable
  event there joins the best rival on all five runs; no archived flight fits it out to 40 km, and whether it is a
  real sound is unresolved. The other three wrong-date runs and the other field recordings have not finished on it.
  With the benchmark's R2 inputs, the change that landed grades that osprey-cam recording high, 220 m off (`fm`).
  Explicitly truncated
  comparisons now fail the margin gate whether a rival was found or not; that correction does not calibrate
  the larger event search. The explicit `--max-events` limit still defines which events can seed a pair.
  A complete comparison within that limit leaves possible explanations involving other driver pairs unexplored.
  Earlier builds also spent slots on events the ridge check refused: 19 of the 24 on that recording.
  Refusals, duplicate measured curves and fits outside the aircraft limits now leave room for later detections;
  the independent-event limit and the measurement-line gate remain in force.
- **A complete comparison can take hours.** The fine stage costs 50–70 ms of CPU per cell, and real searches run
  from tens of cells to about 900,000. A busy 3 h recording searched across a state took 9,602 s and 45,474
  CPU-seconds on an Apple M4 with 32 GiB while another replay ran, against 584 s when the fine stage stopped at
  4,000 cells. Its margin barely moved (23.29 to 24.93 nats). Narrow the region; the county reference search needs
  under a minute.
  Short confirmation-window queries now skip start-sorted prefixes whose tracks have all ended.
  A long later flight no longer forces those queries to rescan every expired short track; returned
  tracks, order and exact scoring stay unchanged. The synthetic index regression reduces one query
  from 5,007 inspected rows to 11. This is an operation count, not a measured end-to-end speedup;
  native Rust execution and real-recording timing remain unverified.
  The independent recording-clock check now skips offsets whose observed flight support cannot supply
  its existing five predictions and 60% trace coverage. Eligible fits, clock order and scoring are unchanged;
  internal gaps still require the exact scorer. The physical equivalence regression covers local and Unix
  clocks, incomplete tracks and engine-tone changes, but has not yet run because the execution environment
  became unavailable. No end-to-end timing improvement is claimed.
- **Margin is not calibrated to the size of the search, and does not separate right from wrong on these runs.** On the
  current code the reference recording's right answers have 8.44–14.78 nats and its wrong dates 0.15 and 2.00, with the
  feeder's wrong answers at 0.19 and 0.99 (`*_gc`). Before measurement went past the old line they had 8.12–16.00,
  0.35 and 0.60, and 0.76 and 2.17 (`*_b1`). The build before the knot rule gave 7.21–17.85 against 1.07 and
  2.95, the last 0.05 under the medium line, and 1.81 for the feeder (`*_r5`). That gap is on the recording every build
  was developed on, and it moved by several nats between builds, so it is not a separation. On `7e5cf3e` the
  true three-day reference answer has 2.92 nats and a false field answer 2.89, both low. The true state-wide
  answer's 5.01 (medium) is below a wrong-date run's 5.49 (low, on one core match of two), and another wrong-date
  run with both core matches was 0.63 nats short of medium. A wider search finds more chance alignments, so widening
  it can lower a right answer's margin. A small margin can also mean other flights at the same place, because a
  shared event matched to another flight counts as a different explanation at any distance: one field run has 0.11
  nats against a rival 140 m away. A wrong answer can pass the core gate, leaving margin alone to keep it low: three
  runs on `7e5cf3e` (2.89, 2.37 and 0.47 nats), three on `cb95fbb`: the 09-07 wrong date (2.95), the feeder (1.81)
  and the osprey cam on 11-02 (0.16; `n_ref_on_0907_r5`, `f_feederwatch_r5`, `f_osprey_1102b_r5`), and with the knot
  rule the first two again (0.61 and 0.75; `n_ref_on_0907_c1`, `f_feederwatch_c1`). The other way round, on `cb95fbb` a
  wrong date on the eagle cam cleared the medium line at 4.79 nats and was low only on its 1 core match of 4
  (`n_duke_on_1102_r5`); with the knot rule it is low at 1.36 nats with no core match of 5 (`n_duke_on_1102_c2`).
  And no rival passes the gate, however small the search: one county search scored 20 fine
  cells, found no rival, and is low only on its other gates. A large margin means nothing when the core gate fails:
  the eagle cam's county search has 26.83 nats with 1 core match of 7, and is low (`f_duke_county_r5`).
- **Trace evidence past what the chance null measures is extrapolated, within a limit.** Below the null's 5 %
  quantile `trace_nats` follows a log-normal tail fitted to two quantiles, where an empirical null of n samples
  supports at most ln(n+1), about 6. The fitted tail stops at ln(n+1) + ln(1000), three orders of magnitude further,
  and never above 25 nats. Without that limit a narrow null gave one chance match the full 25. On `b8abf86` the osprey
  cam on 10-31 was placed 0.12 km from the truth and graded low: one chance match on its +1 h decoy clock carried 25
  trace nats. With the limit it is high, and no null or answer got worse in replays of the development rows and the
  33-null battery ([CHANGELOG](CHANGELOG.md)). The limit was picked by arithmetic on saved runs with these recordings
  in view, so those replays could only have shown harm. Set K's saved runs, read after their seal and used for
  development only, show the same failure. On `b759c6f` and `1dec7d6`, `k_weehawken` was placed 41 m from the
  truth and graded low on its decoy clocks alone: its −2 h decoy had one chance match with 20.4 trace nats against
  a null of 262. First-order arithmetic grades it high under the limit and changes no other set K row; that is not a
  replay. A replay on `b8abf86` and `11313ba` grades it high at 33 m on both, so on the current code the limit is
  not what lifts it. On set M the two gave the same answer on all twelve runs ([bench/SET_M.md](bench/SET_M.md)).
  A match inside the limit can still earn about 6.9 nats more than its null can show. On the older `*_r5`
  runs, one reference event earned 2.3–8.3 nats past ln(n+1) on right and wrong dates alike. Capping at ln(n+1)
  itself in stored candidates moved margins both ways, by up to 3.7 nats, so a tighter limit needs its own replays.
- **The ridge check rests on limited evidence.** The 15 % line was picked with these recordings in view; synthetic
  tests justify its two sides, and the replays can only show harm. Real ridges steeper than 4 Hz/s exist in the
  recordings, but no event follows one, so that side is synthetic only. A faint steep pass can fall under the line
  (amplitude 0.012 at 20 Hz/s and up, in 6 of 81 synthetic rows), as can a pass whose detection is 4 times too
  gentle. At 8 times most are lost, and 3 of 108 synthetic rows with a detection 4–8 times too gentle were accepted
  with a wrong fit (a 120 m/s pass at 1,500 m read 69 m/s at 576 m). Tones spaced under 2 Hz can still pass for a
  ridge, and a tone that keeps falling and jumping back earns each fall, though no real event has read much above a
  full drop (1.02 of 1). On the reference recording it left 4 usable events of 24 on `7e5cf3e`, and 3 on the current
  code (`r_ny_r5`). One it refuses, at 13 %, was a confirmer in a correct county answer; whether that event was a real
  pass is not settled.
- Measurement took 205 s of a 509 s run on a 3 h recording. Full uncertainty profiles and manoeuvre
  diagnostics now run once for the final accepted trace, instead of in every ridge-refinement round. Guided
  rounds also reuse the same normalized short spectrogram and row background while their exact analysis
  window stays unchanged. Only one short spectrum is retained per run of rounds; a different window rebuilds
  it and a return to the main window releases it. The point fits, final diagnostics and gates are retained.
  These changes have no measured end-to-end timing improvement yet. The short-spectrum reuse regressions
  were added during an execution-environment outage and have not run.
- `--near <state>` searches the state's bounding box, which takes in parts of neighbouring states, so a wrong
  (low) answer can land outside the state (Connecticut for a New York search). The report warns when the
  answer's reverse geocode is in another state.
- Helicopter passes (rotor tones, speed changes) can fit with confidently wrong speed and distance. They do
  harm only through false pairings, which the margin gate is meant to catch.
- **With the knot rule, a wrong date can grade medium near the true site.** The development recordings were run
  with a start given 42 times with no right answer: 20 at wrong dates and 22 at places 90 km or more off.
  - One graded **medium**: the osprey cam's 10-31 recording searched on 11-01 (`nd_o31_1101`, local run `nb1`). It
    landed 2.6 km from the cam on 2 core matches, one of them a Sikorsky S-76 helicopter, at 4.98 nats.
  - On `cb95fbb` the same run is low at 2.49 nats, and with only the knot rule added it is medium at 4.98, so the
    rule caused it. The pinned benchmark build `7e66501` grades it low.
  - The curve match ran there and did not stand (−6.87), and the grade ignores a curve match that does not stand.
  - None of the 22 wrong-place runs graded above low.

---

## FAQ

**Does it use the GPS tag in my file?** No. When the probe recognizes a location tag, `fdop` reports its presence and omits the tag's coordinates from the warning. It
does use `creation_time` to narrow the clock search, unless you pass `--ignore-metadata-time`.

**Why does it need two flyovers?** One curve gives a speed, a closest distance and a moment, which places the
recorder on a line beside that flight. A second curve, at its real time offset, intersects that line at one
point and fixes the recording clock. More curves confirm the answer, and an aircraft that passed close but was
not heard counts against it.

**Why exclude jets by default?** The model and field validation were developed for propeller and rotor
tones. Turbofan engines can also produce fan and compressor tones ([NASA](https://ntrs.nasa.gov/citations/19950055972)),
but this does not establish that a recording contains stable tones within `fdop`'s analysis band.
`--include-jets` permits those aircraft to be matched experimentally; it does not fit broadband roar.
Unknown aircraft types are kept in either mode.

**How precise is it?** On the reference recording, the current code lands 263–270 m from the published location with a
379–406 m radius (`r_ny_gc`, `r_md_gc`, `r_nassau_gc`). The validated `7e5cf3e` build landed 271–306 m away with a
304–316 m radius, and earlier builds' high-confidence answers 221–224 m away, inside a 292 m radius. On
the osprey-cam field recording, the validated `7e5cf3e` build is 223 m from the reference recording's published location, just
outside its 214 m radius; an early build was about 150 m from the cam's geocoded street address, just outside its
147 m radius. An address geocode only approximates where a camera is. Precision depends on how many clean passes
there are, how close they were, and the ADS-B cadence. The radius is the run's own measure of its uncertainty, and
is meaningful only for a **high** or **medium** answer. A **low** answer can be close or far off; one was 365 km
off.

**How long does it take?** With the data cached on an Apple M4, the reference recording took 36 s for a county
and 119 s for a state. A busy recording takes far longer: about 2 hours 40 minutes for a state-wide search of a 3 h
osprey-cam recording. The first run on new dates is dominated by the archive download.

**Can I search the whole country?** `--near CONUS` is accepted. It downloads the same daily archives but keeps
far more tracks, and the budgets may truncate the search: a pair-join, fine-stage or confirmation-budget cut appears in the funnel
and the warnings, and an event over its hypothesis budget drops to confirmer-only with a warning. It has not
been validated on real data at that scale.

**Will it work on a phone call or a compressed video?** The source video reports curves surviving a phone call's
audio path. `fdop` decodes anything ffmpeg reads, but it has only been validated on the reference recording.

**Why Rust and the franken libraries?** One native binary that runs the whole pipeline, from FFT to geocoding,
with no Python environment. The franken stack (frankenscipy, asupersync, frankenpandas, FrankenSQLite) provides
the numerics, networking, tables and ledger without tokio or C solvers.

---

## About Contributions

*About Contributions:* Please don't take this the wrong way, but I do not accept outside contributions for any of my projects. I simply don't have the mental bandwidth to review anything, and it's my name on the thing, so I'm responsible for any problems it causes; thus, the risk-reward is highly asymmetric from my perspective. I'd also have to worry about other "stakeholders," which seems unwise for tools I mostly make for myself for free. Feel free to submit issues, and even PRs if you want to illustrate a proposed fix, but know I won't merge them directly. Instead, I'll have Claude or Codex review submissions via `gh` and independently decide whether and how to address them. Bug reports in particular are welcome. Sorry if this offends, but I want to avoid wasted time and hurt feelings. I understand this isn't in sync with the prevailing open-source ethos that seeks community contributions, but it's the only way I can move at this velocity and keep my sanity.

---

## Acknowledgments

- **colsto**, for the method and the reference recording.
- **Henry Alexander's [`dopplerprint`](https://github.com/Hexay/dopplerprint)** (MIT), whose scoring of logged
  flights along their curves on the whole spectrogram the curve match reimplements, and whose check against
  flights from other times it extends to many decoy clocks.
- **adsb.lol** and its volunteer feeders, for the open ADS-B archive (ODbL).
- **Data providers:** the U.S. Census Bureau, USGS The National Map, NOAA NGS, Open-Meteo, the Iowa Environmental
  Mesonet, and AWS Terrain Tiles.
- **Report map:** Leaflet and OpenStreetMap.

## License

MIT with the OpenAI/Anthropic rider. See [LICENSE](LICENSE).
