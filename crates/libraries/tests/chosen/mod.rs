//! Which libraries to try: those that `CLOVER_LIBRARIES` names, such as `raylib,fmt`, or
//! a part of all, such as `2/3`, so that several computers can share the work.

use clover_libraries::recipe::{Recipe, all};

pub fn recipes() -> Vec<&'static Recipe> {
    let wanted = std::env::var("CLOVER_LIBRARIES").unwrap_or_default();
    let part = wanted.split_once('/').map(|(part, parts)| {
        let number = |text: &str| text.parse::<usize>().expect("a part such as 2/3");
        (number(part), number(parts))
    });
    let is_wanted = |(at, recipe): &(usize, &Recipe)| match part {
        Some((part, parts)) => at % parts + 1 == part,
        None => wanted.is_empty() || wanted.split(',').any(|id| id == recipe.id),
    };
    let recipes: Vec<_> = all().iter().enumerate().filter(is_wanted).collect();
    assert!(!recipes.is_empty(), "no library is called {wanted}");
    recipes.into_iter().map(|(_, recipe)| recipe).collect()
}
