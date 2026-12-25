// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Command-line decoder: a WAV file of 15 s in, one line per message out.

use std::{env, io, process};

fn main() -> process::ExitCode {
    use express8rust::programs::{decode, finish};
    finish(decode::run(env::args().skip(1), &mut io::stdout(), &mut io::stderr()))
}
