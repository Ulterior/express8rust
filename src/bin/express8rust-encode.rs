// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Command-line encoder: one message, or many from a file, as a WAV file. An existing file is never overwritten.

use std::{env, io, process};

fn main() -> process::ExitCode {
    use express8rust::programs::{encode, finish};
    finish(encode::run(env::args().skip(1), &mut io::stdin(), &mut io::stdout(), &mut io::stderr()))
}
