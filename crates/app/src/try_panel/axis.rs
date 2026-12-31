//! The values along a curve: from where to where, and in which steps.

use clover_tryout::{Compared, Shape};

/// How many values a curve has when nobody chose the step.
const POINTS: usize = 161;
/// More than this nobody can see, and it would take long.
pub const MOST_POINTS: usize = 1000;
/// Outside of it, numbers next to each other are the same for a computer.
const WIDTHS: std::ops::Range<f64> = 1e-9..1e15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub low: f64,
    pub high: f64,
}

impl Range {
    pub fn size(&self) -> f64 {
        self.high - self.low
    }

    pub fn has(&self, value: f64) -> bool {
        (self.low..=self.high).contains(&value)
    }

    pub fn share(&self, value: f64) -> f32 {
        ((value - self.low) / self.size()).clamp(0., 1.) as f32
    }
}

#[derive(Clone, Debug)]
pub struct Axis {
    is_real: bool,
    is_unsigned: bool,
    /// Numbers in the code, where something may change.
    pub compared: Vec<Compared>,
    pub range: Range,
    /// Someone chose the range, so nothing else changes it.
    is_chosen: bool,
    pub step: Option<f64>,
}

impl Axis {
    /// Only numbers have one.
    pub fn new(shape: &Shape, compared: &[Compared], value: f64) -> Option<Self> {
        let Shape::Number {
            is_real,
            is_unsigned,
            ..
        } = shape
        else {
            return None;
        };
        let mut axis = Self {
            is_real: *is_real,
            is_unsigned: *is_unsigned,
            compared: compared.to_vec(),
            range: Range { low: 0., high: 1. },
            is_chosen: false,
            step: None,
        };
        axis.range = axis.around(value);
        Some(axis)
    }

    pub fn is_real(&self) -> bool {
        self.is_real
    }

    pub fn is_automatic(&self) -> bool {
        !self.is_chosen && self.step.is_none()
    }

    /// Has the value in it, and every number that the function compares it with.
    fn around(&self, value: f64) -> Range {
        let far = value.abs();
        let (mut low, mut high) = match self.is_real {
            true if far <= 10. => (-10., 10.),
            true => (-2. * far, 2. * far),
            false if value >= 0. => (0., (2. * far).max(20.)),
            false => (-(2. * far).max(20.), (2. * far).max(20.)),
        };
        let mut goes_below = false;
        for Compared { number, is_less } in &self.compared {
            if *number > 0.8 * high {
                high = 1.5 * number;
            }
            if *number < 0. && *number < 0.8 * low {
                low = 1.5 * number;
            }
            goes_below |= *is_less && *number <= 0.;
        }
        if goes_below && !self.is_real {
            low = low.min(-high);
        }
        if self.is_unsigned {
            low = 0.;
        }
        match self.is_real {
            true => Range { low, high },
            false => Range {
                low: low.floor(),
                high: high.ceil(),
            },
        }
    }

    /// Someone chose another value.
    pub fn follow(&mut self, value: f64) {
        if !self.is_chosen && !self.range.has(value) {
            self.range = self.around(value);
        }
    }

    pub fn reset(&mut self, value: f64) {
        self.is_chosen = false;
        self.step = None;
        self.range = self.around(value);
    }

    /// Whether it can be so. If not, everything stays.
    pub fn choose(&mut self, low: f64, high: f64) -> bool {
        let is_whole = low.fract() == 0. && high.fract() == 0.;
        let can_be = WIDTHS.contains(&(high - low))
            && (self.is_real || is_whole)
            && !(self.is_unsigned && low < 0.);
        if can_be {
            self.range = Range { low, high };
            self.is_chosen = true;
        }
        can_be
    }

    pub fn choose_step(&mut self, step: Option<f64>) -> bool {
        let can_be = step.is_none_or(|step| {
            step > 0. && step.is_finite() && (self.is_real || step.fract() == 0.)
        });
        if can_be {
            self.step = step;
        }
        can_be
    }

    /// Shows more or less. What is at this place stays there.
    pub fn zoom(&mut self, share: f64, factor: f64) {
        let Range { low, high } = self.range;
        let middle = low + share * (high - low);
        let mut low = middle - (middle - low) * factor;
        let mut high = middle + (high - middle) * factor;
        if self.is_real {
            // No digits that nobody needs.
            let unit = unit(high - low);
            (low, high) = ((low / unit).round() * unit, (high / unit).round() * unit);
        } else {
            (low, high) = (low.round(), high.round());
        }
        if self.is_unsigned {
            low = low.max(0.);
        }
        let least = if self.is_real { 1e-6 } else { 4. };
        if (least..1e12).contains(&(high - low)) {
            self.choose(low, high);
        }
    }

    /// The step that is really used: enough of them would be too many.
    pub fn real_step(&self) -> Option<f64> {
        let mut step = self.step?;
        let most = MOST_POINTS as f64 - 1.;
        if self.range.size() / step > most {
            step = self.range.size() / most;
            if !self.is_real {
                step = step.ceil();
            }
        }
        Some(step)
    }

    /// The value nearest to a place, with as many digits as a hand can choose.
    pub fn at(&self, share: f64) -> f64 {
        let Range { low, high } = self.range;
        let value = low + share.clamp(0., 1.) * (high - low);
        if let Some(step) = self.real_step() {
            let last = ((high - low) / step + 1e-9).floor();
            return low + ((value - low) / step).round().min(last) * step;
        }
        match self.is_real {
            true => {
                let unit = unit(high - low);
                ((value / unit).round() * unit).clamp(low, high)
            }
            false => value.round(),
        }
    }

    pub fn values(&self) -> Vec<f64> {
        let (low, size) = (self.range.low, self.range.size());
        if let Some(step) = self.real_step() {
            // The last one may be a hair above the end.
            let count = (size / step + 1e-9).floor() as usize;
            return (0..=count).map(|at| low + at as f64 * step).collect();
        }
        let steps = match self.is_real {
            false if size < POINTS as f64 => size.round() as usize,
            _ => POINTS - 1,
        };
        let steps = steps.max(1);
        let value = |step: usize| low + size * step as f64 / steps as f64;
        let mut values: Vec<_> = (0..=steps)
            .map(value)
            .map(|it| if self.is_real { it } else { it.round() })
            .collect();
        values.dedup();
        values
    }
}

/// A thousandth of it or more: 0.01 for 10 and for 7.
fn unit(size: f64) -> f64 {
    10f64.powf((size / 1000.).log10().ceil())
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn axis(is_real: bool, compared: &[(f64, bool)], value: f64) -> Axis {
        let shape = Shape::Number {
            type_name: "int".into(),
            is_real,
            is_unsigned: false,
        };
        let compared: Vec<_> = compared
            .iter()
            .map(|&(number, is_less)| Compared { number, is_less })
            .collect();
        Axis::new(&shape, &compared, value).unwrap()
    }

    fn range(axis: &Axis) -> (f64, f64) {
        (axis.range.low, axis.range.high)
    }

    #[test]
    fn an_automatic_range_has_the_value_in_it() {
        for is_real in [true, false] {
            for value in [-300., -2., 0., 7., 10_000.] {
                let mut axis = axis(is_real, &[], 5.);
                axis.follow(value);
                assert!(axis.range.has(value), "{value}");
            }
        }
        assert_eq!(range(&axis(true, &[], 1.5)), (-10., 10.));
        assert_eq!(range(&axis(false, &[], 5.)), (0., 20.));
    }

    #[test]
    fn it_reaches_what_the_code_asks_for() {
        assert_eq!(range(&axis(false, &[(100., false)], 5.)), (0., 150.));
        assert_eq!(range(&axis(false, &[(15., false)], 5.)), (0., 20.));
        assert_eq!(range(&axis(false, &[(0., true)], 5.)), (-20., 20.));
        assert_eq!(range(&axis(false, &[(0., false)], 5.)), (0., 20.));
        assert_eq!(range(&axis(true, &[(-40., false)], 5.)), (-60., 10.));
    }

    #[test]
    fn a_chosen_range_stays() {
        let mut axis = axis(true, &[], 1.);
        assert!(axis.choose(1., 50.));
        axis.follow(400.);
        assert_eq!(range(&axis), (1., 50.));
        assert!(!axis.choose(5., 5.));
        assert!(!axis.choose(5., 1.));
        assert!(!axis.choose(0., f64::NAN));
        assert_eq!(range(&axis), (1., 50.));
        axis.reset(400.);
        assert_eq!(range(&axis), (-800., 800.));
        assert!(axis.is_automatic());
    }

    #[test]
    fn a_step_says_which_values() {
        let mut real = axis(true, &[], 1.);
        assert_eq!(real.values().len(), POINTS);
        real.choose(0., 1.);
        assert!(real.choose_step(Some(0.1)));
        let values = real.values();
        assert_eq!(values.len(), 11);
        assert!((real.at(0.32) - 0.3).abs() < 1e-12);
        real.choose_step(Some(0.4));
        assert_eq!(real.values(), [0., 0.4, 0.8]);
        assert_eq!(real.at(1.), 0.8);
        assert!(!real.choose_step(Some(0.)));
        real.choose_step(Some(1e-9));
        assert_eq!(real.values().len(), MOST_POINTS);

        let mut whole = axis(false, &[], 1.);
        assert_eq!(whole.values().len(), 21);
        assert!(!whole.choose_step(Some(0.5)));
        whole.choose(0., 1_000_000.);
        whole.choose_step(Some(7.));
        assert!(whole.values().len() <= MOST_POINTS);
        assert!(whole.values().iter().all(|it| it.fract() == 0.));
    }

    #[test]
    fn zooming_keeps_what_is_under_the_mouse() {
        let mut real = axis(true, &[], 1.);
        real.zoom(0.25, 0.5);
        assert_eq!(range(&real), (-7.5, 2.5));
        let mut whole = axis(false, &[], 1.);
        whole.zoom(0., 3.);
        assert_eq!(range(&whole), (0., 60.));
        for _ in 0..50 {
            whole.zoom(0.5, 0.5);
        }
        assert!(whole.range.size() >= 4.);
    }
}
