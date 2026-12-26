# express8rust: FT8 decoder and encoder in Rust

express8rust decodes 15-second FT8 recordings, makes FT8 signals and draws spectrograms.
It is all Rust, with no `unsafe` code and no C libraries to install.

**New in 1.1: [`--extra-deep`](#--extra-deep)** (`extra_deep` in the library) decodes signals that are about 1 dB
weaker, and many more next to strong ones. In the 54 test recordings it finds 458 messages instead of 417.
[Known callsigns](#known-callsigns-apriori) now help with many more signals, too.

### Why strong signals were missed

It was a real bug, and WSJT-X's own code has it too. The search scores each frequency for signals starting near the normal
time, then checks only the best 1,000. The normal band has 1,217. A strong signal starting more than 0.4 s off scores very
badly there, so it could be among the 217 never checked. Since version 1.1.1 all of them are checked:

| Messages in the 54 test recordings | Before | Now |
|---|---|---|
| Depth 1 | 343 | 353 |
| Depth 2 | 403 | 417 |
| Depth 3 | 415 | 429 |
| Depth 2, `--extra-deep` | 444 | 458 |
| Depth 3, `--extra-deep` | 448 | 464 |

Every message found before is still found.
[More about it](https://github.com/Ulterior/express8c/blob/main/OPTIMIZATIONS.md#strong-signals-that-were-missed)

### Example and speed

![Spectrogram of a recording with 23 decoded messages](https://raw.githubusercontent.com/Ulterior/express8rust/main/docs/spectrogram.png)

**Decoding speed comparison** on 2 cores of an Intel Xeon server (virtual machine, 8 GB of memory, Linux x64):

| Project | Depth 1 ST | Depth 2 ST | Depth 3 ST | Depth 1 MT4 | Depth 2 MT4 | Depth 3 MT4 |
|---|---|---|---|---|---|---|
| [express8c](https://github.com/Ulterior/express8c) (C) | 15 ms | 36 ms | 87 ms | 9 ms | 22 ms | 52 ms |
| [express8js](https://github.com/Ulterior/express8js) (JavaScript, Node.js 22) | 126 ms | 302 ms | 669 ms | – | – | – |
| [express8net](https://github.com/Ulterior/express8net) (C#, .NET 10) | 45 ms | 96 ms | 202 ms | 25 ms | 54 ms | 114 ms |
| [express8java](https://github.com/Ulterior/express8java) (Java 21) | 71 ms | 132 ms | 221 ms | 38 ms | 74 ms | 123 ms |
| [express8rust](https://github.com/Ulterior/express8rust) (Rust) | 18 ms | 39 ms | 78 ms | 11 ms | 24 ms | 45 ms |

ST is 1 thread and MT4 is 4 threads, which share the 2 cores here. The times are averages per 15-second recording over the
54 test recordings, for the decoding alone, once the program has warmed up. express8js always uses 1 thread.

express8c 1.3, express8js 1.2 and express8net 1.2 find more messages than the others: 430 instead of 417 at depth 2 and 447 instead of 429 at depth 3.

With `--extra-deep`, which finds more messages (in express8rust 458 instead of 417 at depth 2, and 464 instead of 429 at depth 3; express8c 1.3, express8js 1.2 and express8net 1.2 find 481 and 494):

| Project | Depth 2 ST | Depth 3 ST | Depth 2 MT4 | Depth 3 MT4 |
|---|---|---|---|---|
| [express8c](https://github.com/Ulterior/express8c) (C) | 94 ms | 146 ms | 57 ms | 85 ms |
| [express8js](https://github.com/Ulterior/express8js) (JavaScript, Node.js 22) | 773 ms | 1251 ms | – | – |
| [express8net](https://github.com/Ulterior/express8net) (C#, .NET 10) | 217 ms | 307 ms | 124 ms | 169 ms |
| [express8java](https://github.com/Ulterior/express8java) (Java 21) | 312 ms | 529 ms | 172 ms | 290 ms |
| [express8rust](https://github.com/Ulterior/express8rust) (Rust) | 91 ms | 176 ms | 53 ms | 99 ms |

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
that can be copied to other computers with the same system. Always build with `--release`: without it the decoder is many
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

To decode several recordings at once, use a decoder for each. See also [Threads](#threads).

### Known callsigns (`apriori`)

When you wait for an answer, most of the next message is known already. With `apriori` the decoder uses that to
find weaker signals near `qso_frequency`. In a test with 240 signals at -22.5 dB it decoded 138 instead of 5, and
together with `extra_deep` 215 instead of 94.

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

### Other members

| Member | Does |
|---|---|
| `encode(message, frequency, sample_rate)` | The audio of a message: 12.64 s, from -1 to 1. Start it 0.5 s after the slot boundary. |
| `tones(message)` | The 79 tones, 0 to 7 |
| `Wav::read(path)`, `Wav::parse(&bytes)` | Reads a mono 16-bit WAV file |
| `Wav::create(sample_rate, &channels)` | Makes the bytes of a 16-bit WAV file, one list of samples per channel |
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
express8rust-decode <wav> [depth] [hashtable_file] [--png[=FILE]] [--extra-deep] [--threads N]
```

| Argument | Default | Meaning |
|---|---|---|
| `<wav>` | required | Recording to decode: mono, 16-bit, 12000 samples per second |
| `depth` | 1, or 2 with `--extra-deep` | 1, 2 or 3: how hard to search, see [Depth](#depth) |
| `hashtable_file` | none | Remembers callsigns between runs, see [Hashed callsigns](#hashed-callsigns) |
| `--png` | off | Draw a [spectrogram](#spectrogram) next to the WAV, with the extension `.png` |
| `--png=FILE` | off | Draw it to `FILE` |
| `--extra-deep` | off | Decode weaker signals; takes longer, see [below](#--extra-deep) |
| `--threads N` | 4 | Number of [threads](#threads) |

The `--` options can stand anywhere. The others go by position, so to give a callsign file you must also give
the depth. **The default depth of the program is 1 (`Fast`), that of the library is `Normal`.**

One line per message goes to standard output, after a header line. The columns are the members of `Message`;
`dr` is `time_offset`, `nap` is `apriori_type` and `qual` is `quality`. At most 128 messages are printed. The line
`elapsed ...` and all error messages go to standard error.

### Depth

| Depth | How it works | Decodes in the 54 test recordings | 1 thread | 4 threads |
|---|---|---|---|---|
| 1, `Fast` | One stage, basic error correction | 353 | 18 ms | 11 ms |
| 2, `Normal` | Three stages, stronger error correction | 417 | 39 ms | 24 ms |
| 3, `Deep` | As 2, but also tries weaker candidates and harder error correction | 429 | 78 ms | 45 ms |
| 2 `--extra-deep` | As 2, and follows the phase of the signals, see [below](#--extra-deep) | 458 | 91 ms | 53 ms |
| 3 `--extra-deep` | As 3, follows the phase too, and searches one more round | 464 | 176 ms | 99 ms |

The times are averages per recording for the decoding alone, measured like those at the top.

### `--extra-deep`

Decodes signals that are about 1 dB weaker, and many more next to strong ones, but takes a bit more than twice as long.
The normal soft decisions compare tones within groups of up to 3 symbols. With this option the decoder follows the phase
and strength of a signal through all 79 symbols. It also refines the timing of the signals that it subtracts, and at
depth 3 it repeats the later stages once more, in another way, to find what is left.

Synthetic signals at depth 2, each decoded with and without the option:

| | Without | `--extra-deep` | Gain |
|---|---|---|---|
| Plain noise | 46.5% | 66.6% | +1.2 dB |
| Slow fading | 73.3% | 81.0% | +1.1 dB |
| Fast fading | 72.7% | 78.6% | +0.8 dB |
| Drift up to ±2 Hz | 58.9% | 69.3% | +0.8 dB |
| Noise pulses | 69.8% | 79.1% | +1.3 dB |
| Next to a strong signal | 65.2% | 79.2% | – |
| Busy band | 69.1% | 75.3% | – |

- In the 54 test recordings it finds 42 more messages at depth 2 and loses 1. At depth 3 it finds 35 more and loses
  none.
- It works at depth 2 and 3. If you give no depth, the program uses depth 2.
- It can lose a signal that the normal decoder finds, but that is rare: of 37,244 synthetic signals it gained 4,085 and
  lost 36.
- False decodes in 2,550 synthetic recordings: 9 at depth 2 instead of 3, and 13 at depth 3 instead of 9. In 6,000
  recordings of noise alone there were none.
- `--refine-fix` of version 1.0 (`refine_fix` in the library) still works by itself. It is the last part of
  `--extra-deep` at depth 3.

The synthetic signals were measured with the C version, which gives the same results in all 54 test recordings. Its
[OPTIMIZATIONS.md](https://github.com/Ulterior/express8c/blob/main/OPTIMIZATIONS.md#extra-deep-decoding) has the method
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
| 1 | The WAV file cannot be opened or has the wrong format |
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
cargo test --release
```

The 54 recordings are decoded at each depth, with and without `--extra-deep` and `--refine-fix`, and compared with the output of express8c 1.2.1.
The messages, SNR, times and frequencies are the same. One of the sync strengths differs in the last digit.
Other tests cover every form of message, the programs and their exit codes. Tested on Linux x64, with and without AVX2.

## License and credits

Copyright (C) 2026 Leo, LY1H. License: [GPL v3](LICENSE), without any warranty.

express8rust is based on [express8c](https://github.com/Ulterior/express8c), which is based on
[express8](https://codeberg.org/hydrogen18/express8) by Eric Urban and, through it, on
[WSJT-X](https://wsjt.sourceforge.io) by Joe Taylor, K1JT, and the WSJT Development Group. The Fourier transforms are
those of [RustFFT](https://github.com/ejmahler/RustFFT). Copies and modified versions must keep the credits in
[NOTICE](NOTICE).
