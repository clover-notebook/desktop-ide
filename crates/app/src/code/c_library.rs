//! What the usual functions of the C library do, in the language of the person. The
//! headers of some systems only have a few English words about them, others nothing.

use clover_words::{msg, t};

/// The headers whose functions are explained here, without `.h` or the `c` of C++.
const HEADERS: [&str; 6] = ["stdio", "stdlib", "string", "ctype", "math", "time"];

/// What a function does, if it comes from one of these headers, such as `<stdio.h>`.
/// A function of a project or a library can have the same name and do something else.
pub fn explained(name: &str, header: &str) -> Option<&'static str> {
    let header = header.strip_prefix('<')?.strip_suffix('>')?;
    let is_known = match header.strip_suffix(".h") {
        Some(plain) => HEADERS.contains(&plain),
        None => header
            .strip_prefix('c')
            .is_some_and(|plain| HEADERS.contains(&plain)),
    };
    let name = name.strip_prefix("std::").unwrap_or(name);
    let (_, words) = FUNCTIONS
        .iter()
        .find(|(names, _)| is_known && names.contains(&name))?;
    Some(t(words))
}

const FUNCTIONS: &[(&[&str], &str)] = &[
    (
        &["printf"],
        msg(
            "Writes text to the terminal. Each % in the pattern stands for one of the values after it, such as %d for an int and %s for a text.",
        ),
    ),
    (
        &["fprintf"],
        msg(
            "Writes text to a file, with values in place of each %. With stderr it goes to the terminal as an error.",
        ),
    ),
    (
        &["sprintf"],
        msg(
            "Writes text into an array, with values in place of each %. It doesn't know how large the array is, so snprintf is safer.",
        ),
    ),
    (
        &["snprintf"],
        msg(
            "Writes text into an array, at most as many bytes as you say, with the zero at the end. It returns how long the whole text would be.",
        ),
    ),
    (
        &["scanf", "fscanf", "sscanf"],
        msg(
            "Reads values that fit the pattern and puts them where the pointers lead, so pass &number. It returns how many it could read.",
        ),
    ),
    (
        &["puts"],
        msg("Writes a text and a new line to the terminal."),
    ),
    (
        &["fputs"],
        msg("Writes a text to a file, without a new line at the end."),
    ),
    (&["putchar", "fputc", "putc"], msg("Writes one character.")),
    (
        &["getchar", "fgetc", "getc"],
        msg("Reads one character. The result is an int, because EOF at the end isn't a character."),
    ),
    (
        &["fgets"],
        msg(
            "Reads a line, at most one character less than you say, and keeps its new line. It returns NULL at the end of the file.",
        ),
    ),
    (
        &["ungetc"],
        msg("Puts a character back, so that the next read gets it again."),
    ),
    (
        &["fopen"],
        msg(
            "Opens a file: \"r\" reads, \"w\" replaces it, \"a\" adds at the end, and a \"b\" is for files that aren't text. It returns NULL if that fails.",
        ),
    ),
    (
        &["fclose"],
        msg("Closes a file and writes what was still waiting. Don't use the file after that."),
    ),
    (
        &["fread"],
        msg("Reads a number of equal pieces into memory and returns how many were complete."),
    ),
    (
        &["fwrite"],
        msg("Writes a number of equal pieces from memory and returns how many were complete."),
    ),
    (
        &["fseek"],
        msg("Moves to another place in a file, counted from the start, from here or from the end."),
    ),
    (
        &["ftell"],
        msg("Where the file is now, in bytes from its start, or -1 if that fails."),
    ),
    (&["rewind"], msg("Goes back to the start of a file.")),
    (
        &["feof"],
        msg(
            "Whether a read already reached the end of the file. It only knows that after the read that failed.",
        ),
    ),
    (
        &["ferror"],
        msg("Whether something went wrong with this file."),
    ),
    (
        &["fflush"],
        msg("Writes now what still waits to be written. With NULL, for all files."),
    ),
    (
        &["perror"],
        msg("Writes your words and the reason of the last mistake, from errno, to the terminal."),
    ),
    (
        &["remove"],
        msg("Deletes a file. It returns 0 if that worked."),
    ),
    (
        &["rename"],
        msg("Gives a file another name or place. It returns 0 if that worked."),
    ),
    (
        &["malloc"],
        msg(
            "Gets memory with this many bytes. What is in it is unknown at first. It returns NULL if there is none left, and free gives it back.",
        ),
    ),
    (
        &["calloc"],
        msg(
            "Gets memory for a number of things of the same size, all set to zero. It returns NULL if there is none left, and free gives it back.",
        ),
    ),
    (
        &["realloc"],
        msg(
            "Makes memory larger or smaller and keeps what is in it. It can move, so use the result. If it returns NULL, the old memory is still there.",
        ),
    ),
    (
        &["free"],
        msg(
            "Gives memory back that came from malloc, calloc or realloc. Don't use it after that, and don't free it twice. NULL is fine.",
        ),
    ),
    (
        &["exit"],
        msg("Ends the program at once, after closing all files. 0 means that all went well."),
    ),
    (
        &["abort"],
        msg("Ends the program at once as a crash, without closing files."),
    ),
    (
        &["atexit"],
        msg("Calls this function when the program ends."),
    ),
    (
        &["atoi", "atol", "atoll", "atof"],
        msg(
            "Turns the start of a text into a number. It returns 0 if there is none, so use strtol or strtod to notice mistakes.",
        ),
    ),
    (
        &["strtol", "strtoll", "strtoul", "strtoull"],
        msg(
            "Turns the start of a text into a whole number and tells through the pointer where it ended. The base is 10 for usual numbers, and 0 also reads 0x.",
        ),
    ),
    (
        &["strtod", "strtof", "strtold"],
        msg(
            "Turns the start of a text into a number with a fraction and tells through the pointer where it ended.",
        ),
    ),
    (
        &["rand"],
        msg(
            "A random number from 0 to RAND_MAX. Without srand it is the same row of numbers in each run.",
        ),
    ),
    (
        &["srand"],
        msg(
            "Chooses where the random numbers of rand start. Call it once, for example with time(NULL).",
        ),
    ),
    (
        &["qsort"],
        msg(
            "Puts an array in order. Your function compares two elements: negative if the first comes before the second, 0 if they are equal, positive otherwise.",
        ),
    ),
    (
        &["bsearch"],
        msg(
            "Finds an element in an array that is in order, with the same function as for qsort. It returns NULL if it isn't there.",
        ),
    ),
    (
        &["abs", "labs", "llabs", "fabs"],
        msg("The number without its sign."),
    ),
    (
        &["getenv"],
        msg("The value of an environment variable, or NULL if there is none. Don't change it."),
    ),
    (
        &["system"],
        msg("Has the shell of the system run a command and waits for its end."),
    ),
    (
        &["strlen"],
        msg(
            "The length of a text in bytes, without the zero at its end. It counts each time, so keep the result for a loop.",
        ),
    ),
    (
        &["strcpy"],
        msg(
            "Copies a text with the zero at its end. The array must have room for all of it, which nobody checks.",
        ),
    ),
    (
        &["strncpy"],
        msg(
            "Copies at most this many bytes of a text. If the text is as long or longer, there is no zero at the end, so add it yourself.",
        ),
    ),
    (
        &["strcat", "strncat"],
        msg(
            "Adds a text at the end of another one. The array must have room for both and the zero, which nobody checks.",
        ),
    ),
    (
        &["strcmp", "strncmp"],
        msg(
            "Compares two texts. 0 means that they are equal, so write == 0. Otherwise the sign tells which one comes first.",
        ),
    ),
    (
        &["strchr", "strrchr"],
        msg(
            "Finds a character in a text, strchr the first and strrchr the last one. It returns NULL if it isn't there.",
        ),
    ),
    (
        &["strstr"],
        msg("Finds a text inside another one. It returns NULL if it isn't there."),
    ),
    (
        &["strtok"],
        msg(
            "Cuts a text into parts at these characters. Pass the text first and then NULL for each next part. It changes the text.",
        ),
    ),
    (
        &["strdup"],
        msg("Copies a text into new memory. Give it back with free."),
    ),
    (
        &["strerror"],
        msg("The reason of a mistake in words, for a number such as errno."),
    ),
    (
        &["memcpy"],
        msg("Copies this many bytes. The two places must not overlap, or use memmove."),
    ),
    (
        &["memmove"],
        msg("Copies this many bytes, also when the two places overlap."),
    ),
    (
        &["memset"],
        msg(
            "Sets this many bytes to the same value. For numbers larger than a byte, only 0 does what one expects.",
        ),
    ),
    (
        &["memcmp"],
        msg("Compares this many bytes. 0 means that they are equal."),
    ),
    (
        &[
            "isalpha", "isdigit", "isalnum", "isspace", "isupper", "islower", "ispunct",
            "isxdigit", "isprint",
        ],
        msg(
            "Whether a character is of this kind. Any result but 0 means yes. Turn a char into an unsigned char first, because negative values aren't allowed.",
        ),
    ),
    (
        &["toupper", "tolower"],
        msg("The character as a capital or small letter. Anything else stays as it is."),
    ),
    (
        &["sqrt", "sqrtf", "sqrtl"],
        msg("The square root. For a negative number the result is NaN."),
    ),
    (
        &["pow", "powf", "powl"],
        msg(
            "The first number to the power of the second. For a square of whole numbers, x * x is exact.",
        ),
    ),
    (
        &["fmod", "fmodf", "fmodl"],
        msg(
            "What is left after a division, for numbers with a fraction. It has the sign of the first number. For whole numbers there is %.",
        ),
    ),
    (
        &["floor", "floorf", "floorl"],
        msg("The next whole number below, so -2.5 becomes -3."),
    ),
    (
        &["ceil", "ceilf", "ceill"],
        msg("The next whole number above, so -2.5 becomes -2."),
    ),
    (
        &["round", "roundf", "roundl", "lround", "llround"],
        msg("The nearest whole number. Halves go away from zero, so 2.5 becomes 3."),
    ),
    (
        &["trunc", "truncf", "truncl"],
        msg("The number without its fraction, so -2.5 becomes -2."),
    ),
    (
        &["sin", "cos", "tan", "sinf", "cosf", "tanf"],
        msg("The angle is in radians. For degrees, multiply them by 3.14159265 / 180 first."),
    ),
    (
        &["atan2", "atan2f"],
        msg(
            "The angle to a point in radians, from its y and then its x. It works in all directions, also when x is 0.",
        ),
    ),
    (
        &["log", "logf", "logl"],
        msg(
            "The natural logarithm, to the base e. For the base 10 there is log10, and for 2 log2.",
        ),
    ),
    (
        &["hypot", "hypotf"],
        msg(
            "The length of the longest side of a right triangle, which is also the distance to a point.",
        ),
    ),
    (
        &["time"],
        msg(
            "The time now, on most systems in seconds since 1970. Pass NULL if you only need the result.",
        ),
    ),
    (
        &["clock"],
        msg(
            "The time that the program has used so far. Divide a difference by CLOCKS_PER_SEC for seconds.",
        ),
    ),
    (
        &["localtime", "gmtime"],
        msg(
            "Splits a time into year, month, day and so on. The year counts from 1900 and the month from 0. The next call writes over the result.",
        ),
    ),
    (
        &["strftime"],
        msg("Writes a date or time as a text, with a pattern such as %Y-%m-%d %H:%M."),
    ),
];

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{FUNCTIONS, explained};

    #[test]
    fn explains_only_functions_of_the_c_library() {
        assert!(
            explained("strlen", "<string.h>")
                .unwrap()
                .contains("length")
        );
        assert_eq!(
            explained("std::round", "<cmath>"),
            explained("lround", "<math.h>")
        );
        // These do something else, although they have the same names.
        assert_eq!(explained("remove", "\"list.h\""), None);
        assert_eq!(explained("std::remove", "<algorithm>"), None);
        assert_eq!(explained("time", "<raylib.h>"), None);
        assert_eq!(explained("strange", "<string.h>"), None);
    }

    #[test]
    fn names_each_function_once() {
        let mut names: Vec<_> = FUNCTIONS.iter().flat_map(|(names, _)| *names).collect();
        let all = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all);
    }
}
