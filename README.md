# express8rust: FT8 decoder and encoder in Rust

express8rust decodes 15-second FT8 recordings, makes FT8 signals and draws spectrograms.
It is all Rust, with no `unsafe` code and no C libraries to install.

**Decodes signals down to about -23 dB SNR, up to about 1.8 dB weaker than the standard WSJT-X decoder does.** See
[Sensitivity](https://github.com/Ulterior/express8c#sensitivity) of the C version, which finds the same.

**New in 1.7: [`kiwi-sdr-skimmer`](#live-from-a-kiwisdr) finds about 15% more with `--extra-deep`.** It remembers what the last slots have brought and
looks for [messages that are expected](#expected-messages), such as the next `CQ` of a station that has faded, or its `73`. A `+` marks them. In your
own program, use [`decode_next`](#expected-messages) with a `Memory`. Single recordings decode as before. Messages with `CQ`, `DE` or `QRZ` where the
sender should be, which were always false, are no longer shown, and callsigns such as `W1MA/1MA` get their country.

**New in 1.6: `--extra-deep` finds 2% more in busy slots,** as [express8c 1.6.0](https://github.com/Ulterior/express8c/blob/main/OPTIMIZATIONS.md#overlapping-stations-together-version-16)
does. It takes stations that overlap out of the recording together, which uncovers weaker ones below them. In 4,293 slots from KiwiSDR receivers express8c
found 2,540 messages more than before and missed 17. In 1,577 of these slots express8rust finds the same messages, but for 12 of 38,381 at the
limit of what can be decoded, 5 of them gained and 7 lost.
In busy slots it takes about 4% longer. Without the option nothing changes.

**New in 1.5: fewer false messages, and faster.** It decodes as express8c 1.5 does:

- Messages of [kinds that random bits often look like](https://github.com/Ulterior/express8c/blob/main/OPTIMIZATIONS.md#more-kinds-of-false-messages),
  such as `P6ROU U02KSX/R R OB42`, are checked more strictly.
- A message is shown only once, and with its callsign, if a [hashed callsign](#hashed-callsigns) becomes known within the slot.
- At depth 3 `--extra-deep` no longer misses the few messages that only depth 3 found.
- It is faster in the test recordings: 11% at depth 3, with and without `--extra-deep`, and 18% at depth 2 with it. In very busy slots
  depth 3 with `--extra-deep` gains 4%, because it also does more. It
  [gives up early](https://github.com/Ulterior/express8c/blob/main/OPTIMIZATIONS.md#giving-up-early) on candidates that cannot be decoded.

[`kiwi-sdr-skimmer`](#live-from-a-kiwisdr) takes bands such as `20m`, leaves a receiver that brings no messages, and can write a
[detailed log](#the-log-file) with `--output`.

**New in 1.3: [`--extra-deep`](#--extra-deep) (`extra_deep`) finds more, again without losing anything.** It copes better with other stations
in the way, and finds stations almost on top of a stronger one. A `*` marks what only it finds. `--cty.dat` adds the
[country of the caller](#country-of-the-caller), and `--json` prints the messages as [JSON](#json). There are also fewer
[false free texts](https://github.com/Ulterior/express8c/blob/main/OPTIMIZATIONS.md#false-free-texts) such as `4B+HUILPVLMHG`.

**Also new in 1.3: [`kiwi-sdr-skimmer`](#live-from-a-kiwisdr)** decodes FT8 live from a KiwiSDR receiver on the internet and prints the
messages in the terminal. It needs no radio and no sound card.

**New in 1.2: more signals at depth 2 and 3, and nothing gets lost.** A signal that does not decode gets a
[second try](https://github.com/Ulterior/express8c/blob/main/OPTIMIZATIONS.md#keep-everything-and-a-second-try), a little beside its best time and
frequency. Depth 3 and [`--extra-deep`](#--extra-deep) (`extra_deep` in the library) now keep every message that depth 2 finds. Version
1.1.1 found more because it no longer [misses strong signals](#why-strong-signals-were-missed).

| Messages in the 54 test recordings | 1.1.0 | 1.1.1 | 1.2.0 | 1.3.0 | 1.5.0 | 1.6.0 | 1.7.0 |
|---|---|---|---|---|---|---|---|
| Depth 1 | 343 | 353 | 353 | 353 | 353 | 353 | 353 |
| Depth 2 | 403 | 417 | 430 | 430 | 430 | 430 | 430 |
| Depth 3 | 415 | 429 | 447 | 447 | 447 | 447 | 447 |
| Depth 2, `--extra-deep` | 444 | 458 | 481 | 490 | 490 | 491 | 491 |
| Depth 3, `--extra-deep` | 448 | 464 | 494 | 501 | 502 | 503 | 503 |

### Why strong signals were missed

It was a real bug, and WSJT-X's own code has it too. The search scores each frequency for signals starting near the normal
time, then checks only the best 1,000. The normal band has 1,217. A strong signal starting more than 0.4 s off scores very
badly there, so it could be among the 217 never checked. Since version 1.1.1 all of them are checked.
That found 10 to 16 more messages in the 54 test recordings and lost none.
[More about it](https://github.com/Ulterior/express8c/blob/main/OPTIMIZATIONS.md#strong-signals-that-were-missed)

### Example and speed

![Spectrogram of a recording with 25 decoded messages](https://raw.githubusercontent.com/Ulterior/express8rust/main/docs/spectrogram.png)

**Decoding speed comparison** on 2 cores of an Intel Xeon server (virtual machine, 8 GB of memory, Linux x64):

| Project | Depth 1 ST | Depth 2 ST | Depth 3 ST | Depth 1 MT4 | Depth 2 MT4 | Depth 3 MT4 |
|---|---|---|---|---|---|---|
| [express8c](https://github.com/Ulterior/express8c) (C) | 15 ms | 34 ms | 75 ms | 9 ms | 20 ms | 44 ms |
| [express8js](https://github.com/Ulterior/express8js) (JavaScript, Node.js 22) | 114 ms | 240 ms | 504 ms | 94 ms | 214 ms | 402 ms |
| [express8net](https://github.com/Ulterior/express8net) (C#, .NET 10) | 45 ms | 96 ms | 175 ms | 25 ms | 54 ms | 99 ms |
| [express8java](https://github.com/Ulterior/express8java) (Java 25, vector instructions) | 35 ms | 79 ms | 153 ms | 19 ms | 45 ms | 93 ms |
| [express8rust](https://github.com/Ulterior/express8rust) (Rust) | 19 ms | 43 ms | 91 ms | 11 ms | 26 ms | 53 ms |

ST is 1 thread and MT4 is 4 threads, which share the 2 cores here. The times are averages per 15-second recording over the
54 test recordings, for the decoding alone, once the program has warmed up. In express8js, 4 workers
help the main thread.

All find the same messages: 430 at depth 2 and 447 at depth 3.

With `--extra-deep` all of them find 491 at depth 2 and 503 at depth 3 since version 1.6.0:

| Project | Depth 2 ST | Depth 3 ST | Depth 2 MT4 | Depth 3 MT4 |
|---|---|---|---|---|
| [express8c](https://github.com/Ulterior/express8c) (C) | 126 ms | 207 ms | 74 ms | 117 ms |
| [express8js](https://github.com/Ulterior/express8js) (JavaScript, Node.js 22) | 820 ms | 1255 ms | 640 ms | 915 ms |
| [express8net](https://github.com/Ulterior/express8net) (C#, .NET 10) | 284 ms | 423 ms | 160 ms | 232 ms |
| [express8java](https://github.com/Ulterior/express8java) (Java 25, vector instructions) | 264 ms | 403 ms | 151 ms | 235 ms |
| [express8rust](https://github.com/Ulterior/express8rust) (Rust) | 160 ms | 254 ms | 94 ms | 146 ms |

It is a translation of [express8c](https://github.com/Ulterior/express8c), the C version. On the 54 test
recordings, both find exactly the same messages at every depth. There are also versions in
[C#](https://github.com/Ulterior/express8net), [Java](https://github.com/Ulterior/express8java) and
[JavaScript](https://github.com/Ulterior/express8js).

**Contents:**
[Quick start](#quick-start) ·
[Library](#library) ·
[Threads](#threads) ·
[Decoder program](#decoder-program) ·
[Spectrogram](#spectrogram) ·
[Encoder program](#encoder-program) ·
[Live from a KiwiSDR](#live-from-a-kiwisdr) ·
[Processors](#processors) ·
[Tests](#tests) ·
[License and credits](#license-and-credits)

## Quick start

You need [Rust](https://rustup.rs) 1.90 or later, and git:

```sh
git clone https://github.com/Ulterior/express8rust
cd express8rust
cargo build --release
target/release/express8rust-decode tests/recordings/240822_182015.wav 2
```

```
filename, index, message, sync, SNR, dr, freq, nap, qual
tests/recordings/240822_182015.wav, 0, UA3LID RW3DW KO84, 85.9, 4, 0.5, 908.9, 0, 1.00
tests/recordings/240822_182015.wav, 1, CQ G0FHM JO02, 26.4, 0, 0.5, 577.6, 0, 1.00
tests/recordings/240822_182015.wav, 2, F5OYA/P RX3VF R-09, 22.4, -10, 1.1, 1031.2, 0, 0.92
...
```

The `2` is the [depth](#depth). To find the most, add [`--extra-deep`](#--extra-deep):

```sh
target/release/express8rust-decode tests/recordings/240822_182015.wav 2 --extra-deep
```

Both programs, `express8rust-decode` and `express8rust-encode`, are then in `target/release`. Each is a single file
that can be copied to other computers with the same system. For `--cty.dat` the decoder also needs the file `cty.dat`. Always build with `--release`: without it the decoder is many
times slower.

## Library

Put the folder of express8rust next to your project, and into its `Cargo.toml`:

```toml
[dependencies]
express8rust = { path = "../express8rust" }
```

```rust
use express8rust::{DecodeOptions, Decoder, Depth, Wav, encode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut decoder = Decoder::new();              // keep it from slot to slot: it remembers callsigns

    let slot = Wav::read("slot.wav")?;             // 12000 samples per second, mono, 16-bit
    for m in decoder.decode(&slot.samples, &DecodeOptions { depth: Depth::Normal, ..Default::default() }) {
        println!("{} {:.1} {:.0} {}", m.snr, m.time_offset, m.frequency, m.text);
    }

    let audio = encode("CQ G0ABC IO91", 1500.0, 48000)?;
    std::fs::write("cq.wav", Wav::create(48000, &[audio]))?;
    Ok(())
}
```

`cargo doc --open` in the folder of express8rust shows the documentation of everything in it. If you share a program that
contains express8rust, its [license](#license-and-credits) applies to the whole program.

### `decoder.decode(&samples, &options)`

`samples` is one 15-second slot, from the slot boundary on (seconds 0, 15, 30 or 45): 12000 samples per second
as `i16`, or as `f32` from -1 to 1. A shorter recording is filled up with silence, and a longer one is cut.

| `DecodeOptions` | Default | Meaning |
|---|---|---|
| `depth` | `Normal` | `Fast`, `Normal` or `Deep`: how hard to search, see [Depth](#depth) |
| `low_frequency`, `high_frequency` | 200, 4000 | Band to search in Hz, for the lowest tone of a signal, from 100 to 4910 |
| `qso_frequency` | 1500 | Signals within 10 Hz of this frequency are tried first |
| `extra_deep` | `false` | Decode weaker signals; takes longer, and has no effect at depth `Fast`, see [below](#--extra-deep) |
| `apriori` | `false` | Use what is known about your contact, see below |
| `my_call`, `his_call` | | Callsigns, for `apriori` |
| `qso_state` | `Calling` | How far the contact has got, for `apriori` |

It returns a list of messages in the order they were decoded, at most 200:

| `Message` | Meaning |
|---|---|
| `text` | Decoded text |
| `snr` | Signal-to-noise ratio in dB in 2500 Hz bandwidth, not below -24 |
| `time_offset` | Start time in seconds relative to the nominal start, which is 0.5 s into the slot |
| `frequency` | Frequency of the lowest tone in Hz |
| `sync` | Strength of the synchronisation tones relative to the noise |
| `quality` | Near 1 is a clean decode, near 0 or negative is marginal and more likely false |
| `apriori_type` | Type of a-priori information used, 0 if none |
| `extra_deep` | `true` if only the extra deep steps found it |
| `expected` | `true` for an [expected message](#expected-messages) |

To decode several recordings at once, use a decoder for each. See also [Threads](#threads).

### Known callsigns (`apriori`)

When you wait for an answer, most of the next message is known already. With `apriori` the decoder uses that to
find weaker signals near `qso_frequency`. In a test with 240 signals at -22.5 dB it decoded 138 instead of 10, and
together with `extra_deep` 215 instead of 150.

```rust
let options = DecodeOptions {
    apriori: true, my_call: "LY1H".into(), his_call: "K1ABC".into(), qso_frequency: 1210, qso_state: QsoState::RogerReport,
    ..Default::default()
};
```

| `QsoState` | It looks for |
|---|---|
| `Calling` | `CQ`, and messages to you |
| `Replying`, `Report` | messages to you, and those from the other station |
| `RogerReport`, `Rogers` | messages from the other station, and exactly `RRR`, `73` and `RR73` |
| `Signoff` | messages from the other station, `CQ`, and messages to you |

### Expected messages

To read a message that can be anything, a signal needs a certain strength. To tell whether a message that is known already is there takes much
less. A `Memory` keeps what was received. After each slot the decoder then looks for the stations of the last 2 minutes that it has not heard now, with the
messages they may send:

- what they have sent before,
- the next steps of their contacts: a report from -26 to +24 dB with or without `R`, `RRR`, `RR73`, `73`,
- `CQ` with their locator.

It looks near the frequency where the station itself was sending, and on that of its partner. A station that was never heard before cannot be found in this way.
[`kiwi-sdr-skimmer`](#live-from-a-kiwisdr) does this with `--extra-deep`. In your own program:

```rust
let (mut decoder, mut memory) = (Decoder::new(), Memory::new());
let options = DecodeOptions { depth: Depth::Deep, extra_deep: true, ..Default::default() };

// for one slot after the other; start: its UTC time in s
let messages = decoder.decode_next(&samples, &options, &mut memory, start/15);
```

- The last number says which slot it is, as an `i64`. The next one has the next number, also if a slot is left out in between.
- For an expected message, `sync` tells how far it is above chance, in standard deviations, and `quality` the share of the symbols whose strongest
  tone is the right one.
- Call `memory.clear()` when the receiver or the band changes.
- Use it with `extra_deep`. It works without, too, but was not measured there.

In 2,453 slots from KiwiSDR receivers, depth 3 with extra deep, express8c found 92,126 messages, and 13,714 expected ones on top (14.9%). About 1 to 2 in
1,000 of these are false. express8rust finds practically the same: in 240 of these slots 12,383 messages and 1,376
expected ones, where express8c finds 12,386 and 1,375. Only 11 borderline ones differ. The search takes a few percent more time.
[How that was measured](https://github.com/Ulterior/express8c/blob/main/OPTIMIZATIONS.md#expected-messages-version-17)

### Other members

| Member | Does |
|---|---|
| `encode(message, frequency, sample_rate)` | The audio of a message: 12.64 s, from -1 to 1. Start it 0.5 s after the slot boundary. |
| `tones(message)` | The 79 tones, 0 to 7 |
| `Wav::read(path)`, `Wav::parse(&bytes)` | Reads a mono 16-bit WAV file |
| `Wav::create(sample_rate, &channels)` | Makes the bytes of a 16-bit WAV file, one list of samples per channel. `wav.to_bytes()` does it for a `Wav`. |
| `message.to_json(file, index, countries)` | A message as a line of [JSON](#json), as the program prints it. Each of the three can be `None`. |
| `Countries::read(path)`, `countries.find(callsign)` | Country, zones and position of a callsign, from [cty.dat](#country-of-the-caller) |
| `Countries::sender_of(&message.text)` | The callsign of the station that sends a message, if it is known |
| `Spectrogram::draw(&samples, &messages, decoder.sync(), &options)` | A [picture](#spectrogram), if there is anything to draw; `to_png()` makes a PNG file of it |
| `decoder.callsigns.to_string()`, `.load(text)` | Save and load the [callsigns](#hashed-callsigns) |

`encode` and `tones` return a `MessageError` if FT8 cannot send the text exactly. Its `sent` is what a receiver would show.

## Threads

The decoder uses 4 threads, or fewer if the computer has fewer processors. The number only changes the speed: the
messages are always the same. To set another one:

| Where | How |
|---|---|
| Library | `Decoder::with_threads(2)` |
| Decoder program | `--threads 2` |
| Decoder program, for all runs | `FT8_NTHREADS=2` in the environment. `--threads` takes precedence. |

When you decode several recordings at once, one thread for each decoder is usually best.

## Decoder program

```
express8rust-decode <wav> [depth] [hashtable_file] [--png[=FILE]] [--extra-deep] [--json] [--cty.dat[=FILE]] [--threads N]
```

| Argument | Default | Meaning |
|---|---|---|
| `<wav>` | required | Recording to decode: mono, 16-bit, 12000 samples per second |
| `depth` | 1, or 2 with `--extra-deep` | 1, 2 or 3: how hard to search, see [Depth](#depth) |
| `hashtable_file` | none | Remembers callsigns between runs, see [Hashed callsigns](#hashed-callsigns) |
| `--png` | off | Draw a [spectrogram](#spectrogram) next to the WAV, with the extension `.png` |
| `--png=FILE` | off | Draw it to `FILE` |
| `--extra-deep` | off | Decode weaker signals; takes longer, see [below](#--extra-deep) |
| `--json` | off | Print each message as a [JSON](#json) object |
| `--cty.dat` | off | Add the [country of the caller](#country-of-the-caller) |
| `--cty.dat=FILE` | off | The same with your own `cty.dat` |
| `--threads N` | 4 | Number of [threads](#threads) |

The `--` options can stand anywhere. The others go by position, so to give a callsign file you must also give
the depth. **The default depth of the program is 1 (`Fast`), that of the library is `Normal`.**

One line per message goes to standard output, after a header line. The columns are the members of `Message`;
`dr` is `time_offset`, `nap` is `apriori_type` and `qual` is `quality`. At most 200 messages are printed. The line
`elapsed ...` and all error messages go to standard error.

A `*` after the `SNR`, like `-24*`, marks messages that only [`--extra-deep`](#--extra-deep) found.

### JSON

With `--json` each message is a JSON object on a line of its own, without a header line. If no message was found, nothing is printed:

```
{"file": "tests/recordings/240822_182015.wav", "index": 0, "message": "UA3LID RW3DW KO84", "snr": 4, "dt": 0.5, "freq": 908.9, "sync": 85.9, "quality": 1.00, "extra_deep": false, "expected": false}
```

`extra_deep` is true where the other output has a `*`. `expected` is only true in `kiwi-sdr-skimmer`, for
[expected messages](#expected-messages).

### Country of the caller

`--cty.dat` adds a last column with the country of the station that sends the message. It is empty if the country or the sender is
unknown, as in `<...>`:

```
tests/recordings/240822_182015.wav, 1, CQ G0FHM JO02, 26.4, 0, 0.5, 577.6, 0, 1.00, England
```

With `--json` it adds more about the caller:

```
{"file": "tests/recordings/240822_182015.wav", "index": 1, "message": "CQ G0FHM JO02", …, "caller": {"callsign": "G0FHM", "country": "England", "prefix": "G", "continent": "EU", "cq_zone": 14, "itu_zone": 27, "latitude": 52.77, "longitude": -1.47, "utc_offset": 0, "wae_only": false}}
```

Latitude north and longitude east are positive, `utc_offset` is in hours ahead of UTC, and `wae_only` is true if only the Worked All
Europe award counts it as a country. If the country is unknown, `caller` has only the callsign; if the sender is unknown, there is no `caller`.

The list is [cty.dat](https://www.country-files.com) by Jim Reisert AD1C, next to the program or in a folder above it. For a newer one, replace it or give
`--cty.dat=FILE`.

### Depth

| Depth | How it works | Decodes in the 54 test recordings | 1 thread | 4 threads |
|---|---|---|---|---|
| 1, `Fast` | One stage, basic error correction | 353 | 19 ms | 11 ms |
| 2, `Normal` | Three stages, stronger error correction, a second try for signals that do not decode | 430 | 43 ms | 26 ms |
| 3, `Deep` | All of depth 2, then weaker candidates and harder error correction on what is left | 447 | 91 ms | 53 ms |
| 2 `--extra-deep` | All of depth 2, then follows the phase of the signals that are left, see [below](#--extra-deep) | 491 | 160 ms | 94 ms |
| 3 `--extra-deep` | The same, and tries harder | 503 | 254 ms | 146 ms |

The times are averages per recording for the decoding alone, measured like those at the top.

### `--extra-deep`

Decodes signals that are 0.8 to 1.4 dB weaker than depth 2 does, and many more next to strong ones, but takes
about 3.5 times as long. It works in these steps:

1. It runs the normal decoder at depth 2 and keeps every message, so nothing it finds can get lost.
2. It takes these signals out of the recording with refined timing, and looks at what is left in another way. The normal
   soft decisions compare tones within groups of up to 3 symbols. Now the decoder follows the phase and strength of a signal
   through all 79 symbols.
3. If a signal is there but does not decode, it tries more: as if another station hit some of the tones, with the noise of each tone
   measured by itself, with both, and 5 or 10 ms beside the best time. At depth 3 it goes up to 15 ms and 0.5 Hz beside it.
4. It takes the signals out once more, in a way that leaves stations only a few Hz away in place, and looks again.
5. At depth 3 it looks at what is left once more with the methods of depth 3.
6. It takes the signals out a last time, those that overlap together, and looks once more.

In the output a `*` after the SNR, like `-24*`, marks the messages that only the steps 2 to 4 and 6 found.

Synthetic signals at depth 2, each decoded with and without the option:

| | Without | `--extra-deep` | Gain |
|---|---|---|---|
| Plain noise | 53.4% | 76.2% | +1.4 dB |
| Slow fading | 77.2% | 84.2% | +1.0 dB |
| Fast fading | 76.2% | 81.6% | +0.8 dB |
| Drift up to ±2 Hz | 62.3% | 73.0% | +0.9 dB |
| Noise pulses | 71.0% | 81.2% | +1.4 dB |
| Next to a strong signal | 66.7% | 84.0% | – |
| Busy band | 71.2% | 79.0% | – |

- In the 54 test recordings it finds 61 more messages than depth 2 and loses none. With depth 3 it finds 73 more.
- It works at depth 2 and 3. If you give no depth, the program uses depth 2.
- Of 33,974 synthetic signals it gained 3,695 at depth 2 and 4,159 at depth 3, and lost none that depth 2 finds.
- False decodes in these 2,450 synthetic recordings: 16 at depth 2 instead of 6, and 17 at depth 3 instead of 11. In
  3,000 recordings of noise alone there were none.
- `--refine-fix` of earlier versions (`refine_fix` in the library) still works at depth 2. Depth 3 and `--extra-deep` include it.

The synthetic signals were measured with the C version, which gives the same results in all 54 test recordings. Its
[OPTIMIZATIONS.md](https://github.com/Ulterior/express8c/blob/main/OPTIMIZATIONS.md#extra-deep-decoding-version-14) has the method
and all measurements.

### Hashed callsigns

FT8 shortens some callsigns to a hash. The decoder can show such a callsign only if it has heard it in full before:
`<...>` is not known, `<IK8HEQ>` was recognised. To remember callsigns from run to run, give a file name after the
depth and use the same file for each slot, in order of time. It is created if it does not exist, and has the same
format as in the other versions.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | Decoded, even if no message was found, or the picture or callsign file could not be written |
| 1 | The WAV file cannot be opened or has the wrong format, or `cty.dat` cannot be read |
| 2 | No arguments, an unknown option, or a wrong depth or number of threads |

## Spectrogram

Frequency runs from left to right and time from top to bottom. Each message has a box around its signal and a label
with its index and text. The white curve at the bottom is the synchronisation strength at each frequency, and the
dotted line is the threshold for trying to decode.

| `SpectrogramOptions` | Environment variable | Default | Meaning |
|---|---|---|---|
| | `FT8_SPECTROGRAM` | | File name. Same as `--png=FILE`, and takes precedence over it. |
| `low_frequency`, `high_frequency` | `FT8_SPEC_FMIN`, `FT8_SPEC_FMAX` | 0, 4000 | Frequency range in Hz, up to 6000. One pixel is 3.125 Hz. |
| `darkest`, `brightest` | `FT8_SPEC_MIN`, `FT8_SPEC_MAX` | -8, 24 | Levels in dB, relative to the noise, of the darkest and brightest colour |
| `row_pixels` | `FT8_SPEC_ROWPX` | 2 | Height in pixels of each 0.04 s, 1 to 8 |
| `even_out` | `FT8_SPEC_FLATTIME` | off | Evens out level changes over time, such as noise bursts |
| `boxes`, `labels` | `FT8_SPEC_BOX`, `FT8_SPEC_LABELS` | on | Boxes and labels. `FT8_SPEC_MARKS=0` hides both. |
| `sync_curve` | `FT8_SPEC_SYNC` | on | The curve at the bottom |
| `sync_maximum`, `sync_height` | `FT8_SPEC_SYNCMAX`, `FT8_SPEC_SYNCH` | 6, 90 | Value at the top of the curve, and its height in pixels |
| `ruler` | `FT8_SPEC_RULER` | on | The frequency scale |
| | `FT8_SPEC_DEBUG` | | File for a table of levels: column, Hz, noise, mean, maximum |

For on and off in the environment, use 1 and 0.

## Encoder program

`ft8` writes one message, and `multift8` writes many at different frequencies:

```
express8rust-encode ft8      [options] <out.wav> <message>
express8rust-encode multift8 [options] <out.wav> <messages.txt>
```

| Option | Default | Meaning |
|---|---|---|
| `-r`, `--sample-rate N` | 48000 | 12000 or 48000. Use 12000 for the decoder program. |
| `-b`, `--baseband F` | 1500, `multift8`: 235 | Frequency of the lowest tone in Hz, at least 51 |
| `--speedup N` | 1 | `ft8` only: plays N times as fast |
| `-c`, `--single-channel` | off | `multift8` only: all messages in one channel. Without it, each has its own. |
| `--spacing N` | 55 | `multift8` only: Hz from one message to the next |
| `-v`, `--verbose` | off | Report what is done |

`-` stands for standard output or input. An existing file is never overwritten.

| Exit code | Meaning |
|---|---|
| 0 | The file was written |
| 1, 2 | Wrong options or arguments, or the output file exists already |
| 51 | FT8 cannot send the message exactly |
| 60, 70 | The output cannot be written, the input cannot be read |
| 255 | No messages, or more than 254 |

## Live from a KiwiSDR

[KiwiSDR](http://kiwisdr.com) receivers are shortwave radios that their owners share on the internet. `kiwi-sdr-skimmer` connects to one,
decodes every 15-second slot and prints the messages. **Enter** changes to another receiver, Ctrl+C stops:

```
kiwi-sdr-skimmer <band or frequency in kHz> [address] [options]
```

| Command | Does |
|---|---|
| `kiwi-sdr-skimmer` | shows the help |
| `kiwi-sdr-skimmer 20m` | decodes 20 m, on a random receiver from the list |
| `kiwi-sdr-skimmer 17m sa4bna.hopto.org:8073` | decodes 17 m, on this receiver |
| `kiwi-sdr-skimmer 14090` | decodes at another frequency, here 14090 kHz |
| `kiwi-sdr-skimmer 20m --extra-deep --cty.dat` | finds more weak signals, and shows the country of the caller |
| `kiwi-sdr-skimmer 20m --output log.txt` | shows the messages, and writes everything to a file |
| `kiwi-sdr-skimmer 20m --json > messages.json` | writes the messages as [JSON](#json) to a file |

A band stands for its usual FT8 frequency:

| Band | 160m | 80m | 60m | 40m | 30m | 20m | 17m | 15m | 12m | 10m |
|---|---|---|---|---|---|---|---|---|---|---|
| kHz | 1840 | 3573 | 5357 | 7074 | 10136 | 14074 | 18100 | 21074 | 24915 | 28074 |

In the [release](https://github.com/Ulterior/express8rust/releases) the program is in the folder `examples/kiwi-sdr-skimmer`. From the source code:

```sh
cargo build --release -p kiwi-sdr-skimmer
target/release/kiwi-sdr-skimmer 20m --list examples/kiwi-sdr-skimmer/kiwi_receivers.txt --extra-deep --cty.dat
```

It uses some more libraries for the connection. They need a C compiler, which Rust on Linux needs anyway.

```
receiving 44.27.141.185:8073, 18100.000 kHz USB, -99 dBm
---- 10:14:00 UTC  44.27.141.185:8073  -103 dBm
101400    4   0.2  1047 ~  YO4GOU F6EXV IN94       France
101400    3   0.6  2018 ~  E21EIC GM0KMJ IO86      Scotland
101400  -10* -0.2  1179 ~  CQ RA2FCL KO04          Kaliningrad
```

The columns are the time (UTC), SNR in dB, time offset in s, audio frequency in Hz and the message, as in WSJT-X. A `*` after the SNR marks
what only `--extra-deep` found, and a `+` [expected messages](#expected-messages). With `--json` the objects have these fields in place of `file` and `index`:

| Field | Meaning |
|---|---|
| `time` | Start of the slot, UTC |
| `receiver`, `level_dbm`, `received` | Address of the receiver, level of its signal, and the part of the slot that arrived, 1 for all of it |
| `dial_khz`, `rf_khz` | Frequency of the receiver, and of the lowest tone of the signal |

**The delay.** The audio arrives late, often by more than a second, because of the receiver's buffer and the network. The program measures
this with the time offsets of the first messages and corrects it. It takes one or two slots after each change of the receiver.

**Expected messages.** With `--extra-deep` the program also looks for [messages that are expected](#expected-messages) from the last 2 minutes, and
marks them with a `+`. It forgets them when the receiver or the correction of the delay changes.

**Quiet receivers.** After 5 slots in a row without a message the program goes on to another receiver of the list, because
this one may have no antenna or hear nothing on this band. It does so with an address you give, too. To stay with your
address, use `--list` with an empty file.

**The list.** `kiwi_receivers.txt`, next to the program or in a folder above, holds 849 receivers, 36 of them with `https`. Without an address the program takes them
in random order, and so it does when you press Enter. If a receiver is full, does not answer or stops sending, it prints the error and goes on
to another one; an address you give is tried first. You can edit the list: one address per line.

| Option | Default | Meaning |
|---|---|---|
| `--depth N` | 3 | Depth, 1 to 3 |
| `--extra-deep` | off | As in the [decoder](#--extra-deep), and also looks for [expected messages](#expected-messages); needs depth 2 or 3 |
| `--json` | off | Print each message as a [JSON](#json) object |
| `--cty.dat`, `--cty.dat=FILE` | off | Add the [country of the caller](#country-of-the-caller) |
| `--user NAME` | `express8rust` | Shown to the owner in the list of users; your callsign is a good choice |
| `--password PW` | none | Only sent to the address you give |
| `--list FILE` | `kiwi_receivers.txt` | Another list; an empty file makes it stay with the address you give |
| `--cf HZ`, `--bw HZ` | 1500, 2400 | Centre and width of the received audio band |
| `--save FOLDER` | off | Also saves every slot as a WAV file. The folder has to exist |
| `--output FILE` | off | Also writes [everything](#the-log-file) to this file |

### The log file

`--output FILE` writes a log for looking at a run later; the screen stays the same. It has the settings, every connection and error,
and every slot with its messages. A new run adds to the file. Each line starts with the time (UTC) and its kind:

```
2026-12-29 03:39:45  note   connecting to 127.0.0.1:18712, chosen at random
2026-12-29 03:40:00  slot   receiver=127.0.0.1:18712 level=-80 received=1.00 delay=0.00 rms=1216 peak=9444 messages=6 decode_s=0.29 ready_s=0.3
2026-12-29 03:40:00  msg      -1    1.4 1717.8  13.8  1.00  SB0M IK8HEQ 73 | Italy
```

| Kind | Meaning |
|---|---|
| `start` | Version and settings, without the password |
| `note` | What the program also tells on the screen, such as a change of the receiver |
| `slot` | A slot: receiver, level in dBm, part that arrived, corrected delay in s, mean and highest sample value, number of messages, time for decoding, and how long after the end of the slot the messages were there |
| `msg` | A message: SNR in dB, with `*` if only `--extra-deep` found it and `+` if it was [expected](#expected-messages), time offset in s, audio frequency in Hz, `sync` and `qual` as in the [output of the decoder](#decoder-program) (with a `+`: how far it is above chance, in standard deviations, and the share of the symbols whose strongest tone is the right one), message, and with `--cty.dat` the country |
| `skip` | A slot that was not decoded, and why |

For `start` and `note` the time is that of the event, for the others the start of the slot. After each slot the file is written to the disk, so a
power cut costs one slot at most.

The computer's clock should be right to about a second. Many receivers limit the time per day for each user. It is a translation of the
[one in express8c](https://github.com/Ulterior/express8c#live-from-a-kiwisdr), which cannot use receivers with `https`. `source.rs` and
`connection.rs` are the connection to the receiver by itself, for your own program.

## Processors

On Intel and AMD processors, the file `.cargo/config.toml` lets the compiler use AVX2, which makes the decoder about 20%
faster. A program built like this needs an Intel processor from 2013 or an AMD one from 2015 on, and crashes on an older one.
For those, build it without:

```sh
RUSTFLAGS="-C target-cpu=x86-64" cargo build --release
```

Cargo only reads that file when you build in the folder of express8rust. To have AVX2 when you use the library, copy the file
into your own project. The results are the same in both cases.

The code also has vector instructions for ARM, but it has not been tried there.

## Tests

```sh
cargo test --release --workspace
```

The 54 recordings are decoded at each depth, with and without `--extra-deep` and `--refine-fix`, and compared with the output of express8c.
The messages, SNR, times and frequencies are the same. One of the sync strengths differs in the last digit.
Other tests cover every form of message, the countries, the programs and their exit codes. Tested on Linux x64, with and without AVX2.

## License and credits

Copyright (C) 2026 Leo, LY1H. License: [GPL v3](LICENSE), without any warranty.

express8rust is based on [express8c](https://github.com/Ulterior/express8c), which is based on
[express8](https://codeberg.org/hydrogen18/express8) by Eric Urban and, through it, on
[WSJT-X](https://wsjt.sourceforge.io) by Joe Taylor, K1JT, and the WSJT Development Group. The Fourier transforms are
those of [RustFFT](https://github.com/ejmahler/RustFFT). Copies and modified versions must keep the credits in
[NOTICE](NOTICE).
