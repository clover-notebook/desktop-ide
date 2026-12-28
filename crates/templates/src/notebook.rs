//! The first notebook of a project.

use clover_cells::file::{Cell, Kind, Notebook};

use crate::Wish;

const START: &str = "\
Text is Markdown, and each cell of code is a part of one program.";
const NUMBERS: &str = "\
double height = 100;
int bounces = 0;
while (height > 1) {
    height = height * 0.7;
    bounces++;
}
printf(\"%d bounces until the ball is lower than 1 cm\\n\", bounces);";
const CHART: &str = "\
plot_chart(\"A falling ball\", \"bounce\", \"height in cm\");
height = 100;
for (int i = 0; i <= bounces; i++) {
    plot(\"Height\", i, height);
    height = height * 0.7;
}";

/// Its name in the project and its text.
pub fn file(wish: &Wish) -> (String, String) {
    let ending = if wish.is_cpp() { "cppcnb" } else { "ccnb" };
    let title = format!("# {}", wish.name);
    let mut notebook = Notebook::default();
    notebook.cells = if wish.has_example {
        vec![
            Cell::new(Kind::Markdown, format!("{title}\n\n{START}")),
            Cell::new(Kind::Declarations, "#include \"plot.h\""),
            Cell::new(Kind::Code, NUMBERS),
            Cell::new(Kind::Code, CHART),
        ]
    } else {
        vec![
            Cell::new(Kind::Markdown, title),
            Cell::new(Kind::Code, "printf(\"Hello!\\n\");"),
        ]
    };
    (format!("{}.{ending}", wish.name), notebook.write())
}
