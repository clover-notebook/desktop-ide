//! Where new functions go and how they look.

use clover_members::{Choice, Wish, read};

fn wish<'a>(choices: &'a [Choice], fields: &'a [usize]) -> Wish<'a> {
    Wish {
        choices,
        fields,
        is_modern: true,
        is_old: false,
        is_header: true,
        indent: "  ",
    }
}

fn fill(text: &str, is_cpp: bool, choices: &[Choice], fields: &[usize]) -> String {
    let it = read(text, 0, is_cpp).unwrap();
    it.write(&wish(choices, fields)).unwrap().apply(text)
}

#[test]
fn a_class_gets_a_public_part() {
    let text = "class Dog {\n  int age; // in years\n};\n";
    let new = "class Dog {\n  int age; // in years\n\npublic:\n  explicit Dog(int age) : age(age) {}\n\n  int get_age() const { return age; }\n};\n";
    let choices = [Choice::Getters, Choice::Constructor];
    assert_eq!(fill(text, true, &choices, &[0]), new);
}

#[test]
fn goes_into_the_public_part_that_is_there() {
    let text = "class Dog\n{\npublic:\n    void bark();\nprivate:\n    int m_age;\n};\n";
    let new = "class Dog\n{\npublic:\n    void bark();\n\n    int age() const { return m_age; }\n\nprivate:\n    int m_age;\n};\n";
    assert_eq!(fill(text, true, &[Choice::Getters], &[0]), new);
    let empty = "class Dog {\n  int age;\npublic:\n};\n";
    let new = "class Dog {\n  int age;\npublic:\n  Dog() = default;\n};\n";
    assert_eq!(fill(empty, true, &[Choice::Empty], &[]), new);
}

#[test]
fn a_type_in_one_line_gets_more() {
    let text = "namespace a {\n  struct P { int x; };\n}\n";
    let new = "namespace a {\n  struct P { int x;\n\n    Dummy\n  };\n}\n";
    let new = new.replace("Dummy", "void set_x(int value) { x = value; }");
    assert_eq!(fill(text, true, &[Choice::Setters], &[0]), new);
}

#[test]
fn includes_go_where_they_belong() {
    let text =
        "// Dogs\n#ifndef DOG_H\n#define DOG_H\n\ntypedef struct {\n  int age;\n} Dog;\n\n#endif\n";
    let new = fill(text, false, &[Choice::Print], &[0]);
    let expected = "// Dogs\n#ifndef DOG_H\n#define DOG_H\n\n#include <stdio.h>\n\ntypedef struct {\n  int age;\n} Dog;\n\nstatic inline void dog_print(const Dog *value) {\n  printf(\"Dog {age: %d}\\n\",\n    value->age);\n}\n\n#endif\n";
    assert_eq!(new, expected);
    let once = "#pragma once\nstruct Dog { int age; };\n";
    let new = fill(once, true, &[Choice::Print], &[0]);
    assert!(
        new.starts_with("#pragma once\n#include <ostream>\n\nstruct Dog"),
        "{new}"
    );
    let known = "#include <iostream> // to show it\nstruct Dog { int age; };\n";
    let new = fill(known, true, &[Choice::Print, Choice::Order], &[0]);
    assert!(
        new.starts_with("#include <iostream> // to show it\n#include <compare>\nstruct Dog"),
        "{new}"
    );
}

#[test]
fn never_writes_what_is_there() {
    let text = "struct P {\n  int x, y;\n  P(int x, int y);\n  int get_x() const;\n  bool operator == (const P &) const;\n};\nstd::ostream &operator<<(std::ostream &, const P &);\n";
    let it = read(text, 0, true).unwrap();
    assert!(!it.can(Choice::Equality) && !it.can(Choice::Print));
    assert!(it.can(Choice::Getters) && !it.allows(Choice::Getters, 0));
    let written = it.write(&wish(&Choice::ALL, &[0, 1])).unwrap();
    assert!(
        !written.code.contains("P(int x, int y)"),
        "{}",
        written.code
    );
    assert!(!written.code.contains("get_x") && written.code.contains("get_y"));
    let written = it.write(&wish(&[Choice::Constructor], &[0])).unwrap();
    assert_eq!(written.code, "explicit P(int x) : x(x) {}");
    assert_eq!(it.write(&wish(&[Choice::Constructor], &[0, 1])), None);
}

#[test]
fn follows_the_style_of_the_text() {
    let text = "struct Pet {\n  std::string firstName;\n  Pet* friendOf;\n  void feed(const Food& food);\n};\n";
    let new = fill(text, true, &[Choice::Getters, Choice::Setters], &[0, 1]);
    for line in [
        "const std::string& getFirstName() const { return firstName; }",
        "Pet* getFriendOf() const { return friendOf; }",
        "void setFriendOf(Pet* value) { friendOf = value; }",
    ] {
        assert!(new.contains(line), "{new}");
    }
}

#[test]
fn says_what_is_missing() {
    let problem = |text: &str, at: usize, is_cpp| read(text, at, is_cpp).unwrap_err();
    assert!(problem("int x;", 0, true).contains("Put the cursor in"));
    assert!(
        problem("struct A { int x; };\n\n\nstruct B { int x; };\n", 22, true).contains("cursor")
    );
    assert!(problem("struct A {};", 0, true).contains("no fields"));
    assert!(problem("struct A { int x y z; };", 0, true).contains("Correct it"));
    let local = "int main(void) { struct A { int x; }; }";
    assert!(problem(local, 0, false).contains("C has no functions"));
    let it = read(local, 0, true).unwrap();
    assert!(!it.can(Choice::Print) && it.can(Choice::Getters));
}

#[test]
fn strange_texts_never_end_it() {
    let text = "struct É { unsigned :3; int (*f)(int), *g[2][3], &&h; union { int a; }; const struct É *é; };";
    for end in (0..text.len()).filter(|end| text.is_char_boundary(*end)) {
        for is_cpp in [false, true] {
            if let Ok(it) = read(&text[..end], end, is_cpp) {
                let fields: Vec<_> = (0..it.fields.len()).collect();
                it.write(&wish(&Choice::ALL, &fields));
            }
        }
    }
}
