//! What an instruction does, in a few words, for x86, ARM and WebAssembly.

use clover_words::{msg, t};

const GROUPS: &[(&str, &[&str])] = &[
    (
        msg("Copies a value"),
        &[
            "mov",
            "movabs",
            "movq",
            "movd",
            "movss",
            "movsd",
            "movaps",
            "movapd",
            "movups",
            "movupd",
            "movdqa",
            "movdqu",
            "vmovss",
            "vmovsd",
            "vmovaps",
            "vmovapd",
            "vmovups",
            "vmovupd",
            "vmovdqa",
            "vmovdqu",
            "vmovd",
            "vmovq",
            "fmov",
            "movz",
            "movk",
            "movn",
            "movi",
            "local.get",
            "local.set",
            "local.tee",
            "global.get",
            "global.set",
        ],
    ),
    (
        msg("Copies a small number into a larger place"),
        &[
            "movzx", "movsx", "movsxd", "cdq", "cdqe", "cqo", "cwde", "sxtw", "sxtb", "sxth",
            "uxtb", "uxth", "uxtw",
        ],
    ),
    (
        msg("Reads from memory"),
        &[
            "ldr", "ldrb", "ldrh", "ldrsb", "ldrsh", "ldrsw", "ldur", "ldurb", "ldp",
        ],
    ),
    (
        msg("Writes to memory"),
        &["str", "strb", "strh", "stur", "sturb", "stp"],
    ),
    (
        msg("Works out an address, or adds without touching anything else"),
        &["lea", "adr", "adrp"],
    ),
    (
        msg("Adds"),
        &[
            "add", "adc", "inc", "addss", "addsd", "addps", "addpd", "paddd", "paddq", "paddw",
            "paddb", "vaddss", "vaddsd", "vaddps", "vaddpd", "vpaddd", "vpaddq", "adds", "fadd",
            "xadd", "faddp", "addv", "addp", "haddps", "haddpd",
        ],
    ),
    (
        msg("Subtracts"),
        &[
            "sub", "sbb", "dec", "subss", "subsd", "subps", "subpd", "psubd", "psubq", "vsubss",
            "vsubsd", "vsubps", "vsubpd", "vpsubd", "subs", "fsub",
        ],
    ),
    (
        msg("Multiplies"),
        &[
            "mul", "imul", "mulss", "mulsd", "mulps", "mulpd", "pmulld", "pmuludq", "vmulss",
            "vmulsd", "vmulps", "vmulpd", "vpmulld", "smull", "umull", "smulh", "umulh", "fmul",
        ],
    ),
    (
        msg("Multiplies and adds at once"),
        &[
            "madd", "msub", "fmadd", "fmsub", "fmla", "mla", "smaddl", "umaddl",
        ],
    ),
    (
        msg("Divides, which takes much longer than other calculations"),
        &[
            "div", "idiv", "divss", "divsd", "divps", "divpd", "vdivss", "vdivsd", "vdivps",
            "vdivpd", "sdiv", "udiv", "fdiv",
        ],
    ),
    (msg("Changes the sign"), &["neg", "negs", "fneg"]),
    (
        msg("Combines the bits of two values. Combining a value with itself this way makes it 0"),
        &[
            "xor", "xorps", "xorpd", "pxor", "vxorps", "vxorpd", "vpxor", "eor",
        ],
    ),
    (
        msg("Keeps or combines single bits"),
        &[
            "and", "or", "not", "andps", "andpd", "andnps", "pand", "por", "vpand", "vpor",
            "vandps", "vandpd", "orr", "bic", "mvn", "ands", "orn", "ubfx", "sbfx", "bfi", "bt",
            "bsf", "bsr", "tzcnt", "lzcnt", "popcnt", "clz", "rbit",
        ],
    ),
    (
        msg("Moves bits to the left or right, often to multiply or divide by 2, 4, 8 and so on"),
        &[
            "shl", "shr", "sal", "sar", "rol", "ror", "shld", "shrd", "sarx", "shlx", "shrx",
            "psrld", "psrlq", "pslld", "psllq", "psrldq", "pslldq", "lsl", "lsr", "asr",
        ],
    ),
    (
        msg("Compares, for the instruction after it"),
        &[
            "cmp", "test", "ucomiss", "ucomisd", "comiss", "comisd", "vucomiss", "vucomisd",
            "vcomiss", "vcomisd", "fcmp", "cmn", "tst", "ccmp",
        ],
    ),
    (
        msg("Goes on somewhere else"),
        &["jmp", "b", "br", "return_call"],
    ),
    (
        msg("Calls a function"),
        &["call", "bl", "blr", "call_indirect"],
    ),
    (
        msg("Goes back to the caller"),
        &["ret", "retn", "retaa", "return"],
    ),
    (msg("Puts a value on the stack"), &["push"]),
    (msg("Takes a value from the stack"), &["pop"]),
    (
        msg("Changes between whole numbers and decimals, or their size"),
        &[
            "cvtsi2sd",
            "cvtsi2ss",
            "cvttsd2si",
            "cvttss2si",
            "cvtss2sd",
            "cvtsd2ss",
            "cvtdq2pd",
            "cvtdq2ps",
            "cvttps2dq",
            "vcvtsi2sd",
            "vcvtsi2ss",
            "vcvttsd2si",
            "vcvttss2si",
            "vcvtss2sd",
            "vcvtsd2ss",
            "scvtf",
            "ucvtf",
            "fcvt",
            "fcvtzs",
            "fcvtzu",
        ],
    ),
    (
        msg("Takes a square root"),
        &[
            "sqrtss", "sqrtsd", "sqrtps", "sqrtpd", "vsqrtss", "vsqrtsd", "fsqrt",
        ],
    ),
    (
        msg("Keeps the smaller or the larger value"),
        &[
            "minss", "minsd", "maxss", "maxsd", "minps", "maxps", "minpd", "maxpd", "vminss",
            "vminsd", "vmaxss", "vmaxsd", "fmin", "fmax", "fminnm", "fmaxnm", "pminsd", "pmaxsd",
        ],
    ),
    (
        msg("Puts the parts of a large value in another order"),
        &[
            "pshufd",
            "pshufb",
            "shufps",
            "shufpd",
            "unpcklps",
            "unpcklpd",
            "unpckhpd",
            "punpckldq",
            "punpcklqdq",
            "vpermq",
            "vpshufd",
            "vextracti128",
            "vextractf128",
            "movhlps",
            "movlhps",
            "movshdup",
            "dup",
            "ext",
            "zip1",
            "zip2",
        ],
    ),
    (
        msg("Marks a place where a jump may arrive, against attacks"),
        &["endbr64", "endbr32", "bti", "paciasp", "autiasp"],
    ),
    (msg("Does nothing"), &["nop", "int3"]),
    (
        msg("Should never be reached, and ends the program"),
        &["ud2", "brk", "udf", "unreachable", "trap"],
    ),
];

const JUMP: &str = msg("Goes on somewhere else, if the comparison before it says so");
const CHOOSE: &str = msg("Uses one of two values, by the comparison before it, without a jump");

/// Nothing for the rare ones.
pub fn explain(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    let found = GROUPS
        .iter()
        .find(|(_, names)| names.contains(&name.as_str()));
    if let Some((words, _)) = found {
        return Some(t(words));
    }
    let starts = |all: &[&str]| all.iter().any(|start| name.starts_with(start));
    if starts(&[
        "cmov", "set", "csel", "cset", "csinc", "csinv", "csneg", "fcsel", "select",
    ]) {
        return Some(t(CHOOSE));
    }
    let is_jump = name.len() <= 5 && name.starts_with('j')
        || name.starts_with("b.")
        || matches!(name.as_str(), "cbz" | "cbnz" | "tbz" | "tbnz" | "br_if");
    if is_jump {
        return Some(t(JUMP));
    }
    // WebAssembly names the type first: `i32.add`.
    let (_, action) = name.split_once('.')?;
    let known = match action.split(['_', '8', '1', '3']).next()? {
        "load" => "ldr",
        "store" => "str",
        "const" => "mov",
        "shl" | "shr" => "shl",
        "eq" | "ne" | "lt" | "gt" | "le" | "ge" | "eqz" => "cmp",
        "rem" => "div",
        "convert" | "trunc" | "extend" | "wrap" | "promote" | "demote" => "scvtf",
        other => other,
    };
    let found = GROUPS.iter().find(|(_, names)| names.contains(&known));
    found.map(|(words, _)| t(words))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_usual_ones() {
        for (name, words) in [
            ("mov", "Copies a value"),
            ("jne", JUMP),
            ("b.lt", JUMP),
            ("cmovg", CHOOSE),
            ("i32.add", "Adds"),
            (
                "f64.div",
                "Divides, which takes much longer than other calculations",
            ),
            ("i32.load8_u", "Reads from memory"),
            ("BL", "Calls a function"),
        ] {
            assert_eq!(explain(name), Some(words), "{name}");
        }
        assert_eq!(explain("vgatherdps"), None);
    }

    #[test]
    fn no_instruction_is_in_two_groups() {
        let mut all: Vec<_> = GROUPS.iter().flat_map(|(_, names)| *names).collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
    }
}
