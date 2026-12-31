//! The places of cells. Each is a number, and cells are in the order of these.

/// Which places have to change so that the cells are in this order. As few as possible, so
/// that moving one cell and adding another at the same time both count.
pub fn arrange(places: &[Option<f64>]) -> Vec<(usize, f64)> {
    let stay = rising(places);
    let mut changes = Vec::new();
    let mut before: Option<f64> = None;
    for (at, place) in places.iter().enumerate() {
        if stay[at] {
            before = *place;
            continue;
        }
        let mut later = (at + 1..places.len()).filter(|&at| stay[at]);
        let after = later.next().and_then(|at| places[at]);
        let place = match (before, after) {
            (None, after) => after.unwrap_or(1.) - 1.,
            (Some(before), None) => before + 1.,
            (Some(before), Some(after)) => f64::midpoint(before, after),
        };
        // After about fifty times at the same spot, no number is left between.
        if Some(place) == before || Some(place) == after {
            return (0..places.len()).map(|at| (at, at as f64)).collect();
        }
        changes.push((at, place));
        before = Some(place);
    }
    changes
}

/// The longest part that is in order already.
fn rising(places: &[Option<f64>]) -> Vec<bool> {
    let mut best = vec![0; places.len()];
    let mut from = vec![None; places.len()];
    let mut last: Option<usize> = None;
    for (at, place) in places.iter().enumerate() {
        let Some(place) = place else { continue };
        best[at] = 1;
        for earlier in 0..at {
            if places[earlier].is_some_and(|it| it < *place) && best[earlier] + 1 > best[at] {
                best[at] = best[earlier] + 1;
                from[at] = Some(earlier);
            }
        }
        if last.is_none_or(|last| best[at] > best[last]) {
            last = Some(at);
        }
    }
    let mut stay = vec![false; places.len()];
    while let Some(at) = last {
        stay[at] = true;
        last = from[at];
    }
    stay
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(places: &[Option<f64>]) -> Vec<f64> {
        let mut places = places.to_vec();
        for (at, place) in arrange(&places) {
            places[at] = Some(place);
        }
        places.into_iter().map(Option::unwrap).collect()
    }

    #[test]
    fn changes_as_few_places_as_possible() {
        assert_eq!(arrange(&[Some(0.), Some(1.), Some(2.)]), []);
        // The last cell went to the top.
        assert_eq!(arrange(&[Some(2.), Some(0.), Some(1.)]), [(0, -1.)]);
        assert_eq!(arrange(&[Some(0.), None, Some(1.)]), [(1, 0.5)]);
        assert_eq!(after(&[None, None, None]), [0., 1., 2.]);
        assert_eq!(after(&[Some(1.), Some(1.), Some(1.)]).len(), 3);
        let mut places = vec![Some(0.), Some(1.)];
        for _ in 0..200 {
            places.insert(1, None);
            let new = after(&places);
            assert!(new.is_sorted_by(|a, b| a < b), "{new:?}");
            places = new.into_iter().map(Some).collect();
        }
    }
}
