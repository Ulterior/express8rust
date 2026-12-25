// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The pulse that shapes the frequency of a signal.

use crate::constants::*;

/// The error function.
fn erf(x: f64) -> f64 {
    let z = x.abs();
    let result = if z < ERF_SERIES_END {                              // power series
        let (mut term, mut sum, mut n) = (z, z, 1.0);
        while term.abs() > ERF_PRECISION*sum {
            term *= -z*z/n;
            sum += term/(2.0*n + 1.0);
            n += 1.0;
        }
        2.0/PI.sqrt()*sum
    } else {                                                  // continued fraction
        let f = (1..=ERF_FRACTIONS).rev().fold(0.0, |f, n| n as f64/2.0/(z + f));
        1.0 - (-z*z).exp()/((z + f)*PI.sqrt())
    };
    if x < 0.0 { -result } else { result }
}

/// The pulse at t, in symbols from its middle.
pub fn pulse(t: f64) -> f64 {
    let c = PI*(2.0/2f64.ln()).sqrt()*GFSK_BT;
    0.5*(erf(c*(t + 0.5)) - erf(c*(t - 0.5)))
}
