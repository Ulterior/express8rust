// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! A picture of a recording like the waterfall of WSJT-X: frequency from left to right, time from top to bottom, with a box and
//! a label for each message.

use std::sync::LazyLock;

use rustfft::num_complex::Complex32;

use crate::constants::*;
use crate::decoder::{Message, Sample, SyncCurve};
use crate::fft::{Transform, ZERO, power_spectrum};
use crate::font::glyph;
use crate::tables::nuttall_window;

/// Settings of [`Spectrogram::draw`].
#[derive(Clone, Debug)]
pub struct SpectrogramOptions {
    /// Lower end of the picture in Hz. One pixel is 3.125 Hz.
    pub low_frequency: f64,
    /// Upper end of the picture in Hz, up to 6000.
    pub high_frequency: f64,
    /// Level of the darkest colour, in dB relative to the noise.
    pub darkest: f64,
    /// Level of the brightest colour, in dB relative to the noise.
    pub brightest: f64,
    /// Height in pixels of each 0.04 s, 1 to 8.
    pub row_pixels: i32,
    /// Even out level changes over time, such as noise bursts.
    pub even_out: bool,
    /// Draw a box around each signal.
    pub boxes: bool,
    /// Draw a label with the index and the text of each message.
    pub labels: bool,
    /// Draw the frequency scale.
    pub ruler: bool,
    /// Draw the match with the sync tones at the bottom.
    pub sync_curve: bool,
    /// Value at the top of that curve.
    pub sync_maximum: f64,
    /// Height of that curve in pixels.
    pub sync_height: i32,
}

impl Default for SpectrogramOptions {
    fn default() -> Self {
        Self {
            low_frequency: LOW_FREQUENCY,
            high_frequency: HIGH_FREQUENCY,
            darkest: DARKEST_DB,
            brightest: BRIGHTEST_DB,
            row_pixels: ROW_PIXELS,
            even_out: false,
            boxes: true,
            labels: true,
            ruler: true,
            sync_curve: true,
            sync_maximum: SYNC_MAXIMUM,
            sync_height: SYNC_HEIGHT,
        }
    }
}

/// Levels of one column of a spectrogram, as power.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    /// In Hz.
    pub frequency: f64,
    /// Noise level.
    pub noise: f64,
    /// Mean over time.
    pub mean: f64,
    /// Maximum over time.
    pub maximum: f64,
}

/// A picture of a recording.
#[derive(Clone, Debug)]
pub struct Spectrogram {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
    levels: Vec<Level>,
}

static PALETTE: LazyLock<[[u8; RGB]; PALETTE_SIZE]> = LazyLock::new(|| {
    let mut palette = [[0; RGB]; PALETTE_SIZE];
    for (i, colour) in palette[..GRADIENT_SIZE].iter_mut().enumerate() {
        let t = i as f64/(GRADIENT_SIZE - 1) as f64;
        let k = GRADIENT.iter().position(|point| t <= point[0]).unwrap_or(GRADIENT.len()).clamp(1, GRADIENT.len() - 1);
        let (a, b) = (GRADIENT[k - 1], GRADIENT[k]);
        *colour = std::array::from_fn(|j| (a[j + 1] + (t - a[0])/(b[0] - a[0])*(b[j + 1] - a[j + 1]) + 0.5) as u8);
    }
    let fixed = [(COL_TICK, RGB_TICK), (COL_TEXT, RGB_TEXT), (COL_TEXT_BACK, RGB_TEXT_BACK), (COL_BOX, RGB_BOX), (COL_SYNC, RGB_SYNC),
        (COL_THRESHOLD, RGB_THRESHOLD)];
    for (colour, value) in fixed { palette[colour as usize] = value; }
    palette
});

fn round(x: f64) -> i32 {
    (x + 0.5).floor() as i32
}

fn nth(values: &[f32], n: usize) -> f32 {
    let mut values = values.to_vec();
    *values.select_nth_unstable_by(n, f32::total_cmp).1
}

/// Noise level of each bin. A signal lasts 12.6 of the 15 s, so the lowest tenth of the values of a bin are from the gap
/// between transmissions. The power of noise is distributed exponentially, so that its mean follows from the 10th percentile.
fn noise_levels(power: &[Vec<f32>]) -> Vec<f64> {
    let totals: Vec<f32> = power.iter().map(|row| row.iter().fold(0.0, |sum, v| sum + v)).collect();
    // recordings can have parts of digital silence, which are no measure of the noise
    let least = nth(&totals, totals.len() - 1 - (totals.len() >> 1)) as f64*SILENT_ROW;
    let mut used: Vec<&Vec<f32>> = power.iter().zip(&totals).filter(|(_, total)| **total as f64 > least).map(|(row, _)| row).collect();
    if used.len() < MIN_ROWS { used = power.iter().collect(); }
    let rank = (used.len()/NOISE_QUANTILE).max(1);
    let column = |x: usize| used.iter().map(|row| row[x]).collect::<Vec<f32>>();
    (0..power[0].len()).map(|x| (nth(&column(x), rank) as f64).max(TINY_POWER)*P10_TO_MEAN).collect()
}

/// The first and last sample to use: without the digital silence at both ends and half a window more, because a hard cut
/// spreads over all frequencies.
fn used_samples(audio: &[f32]) -> (usize, usize) {
    let (first, last) = (audio.iter().position(|v| *v != 0.0), audio.iter().rposition(|v| *v != 0.0));
    match (first, last) {
        (Some(first), Some(last)) if last - first + 1 >= MIN_FFTS*SPEC_FFT => (first + SPEC_BINS, last - SPEC_BINS),
        _ => (0, audio.len().saturating_sub(1)),
    }
}

impl Spectrogram {
    /// Width in pixels.
    pub fn width(&self) -> usize {
        self.width as usize
    }
    /// Height in pixels.
    pub fn height(&self) -> usize {
        self.height as usize
    }
    /// The numbers of the colours, row by row.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
    /// The levels of each column.
    pub fn levels(&self) -> &[Level] {
        &self.levels
    }
    /// Red, green and blue of each of the 256 colours.
    pub fn palette() -> &'static [[u8; RGB]; PALETTE_SIZE] {
        &PALETTE
    }

    /// Draws a recording: 12000 samples per second. The messages are marked; their labels are their index and text. sync is
    /// the curve at the bottom, from [`Decoder::sync`](crate::Decoder::sync). Returns None if there is nothing to draw.
    pub fn draw<S: Sample>(samples: &[S], messages: &[Message], sync: Option<&SyncCurve>, options: &SpectrogramOptions) -> Option<Self> {
        let audio: Vec<f32> = samples.iter().map(|sample| sample.to_level()).collect();
        let row_pixels = options.row_pixels.clamp(1, ROW_PIXELS_MAX);
        let low = round(options.low_frequency/SPEC_DF as f64).max(0);
        let width = round(options.high_frequency/SPEC_DF as f64).min(SPEC_BINS as i32).checked_sub(low)?;
        let (first, last) = used_samples(&audio);
        let rows = ((last + 1).saturating_sub(first)).checked_sub(SPEC_FFT)?/SPEC_STEP + 1;
        if width <= 0 || rows < 2 { return None; }

        let window = nuttall_window(SPEC_FFT);
        let (mut fft, mut z, mut line) = (Transform::forward(SPEC_FFT/2), vec![ZERO; SPEC_BINS + 1], vec![0.0; SPEC_BINS]);
        let power: Vec<Vec<f32>> = (0..rows).map(|r| {
            let part = audio[first + r*SPEC_STEP..][..SPEC_FFT].iter().zip(&window);
            let x: Vec<f32> = part.map(|(x, w)| (*x as f64*w) as f32).collect();
            let sum = x.iter().fold(0.0, |sum, v| sum + v);
            for (z, x) in z.iter_mut().zip(x.chunks_exact(2)) { *z = Complex32::new(x[0], x[1]); }
            power_spectrum(&mut fft, &mut z, &mut line, 1.0);
            (low..low + width).map(|bin| if bin == 0 { sum*sum } else { line[bin as usize - 1] }).collect()
        }).collect();
        let noise = noise_levels(&power);
        let level = |(i, noise): (usize, &f64)| {
            let column = || power.iter().map(|row| row[i] as f64);
            let frequency = (low as usize + i) as f64*SPEC_DF as f64;
            Level { frequency, noise: *noise, mean: column().sum::<f64>()/rows as f64, maximum: column().fold(0.0, f64::max) }
        };
        let levels = noise.iter().enumerate().map(level).collect();

        let bottom = rows as i32*row_pixels;
        let height = bottom + if options.ruler { RULER_HEIGHT } else { 0 };
        let mut picture = Self { width, height, pixels: Vec::with_capacity((width*height) as usize), levels };
        let span = options.brightest - options.darkest;
        let span = if span > 0.0 { span } else { 1.0 };
        for row in &power {
            let db: Vec<f32> = row.iter().zip(&noise).map(|(v, noise)| (DB_PER_BEL as f64*((*v as f64).max(TINY_POWER)/noise).log10()) as f32).collect();
            let offset = if options.even_out { nth(&db, db.len() >> 1) as f64 + MEDIAN_DB } else { 0.0 };
            let colour = |v: &f32| (((*v as f64 - offset - options.darkest)/span).clamp(0.0, 1.0)*(GRADIENT_SIZE - 1) as f64 + 0.5) as u8;
            let colours: Vec<u8> = db.iter().map(colour).collect();
            for _ in 0..row_pixels { picture.pixels.extend(&colours); }
        }
        picture.pixels.resize((width*height) as usize, COL_RULER);
        if options.ruler { picture.draw_ruler(bottom, low); }
        let row_at = |time: f64| ((time*SAMPLE_RATE as f64 - first as f64)/SPEC_STEP as f64 + 0.5) as i32*row_pixels;
        picture.draw_messages(bottom, low, messages, options, row_at, row_pixels);
        if let Some(sync) = sync.filter(|_| options.sync_curve) { picture.draw_sync(bottom, low, sync, options); }
        Some(picture)
    }

    /// The picture as a PNG file.
    pub fn to_png(&self) -> Vec<u8> {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_palette(PALETTE.as_flattened());
        encoder.set_filter(png::Filter::NoFilter);
        let written = encoder.write_header().and_then(|mut writer| {
            writer.write_image_data(&self.pixels)?;
            writer.finish()
        });
        written.expect("a picture in memory can always be written");
        file
    }

    // ---- drawing ---------------------------------------------------------------------------

    /// Fills a rectangle, both corners included, as far as it is in the picture.
    fn fill(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, colour: u8) {
        let (x0, x1) = (x0.max(0), x1.min(self.width - 1));
        if x0 > x1 { return; }
        for y in y0.max(0)..=y1.min(self.height - 1) {
            let row = (y*self.width) as usize;
            self.pixels[row + x0 as usize..=row + x1 as usize].fill(colour);
        }
    }

    fn write(&mut self, x: i32, y: i32, text: &str, colour: u8) {
        for (n, c) in (0..).zip(text.chars()) {
            for (i, column) in (0..).zip(glyph(c)) {
                let at = x + n*GLYPH_ADVANCE + i;
                for j in (0..GLYPH_HEIGHT).filter(|j| column >> j & 1 != 0) { self.fill(at, y + j, at, y + j, colour); }
            }
        }
    }

    fn draw_ruler(&mut self, bottom: i32, low: i32) {
        for hz in (0..=RULER_END).step_by(TICK as usize) {
            let x = round(hz as f64/SPEC_DF as f64) - low;
            if x < 0 || x >= self.width { continue; }
            let labelled = hz%TICK_LABEL == 0;
            self.fill(x, bottom, x, bottom + if labelled { TICK_LEN_LABEL } else { TICK_LEN } - 1, COL_TICK);
            if !labelled { continue; }
            let text = hz.to_string();
            let size = text.len() as i32*GLYPH_ADVANCE;
            self.write((x - ((size - 1) >> 1)).max(0).min(self.width - size), bottom + RULER_TEXT_Y, &text, COL_TICK);
        }
    }

    fn draw_messages(&mut self, bottom: i32, low: i32, messages: &[Message], options: &SpectrogramOptions, row_at: impl Fn(f64) -> i32, row_pixels: i32) {
        let signal_width = round((TONES as f32*BAUD/SPEC_DF) as f64);
        let signal_height = (SIGNAL_SAMPLES as f64/SPEC_STEP as f64 + 0.5) as i32*row_pixels;
        let place = |(i, message): (usize, &Message)| {
            let text: String = format!("{i} {}", message.text).chars().take(LABEL_CHARS).collect();
            let y = row_at((message.time_offset + NOMINAL_START) as f64).clamp(0, bottom - 1);
            (text.trim_end().to_string(), round((message.frequency/SPEC_DF) as f64) - low, y)
        };
        let places: Vec<(String, i32, i32)> = messages.iter().enumerate().map(place).filter(|(_, x, _)| (0..self.width).contains(x)).collect();
        for &(_, x, y) in places.iter().filter(|_| options.boxes) {
            let (x0, x1) = ((x - 1).max(0), (x + signal_width).min(self.width - 1));
            let (y0, y1) = ((y - 1).max(0), (y + signal_height).min(bottom - 1));
            self.fill(x0, y0, x1, y0, COL_BOX);
            self.fill(x0, y1, x1, y1, COL_BOX);
            self.fill(x0, y0, x0, y1, COL_BOX);
            self.fill(x1, y0, x1, y1, COL_BOX);
        }
        let mut next = 0;                                     // labels are staggered so that they do not cover each other
        for (text, x, y) in places.iter().filter(|_| options.labels) {
            let (top, size) = (next.max(*y), text.len() as i32*GLYPH_ADVANCE);
            next = top + LABEL_STEP;
            if top < 1 || top + GLYPH_HEIGHT >= bottom { continue; }
            let mut left = x + signal_width + LABEL_GAP;
            if left + size + 1 >= self.width { left = self.width - size - 2; }
            let mut shown = text.as_str();
            if left < 1 {
                left = 1;
                if size > self.width - LABEL_EDGE { shown = &text[..text.len().min(((self.width - LABEL_EDGE)/GLYPH_ADVANCE).max(0) as usize)]; }
            }
            let right = left + shown.len() as i32*GLYPH_ADVANCE;
            self.fill(left - 1, top - 1, right, (top + GLYPH_HEIGHT).min(bottom - 1), COL_TEXT_BACK);
            self.write(left, top, shown, COL_TEXT);
        }
    }

    /// The match with the sync tones at each frequency, and the threshold for candidates.
    fn draw_sync(&mut self, bottom: i32, low: i32, sync: &SyncCurve, options: &SpectrogramOptions) {
        if options.sync_height <= SYNC_MIN_HEIGHT { return; }
        let height = options.sync_height.min(bottom >> 1);
        let (floor, top) = (bottom - 1, bottom - 1 - height);
        let full = if options.sync_maximum > SYNC_MIN_SCALE { options.sync_maximum } else { SYNC_MAXIMUM };
        for pixel in &mut self.pixels[(top*self.width) as usize..(bottom*self.width) as usize] { *pixel /= SYNC_DIM; }
        let height_of = |v: f64| floor - (v/full*height as f64 + 0.5) as i32;
        let match_at = |x: i32| usize::try_from(x + low - sync.first_bin as i32).ok().and_then(|i| sync.matches.get(i)).copied();
        let line = height_of(sync.threshold as f64);
        for x in (0..self.width).step_by(SYNC_DASH) {         // only where it was searched
            if line >= top && match_at(x).is_some() { self.fill(x, line, x, line, COL_THRESHOLD); }
        }
        let mut before = None;
        for x in 0..self.width {
            let y = match_at(x).filter(|v| !v.is_nan()).map(|v| height_of((v as f64).clamp(0.0, full)).max(top));
            if let Some(y) = y {
                let from = before.unwrap_or(y);
                self.fill(x, y.min(from), x, y.max(from), COL_SYNC);
            }
            before = y;
        }
    }
}
