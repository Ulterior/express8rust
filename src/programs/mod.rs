// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The command-line programs. They are not part of the interface of the library.

use std::fmt::Display;
use std::io::{self, Write};
use std::process::ExitCode;

use crate::constants::*;

pub mod decode;
pub mod encode;

/// Ends a program with a message and an exit code.
#[derive(Debug)]
pub struct Stop {
    code: i32,
    message: String,
}

impl Stop {
    fn new(code: i32, message: impl Display) -> Self {
        Self { code, message: message.to_string() }
    }
}

/// Turns the result of a program into its exit code. The message goes to standard error.
pub fn finish(result: Result<(), Stop>) -> ExitCode {
    let Err(stop) = result else { return ExitCode::from(EXIT_OK as u8) };
    let _ = writeln!(io::stderr(), "{}", stop.message);
    ExitCode::from(stop.code as u8)
}

/// Bytes as text: each one is a character. Files with callsigns and messages are read and written like this.
pub(crate) fn from_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}
fn to_latin1(text: &str) -> Vec<u8> {
    text.chars().map(|c| u8::try_from(c as u32).unwrap_or(b'?')).collect()
}
