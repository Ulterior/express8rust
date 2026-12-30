// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Every constant of the library and the programs, in one place. Changing a value in groups 1, 2, 4 or 5 breaks
//! compatibility with FT8; one in group 3 changes what is decoded.

#![allow(clippy::excessive_precision)]                 // the coefficients are kept as published

// ==== 1  FT8 protocol ========================================================

// LDPC (174,91) code
pub const LDPC_N: usize = 174;                          // bits of a codeword
pub const LDPC_K: usize = 91;                           // information bits: MSG_BITS + CRC_BITS
pub const LDPC_M: usize = 83;                           // parity bits
pub const BIT_CHECKS: usize = 3;                        // parity checks of each bit
pub const CHECK_BITS: usize = 7;                        // bits of each parity check (some have 6)
pub const MSG_BITS: usize = 77;
pub const CRC_BITS: usize = 14;
pub const CRC_POLYNOMIAL: u32 = 0x2757;                 // without its highest term
pub const CRC_INPUT_BITS: usize = 82;                   // the message and 5 zeros

// the 79 symbols: Costas 7, data 29, Costas 7, data 29, Costas 7
pub const SYMBOLS: usize = 79;
pub const DATA_SYMBOLS: usize = 58;
pub const COSTAS: [usize; COSTAS_LEN] = [3, 1, 4, 0, 6, 5, 2];
pub const COSTAS_LEN: usize = 7;
pub const COSTAS_ARRAYS: usize = 3;
pub const COSTAS_STEP: usize = 36;                      // symbols from one Costas array to the next

// 8-FSK with Gaussian shaping
pub const TONES: usize = 8;
pub const SYMBOL_BITS: usize = 3;                       // bits per data symbol
pub const GRAY_MAP: [usize; TONES] = [0, 1, 3, 2, 5, 6, 4, 7];
pub const BAUD: f32 = 6.25;                             // symbols per second, and Hz between tones
pub const GFSK_BT: f64 = 2.0;                           // bandwidth-time product of the pulse
pub const PULSE_SYMBOLS: usize = 3;                     // symbols that a pulse extends over
pub const RAMP_FRACTION: usize = 8;                     // 1/8 symbol of fade-in and fade-out
pub const NOMINAL_START: f32 = 0.5;                     // s: a signal starts this long after the slot

// ==== 2  audio and transforms ================================================

pub const SAMPLE_RATE: usize = 12000;
pub const SLOT_SAMPLES: usize = 180000;                 // 15 s
pub const SYMBOL_SAMPLES: usize = 1920;                 // SAMPLE_RATE/BAUD
pub const SIGNAL_SAMPLES: usize = SYMBOLS*SYMBOL_SAMPLES;

// candidates are demodulated at 200 samples per second
pub const DOWN: usize = 60;                             // SAMPLE_RATE/200
pub const DOWN_RATE: usize = SAMPLE_RATE/DOWN;
pub const DOWN_SYMBOL: usize = 32;                      // samples per symbol
pub const DOWN_FFT: usize = 3200;                       // 16 s
pub const DOWN_SAMPLES: usize = 2812;                   // samples used; later ones count as empty
pub const TAPER_BINS: usize = 100;                      // tapered bins at each edge of the band
pub const BAND_BELOW: f32 = 1.5;                        // the band cut out for a signal, in tones
pub const BAND_ABOVE: f32 = 8.5;                        //   below and above its lowest tone

// spectra for the sync search and the noise baseline
pub const SPEC_FFT: usize = 3840;                       // 2*SYMBOL_SAMPLES
pub const SPEC_BINS: usize = 1920;
pub const SPEC_DF: f32 = 3.125;                         // Hz per bin
pub const SYMBOL_STEPS: usize = 4;                      // spectra per symbol
pub const SPEC_STEP: usize = SYMBOL_SAMPLES/SYMBOL_STEPS;
pub const SYNC_SPECTRA: usize = 372;                    // (SLOT_SAMPLES - SYMBOL_SAMPLES)/SPEC_STEP + 1
pub const BASE_SPECTRA: usize = 92;                     // for the baseline: half-overlapped
pub const SPEC_SCALE: f32 = 1.0/90000.0;
pub const WINDOW_SCALE: f32 = 300.0;
pub const NUTTALL: [f64; 4] = [0.3635819, -0.4891775, 0.1365995, -0.0106411];

// spectrum of the whole recording: 16 s, 1/16 Hz per bin
pub const BAND_FFT: usize = 192000;
pub const BAND_BLOCK: usize = 16;                       // bins per block (1 Hz) of the change record
pub const BAND_MAX_BIN: usize = 80384;                  // bins kept (5024 Hz; the band ends below)
pub const BAND_BLOCKS: usize = BAND_MAX_BIN/BAND_BLOCK;
pub const BAND_ALIGN: usize = 256;                      // the kept band starts and ends at multiples

// signal subtraction
pub const FILTER_LEN: usize = 4000;                     // length of the low-pass filter
pub const SUB_BLOCK: usize = 16;                        // its output is computed every 16th sample
pub const SUB_BLOCKS: usize = SIGNAL_SAMPLES/SUB_BLOCK;
pub const FILTER_LEN_LONG: usize = 9600;                // the same in the second stage of extra_deep
pub const TOGETHER_NEAR: f32 = 50.0;                    // Hz: stations closer than this overlap; their amplitudes are found together, ...
pub const TOGETHER_STEP: usize = 64;                    //   ... at every 64th sample, ...
pub const TOGETHER_TASK: usize = 64;                    //   ... this many points per task, ...
pub const TOGETHER_ROUNDS: usize = 15;                  //   ... in this many rounds, ...
pub const TOGETHER_DAMP: f32 = 0.01;                    //   ... a little too small, in case two of them are hardly different
pub const TOGETHER_LEAST: f32 = 1e-4;                   // less of the filter's window than this is none
pub const PHASE_BLOCK: usize = 32;                      // samples per phase block
pub const TRIALS: usize = 3;                            // start times compared by the refinement
pub const TRIAL_STEP: i32 = 90;                         // samples between them
pub const TRIAL_FFT: usize = 45000;                     // half the real FFT that measures the rest
// the corrected refinement measures only the band of the signal, which a filter cuts out
pub const ZOOM: usize = 15;                             // its output is needed at every 15th sample. It is a sum of as many ...
pub const ZOOM_ORDER: usize = 3;                        //   ... this many times over
pub const ZOOM_ROW: usize = 16;                         // a block of samples and one more, for whole vectors
pub const ZOOM_FFT: usize = SLOT_SAMPLES/ZOOM;          // of that output
pub const ZOOM_GAINS: usize = 480;                      // bins from the middle of the band to its ends, and some more

// ==== 3  decoder settings ====================================================

pub const DEPTH_FAST: i32 = 1;
pub const DEPTH_NORMAL: i32 = 2;
pub const DEPTH_DEEP: i32 = 3;

// the middle stage uses the first 13.5 s of the audio
pub const MIDDLE_SAMPLES: usize = 47*3456;
pub const EARLY_MAX_DT: f32 = 0.396;                    // s: later signals are not complete at the middle stage
pub const PASSES_FAST: usize = 2;                       // passes per stage at depth 1 ...
pub const PASSES_FULL: usize = 3;                       //   ... and at depths 2 and 3
pub const TRIED_TRACKER: i32 = 8;                       // added to the depth for failed candidates that were tried with the tracker
pub const MAX_PASSES: usize = 18;                       // searches per recording

// band searched, Hz
pub const BAND_LOW: i32 = 200;
pub const BAND_HIGH: i32 = 4000;
pub const BAND_LOW_LIMIT: i32 = 100;                    // the decoder cannot go beyond these
pub const BAND_HIGH_LIMIT: i32 = 4910;
pub const BAND_MIN_WIDTH: i32 = 100;
pub const BAND_MARGIN_LOW: i32 = 20;                    // spectrum kept beyond the band
pub const BAND_MARGIN_HIGH: i32 = 70;
pub const QSO_FREQ: i32 = 1500;                         // tried first ...
pub const QSO_NEAR: f32 = 10.0;                         //   ... with everything this near to it

// sync search: lags in spectra (1/4 symbol)
pub const SYNCMIN_EARLY: f32 = 2.0;                     // threshold for candidates
pub const SYNCMIN_NORMAL: f32 = 1.6;
pub const SYNCMIN_DEEP: f32 = 1.3;
pub const SYNCMIN_TRACK: f32 = 1.3;                     // with the channel tracker
pub const SYNC_LAG_MAX: i32 = 62;
pub const SYNC_LAG_NEAR: i32 = 10;
pub const SYNC_LAG_START: i32 = 12;                     // lag 0 is a start 0.5 s into the slot
pub const SYNC_PERCENTILE: f32 = 0.40;                  // the bin that stands for no signal
pub const MAX_CANDIDATES: usize = 600;                  // candidates of a pass, without duplicates
pub const DUP_FREQ: f32 = 4.0;                          // two candidates nearer than this in Hz ...
pub const DUP_TIME: f32 = 0.04;                         //   ... and s are one

// one candidate
pub const TIME_SEARCH: i32 = 10;                        // 5 ms steps, first search ...
pub const TIME_REFINE: i32 = 4;                         //   ... and second
pub const FREQ_OFFSETS: usize = 11;                     // frequency offsets tried ...
pub const FREQ_STEP: f32 = 0.5;                         //   ... this far apart in Hz
pub const FREQ_SEARCH: f32 = 2.5;                       // the largest one
pub const SYNC_REJECT: usize = 6;                       // with at most this many good sync symbols a
                                                        // candidate is given up
pub const SYNC_WEAK: usize = 10;                        // with at most this many it needs SNR_MIN
pub const LLR_SETS: usize = 4;                          // sets of soft bits: 1, 2, 3 symbols, ratios
pub const LLR_SCALE: f32 = 2.83;
// Second try of a signal that did not decode, a little beside the best time and frequency of its sync symbols: steps (time,
// frequency) of 5 ms and of SECOND_TRY_HZ. The first SECOND_TRIES at depth 2, all at depth 3.
pub const SYNC_SECOND_TRY: usize = 10;                  // least number of good sync symbols
pub const SECOND_TRIES: usize = 4;
pub const SECOND_TRY_HZ: f32 = 0.25;
pub const SECOND_TRY_STEPS: [(i32, i32); 8] = [(-1, 0), (1, 0), (0, -1), (0, 1), (-2, 0), (2, 0), (0, -2), (0, 2)];
pub const LLR_LIMIT: f32 = 3.0e38;                      // anything larger is no number
pub const MAX_HARD_ERRORS: i32 = 36;
pub const SNR_MIN: f32 = -24.0;                         // dB
pub const SNR_BANDWIDTH_DB: f32 = 27.0;                 // from a tone's bandwidth to 2500 Hz
pub const SNR_NOISE_SCALE: f32 = 3.0e6;
pub const SNR_RATIO_MIN: f32 = 0.1;                     // below this ...
pub const SNR_RATIO_FLOOR: f32 = 0.001;                 //   ... the ratio counts as this
pub const QUAL_SCALE: f32 = 60.0;                       // quality = 1 - (errors + distance)/60
pub const REUSE_CHANGE: f64 = 1e-8;                     // a failed candidate is tried again if its band
                                                        // changed by more than this share of its energy, ...
pub const REUSE_CHANGE_DEEP: f64 = 1e-4;                //   ... beyond depth 2 ...
pub const REUSE_CHANGE_LAST: f64 = 1e-2;                //   ... and in the last stage of extra_deep

// noise baseline
pub const BASE_SEGMENTS: usize = 10;
pub const BASE_PERCENTILE: usize = 10;
pub const BASE_TERMS: usize = 5;                        // of the polynomial
pub const BASE_POINTS: usize = 1000;
pub const BASE_RAISE_DB: f32 = 0.65;
pub const BASE_REF_DB: f32 = 40.0;
pub const FIT_MIN_POWER: f64 = 1e-20;                 // a term is left out if its mean square over the
                                                        // points is no more than this

// belief propagation
pub const BP_MAX_ITER: usize = 30;
pub const BP_STALL: usize = 5;                          // give up after this many rounds without gain
pub const BP_MIN_ITER: usize = 10;                      //   ... but not before this one
pub const BP_MIN_CHECKS: usize = 15;                    //   ... nor with so few checks unsatisfied

pub const BP_LEARNT: usize = 6;                         // the round that tells the channel tracker what it has
                                                        // learnt. If it does not converge, later ones are chaotic:
                                                        // rounding would change the messages

// ordered-statistics decoding
pub const OSD_TRIES_DEEP: usize = 2;                    // sums of belief propagation tried at depth 3 ...
pub const OSD_MAX_TRIES: usize = 3;                     //   ... and with the channel tracker, too
pub const OSD_PIVOT_EXTRA: usize = 20;                  // columns past LDPC_K searched for a pivot
pub const OSD_TEST_BITS: usize = 40;                    // parity bits looked at first ...
pub const OSD_MAX_ERRORS: u32 = 12;                     //   ... and the most errors allowed in them
pub const OSD_HASH_BITS: usize = 14;                    // parity bits hashed to find triples

// channel tracker, see tracker.rs. The gain of the channel is one of TRACK_LEVELS amplitudes and TRACK_PHASES phases.
pub const TRACK_PHASES: usize = 16;
pub const TRACK_LEVELS: usize = 3;
pub const TRACK_OFFSET: f64 = 0.2;                      // one frequency offset: radians per symbol, 0.2 Hz
// Models of the channel: with fast fading, slow fading, a phase that says next to nothing, and no fading.
pub const TRACK_FAST_STEP: f32 = 0.8;                   // how much the phase wanders per symbol: standard deviation ...
pub const TRACK_SLOW_STEP: f32 = 0.4;
pub const TRACK_LOOSE_STEP: f32 = 3.0;
pub const TRACK_STEADY_STEP: f32 = 0.2;
pub const TRACK_FAST_STAY: f32 = 0.5;                   //   ... and the probability that the amplitude stays
pub const TRACK_SLOW_STAY: f32 = 0.7;
pub const TRACK_LOOSE_STAY: f32 = 0.5;
pub const TRACK_SLOW_OFFSETS: i32 = 1;                  // frequency offsets each way
pub const TRACK_STEADY_OFFSETS: i32 = 5;
pub const TRACK_TAP_MIN: f64 = 1e-4;                    // less likely steps are left out
pub const TRACK_ROUNDS: usize = 2;                      // rounds with what the error correction has learnt ...
pub const TRACK_FEEDBACK: f32 = 0.8;                    //   ... and the share of it that is used
pub const TRACK_FEEDBACK_MAX: f32 = 8.0;
pub const TRACK_KNOWN: f32 = 20.0;                      // log-likelihood ratio of a bit that is known a priori
pub const TRACK_OSD_TRIES: usize = 2;
pub const TRACK_TRIES: usize = 3;                       // second tries, as above: at depth 2; all of these at depth 3
pub const TRACK_TRY_STEPS: [(i32, i32); 10] = [(-1, 0), (1, 0), (-2, 0), (2, 0), (-3, 0), (3, 0), (0, -1), (0, 1), (0, -2), (0, 2)];
pub const TRACK_UNLIKELY: f32 = 5.0;                    // models this much (e^5) less likely than the best are left out
pub const TRACK_SNR_MIN: f32 = 0.5;                     // signal to noise in a tone is taken as at least this ...
pub const TRACK_SNR_MAX: f32 = 40.0;                    //   ... and at most this
pub const TRACK_LOG_MIN: f32 = -80.0;                   // logarithm of the least likelihood of a symbol
// The numbers of the tracker have to stay above the least normal one, 1e-38, below which processors are very slow. So the
// likelihoods, which go down to e^-80, are multiplied by a power of 2, and gains that are less likely than this are left out.
pub const TRACK_SCALE: f32 = (1u128 << 110) as f32;
pub const TRACK_GAIN_MIN: f32 = 1e-32;
pub const TRACK_PULSE: f32 = 2.2;                       // a symbol with this many times the usual noise was hit by a pulse
pub const TRACK_WEAK_TONES: f32 = 6.4;                  // mean noise of the tones but the strongest, in units of one tone
pub const TRACK_TONE_NOISE_MIN: f32 = 0.8;              // least noise of one tone, relative to the mean
// A signal that does not decode is tried again as if other stations were in the way: with some tones that are hit by them,
// then with other noise in each tone, then with both.
pub const TRACK_HIT: f32 = 0.05;                        // share of the tones that are hit ...
pub const TRACK_HIT_NOISE: f32 = 5.0;                   //   ... and their noise, relative to the usual
pub const TRACK_CALM: f32 = 0.7;                        // the noise of a tone is the mean of this share of its powers, the weakest ...
pub const TRACK_UNEVEN_MIN: f32 = 0.3;                  //   ... but at least this, relative to the mean of the tones
// what a candidate has to reach: log of its probability against noise alone
pub const TRACK_QUICK: f32 = 15.0;                      // in the quick test
pub const TRACK_FIRST: f32 = 12.0;                      // with the first model
pub const TRACK_ALL: f32 = 25.0;                        // with all models
// A message with many errors has to explain the recording better than chance, less a margin, as no model of the channel is
// exact: this much, and this share of the evidence for a signal.
pub const TRACK_CHECK_ERRORS: i32 = 24;
pub const TRACK_CHECK_SLACK: f32 = 10.0;
pub const TRACK_CHECK_SHARE: f32 = 0.01;
// Some kinds of message are rare on the air, but random bits are often one: /R at a callsign, /P at both, R with a locator, the
// contest messages, a callsign of 11 characters. Free text and telemetry can be any bits. These are checked from fewer errors on,
// and have to be better than chance by this much.
pub const TRACK_CHECK_ERRORS_RARE: i32 = 16;
pub const TRACK_CHECK_LEAST_RARE: f32 = 5.0;
pub const TRACK_CHECK_LEAST_TEXT: f32 = 0.0;
// What the soft bits of the tracker have to promise, or the ordered-statistics decoding is left out: their information in bits, of
// which a message needs 91, less the fewest failed checks of belief propagation. The least with which a message was found in 861
// busy slots is given behind.
pub const TRACK_LEAST_FIRST: f32 = -15.0;               // in the first round: -8
pub const TRACK_LEAST_ROUNDS: f32 = 5.0;                // in the first round, for more rounds: 11
pub const TRACK_LEAST_LAST: f32 = 8.0;                  // in the last round: 15
pub const TRACK_LEAST_OTHERS: f32 = 45.0;               // in the first round, to try those of the decoder without the tracker, too
pub const OSD_LEAST_MORE: f32 = 12.0;                   // for more than the first set of sums from belief propagation
pub const INFORMATION_STEPS: usize = 16;                // table of the information in a soft bit: steps for 1 ...
pub const INFORMATION_SIZE: usize = 256;                //   ... and all of them

// a-priori decoding: the types of known message
pub const AP_CQ: i32 = 1;                               // CQ ??? ???
pub const AP_MYCALL: i32 = 2;                           // MyCall ??? ???
pub const AP_BOTH_CALLS: i32 = 3;                       // MyCall DxCall ???
pub const AP_RRR: i32 = 4;                              // MyCall DxCall RRR
pub const AP_73: i32 = 5;
pub const AP_RR73: i32 = 6;                             // sent as a locator, as most programs do
pub const AP_RR73_REPORT: i32 = 7;                      // sent as a report, as WSJT-X does from version 3.3 on; counts
                                                        // as AP_RR73
/// The types tried in each state of a contact.
pub const AP_TYPES: [&[i32]; 6] = [
    &[AP_CQ, AP_MYCALL], &[AP_MYCALL, AP_BOTH_CALLS], &[AP_MYCALL, AP_BOTH_CALLS], 
    &[AP_BOTH_CALLS, AP_RRR, AP_73, AP_RR73, AP_RR73_REPORT], &[AP_BOTH_CALLS, AP_RRR, AP_73, AP_RR73, AP_RR73_REPORT],
    &[AP_BOTH_CALLS, AP_CQ, AP_MYCALL],
];
pub const AP_WIDTH: f32 = 75.0;                         // Hz around the QSO frequency
pub const AP_LLR_GAIN: f32 = 1.01;
pub const AP_CALL_BITS: usize = 29;                     // a callsign and its /R or /P
pub const AP_DUMMY_CALL: &str = "KA1ABC";               // stands for an unknown second callsign

// Expected messages, see memory.rs: what the stations of the last slots have sent, or would send next, is compared with what is left of
// the audio
pub const MEMORY_SLOTS: i64 = 8;                        // slots back
pub const MEMORY_ANSWERS: i64 = 3;                      //   ... and for messages that ask for an answer
pub const MEMORY_STATIONS: usize = 600;                 // looked for in a slot
pub const MEMORY_PARTNERS: usize = 4;                   // whom a station has called, its last ones
pub const MEMORY_TEXTS: usize = 2048;                   // expected of a station
pub const MEMORY_NEAR: f32 = 10.0;                      // Hz: a station heard at two places further apart than this sends two signals
pub const MEMORY_DF: i32 = 4;                           // it is looked for around its last place, this many steps each way in frequency ...
pub const MEMORY_DT: i32 = 4;                           //   ... and in time ...
pub const MEMORY_HZ: f32 = 0.5;                         //   ... of 0.5 Hz and 5 ms, ...
pub const MEMORY_COARSE: usize = 2;                     //   ... first only at every second one
pub const MEMORY_GROUPS: usize = 4;                     // the amplitudes of 1, 2, 4 and 8 symbols are added before they are squared
pub const MEMORY_CAP: f32 = 12.0;                       // the most that one group can count, in units of the noise
pub const MEMORY_CHANCE: usize = 64;                    // random messages that show what chance reaches ...
pub const MEMORY_CHANCE_COARSE: usize = 16;             //   ... and in the first look
pub const MEMORY_SEED: u32 = 12345;
pub const RANDOM_FACTOR: u32 = 1103515245;
pub const RANDOM_STEP: u32 = 12345;
pub const MEMORY_SPREAD_MIN: f64 = 1e-3;
pub const MEMORY_REPORTS: std::ops::RangeInclusive<i32> = -26..=24; // dB: reports that are expected
// What a message has to reach, in standard deviations of the random ones: all of it, and its second half alone, which has nothing but
// parity and checksum, so that it is different for each text of a station. More for a report, as there are 51 of them
pub const MEMORY_LEAST: f64 = 6.0;
pub const MEMORY_LEAST_HALF: f64 = 4.0;
pub const MEMORY_LEAST_REPORT: f64 = 7.0;
pub const MEMORY_LEAST_REPORT_HALF: f64 = 5.5;
pub const MEMORY_LEAST_COARSE: f64 = 2.5;               // in the first look

pub const MAX_DECODES: usize = 200;                     // messages kept per recording

// ==== 4  text and callsigns ==================================================

pub const MSG_LEN: usize = 37;                          // characters of a message
pub const WORD_LEN: usize = 13;                         // a callsign, with room for < and >
pub const CALL_LEN: usize = 11;                         // the longest callsign
pub const BASE_CALL_LEN: usize = 6;                     // a callsign without prefix or suffix
pub const MIN_CALL_LEN: usize = 3;
pub const FREE_TEXT_LEN: usize = 13;

// callsign memory
pub const HASH10: u32 = 10;
pub const HASH12: u32 = 12;
pub const HASH22: u32 = 22;
pub const MAX_CALLS: usize = 1000;                      // callsigns with a 22-bit hash
pub const HASH_MULTIPLIER: u64 = 47055833459;
pub const HASHED_MIN_LEN: usize = 5;                    // a callsign of 3 characters in < >
pub const HASH_CHARS: &str = " 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ/";
pub const HASH_FILE_HEADER: &str = "# express8c hashtable v1"; // the same file as the C version's

pub const CALL_CHARS_1: &str = " 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub const CALL_CHARS_2: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub const CALL_CHARS_3: &str = "0123456789";
pub const CALL_CHARS_4: &str = " ABCDEFGHIJKLMNOPQRSTUVWXYZ";
pub const FREE_TEXT_CHARS: &str = " 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ+-./?";
pub const CALL_ALPHABETS: [&str; BASE_CALL_LEN] = [CALL_CHARS_1, CALL_CHARS_2, CALL_CHARS_3, CALL_CHARS_4, CALL_CHARS_4, CALL_CHARS_4];
pub const DIGIT_BASE: u32 = 10;
pub const ALNUM_BASE: u32 = 36;                         // a digit or a letter
pub const HEX_BASE: u32 = 16;
pub const HEX_BITS: usize = 4;

// words with a meaning
pub const WORD_CQ: &str = "CQ";
pub const WORD_CQ_SP: &str = "CQ ";
pub const WORD_CQ_MOD: &str = "CQ_";                    // CQ with a modifier: "CQ DX" becomes CQ_DX
pub const WORD_DE: &str = "DE";
pub const WORD_QRZ: &str = "QRZ";
pub const WORD_RRR: &str = "RRR";
pub const WORD_RR73: &str = "RR73";
pub const WORD_73: &str = "73";
pub const WORD_R: &str = "R";
pub const WORD_R_SP: &str = "R ";
pub const WORD_TU: &str = "TU;";
pub const WORD_TU_SP: &str = "TU; ";
pub const WORD_RR73_NEXT: &str = "RR73;";               // DXpedition: one gets RR73, the next a report
pub const UNKNOWN_CALL: &str = "<...>";
pub const PLACEHOLDER_CALL: &str = "QU1RK";
pub const BAD_CQ: &str = "CQ <";
pub const ANY_CQ: &str = "CQ K1ABC FN42";               // any message that starts with CQ
pub const SUFFIX_P: &str = "/P";
pub const SUFFIX_R: &str = "/R";

// ==== 5  message fields ======================================================

// message types: i3, and n3 when i3 is 0
pub const N3_BIT: usize = 71;                           // their place in the message
pub const I3_BIT: usize = 74;
pub const SUFFIX_1_BIT: usize = 28;                     // in a standard message: /R or /P at the first callsign, ...
pub const SUFFIX_2_BIT: usize = 57;                     //   ... at the second, ...
pub const ROGER_BIT: usize = 58;                        //   ... R before what follows, ...
pub const GRID4_BIT: usize = 59;                        //   ... and the locator or report
pub const TYPE_BITS: usize = 3;
pub const TYPE_MASK: u128 = (1 << TYPE_BITS) - 1;
pub const I3_N3: u32 = 0;
pub const I3_STANDARD: u32 = 1;                         // with /R
pub const I3_STANDARD_P: u32 = 2;                       // with /P
pub const I3_RTTY: u32 = 3;
pub const I3_NONSTANDARD: u32 = 4;
pub const I3_EU_VHF: u32 = 5;
pub const N3_FREE_TEXT: u32 = 0;
pub const N3_DXPEDITION: u32 = 1;
pub const N3_FIELD_DAY: u32 = 3;                        // up to 16 transmitters
pub const N3_FIELD_DAY_2: u32 = 4;                      // 17 to 32
pub const N3_TELEMETRY: u32 = 5;
pub const N3_WSPR: u32 = 6;

// callsigns
pub const CALL_BITS: usize = 28;
pub const TOKENS: u32 = 2063592;                        // CQ, DE, QRZ and CQ with a modifier
pub const HASHES: u32 = 4194304;                        // 2^HASH22
pub const TOKEN_DE: u32 = 0;
pub const TOKEN_QRZ: u32 = 1;
pub const TOKEN_CQ: u32 = 2;
pub const TOKEN_CQ_NUM: u32 = 3;                        // CQ 000 ...
pub const TOKEN_CQ_NUM_LAST: u32 = 1002;
pub const TOKEN_CQ_ABC: u32 = 1003;                     // CQ with 1 to 4 letters ...
pub const TOKEN_CQ_ABC_LAST: u32 = 532443;
pub const CALL58_BITS: usize = 58;                      // a whole callsign
pub const CALL58_LONG: u128 = (HASH_CHARS.len() as u128).pow(CALL_LEN as u32 - 1);  // from here on it does not start with a blank
pub const CALL_AREA_MIN: usize = 2;                     // place of the digit of a standard callsign: 2nd ...
pub const CALL_AREA_MAX: usize = 3;                     //   ... or 3rd character
pub const CALL_SUFFIX_MAX: usize = 3;                   // letters after it
pub const CQ_NUM_DIGITS: usize = 3;                     // CQ 000 to CQ 999
pub const CQ_ABC_LEN: usize = 4;                        // CQ A to CQ ZZZZ

// grid locators
pub const GRID4_LEN: usize = 4;
pub const GRID6_LEN: usize = 6;
pub const GRID_FIELDS: u32 = 18;                        // A to R
pub const GRID_FIELD_LAST: u8 = b'R';
pub const GRID_SUBSQUARE_LAST: u8 = b'X';
pub const GRID4_BITS: usize = 15;
pub const GRID6_BITS: usize = 25;
pub const MAX_GRID4: i32 = 32400;                       // 18*18*10*10; larger values are reports
pub const MAX_GRID6: u32 = 18662400;                    // 18*18*10*10*24*24
pub const SUBSQUARES: u32 = 24;                         // A to X
pub const SUBSQUARES_OPT: u32 = 25;                     //   ... or none

// reports, after MAX_GRID4
pub const REPORT_BLANK: i32 = 1;
pub const REPORT_RRR: i32 = 2;
pub const REPORT_RR73: i32 = 3;
pub const REPORT_73: i32 = 4;
pub const REPORT_FIRST: i32 = 5;                         // a number from here on: dB + REPORT_OFFSET
pub const REPORT_OFFSET: i32 = 35;
pub const REPORT_MAX: i32 = 50;                         // -50 to -31 dB are sent as 51 to 70
pub const REPORT_WRAP: i32 = 101;
pub const REPORT_WRAP_MIN: i32 = -50;
pub const REPORT_WRAP_MAX: i32 = -31;

pub const DXP_REPORT_BITS: usize = 5;                   // DXpedition: (dB + 30)/2
pub const DXP_REPORT_OFFSET: i32 = 30;
pub const DXP_REPORT_MAX: i32 = 31;
pub const FD_TX_BITS: usize = 4;                        // ARRL Field Day
pub const FD_TX_PER_TYPE: i32 = 16;
pub const FD_TX_MAX: i32 = 32;
pub const FD_TX_DIGITS: usize = 2;
pub const FD_CLASS_BITS: usize = 3;
pub const FD_CLASS_LAST: u8 = b'H';
pub const FD_SECTION_BITS: usize = 7;
/// The sections of ARRL Field Day.
pub const SECTIONS: &str = "AB AK AL AR AZ BC CO CT DE EB EMA ENY EPA EWA GA GH IA ID IL IN KS KY LA LAX NS MB MDC ME MI MN MO MS MT NC \
    ND NE NFL NH NL NLI NM NNJ NNY TER NTX NV OH OK ONE ONN ONS OR ORG PAC PR QC RI SB SC SCV SD SDG SF SFL SJV \
    SK SNJ STX SV TN UT VA VI VT WCF WI WMA WNY WPA WTX WV WWA WY DX PE NB";
/// The states and provinces of RTTY Roundup. X01 to X99 follow.
pub const STATES: &str = "AL AK AZ AR CA CO CT DE FL GA HI ID IL IN IA KS KY LA ME MD MA MI MN MS MO MT NE NV NH NJ NM NY NC ND OH OK \
    OR PA RI SC SD TN TX UT VT VA WA WV WI WY NB NS QC ON MB SK AB BC NWT NF LB NU YT PEI DC DR FR GD GR OV ZH \
    ZL";
pub const TELEMETRY_DIGITS: usize = 18;                 // hexadecimal
pub const TELEMETRY_GROUP: usize = 6;
pub const TELEMETRY_BITS: [usize; 3] = [23, 24, 24];
pub const WSPR_DBM_BITS: usize = 5;                     // WSPR-type messages
pub const WSPR_DBM_MAX: i32 = 60;
pub const WSPR_DBM_SCALE: f64 = 0.3;
pub const WSPR_DBM_LEN: usize = 2;                      // digits
pub const WSPR_AFFIX_LEN: usize = 3;                    // characters of a prefix or suffix
pub const WSPR_SUFFIX_2_LEN: usize = 2;                 // a suffix of 3 characters ends with a digit, a shorter one need not
pub const WSPR_CALL_MIN: usize = 5;                     // length of a callsign with a prefix or suffix
pub const WSPR_CALL_MAX: usize = 10;
pub const WSPR_PREFIX_BITS: usize = 16;
pub const WSPR_PREFIXES: u32 = 46656;                   // 36^3; larger values are suffixes
pub const WSPR_KIND_BIT: usize = 48;                    // two bits that tell the kinds apart
pub const RTTY_STATE_BASE: i32 = 8000;                  // RTTY Roundup; smaller values are serial numbers
pub const RTTY_REPORT_BITS: usize = 3;
pub const RTTY_REPORT_MAX: i32 = 7;
pub const RTTY_REPORT_BASE: i32 = 529;                  // 529 to 599 are sent as 0 to 7
pub const RTTY_REPORT_STEP: i32 = 10;
pub const RTTY_REPORT_LEN: usize = 3;
pub const RTTY_EXCH_BITS: usize = 13;
pub const RTTY_OTHER_PREFIX: char = 'X';                // areas without a name: X01 to X99
pub const RTTY_OTHER_DIGITS: usize = 2;
pub const RTTY_OTHER_MAX: i32 = 99;
pub const NONSTD_ENDS: [&str; 4] = ["", " RRR", " RR73", " 73"]; // nonstandard callsigns
pub const NONSTD_REPORT_BITS: usize = 2;
pub const NONSTD_CQ_MIN: usize = 5;                     // length of the shortest nonstandard callsign after CQ
pub const VHF_EXCH_MIN: i32 = 520001;                   // EU VHF contest: a report of 52 to 59 and a serial number
pub const VHF_EXCH_MAX: i32 = 594095;
pub const VHF_EXCH_DIV: i32 = 10000;
pub const VHF_REPORT_BASE: i32 = 52;
pub const VHF_REPORT_BITS: usize = 3;
pub const VHF_SERIAL_BITS: usize = 11;
pub const VHF_SERIAL_MAX: i32 = 2047;

// the countries of cty.dat
pub const CTY_COUNTRY_END: char = ';';
pub const CTY_FIELD_END: char = ':';
pub const CTY_PREFIX_END: char = ',';
pub const CTY_WAE: char = '*';                          // before the main prefix: only the Worked All Europe award counts the country
pub const CTY_WHOLE: char = '=';                        // before a callsign that is listed by itself
pub const CTY_MARKS: [char; 5] = ['(', '[', '<', '{', '~'];     // begin what differs from the country, behind a prefix
pub const CTY_NUMBER: &str = "+-.0123456789";
pub const CTY_CONTINENT_LEN: usize = 2;
pub const CTY_CALL_LEN: std::ops::RangeInclusive<usize> = 3..=15;
pub const CTY_NOWHERE: [&str; 2] = ["/MM", "/AM"];      // on the sea or in the air
pub const CTY_NO_PREFIX_LETTERS: &str = "0123456789AMPQR";    // after a slash alone: says nothing about the country ...
pub const CTY_NO_PREFIX: [&str; 7] = ["FD", "FF", "AM", "MM", "LH", "LT", "LGT"];   //   ... nor do these, ...
pub const CTY_LOW_POWER: &str = "QRP";                  //   ... nor this, with any number of P behind it
pub const CTY_GUANTANAMO: &str = "KG4";                 // with two letters it is Guantanamo Bay; other KG4 callsigns are in the USA
pub const CTY_GUANTANAMO_LEN: [usize; 2] = [3, 5];
pub const CTY_GUANTANAMO_OTHERS: &str = "K";

// ==== 6  encoder =============================================================

pub const RATE_LOW: u32 = SAMPLE_RATE as u32;
pub const RATE_HIGH: u32 = 48000;
pub const BASEBAND_MIN: f64 = 51.0;                     // Hz
pub const BASEBAND_FT8: f64 = 1500.0;
pub const BASEBAND_MULTIFT8: f64 = 235.0;
pub const SPACING_DEFAULT: usize = 55;                  // Hz
pub const MULTIFT8_MAX_MESSAGES: usize = 254;

// ==== 7  command line, files and exit codes ==================================

pub const STD_STREAM: &str = "-";                       // standard input or output
pub const OPT_LONG: &str = "--";                        // before the name of an option; alone it ends the options
pub const VALUE_NUMBER: &str = "N";                     // kinds of option value, as the help shows them
pub const VALUE_REAL: &str = "F";
pub const VALUE_OFF: &str = "off";

// decoder
pub const OPT_PNG: &str = "--png";
pub const OPT_EXTRA_DEEP: &str = "--extra-deep";
pub const OPT_JSON: &str = "--json";
pub const OPT_CTY: &str = "--cty.dat";                  // add the country of the caller
pub const CTY_FILE: &str = "cty.dat";                   // next to the program, or in a folder above
pub const OPT_REFINE_FIX: &str = "--refine-fix";        // for command lines made for earlier versions
pub const OPT_THREADS: &str = "--threads";
pub const EXT_WAV: &str = ".wav";
pub const EXT_PNG: &str = ".png";
pub const CSV_HEADER: &str = "filename, index, message, sync, SNR, dr, freq, nap, qual";
pub const CSV_COUNTRY: &str = ", country";              // with --cty.dat, the last column
pub const EXTRA_DEEP_MARK: &str = "*";                  // after the SNR of a message that only --extra-deep finds
pub const ENV_SPECTROGRAM: &str = "FT8_SPECTROGRAM";
pub const ENV_SPEC_FMIN: &str = "FT8_SPEC_FMIN";
pub const ENV_SPEC_FMAX: &str = "FT8_SPEC_FMAX";
pub const ENV_SPEC_MIN: &str = "FT8_SPEC_MIN";
pub const ENV_SPEC_MAX: &str = "FT8_SPEC_MAX";
pub const ENV_SPEC_ROWPX: &str = "FT8_SPEC_ROWPX";
pub const ENV_SPEC_FLATTIME: &str = "FT8_SPEC_FLATTIME";
pub const ENV_SPEC_MARKS: &str = "FT8_SPEC_MARKS";
pub const ENV_SPEC_BOX: &str = "FT8_SPEC_BOX";
pub const ENV_SPEC_LABELS: &str = "FT8_SPEC_LABELS";
pub const ENV_SPEC_RULER: &str = "FT8_SPEC_RULER";
pub const ENV_SPEC_SYNC: &str = "FT8_SPEC_SYNC";
pub const ENV_SPEC_SYNCMAX: &str = "FT8_SPEC_SYNCMAX";
pub const ENV_SPEC_SYNCH: &str = "FT8_SPEC_SYNCH";
pub const ENV_SPEC_DEBUG: &str = "FT8_SPEC_DEBUG";

// encoder
pub const CMD_FT8: &str = "ft8";
pub const CMD_MULTIFT8: &str = "multift8";
pub const OPT_HELP: &str = "help";
pub const OPT_HELP_LONG: &str = "--help";
pub const OPT_HELP_SHORT: &str = "-h";
pub const OPT_VERBOSE: &str = "verbose";
pub const OPT_SAMPLE_RATE: &str = "sample-rate";
pub const OPT_BASEBAND: &str = "baseband";
pub const OPT_SPEEDUP: &str = "speedup";
pub const OPT_SINGLE_CHANNEL: &str = "single-channel";
pub const OPT_SPACING: &str = "spacing";
pub const ARG_OUTPUT: &str = "output-file-name";
pub const ARG_SOURCE: &str = "source-file-name";
pub const ARG_MESSAGE: &str = "message";
pub const SPEEDUP_DEFAULT: f64 = 1.0;
pub const SPEEDUP_MAX: u32 = i32::MAX as u32/RATE_HIGH;
pub const WORDS_NEEDED: usize = 2;                      // the output file, and the message or its file

// WAV files
pub const WAV_RIFF: &[u8; 4] = b"RIFF";
pub const WAV_WAVE: &[u8; 4] = b"WAVE";
pub const WAV_FMT: &[u8; 4] = b"fmt ";
pub const WAV_DATA: &[u8; 4] = b"data";
pub const WAV_RIFF_LEN: usize = 12;                     // RIFF, size, WAVE
pub const WAV_CHUNK_LEN: usize = 8;                     // tag, size
pub const WAV_FMT_LEN: u32 = 16;
pub const WAV_HEADER_LEN: u32 = 44;
pub const WAV_PCM: u16 = 1;
pub const WAV_MONO: u16 = 1;
pub const SAMPLE_BITS: u16 = 16;
pub const SAMPLE_BYTES: u16 = 2;
pub const SAMPLE_MAX: f32 = 32767.0;

// exit codes
pub const EXIT_OK: i32 = 0;
pub const EXIT_BAD_INPUT: i32 = 1;                      // decoder: the WAV; encoder: an option
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_NOT_POSSIBLE: i32 = 51;                  // the message cannot be sent as FT8
pub const EXIT_OUTPUT: i32 = 60;
pub const EXIT_INPUT: i32 = 70;
pub const EXIT_MESSAGE_COUNT: i32 = 255;
pub const MAX_RESULTS: usize = 200;                     // messages printed by the decoder

// ==== 8  spectrogram =========================================================

// default settings
pub const LOW_FREQUENCY: f64 = 0.0;                     // Hz
pub const HIGH_FREQUENCY: f64 = 4000.0;
pub const DARKEST_DB: f64 = -8.0;                       // relative to the noise
pub const BRIGHTEST_DB: f64 = 24.0;
pub const ROW_PIXELS: i32 = 2;
pub const SYNC_MAXIMUM: f64 = 6.0;
pub const SYNC_HEIGHT: i32 = 90;

// noise reference
pub const P10_TO_MEAN: f64 = 1.0/0.105361;              // 10th percentile of noise power to its mean
pub const MEDIAN_DB: f64 = 1.6;                         // median of noise, dB below the mean
pub const SILENT_ROW: f64 = 1e-6;                     // a row is silent below this share of the median
pub const MIN_ROWS: usize = 8;
pub const MIN_FFTS: usize = 4;                          // recordings shorter than this are drawn whole
pub const NOISE_QUANTILE: usize = 10;                   // 1/10
pub const TINY_POWER: f64 = 1e-20;

// picture
pub const RULER_HEIGHT: i32 = 20;                       // pixels
pub const RULER_END: i32 = 6000;                        // Hz
pub const TICK: i32 = 100;
pub const TICK_LABEL: i32 = 500;
pub const TICK_LEN: i32 = 2;
pub const TICK_LEN_LABEL: i32 = 5;
pub const RULER_TEXT_Y: i32 = 8;
pub const LABEL_STEP: i32 = 20;
pub const LABEL_GAP: i32 = 4;
pub const LABEL_CHARS: usize = 39;
pub const LABEL_EDGE: i32 = 3;                          // a label is this much narrower than the picture
pub const SYNC_DIM: u8 = 3;                             // the background of the sync curve is 1/3 as bright
pub const SYNC_DASH: usize = 3;
pub const SYNC_MIN_HEIGHT: i32 = 8;
pub const SYNC_MIN_SCALE: f64 = 0.1;
pub const ROW_PIXELS_MAX: i32 = 8;
pub const GLYPH_HEIGHT: i32 = 9;
pub const GLYPH_ADVANCE: i32 = 7;                       // from one character to the next

// palette: a gradient, then fixed colours
pub const PALETTE_SIZE: usize = 256;
pub const GRADIENT_SIZE: usize = 248;
pub const COL_RULER: u8 = 248;                          // background of the frequency scale
pub const COL_TICK: u8 = 249;
pub const COL_TEXT: u8 = 250;
pub const COL_TEXT_BACK: u8 = 252;
pub const COL_BOX: u8 = 253;
pub const COL_SYNC: u8 = 254;
pub const COL_THRESHOLD: u8 = 255;
pub const RGB: usize = 3;
/// From navy over blue, grey and yellow to red: position, red, green, blue.
pub const GRADIENT: [[f64; RGB + 1]; 9] = [
    [0.0, 0.0, 0.0, 36.0], [0.18, 8.0, 16.0, 150.0], [0.38, 22.0, 36.0, 210.0], [0.55, 70.0, 110.0, 205.0], [0.66, 170.0, 185.0, 190.0],
    [0.76, 236.0, 232.0, 120.0], [0.86, 255.0, 224.0, 40.0], [0.94, 255.0, 150.0, 10.0], [1.0, 214.0, 26.0, 20.0],
];
pub const RGB_TICK: [u8; RGB] = [190, 190, 190];
pub const RGB_TEXT: [u8; RGB] = [255, 255, 255];
pub const RGB_TEXT_BACK: [u8; RGB] = [12, 12, 28];
pub const RGB_BOX: [u8; RGB] = [255, 0, 255];
pub const RGB_SYNC: [u8; RGB] = [255, 255, 255];
pub const RGB_THRESHOLD: [u8; RGB] = [140, 140, 150];

// ==== 9  implementation ======================================================

pub const DEFAULT_THREADS: usize = 4;
pub const ENV_THREADS: &str = "FT8_NTHREADS";
pub const LANES: usize = 8;                             // floats handled at once
pub const CHECK_PAD: usize = 88;                        // LDPC_M rounded up to whole vectors
pub const BIT_PAD: usize = 176;                         // LDPC_N rounded up to whole vectors
pub const EDGES: usize = CHECK_BITS*CHECK_PAD;          // places in the tables of parity checks
pub const LEAD_IN: usize = 27000;                       // zeros before the recording: a signal can start earlier
pub const AUDIO_LENGTH: usize = LEAD_IN + BAND_FFT;     //   ... or run past its end
pub const REST_LENGTH: usize = SLOT_SAMPLES + 2;        // samples of the rest that the refinement measures
pub const SPEC_TASK: usize = 12;                        // work per parallel task: spectra ...
pub const BASE_TASK: usize = 8;                         //   ... baseline spectra ...
pub const MATCH_TASK: usize = 64;                       //   ... bins of the sync search ...
pub const SYMBOL_TASK: usize = 8;                       //   ... and symbols
pub const MESSAGE_PLACES: usize = 1024;                 // EDGES and one more, rounded up to a power of 2
pub const BIT_PLACES: usize = 256;                      // LDPC_N, rounded up to a power of 2
pub const CODE_WORDS: usize = 3;                        // 64-bit words of a codeword
pub const CODE_WORD_BITS: usize = 64;
pub const CODE_WORD_SHIFT: usize = 6;                   // bit i is in word i >> CODE_WORD_SHIFT ...
pub const CODE_WORD_MASK: usize = CODE_WORD_BITS - 1;   //   ... at i & CODE_WORD_MASK
pub const LOW_HALF: u64 = 0xffff_ffff;                  // start of a 64x64 bit transposition
pub const PARITY_BYTES: usize = 11;                     // bytes of its parity bits
pub const BYTE_BITS: usize = 8;
pub const BYTE_VALUES: usize = 256;
pub const OSD_ROUNDING: f32 = 1.0001;                   // sums within this factor are compared exactly
pub const INDEX_BITS: u32 = 11;                         // sorting, see ranking
pub const FLOAT_SIGN_BIT: u32 = 1 << 31;

// ==== 10  mathematics ========================================================

pub const PI: f64 = std::f64::consts::PI;
pub const TWO_PI: f64 = 2.0*PI;
pub const TWO_OVER_PI: f32 = std::f32::consts::FRAC_2_PI;
pub const HALF_SQRT2: f32 = std::f32::consts::FRAC_1_SQRT_2;    // cos 45
pub const DB_PER_BEL: f32 = 10.0;                       // dB = 10 log10(ratio) ...
pub const BEL_PER_DB: f32 = 0.1;                        //   ... and ratio = 10^(dB/10)
pub const PERCENT: f32 = 0.01;
pub const TINY: f32 = 1e-37;                            // a probability that is as good as 0, but has a logarithm
pub const TINY_PRODUCT: f64 = 1e-200;                   // products of probabilities go into a logarithm below this

// e^x = 2^n e^f with f = x - n ln 2, where e^f = 1 + f + f^2/2 + EXP_X3 f^3 + EXP_X4 f^4
pub const EXP_X3: f32 = 1.66666667e-1;
pub const EXP_X4: f32 = 4.31e-2;                        // a little more than 1/24, for the terms left out
pub const ONE_OVER_LN_2: f32 = std::f32::consts::LOG2_E;
pub const LN_2_A: f32 = 0.693359375;                    // ln 2 in two parts, so that n LN_2_A is exact
pub const LN_2_B: f32 = -2.12194440e-4;
pub const LN_2: f64 = std::f64::consts::LN_2;
pub const SQRT_2: f64 = std::f64::consts::SQRT_2;
pub const FLOAT_TO_INT: f32 = 12582912.0;               // 1.5 2^23: a small number added to it is rounded to a whole one
pub const FLOAT_EXP_SHIFT: i32 = 23;                    // the exponent in the bits of a float
pub const DOUBLE_EXP_SHIFT: u32 = 52;                   // the same for a double, its offset and the bits of the fraction
pub const DOUBLE_EXP_BIAS: i32 = 1023;
pub const DOUBLE_FRACTION: u64 = (1 << DOUBLE_EXP_SHIFT) - 1;

// tanh x = x (P1 + P3 x^2 + ... + P13 x^12)/(Q0 + Q2 x^2 + Q4 x^4 + Q6 x^6) for |x| <= TANH_LIMIT; beyond it tanh is 1 to
// float accuracy
pub const TANH_LIMIT: f32 = 7.90531110763549805;
pub const TANH_P1: f32 = 4.89352455891786e-03;
pub const TANH_P3: f32 = 6.37261928875436e-04;
pub const TANH_P5: f32 = 1.48572235717979e-05;
pub const TANH_P7: f32 = 5.12229709037114e-08;
pub const TANH_P9: f32 = -8.60467152213735e-11;
pub const TANH_P11: f32 = 2.00018790482477e-13;
pub const TANH_P13: f32 = -2.76076847742355e-16;
pub const TANH_Q0: f32 = 4.89352518554385e-03;
pub const TANH_Q2: f32 = 2.26843463243900e-03;
pub const TANH_Q4: f32 = 1.18534705686654e-04;
pub const TANH_Q6: f32 = 1.19825839466702e-06;

// atanh in straight pieces, as in WSJT-X: (x - offset)/slope between the limits, and ATANH_MAX above the last one
pub const ATANH_LIMIT_1: f32 = 0.664;
pub const ATANH_LIMIT_2: f32 = 0.9217;
pub const ATANH_LIMIT_3: f32 = 0.9951;
pub const ATANH_LIMIT_4: f32 = 0.9998;
pub const ATANH_OFFSET_2: f32 = 0.4064;                 // the first piece starts at 0
pub const ATANH_OFFSET_3: f32 = 0.8378;
pub const ATANH_OFFSET_4: f32 = 0.9914;
pub const ATANH_SLOPE_1: f32 = 0.83;
pub const ATANH_SLOPE_2: f32 = 0.322;
pub const ATANH_SLOPE_3: f32 = 0.0524;
pub const ATANH_SLOPE_4: f32 = 0.0012;
pub const ATANH_MAX: f32 = 7.0;

// sine and cosine: x less the nearest multiple of pi/2, which is subtracted in three parts, then a polynomial
pub const HALF_PI_A: f32 = 1.5703125;
pub const HALF_PI_B: f32 = 4.837512969970703e-4;
pub const HALF_PI_C: f32 = 7.549789948768648e-8;
pub const SIN_X3: f32 = -1.6666654611e-1;
pub const SIN_X5: f32 = 8.3321608736e-3;
pub const SIN_X7: f32 = -1.9515295891e-4;
pub const COS_X2: f32 = -0.5;
pub const COS_X4: f32 = 4.166664568298827e-2;
pub const COS_X6: f32 = -1.388731625493765e-3;
pub const COS_X8: f32 = 2.443315711809948e-5;
pub const SIGN_SHIFT: i32 = 30;                         // from bit 1 to the sign bit of a float

// the error function: a power series below ERF_SERIES_END, a continued fraction above it
pub const ERF_SERIES_END: f64 = 2.5;
pub const ERF_PRECISION: f64 = 1e-17;                   // of the last term
pub const ERF_FRACTIONS: u32 = 60;
