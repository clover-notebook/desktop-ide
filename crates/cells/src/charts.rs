//! The charts that a program can draw, and how a notebook file keeps them. The
//! form and the limits are those of the web IDE (`src/charts.ts`).

use clover_words::t;
use serde_json::{Map, Value, json};

use crate::file::Output;

pub const MOST_CHARTS: usize = 16;
pub const MOST_SERIES: usize = 16;
/// In one run.
pub const MOST_POINTS: usize = 20_000;
pub const MOST_LABELS: usize = 200;
pub const MOST_BINS: usize = 200;
/// Values of all heatmaps in one run.
pub const MOST_HEAT: usize = 65_536;
const LONGEST_NAME: usize = 512;

#[derive(Clone, Debug, PartialEq)]
pub struct Named<T> {
    pub name: String,
    pub values: Vec<T>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    Lines(Vec<Named<(f64, f64)>>),
    /// One value for each label. `None` leaves a gap.
    Bars {
        labels: Vec<String>,
        series: Vec<Named<Option<f64>>>,
    },
    Histogram {
        /// How many bars, if the program chose it.
        bins: Option<usize>,
        series: Vec<Named<f64>>,
    },
    /// Row by row. `None` is a value without a color, such as NaN.
    Heatmap {
        name: String,
        columns: usize,
        values: Vec<Option<f64>>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Titles {
    pub title: Option<String>,
    pub x: Option<String>,
    pub y: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub titles: Titles,
    pub data: Data,
}

impl Chart {
    /// The names of what it shows. A heatmap has one.
    pub fn names(&self) -> Vec<&str> {
        fn of<T>(series: &[Named<T>]) -> Vec<&str> {
            series.iter().map(|one| one.name.as_str()).collect()
        }
        match &self.data {
            Data::Lines(series) => of(series),
            Data::Bars { series, .. } => of(series),
            Data::Histogram { series, .. } => of(series),
            Data::Heatmap { name, .. } => vec![name],
        }
    }

    /// In words, for people who can't see it.
    pub fn description(&self) -> String {
        let kind = match self.data {
            Data::Lines(_) => t("Line plot"),
            Data::Bars { .. } => t("Bar chart"),
            Data::Histogram { .. } => t("Histogram"),
            Data::Heatmap { .. } => t("Heatmap"),
        };
        let title = self.titles.title.iter().map(|title| format!("{title}. "));
        format!(
            "{}{kind} of {}",
            title.collect::<String>(),
            self.names().join(", ")
        )
    }

    pub fn to_value(&self) -> Value {
        let mut fields = Map::new();
        let titles = &self.titles;
        for (key, text) in [("title", &titles.title), ("x", &titles.x), ("y", &titles.y)] {
            if let Some(text) = text {
                fields.insert(key.into(), json!(text));
            }
        }
        let mut add = |key: &str, value: Value| fields.insert(key.into(), value);
        match &self.data {
            Data::Lines(series) => {
                add("kind", json!("lines"));
                add("series", lines_to_value(series));
            }
            Data::Bars { labels, series } => {
                add("kind", json!("bars"));
                add("labels", json!(labels));
                add("series", named_to_value(series, |value| sparse(*value)));
            }
            Data::Histogram { bins, series } => {
                add("kind", json!("histogram"));
                if let Some(bins) = bins {
                    add("bins", json!(bins));
                }
                add("series", named_to_value(series, |value| number(*value)));
            }
            Data::Heatmap {
                name,
                columns,
                values,
            } => {
                add("kind", json!("heatmap"));
                add("name", json!(name));
                add("columns", json!(columns));
                add(
                    "values",
                    values.iter().map(|value| sparse(*value)).collect(),
                );
            }
        }
        Value::Object(fields)
    }

    /// Files come from anywhere, so nothing in them is taken for granted.
    fn from_value(value: &Value) -> Option<Self> {
        let title = |key: &str| match &value[key] {
            Value::Null => Some(None),
            text => name(text).map(Some),
        };
        let titles = Titles {
            title: title("title")?,
            x: title("x")?,
            y: title("y")?,
        };
        let data = match value["kind"].as_str()? {
            "lines" => Data::Lines(lines_from_value(&value["series"])?),
            "bars" => {
                let labels = list(&value["labels"], MOST_LABELS)?;
                let labels = labels.iter().map(name).collect::<Option<Vec<_>>>()?;
                let series = named_from_value(&value["series"], MOST_LABELS, read_sparse)?;
                let fits = series.iter().all(|one| one.values.len() == labels.len());
                fits.then_some(Data::Bars { labels, series })?
            }
            "histogram" => {
                let bins = match &value["bins"] {
                    Value::Null => None,
                    bins => {
                        let bins = usize::try_from(bins.as_u64()?).ok()?;
                        Some((1..=MOST_BINS).contains(&bins).then_some(bins)?)
                    }
                };
                let series = named_from_value(&value["series"], MOST_POINTS, Value::as_f64)?;
                Data::Histogram { bins, series }
            }
            "heatmap" => {
                let values = list(&value["values"], MOST_HEAT)?;
                let columns = usize::try_from(value["columns"].as_u64()?).ok()?;
                let is_whole = !values.is_empty() && values.len().is_multiple_of(columns);
                is_whole.then_some(())?;
                Data::Heatmap {
                    name: name(&value["name"])?,
                    columns,
                    values: values.iter().map(read_sparse).collect::<Option<_>>()?,
                }
            }
            _ => return None,
        };
        Some(Self { titles, data })
    }
}

/// Everything that an output has. Points that belong to no chart come first, as
/// one of their own. What can't be read is left out, but stays in the file.
pub fn read(output: &Output) -> Vec<Chart> {
    let loose = Value::Array(output.series.clone());
    let loose = lines_from_value(&loose).filter(|series| !series.is_empty());
    let loose = loose.map(|series| Chart {
        titles: Titles::default(),
        data: Data::Lines(series),
    });
    let others = output.charts.as_ref().and_then(Value::as_array);
    let others = others.into_iter().flatten().take(MOST_CHARTS);
    loose
        .into_iter()
        .chain(others.filter_map(Chart::from_value))
        .collect()
}

/// As JavaScript writes numbers, so that both apps write the same file.
fn number(value: f64) -> Value {
    #[allow(clippy::cast_possible_truncation)] // It is a small whole number.
    if value.fract() == 0. && value.abs() < 1e15 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

fn sparse(value: Option<f64>) -> Value {
    value.map_or(Value::Null, number)
}

fn read_sparse(value: &Value) -> Option<Option<f64>> {
    match value {
        Value::Null => Some(None),
        value => value.as_f64().map(Some),
    }
}

fn name(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    (text.len() <= LONGEST_NAME * 4).then(|| text.to_owned())
}

fn list(value: &Value, most: usize) -> Option<&Vec<Value>> {
    value.as_array().filter(|items| items.len() <= most)
}

pub fn lines_to_value(series: &[Named<(f64, f64)>]) -> Value {
    let points = |one: &Named<(f64, f64)>| -> Value {
        let points = one.values.iter();
        points
            .map(|&(x, y)| json!([number(x), number(y)]))
            .collect()
    };
    series
        .iter()
        .map(|one| json!({ "name": one.name, "points": points(one) }))
        .collect()
}

fn lines_from_value(value: &Value) -> Option<Vec<Named<(f64, f64)>>> {
    let point = |point: &Value| match point.as_array()?.as_slice() {
        [x, y] => Some((x.as_f64()?, y.as_f64()?)),
        _ => None,
    };
    let one = |one: &Value| {
        let points = list(&one["points"], MOST_POINTS)?;
        Some(Named {
            name: name(&one["name"])?,
            values: points.iter().map(point).collect::<Option<_>>()?,
        })
    };
    list(value, MOST_SERIES)?.iter().map(one).collect()
}

fn named_to_value<T>(series: &[Named<T>], write: impl Fn(&T) -> Value) -> Value {
    let values = |one: &Named<T>| one.values.iter().map(&write).collect::<Value>();
    series
        .iter()
        .map(|one| json!({ "name": one.name, "values": values(one) }))
        .collect()
}

fn named_from_value<T>(
    value: &Value,
    most: usize,
    read: impl Fn(&Value) -> Option<T>,
) -> Option<Vec<Named<T>>> {
    let one = |one: &Value| {
        let values = list(&one["values"], most)?;
        Some(Named {
            name: name(&one["name"])?,
            values: values.iter().map(&read).collect::<Option<_>>()?,
        })
    };
    list(value, MOST_SERIES)?.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(charts: Value) -> Output {
        Output {
            series: vec![json!({ "name": "loose", "points": [[0, 1.5], [1, 2]] })],
            charts: Some(charts),
            ..Output::default()
        }
    }

    #[test]
    fn reads_what_it_writes() {
        let written = json!([
            { "title": "T", "kind": "lines", "series": [{ "name": "a", "points": [[0, 0.5]] }] },
            { "x": "X", "kind": "bars", "labels": ["a", "b"],
              "series": [{ "name": "s", "values": [1, null] }] },
            { "kind": "histogram", "bins": 4, "series": [{ "name": "s", "values": [1.25, -3] }] },
            { "kind": "heatmap", "name": "h", "columns": 2, "values": [1, 2, null, 1e300] },
        ]);
        let charts = read(&output(written.clone()));
        assert_eq!(charts.len(), 5);
        assert_eq!(charts[0].names(), ["loose"]);
        assert_eq!(charts[1].description(), "T. Line plot of a");
        let again: Value = charts[1..].iter().map(Chart::to_value).collect();
        assert_eq!(again.to_string(), written.to_string());
    }

    #[test]
    fn leaves_out_what_is_damaged() {
        let charts = read(&output(json!([
            null,
            { "kind": "song" },
            { "kind": "bars", "labels": ["a"], "series": [{ "name": "s", "values": [1, 2] }] },
            { "kind": "histogram", "bins": 0, "series": [] },
            { "kind": "heatmap", "name": "h", "columns": 0, "values": [1] },
            { "kind": "heatmap", "name": "h", "columns": 2, "values": [1, 2, 3] },
            { "kind": "lines", "series": [{ "name": "a", "points": [[1]] }] },
        ])));
        assert_eq!(charts.len(), 1);
    }
}
