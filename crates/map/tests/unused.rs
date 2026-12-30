//! Which functions are found that nothing uses, and which are left alone.

use clover_map::unused::unused;
use clover_map::{Cell, Source};

fn source(path: &str, text: &str) -> Source {
    Source {
        path: path.into(),
        text: text.into(),
        is_cpp: path.ends_with("pp"),
        cell: None,
    }
}

/// Such as `old` or `older < old`, if only `old` uses it.
fn names(sources: &[(&str, &str)]) -> Vec<String> {
    let sources: Vec<_> = sources
        .iter()
        .map(|(path, text)| source(path, text))
        .collect();
    let found = unused(&sources).into_iter();
    found
        .map(|it| match it.used_by {
            Some(user) => format!("{} < {user}", it.name),
            None => it.name,
        })
        .collect()
}

#[test]
fn finds_functions_in_c() {
    let main = "#include \"ship.h\"\nstatic int old(int n) { return n ? old(n - 1) : older(); }\n\
                /* sink(ship) was here */\n\
                int main(void) { load(3); return 0; }\n";
    let ship = "#include \"ship.h\"\nint older(void) { return 1; }\nstatic int check(int n) { return n; }\n\
                int load(int n) { return check(n); }\nvoid sink(void) {}\n\
                char *(*pick(void))(int) { return 0; }\n";
    let header = "int older(void);\nint load(int n);\nvoid sink(void);\n";
    let all = [("main.c", main), ("ship.c", ship), ("ship.h", header)];
    assert_eq!(names(&all), ["old", "older < old", "sink", "pick"]);
}

#[test]
fn leaves_out_what_can_be_used() {
    let main = "#include <signal.h>\n#define RUN(name) cmd_##name()\n#define AGAIN() again()\n\
                static void on_stop(int n) {}\nstatic void cmd_go(void) {}\nvoid again(void) {}\n\
                __attribute__((constructor)) static void early(void) {}\n\
                void by_name(void) {}\nMYLIB_API int offered(void) { return 1; }\n\
                static int row(void) { return 0; }\nstatic int (*table[])(void) = {row};\n\
                void test_things(void) {}\nTEST(list, grows) { helped(); }\nvoid helped(void) {}\n\
                #if 0\nvoid user(void) { shy(); }\n#endif\nvoid shy(void) {}\n\
                int main(void) { signal(2, on_stop); RUN(go); find(\"by_name\"); return table[0](); }\n";
    // Code that is switched off is still there for people.
    assert_eq!(names(&[("main.c", main)]), ["user", "shy < user"]);
}

#[test]
fn knows_what_c_plus_plus_calls_by_itself() {
    let text = "struct Base { virtual void draw() {} virtual ~Base() {} };\n\
                struct Ship : Base {\n    Ship() {}\n    explicit Ship(int n) : n(n) {}\n    ~Ship() {}\n\
                void draw() override {}\n    int *begin() { return &n; }\n    int *end() { return &n + 1; }\n\
                bool operator==(const Ship &) const { return true; }\n    operator bool() const { return true; }\n\
                int size() const { return n; }\n    int weight() const { return n; }\n    void lost();\n    int n = 0;\n};\n\
                void Ship::lost() {}\n\
                template <typename T> T twice(T it) { return it + it; }\n\
                template <typename T> T thrice(T it) { return it * 3; }\n\
                extern \"C\" void for_python() {}\n\
                namespace { void hidden() {} }\n\
                int main() { Ship ship(2); for (int n : ship) twice(n); return ship.size(); }\n";
    assert_eq!(
        names(&[("main.cpp", text)]),
        ["weight", "lost", "thrice", "hidden"]
    );
}

#[test]
fn trusts_only_static_functions_in_a_library() {
    let text = "static int old(void) { return 1; }\nint offered(void) { return 2; }\n";
    assert_eq!(names(&[("list.c", text)]), ["old"]);
}

#[test]
fn reads_cells() {
    let cell = |number: usize, text: &str| Source {
        path: format!("notes.ccnb/cell-{number}.c").into(),
        text: text.into(),
        is_cpp: false,
        cell: Some(Cell {
            notebook: "notes.ccnb".into(),
            number,
            declares: number == 1,
        }),
    };
    let cells = [
        cell(
            1,
            "int twice(int n) { return n * 2; }\nint other(int n) { return n; }",
        ),
        cell(2, "int a = twice(4);\nprintf(\"%d\", a);"),
    ];
    let found = unused(&cells);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].name.as_str(), found[0].place.line), ("other", 2));
}

/// `CLOVER_CODE=folder cargo test -p clover-map --test unused -- --ignored --nocapture`
#[test]
#[ignore = "needs a folder with code"]
fn reads_real_code() {
    let mut sources = Vec::new();
    let mut open = vec![std::path::PathBuf::from(
        std::env::var("CLOVER_CODE").unwrap(),
    )];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            let end = path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if path.is_dir() {
                open.push(path);
            } else if ["c", "h", "cpp", "hpp", "cc", "cxx"].contains(&end.as_str()) {
                let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
                let mut source = source(&path.to_string_lossy(), &text);
                source.is_cpp |= end.starts_with("cc") || text.contains("namespace ");
                sources.push(source);
            }
        }
    }
    let start = std::time::Instant::now();
    let found = unused(&sources);
    for it in &found {
        let path = sources[it.place.source].path.display();
        println!("{path}:{} {} {:?}", it.place.line, it.name, it.used_by);
    }
    println!(
        "{} of {} files in {:?}",
        found.len(),
        sources.len(),
        start.elapsed()
    );
}
