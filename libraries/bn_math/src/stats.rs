// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "exact binary64 comparison on dyadic test values"
)]
mod tests {
    use bn_core_math::{Reduction, Statistic};

    /// The slice reduction returns `Err` only when an order statistic cannot
    /// copy its values, which a test sample never reaches.
    fn reduce_f64(statistic: Statistic, values: &[f64]) -> Reduction {
        bn_core_math::reduce_f64(statistic, values).expect("a test sample is copied")
    }

    #[test]
    fn float_reductions_match_the_bnmath_contract() {
        let values = [1.0, 2.0, 2.0, 5.0];
        assert!(
            matches!(reduce_f64(Statistic::Mean, &values), Reduction::Float(value) if value == 2.5)
        );
        assert!(
            matches!(reduce_f64(Statistic::Median, &values), Reduction::Float(value) if value == 2.0)
        );
        assert!(
            matches!(reduce_f64(Statistic::Quartile1, &values), Reduction::Float(value) if value == 1.5)
        );
        assert!(
            matches!(reduce_f64(Statistic::Quartile3, &values), Reduction::Float(value) if value == 3.5)
        );
        assert!(
            matches!(reduce_f64(Statistic::Mode, &values), Reduction::Float(value) if value == 2.0)
        );
    }

    #[test]
    fn float_reductions_preserve_nan_and_mode_na_rules() {
        assert!(
            matches!(reduce_f64(Statistic::Mean, &[f64::NAN, 1.0]), Reduction::Float(value) if value.is_nan())
        );
        assert!(matches!(
            reduce_f64(Statistic::Mode, &[1.0, 2.0]),
            Reduction::Na
        ));
        assert!(matches!(reduce_f64(Statistic::Mode, &[]), Reduction::Na));
    }
}
