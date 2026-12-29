//! Variables that stop the program when they change. LLDB calls them watchpoints.

/// One of them, as LLDB lists it.
use clover_words::t;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Followed {
    pub number: i64,
    /// How the function calls it.
    pub name: String,
    /// The value before the last change and the one after it.
    pub before: Option<String>,
    pub now: Option<String>,
}

/// The number of a new one, or why the program can't stop for it.
pub fn created(answer: &str) -> Result<i64, String> {
    let number = answer.lines().find_map(|line| {
        let (_, rest) = line.split_once("Watchpoint created: Watchpoint ")?;
        rest.split(':').next()?.trim().parse().ok()
    });
    number.ok_or_else(|| {
        let problem = answer.lines().find_map(|line| line.strip_prefix("error: "));
        let problem = problem.unwrap_or(t("the debugger doesn't say why"));
        match problem.contains("size") || problem.contains("resource") {
            true => t!(
                "The processor can only follow a few small values. {problem}",
                problem
            ),
            false => problem.to_owned(),
        }
    })
}

/// Reads the list. One whose function has ended is switched off and left out.
pub fn read(list: &str) -> Vec<Followed> {
    let mut all: Vec<(Followed, bool)> = Vec::new();
    for line in list.lines() {
        let line = line.trim();
        if let Some((number, about)) = line
            .strip_prefix("Watchpoint ")
            .and_then(|rest| rest.split_once(": "))
            && let Ok(number) = number.parse()
        {
            let followed = Followed {
                number,
                ..Followed::default()
            };
            all.push((followed, about.contains("state = enabled")));
            continue;
        }
        let Some((last, _)) = all.last_mut() else {
            continue;
        };
        let value = |start: &str| line.strip_prefix(start).map(str::to_owned);
        if let Some(name) = value("watchpoint spec = ") {
            last.name = name.trim_matches('\'').to_owned();
        } else if let Some(before) = value("old value: ") {
            last.before = Some(before);
        } else if let Some(now) = value("new value: ") {
            last.now = Some(now);
        }
    }
    let on = all.into_iter().filter(|(_, is_on)| *is_on);
    on.map(|(followed, _)| followed).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_lldb_lists() {
        let list = "Number of supported hardware watchpoints: 4
Current watchpoints:
Watchpoint 1: addr = 0x7ffe size = 4 state = disabled type = m
    declare @ '/a/tide.c:13'
    watchpoint spec = 'all'
Watchpoint 2: addr = 0x5558 size = 4 state = enabled type = m
    watchpoint spec = 'busiest'
    old value: 4
    new value: 9
Watchpoint 3: addr = 0x5560 size = 8 state = enabled type = m
    watchpoint spec = 'speed'
";
        let all = read(list);
        assert_eq!(
            all,
            [
                Followed {
                    number: 2,
                    name: "busiest".into(),
                    before: Some("4".into()),
                    now: Some("9".into()),
                },
                Followed {
                    number: 3,
                    name: "speed".into(),
                    ..Followed::default()
                },
            ]
        );
        assert!(read("No watchpoints currently set.").is_empty());
    }

    #[test]
    fn knows_whether_one_was_made() {
        let made = "Watchpoint created: Watchpoint 3: addr = 0x7ffe size = 4 state = enabled";
        assert_eq!(created(made), Ok(3));
        let refused = created("error: Watchpoint creation failed. watch size of 48 is too large");
        assert!(refused.unwrap_err().starts_with("The processor can only"));
        assert_eq!(created("error: no variable x"), Err("no variable x".into()));
    }
}
