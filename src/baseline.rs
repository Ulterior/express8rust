// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The noise level at each frequency.

use crate::constants::*;
use crate::ranking;

/// Fits a smooth curve to the lowest tenth of the values in each of 10 parts of a spectrum. power is changed to dB; level
/// gets the curve in dB. It cannot follow the edges of a receiver's filter, where it is much too high or too low, so parts gets another one:
/// the mean of these values in the middle of each part, and straight lines between.
pub fn fit(power: &mut [f32], level: &mut [f32], parts: &mut [f32]) {
    for v in power.iter_mut() { *v = DB_PER_BEL*v.log10(); }
    let (length, middle) = (power.len()/BASE_SEGMENTS, power.len()/2);
    let (mut x, mut y, mut order, mut means) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for n in 0..if length > 0 { BASE_SEGMENTS } else { 0 } {
        let part = &power[n*length..(n + 1)*length];
        ranking::sort(part, &mut order);
        let rank = (length as f32*PERCENT*BASE_PERCENTILE as f32).round() as usize;
        let limit = part[order[rank.clamp(1, length) - 1]];
        let (mut sum, mut quiet) = (0.0, 0);
        for (i, v) in part.iter().enumerate() {
            if *v <= limit {
                sum += *v as f64;
                quiet += 1;
            }
            if *v <= limit && x.len() < BASE_POINTS {
                x.push((n*length + i) as f64 - middle as f64);
                y.push(*v as f64);
            }
        }
        means.push(if quiet > 0 { sum/quiet as f64 } else { limit as f64 });
    }
    let curve = fit_curve(&x, y, -(middle as f64), level.len());
    for (level, c) in level.iter_mut().zip(curve) { *level = (c + BASE_RAISE_DB as f64) as f32; }
    if means.is_empty() { return parts.copy_from_slice(level); }
    for (i, level) in parts.iter_mut().enumerate() {
        let at = (i as f64/length as f64 - 0.5).clamp(0.0, (BASE_SEGMENTS - 1) as f64);
        let n = (at as usize).min(BASE_SEGMENTS - 2);
        *level = (means[n] + (at - n as f64)*(means[n + 1] - means[n]) + BASE_RAISE_DB as f64) as f32;
    }
}

/// The smooth curve of 5 terms that lies closest to the points (least squares), at first, first + 1, ...
///
/// The curve is a sum of polynomials p0, p1, ... that are orthogonal over the points: the sum of pj pk is 0 for j != k. So
/// the share of each one is found by itself, and no system of equations has to be solved. Each polynomial follows from the
/// two before it:
///
/// ```text
/// p0 = 1      p(j+1) = (x - centre) pj - ratio p(j-1)
/// centre = sum(x pj pj)/sum(pj pj)      ratio = sum(pj pj)/sum(p(j-1) p(j-1))
/// ```
///
/// The same steps give the polynomials at the points and along the curve. x is scaled to about -1 ... 1. If the points allow
/// fewer terms, the curve has fewer.
fn fit_curve(x: &[f64], y: Vec<f64>, first: f64, count: usize) -> Vec<f64> {
    let n = x.len();
    let mut rest = y;                                         // what the terms so far leave of y
    let (mut p, mut p_before, mut c, mut c_before) = (vec![1.0; n], vec![0.0; n], vec![1.0; count], vec![0.0; count]);
    let mut curve = vec![0.0; count];
    let (scale, mut power_before) = (2.0/count.max(2) as f64, 1.0);
    for term in 0..BASE_TERMS.min(n) {
        let (mut power, mut moment, mut product) = (0.0, 0.0, 0.0);
        for i in 0..n {
            let square: f64 = p[i]*p[i];
            power += square;
            moment += square*(x[i]*scale);
            product += p[i]*rest[i];
        }
        if power <= n as f64*FIT_MIN_POWER { break; }         // pj is 0 at every point
        let (share, centre, ratio) = (product/power, moment/power, if term > 0 { power/power_before } else { 0.0 });
        for i in 0..n {
            rest[i] -= share*p[i];
            p_before[i] = (x[i]*scale - centre)*p[i] - ratio*p_before[i];
        }
        for i in 0..count {
            curve[i] += share*c[i];
            c_before[i] = ((first + i as f64)*scale - centre)*c[i] - ratio*c_before[i];
        }
        std::mem::swap(&mut p, &mut p_before);
        std::mem::swap(&mut c, &mut c_before);
        power_before = power;
    }
    curve
}
