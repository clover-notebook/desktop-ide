//! Measures how fast a program is, as the panel "Speed" of the window does.

use std::cmp::Ordering;
use std::process::ExitCode;
use std::sync::mpsc;

use clover_build::system::System;
use clover_build::testing::cases;
use clover_tests::inputs;
use clover_tests::run::{Launch, Running};
use clover_tests::speed::{Inputs, Speed, Told, in_words};
use clover_words::{plural, t};

use crate::build::{Built, Job};

pub fn run(mut job: Job, system: Option<System>) -> Result<ExitCode, String> {
    let Some(first) = measure(&job, system)? else {
        return Ok(ExitCode::FAILURE);
    };
    println!("{}", described(&first));
    if !job.choices.compare || job.choices.fast {
        return Ok(ExitCode::SUCCESS);
    }
    job.choices.fast = true;
    let Some(fast) = measure(&job, system)? else {
        return Ok(ExitCode::FAILURE);
    };
    let (order, times) = fast.compared(&first);
    let times = format!("{times:.2}");
    let verdict = match order {
        Ordering::Less => t!("{times} times faster than before", times),
        Ordering::Greater => t!("{times} times slower than before", times),
        Ordering::Equal => t("As fast as before").to_owned(),
    };
    println!("--fast: {}\n{verdict}", described(&fast));
    Ok(ExitCode::SUCCESS)
}

/// Nothing if the code has mistakes. They are on the screen then.
fn measure(job: &Job, system: Option<System>) -> Result<Option<Speed>, String> {
    let Some(built) = job.build(system)? else {
        return Ok(None);
    };
    let (launch, inputs) = prepare(built)?;
    let (sender, told) = mpsc::channel();
    let _running = Running::start_measuring(launch, inputs, move |it| {
        let _ = sender.send(it);
    });
    let mut times = Vec::new();
    for told in told {
        match told {
            Told::Round(time) => times.push(time),
            Told::Ended => break,
            Told::Failed(problem) => return Err(problem),
        }
    }
    Ok(Speed::of(&times))
}

/// With the inputs beside the program, if it has some.
fn prepare(built: Built) -> Result<(Launch, Inputs), String> {
    let found = inputs::find(built.main.iter());
    let tests: Vec<_> = found.into_iter().flat_map(|(_, it)| it.tests).collect();
    let inputs = match &built.main {
        Some(main) if !tests.is_empty() => {
            Inputs::Cases(cases(&[inputs::folder_of(main)], &tests)?)
        }
        _ => Inputs::One(built.input),
    };
    let (program, mut arguments) = built.compiler.launch(&built.program, &built.environment);
    arguments.extend(built.arguments);
    let launch = Launch {
        program,
        arguments,
        folder: built.folder,
        environment: built.environment.into_iter().collect(),
        search: built.search,
    };
    Ok((launch, inputs))
}

fn described(speed: &Speed) -> String {
    let (from, to) = speed.half();
    let details = t!(
        "{rounds}, from {shortest} to {longest}. Half of them took {from} to {to}.",
        rounds = plural(speed.rounds(), "{count} run", "{count} runs", &[]),
        shortest = in_words(speed.shortest()),
        longest = in_words(speed.longest()),
        from = in_words(from),
        to = in_words(to)
    );
    format!("{}  ({details})", in_words(speed.usual()))
}
