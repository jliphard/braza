# Contributing

Ratchet is a research project and help is welcome, most of all from people with radios.

## Test results

The most useful contribution is a test, on the air or in a room. [docs/testing-on-air.md](docs/testing-on-air.md) says how. Each run of `ratchet-modem --test` leaves a folder with a log and a recording; zip it and email it to test.hf.ratchet@proton.me, or post it under [test results](https://github.com/jliphard/ratchet-hf/discussions/categories/test-results), with your radio, sound interface, band, and roughly how far apart the stations were. Failures are as welcome as successes.

A recording holds whatever was on the frequency while you tested. We may publish recordings as test data unless you ask us not to.

No station to test with? The [test partners board](https://github.com/jliphard/ratchet-hf/discussions/categories/test-partners) is where testers find each other.

Test only with stations whose operators have agreed to it, stay at the radio, and identify as your licence requires.

## Changes to the code or documents

Open an issue first if the change is large, so nobody builds something twice. For any change:

- `cargo test --release` in the `modem` folder must pass.
- A change to what goes on the air needs the same change in [docs/protocol.md](docs/protocol.md).
- A change that moves a published figure needs the figure rerun, and the old one mentioned. The changelog is where we record what we got wrong.
- The modem has no dependencies except the optional sound-card library, and we'd like to keep it that way.

## What must never be in this repository

Ratchet began as a study of a link like VARA, a closed-source modem whose author has chosen not to publish his code. Respecting that choice is a condition of contributing here.

- Any part of the VARA programs: code, disassembly, decompiled output, or screenshots of either.
- Any data file shipped with VARA, or anything extracted from one.
- Material taken from descriptions of VARA's internals that were published without the author's consent, whether or not they are publicly available. That covers copies, excerpts, tables, constants and algorithms reimplemented from them.

If you aren't sure whether something falls under this list, leave it out and open an issue to ask.

Every number that describes VARA needs a source in a comment or in the pull request. Three kinds of source are acceptable: material the author has published himself, a standard or textbook, or your own on-air measurement.
