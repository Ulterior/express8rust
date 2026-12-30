// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! All constants of this program.

use express8rust::SLOT_SAMPLES;

// ==== command line ===========================================================

pub const OPT_HELP_LONG: &str = "--help";
pub const OPT_HELP_SHORT: &str = "-h";
pub const OPT_DEPTH: &str = "--depth";
pub const OPT_EXTRA_DEEP: &str = "--extra-deep";
pub const OPT_JSON: &str = "--json";
pub const OPT_CTY: &str = "--cty.dat";                  // add the country of the caller, ...
pub const OPT_CTY_FILE: &str = "--cty.dat=";            //   ... from another file
pub const OPT_LIST: &str = "--list";
pub const OPT_USER: &str = "--user";
pub const OPT_PASSWORD: &str = "--password";
pub const OPT_CENTRE: &str = "--cf";
pub const OPT_WIDTH: &str = "--bw";
pub const OPT_SAVE: &str = "--save";
pub const OPT_OUTPUT: &str = "--output";
pub const FREQ_CHARACTERS: &str = "0123456789.";
// the usual FT8 frequencies of the bands a KiwiSDR receives, in kHz
pub const BANDS: [(&str, f64); 10] = [("160m", 1840.0), ("80m", 3573.0), ("60m", 5357.0), ("40m", 7074.0), ("30m", 10136.0),
    ("20m", 14074.0), ("17m", 18100.0), ("15m", 21074.0), ("12m", 24915.0), ("10m", 28074.0)];
pub const BAND_EXAMPLE: &str = "20m";
pub const FREQ_EXAMPLE: f64 = 14074.0;
pub const FREQ_MIN: f64 = 100.0;
pub const FREQ_MAX: f64 = 32000.0;
pub const DEPTH_FAST: i32 = 1;
pub const DEPTH_NORMAL: i32 = 2;
pub const DEPTH_DEEP: i32 = 3;
pub const CENTRE_DEFAULT: i32 = 1500;                   // Hz above the dial frequency
pub const WIDTH_DEFAULT: i32 = 2400;
pub const WIDTH_MIN: i32 = 100;
pub const PASSBAND_MAX: i32 = 6000;                     // half the sample rate
pub const USER_DEFAULT: &str = "express8rust";          // shown in the receiver's list of users

pub const EXIT_BAD_INPUT: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
pub const EXIT_INTERRUPTED: i32 = 130;                  // after a second Ctrl+C

// ==== files and output =======================================================

pub const LIST_FILE: &str = "kiwi_receivers.txt";       // these two are next to the program, or in a folder above
pub const CTY_FILE: &str = "cty.dat";
pub const COMMENT: char = '#';                          // starts a comment in the list
pub const MESSAGE_WIDTH: usize = 22;                    // of the message, before the country
pub const EXTRA_DEEP_MARK: &str = "*";                  // after the SNR of a message that only --extra-deep finds
pub const EXPECTED_MARK: &str = "+";                    // after the SNR of a message that was only found because it was expected
pub const LOG_KIND_WIDTH: usize = 5;                    // of the kind of a line in the file of --output

// ==== times ==================================================================

pub const STEP_MS: u64 = 100;                           // wait at most this long for the network
pub const POLL_MS: u64 = 20;                            // the same in the thread of a connection, which also sends
pub const KEEPALIVE_MS: u64 = 1000;
pub const CONNECT_MS: u64 = 30000;                      // lookup, connection and login
pub const CONNECT_LIST_MS: u64 = 10000;                 //   ... with others left to try
pub const STALL_MS: u64 = 10000;                        // no audio for this long: reconnect
pub const CLOSE_MS: u64 = 1000;                         // for saying goodbye
pub const BACKOFF_MIN_MS: u64 = 2000;                   // pauses between attempts, doubled each time
pub const BACKOFF_MAX_MS: u64 = 60000;
pub const ADDRESS_MS: u64 = 5000;                       // the receiver looks up its own address
pub const BUSY_MS: u64 = 30000;                         // the receiver is full or down
pub const UPDATE_MS: u64 = 60000;                       // the receiver updates its database
pub const REDIRECT_MS: u64 = 2000;
pub const MOVE_ON_MS: u64 = 1000;                       // before the next receiver of the list
pub const PASS_MS: u64 = 60000;                         // before the list is tried again
pub const MS_PER_S: u64 = 1000;
pub const HZ_PER_KHZ: f64 = 1000.0;
pub const SECONDS_PER_DAY: u64 = 86400;
pub const MAX_REDIRECTS: i32 = 6;

pub const THREADS_MAX: usize = 4;                       // of the decoder
pub const QUIET_SLOTS: i32 = 5;                         // after so many slots without a message it goes on to another receiver

// timing of the audio, see source.rs
pub const RATE_SPREAD: f64 = 100.0;                     // samples/s; other rates than 12000 are not supported
pub const GAP_S: f64 = 1.0;                             // all of a window later than this: audio is missing ...
pub const DRIFT_S: f64 = 0.01;                          //   ... or than this: the receiver's clock is slow
pub const WINDOW_MS: u64 = 3000;
pub const SLIP_S: f64 = 0.2;                            // within a slot, corrections up to this wait for the next one
pub const FLUSH_S: f64 = 3.0;                           // a slot is closed this long after its end
pub const SLOT_SECONDS: f64 = 15.0;
pub const COVER_MIN: usize = SLOT_SAMPLES/4*3;          // samples of a slot that have to be there
pub const COVER_FULL: f64 = 0.995;                      // part from which on it counts as complete
pub const SLOTS_WAITING: usize = 2;                     // slots that wait to be decoded

// the delay of a receiver, from the time offsets of the messages
pub const DELAY_MESSAGES: usize = 5;                    // needs this many ...
pub const DELAY_KEEP: usize = 50;                       //   ... and uses the last ones
pub const DELAY_STEP: f64 = 0.1;                        // s; smaller changes are not made
pub const DELAY_MAX: f64 = 5.0;
pub const DELAY_EMPTY: i32 = 2;                         // after so many slots without a message ...
pub const DELAY_GUESS: f64 = 2.5;                       //   ... it tries this, as the decoder finds nothing that is later

// ==== protocol ===============================================================

pub const SCHEMES: [(&str, bool); 4] = [("http://", false), ("https://", true), ("ws://", false), ("wss://", true)];
pub const KIWI_PORT: u16 = 8073;
pub const HTTP_PORT: u16 = 80;
pub const HTTPS_PORT: u16 = 443;
pub const PORT_DIGITS: usize = 5;
pub const RANGE_DEFAULT: f64 = 30000.0;                 // kHz, highest frequency of a receiver
pub const MESSAGE_MAX: usize = 1 << 20;                 // bytes; no receiver sends more at a time
pub const TAG_LEN: usize = 3;                           // "SND" or "MSG"
pub const SND_HEADER: usize = 7;                        // flags, sequence number, S-meter
pub const FLAG_STEREO: u8 = 0x08;
pub const FLAG_ADPCM: u8 = 0x10;
pub const FLAG_LITTLE: u8 = 0x80;                       // little-endian samples
pub const METER_SCALE: f64 = 0.1;                       // S-meter in dBm
pub const METER_ZERO: f64 = -127.0;

// IMA ADPCM
pub const ADPCM_STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97,
    107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428,
    4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350,
    22385, 24623, 27086, 29794, 32767];
pub const ADPCM_MOVES: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
