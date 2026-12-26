// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Student's t in the normal limit (bnmath.md, "Student's t"), past the
//! point where the error function changes from its series to its fraction.
//! The references were computed with 60 digits.

use bn_core_math::{student_t_cdf, student_t_pvalue};

fn assert_close(actual: f64, reference: f64, what: &str) {
    let error = (actual - reference).abs() / reference;
    assert!(error < 1.0e-13, "{what}: {actual:e}, not {reference:e}");
}

#[test]
fn the_normal_limit_is_right_in_both_tails() {
    for df in [f64::INFINITY, 1.0e300] {
        assert_close(student_t_cdf(3.0, df), 0.998_650_101_968_369_9, "F(3)");
        assert_close(student_t_cdf(-3.0, df), 1.349_898_031_630_094_5e-3, "F(-3)");
        assert_close(student_t_pvalue(4.0, df), 6.334_248_366_623_984e-5, "p(4)");
        assert_close(
            student_t_cdf(-10.0, df),
            7.619_853_024_160_527e-24,
            "F(-10)",
        );
    }
}
