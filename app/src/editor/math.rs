//! LaTeX to readable Unicode, for sheets that carry equations.

use crate::{Block, WritingApp};

impl WritingApp {
    /// Minimal LaTeX-to-Unicode renderer for equations. It covers Greek
    /// letters, common operators and relations, fractions, roots,
    /// superscripts/subscripts, text groups, and accents — enough to read
    /// inline and display math in every export without a typesetting
    /// engine. Unknown commands fall back to their bare name.
    /// A display-equation block: the readable form plus the LaTeX it came
    /// from. Equations without LaTeX (imported as plain text) still work.
    pub(crate) fn math_block(latex: &str) -> Block {
        Block::Math {
            text: Self::latex_to_unicode(latex),
            latex: Some(latex.to_string()),
        }
    }

    pub(crate) fn latex_to_unicode(src: &str) -> String {
        fn superscript(s: &str) -> String {
            const MAP: &[(char, char)] = &[
                ('0', '\u{2070}'),
                ('1', '\u{00b9}'),
                ('2', '\u{00b2}'),
                ('3', '\u{00b3}'),
                ('4', '\u{2074}'),
                ('5', '\u{2075}'),
                ('6', '\u{2076}'),
                ('7', '\u{2077}'),
                ('8', '\u{2078}'),
                ('9', '\u{2079}'),
                ('+', '\u{207a}'),
                ('-', '\u{207b}'),
                ('=', '\u{207c}'),
                ('(', '\u{207d}'),
                (')', '\u{207e}'),
                ('n', '\u{207f}'),
                ('i', '\u{2071}'),
            ];
            let mut out = String::new();
            for c in s.chars() {
                match MAP.iter().find(|(from, _)| *from == c) {
                    Some((_, to)) => out.push(*to),
                    None => return format!("^({s})"),
                }
            }
            out
        }
        fn subscript(s: &str) -> String {
            const MAP: &[(char, char)] = &[
                ('0', '\u{2080}'),
                ('1', '\u{2081}'),
                ('2', '\u{2082}'),
                ('3', '\u{2083}'),
                ('4', '\u{2084}'),
                ('5', '\u{2085}'),
                ('6', '\u{2086}'),
                ('7', '\u{2087}'),
                ('8', '\u{2088}'),
                ('9', '\u{2089}'),
                ('+', '\u{208a}'),
                ('-', '\u{208b}'),
                ('=', '\u{208c}'),
                ('(', '\u{208d}'),
                (')', '\u{208e}'),
                ('a', '\u{2090}'),
                ('e', '\u{2091}'),
                ('h', '\u{2095}'),
                ('i', '\u{1d62}'),
                ('j', '\u{2c7c}'),
                ('k', '\u{2096}'),
                ('l', '\u{2097}'),
                ('m', '\u{2098}'),
                ('n', '\u{2099}'),
                ('o', '\u{2092}'),
                ('p', '\u{209a}'),
                ('r', '\u{1d63}'),
                ('s', '\u{209b}'),
                ('t', '\u{209c}'),
                ('u', '\u{1d64}'),
                ('v', '\u{1d65}'),
                ('x', '\u{2093}'),
            ];
            let mut out = String::new();
            for c in s.chars() {
                match MAP.iter().find(|(from, _)| *from == c) {
                    Some((_, to)) => out.push(*to),
                    None => return format!("_({s})"),
                }
            }
            out
        }
        fn fraction_arg(s: &str) -> String {
            let t = s.trim();
            if t.chars().count() <= 1 || (t.starts_with('(') && t.ends_with(')')) {
                t.to_string()
            } else {
                format!("({t})")
            }
        }
        fn read_group(chars: &[char], i: &mut usize) -> String {
            while *i < chars.len() && chars[*i].is_whitespace() {
                *i += 1;
            }
            if *i >= chars.len() {
                return String::new();
            }
            if chars[*i] == '{' {
                let start = *i + 1;
                let mut depth = 1usize;
                *i += 1;
                while *i < chars.len() && depth > 0 {
                    if chars[*i] == '{' {
                        depth += 1;
                    } else if chars[*i] == '}' {
                        depth -= 1;
                    }
                    *i += 1;
                }
                let end = if depth == 0 { *i - 1 } else { chars.len() };
                chars[start..end].iter().collect()
            } else if chars[*i] == '\\' {
                let start = *i;
                *i += 1;
                while *i < chars.len() && chars[*i].is_ascii_alphabetic() {
                    *i += 1;
                }
                chars[start..*i].iter().collect()
            } else {
                let c = chars[*i];
                *i += 1;
                c.to_string()
            }
        }
        let chars: Vec<char> = src.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '\\' => {
                    if i + 1 >= chars.len() {
                        i += 1;
                        continue;
                    }
                    let next = chars[i + 1];
                    if next.is_ascii_alphabetic() {
                        let start = i + 1;
                        let mut j = start;
                        while j < chars.len() && chars[j].is_ascii_alphabetic() {
                            j += 1;
                        }
                        let cmd: String = chars[start..j].iter().collect();
                        i = j;
                        match cmd.as_str() {
                            "frac" => {
                                let a = read_group(&chars, &mut i);
                                let b = read_group(&chars, &mut i);
                                let a = Self::latex_to_unicode(&a);
                                let b = Self::latex_to_unicode(&b);
                                out.push_str(&format!("{}/{}", fraction_arg(&a), fraction_arg(&b)));
                            }
                            "sqrt" => {
                                let a = read_group(&chars, &mut i);
                                out.push_str(&format!("√({})", Self::latex_to_unicode(&a)));
                            }
                            "text" | "mathrm" | "mathbf" | "mathit" | "mathcal"
                            | "operatorname" | "mathbb" => {
                                let a = read_group(&chars, &mut i);
                                out.push_str(&Self::latex_to_unicode(&a));
                            }
                            "hat" | "bar" | "vec" | "dot" | "ddot" => {
                                let a = Self::latex_to_unicode(&read_group(&chars, &mut i));
                                let mark = match cmd.as_str() {
                                    "hat" => '\u{0302}',
                                    "bar" => '\u{0304}',
                                    "vec" => '\u{20d7}',
                                    "dot" => '\u{0307}',
                                    _ => '\u{0308}',
                                };
                                out.push_str(&a);
                                out.push(mark);
                            }
                            "left" | "right" | "big" | "Big" | "bigl" | "bigr" => {}
                            "begin" | "end" => {
                                let _ = read_group(&chars, &mut i);
                            }
                            "quad" => out.push_str("  "),
                            "qquad" => out.push_str("    "),
                            "space" | "," | ";" | ":" => out.push(' '),
                            "!" => {}
                            "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "log" | "ln"
                            | "exp" | "lim" | "max" | "min" | "det" | "gcd" => {
                                out.push_str(&cmd);
                            }
                            "mod" => out.push_str("mod"),
                            _ => {
                                if let Some(sym) = Self::latex_symbol(&cmd) {
                                    out.push_str(sym);
                                } else {
                                    out.push_str(&cmd);
                                }
                            }
                        }
                    } else {
                        i += 2;
                        match next {
                            '\\' => out.push('\n'),
                            ',' | ';' | ':' | ' ' => out.push(' '),
                            '!' => {}
                            '{' | '}' | '%' | '$' | '&' | '_' | '#' => out.push(next),
                            c => out.push(c),
                        }
                    }
                }
                '^' => {
                    i += 1;
                    let group = read_group(&chars, &mut i);
                    let converted = Self::latex_to_unicode(&group);
                    out.push_str(&superscript(&converted));
                }
                '_' => {
                    i += 1;
                    let group = read_group(&chars, &mut i);
                    let converted = Self::latex_to_unicode(&group);
                    out.push_str(&subscript(&converted));
                }
                '{' | '}' => i += 1,
                '&' | '~' => {
                    out.push(' ');
                    i += 1;
                }
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
        out.trim().to_string()
    }

    /// Unicode symbol for a LaTeX command name.
    pub(crate) fn latex_symbol(cmd: &str) -> Option<&'static str> {
        Some(match cmd {
            "alpha" => "α",
            "beta" => "β",
            "gamma" => "γ",
            "delta" => "δ",
            "epsilon" => "ε",
            "varepsilon" => "ϵ",
            "zeta" => "ζ",
            "eta" => "η",
            "theta" => "θ",
            "vartheta" => "ϑ",
            "iota" => "ι",
            "kappa" => "κ",
            "lambda" => "λ",
            "mu" => "μ",
            "nu" => "ν",
            "xi" => "ξ",
            "pi" => "π",
            "varpi" => "ϖ",
            "rho" => "ρ",
            "varrho" => "ϱ",
            "sigma" => "σ",
            "varsigma" => "ς",
            "tau" => "τ",
            "upsilon" => "υ",
            "phi" => "φ",
            "varphi" => "ϕ",
            "chi" => "χ",
            "psi" => "ψ",
            "omega" => "ω",
            "Gamma" => "Γ",
            "Delta" => "Δ",
            "Theta" => "Θ",
            "Lambda" => "Λ",
            "Xi" => "Ξ",
            "Pi" => "Π",
            "Sigma" => "Σ",
            "Upsilon" => "Υ",
            "Phi" => "Φ",
            "Psi" => "Ψ",
            "Omega" => "Ω",
            "times" => "×",
            "cdot" => "·",
            "div" => "÷",
            "pm" => "±",
            "mp" => "∓",
            "leq" | "le" => "≤",
            "geq" | "ge" => "≥",
            "neq" | "ne" => "≠",
            "approx" => "≈",
            "equiv" => "≡",
            "propto" => "∝",
            "sim" => "∼",
            "simeq" => "≃",
            "cong" => "≅",
            "infty" => "∞",
            "partial" => "∂",
            "nabla" => "∇",
            "forall" => "∀",
            "exists" => "∃",
            "in" => "∈",
            "notin" => "∉",
            "subset" => "⊂",
            "subseteq" => "⊆",
            "supset" => "⊃",
            "supseteq" => "⊇",
            "cup" => "∪",
            "cap" => "∩",
            "emptyset" | "varnothing" => "∅",
            "to" | "rightarrow" => "→",
            "leftarrow" => "←",
            "leftrightarrow" => "↔",
            "Rightarrow" => "⇒",
            "Leftarrow" => "⇐",
            "Leftrightarrow" => "⇔",
            "mapsto" => "↦",
            "sum" => "∑",
            "prod" => "∏",
            "int" => "∫",
            "oint" => "∮",
            "ldots" | "dots" => "…",
            "cdots" => "⋯",
            "degree" => "°",
            "angle" => "∠",
            "perp" => "⊥",
            "parallel" => "∥",
            "prime" => "′",
            "ast" => "∗",
            "star" => "⋆",
            "circ" => "∘",
            "bullet" => "•",
            "therefore" => "∴",
            "because" => "∵",
            "ell" => "ℓ",
            "hbar" => "ℏ",
            "Re" => "ℜ",
            "Im" => "ℑ",
            "aleph" => "ℵ",
            "langle" => "⟨",
            "rangle" => "⟩",
            "lceil" => "⌈",
            "rceil" => "⌉",
            "lfloor" => "⌊",
            "rfloor" => "⌋",
            _ => return None,
        })
    }
}
