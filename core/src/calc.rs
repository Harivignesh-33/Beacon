//! Calculator: a small Pratt parser (no eval, no dependencies).
//!
//! Supports + - * / % ^ ** ! , parentheses, implicit multiplication (2pi, 3(4+1)),
//! percentages (20% of 450, 120 + 18%), "mod", "x" as multiply, thousands separators,
//! hex/bin/oct literals, functions and constants, and "255 in hex|bin|oct|roman".

use std::f64::consts;

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char), // + - * / ^ ( ) , !
    Mod,
    Percent,
}

const FUNCS: &[&str] = &[
    "sqrt", "cbrt", "abs", "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh",
    "ln", "log", "log10", "log2", "exp", "round", "floor", "ceil", "fact", "factorial", "min", "max",
    "pow", "hypot", "rad", "deg", "avg", "sum",
];
const CONSTS: &[(&str, f64)] = &[
    ("pi", consts::PI),
    ("e", consts::E),
    ("tau", consts::TAU),
    ("phi", 1.618_033_988_749_895),
];

fn preprocess(raw: &str) -> String {
    let mut s = raw
        .trim()
        .to_lowercase()
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-")
        .replace('π', "pi")
        .replace('√', "sqrt")
        .replace("**", "^")
        .replace('²', "^2")
        .replace('³', "^3");
    // drop thousands separators: a comma between a digit and exactly three digits
    let b: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in b.iter().enumerate() {
        if c == ','
            && i > 0
            && b[i - 1].is_ascii_digit()
            && b.len() >= i + 4
            && b[i + 1..i + 4].iter().all(|c| c.is_ascii_digit())
            && b.get(i + 4).is_none_or(|c| !c.is_ascii_digit())
        {
            continue;
        }
        out.push(c);
    }
    s = out;
    // "A + B%" -> "(A)*(1+B/100)"
    if let Some(stripped) = s.trim_end().strip_suffix('%') {
        if let Some(pos) = stripped.rfind(['+', '-']) {
            let (left, right) = (stripped[..pos].trim(), stripped[pos + 1..].trim());
            if !left.is_empty() && !right.is_empty() && right.parse::<f64>().is_ok() {
                let sign = &stripped[pos..pos + 1];
                return format!("({left})*(1{sign}{right}/100)");
            }
        }
    }
    s
}

fn tokenize(s: &str) -> Option<Vec<Tok>> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut toks = Vec::new();
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            // radix literals
            if ch == '0' && matches!(c.get(i + 1), Some('x' | 'b' | 'o')) {
                let radix = match c[i + 1] {
                    'x' => 16,
                    'b' => 2,
                    _ => 8,
                };
                let mut j = i + 2;
                while j < c.len() && (c[j].is_digit(radix) || c[j] == '_') {
                    j += 1;
                }
                if j > i + 2 {
                    let digits: String = c[i + 2..j].iter().filter(|&&d| d != '_').collect();
                    toks.push(Tok::Num(i64::from_str_radix(&digits, radix).ok()? as f64));
                    i = j;
                    continue;
                }
            }
            let mut j = i;
            while j < c.len() && (c[j].is_ascii_digit() || c[j] == '.') {
                j += 1;
            }
            // exponent: 1e5, 2.5e-3 (only when followed by digits)
            if j < c.len() && c[j] == 'e' {
                let mut k = j + 1;
                if k < c.len() && (c[k] == '-' || c[k] == '+') {
                    k += 1;
                }
                if k < c.len() && c[k].is_ascii_digit() {
                    while k < c.len() && c[k].is_ascii_digit() {
                        k += 1;
                    }
                    j = k;
                }
            }
            let txt: String = c[i..j].iter().collect();
            toks.push(Tok::Num(txt.parse().ok()?));
            i = j;
            continue;
        }
        if ch.is_alphabetic() {
            let mut j = i;
            while j < c.len() && (c[j].is_alphanumeric() || c[j] == '_') {
                j += 1;
            }
            let word: String = c[i..j].iter().collect();
            i = j;
            match word.as_str() {
                "mod" => toks.push(Tok::Mod),
                "of" => {
                    // "20% of 450" — the percent before already divided by 100
                    toks.push(Tok::Op('*'));
                }
                "x" if matches!(toks.last(), Some(Tok::Num(_) | Tok::Op(')') | Tok::Percent)) => {
                    toks.push(Tok::Op('*'))
                }
                _ => toks.push(Tok::Ident(word)),
            }
            continue;
        }
        if ch == '%' {
            // modulo if an operand follows (other than "of"), else percent
            let rest: String = c[i + 1..].iter().collect();
            let rest = rest.trim_start();
            let operand_follows = rest
                .chars()
                .next()
                .is_some_and(|n| n.is_ascii_digit() || n == '(' || n == '.' || n.is_alphabetic())
                && !rest.starts_with("of");
            toks.push(if operand_follows { Tok::Mod } else { Tok::Percent });
            i += 1;
            continue;
        }
        if "+-*/^(),!".contains(ch) {
            toks.push(Tok::Op(ch));
            i += 1;
            continue;
        }
        return None;
    }
    Some(toks)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    fn expr(&mut self, min_bp: u8) -> Option<f64> {
        self.depth += 1;
        if self.depth > 200 {
            return None;
        }
        let mut lhs = match self.next()? {
            Tok::Num(n) => n,
            Tok::Op('(') => {
                let v = self.expr(0)?;
                if self.next()? != Tok::Op(')') {
                    return None;
                }
                v
            }
            Tok::Op('-') => -self.expr(5)?,
            Tok::Op('+') => self.expr(5)?,
            Tok::Ident(name) => self.ident(&name)?,
            _ => return None,
        };
        loop {
            let tok = match self.peek() {
                None => break,
                Some(t) => t.clone(),
            };
            // postfix
            match tok {
                Tok::Op('!') => {
                    self.pos += 1;
                    lhs = factorial(lhs)?;
                    continue;
                }
                Tok::Percent => {
                    self.pos += 1;
                    lhs /= 100.0;
                    continue;
                }
                _ => {}
            }
            let (lbp, rbp, op) = match tok {
                Tok::Op('+') => (1, 2, '+'),
                Tok::Op('-') => (1, 2, '-'),
                Tok::Op('*') => (3, 4, '*'),
                Tok::Op('/') => (3, 4, '/'),
                Tok::Mod => (3, 4, '%'),
                Tok::Op('^') => (7, 6, '^'),
                // implicit multiplication: 2pi, 3(1+2), (a)(b)
                Tok::Ident(_) | Tok::Op('(') => (3, 4, 'i'),
                Tok::Num(_) if matches!(self.toks.get(self.pos.wrapping_sub(1)), Some(Tok::Op(')'))) => {
                    (3, 4, 'i')
                }
                _ => break,
            };
            if lbp < min_bp {
                break;
            }
            if op != 'i' {
                self.pos += 1;
            }
            let rhs = self.expr(rbp)?;
            lhs = match op {
                '+' => lhs + rhs,
                '-' => lhs - rhs,
                '*' | 'i' => lhs * rhs,
                '/' => {
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs / rhs
                }
                '%' => {
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs.rem_euclid(rhs)
                }
                '^' => lhs.powf(rhs),
                _ => unreachable!(),
            };
        }
        self.depth -= 1;
        Some(lhs)
    }

    fn ident(&mut self, name: &str) -> Option<f64> {
        if let Some((_, v)) = CONSTS.iter().find(|(n, _)| *n == name) {
            return Some(*v);
        }
        if !FUNCS.contains(&name) {
            return None;
        }
        // function: name(args) or name arg  (sqrt 2)
        let mut args = Vec::new();
        if self.peek() == Some(&Tok::Op('(')) {
            self.pos += 1;
            if self.peek() != Some(&Tok::Op(')')) {
                loop {
                    args.push(self.expr(0)?);
                    match self.next()? {
                        Tok::Op(',') => continue,
                        Tok::Op(')') => break,
                        _ => return None,
                    }
                }
            } else {
                self.pos += 1;
            }
        } else {
            args.push(self.expr(6)?);
        }
        let a = |i: usize| args.get(i).copied();
        let one = || if args.len() == 1 { a(0) } else { None };
        Some(match name {
            "sqrt" => one()?.sqrt(),
            "cbrt" => one()?.cbrt(),
            "abs" => one()?.abs(),
            "sin" => one()?.sin(),
            "cos" => one()?.cos(),
            "tan" => one()?.tan(),
            "asin" => one()?.asin(),
            "acos" => one()?.acos(),
            "atan" => one()?.atan(),
            "sinh" => one()?.sinh(),
            "cosh" => one()?.cosh(),
            "tanh" => one()?.tanh(),
            "ln" => one()?.ln(),
            "log" | "log10" => one()?.log10(),
            "log2" => one()?.log2(),
            "exp" => one()?.exp(),
            "round" => match args.len() {
                1 => a(0)?.round(),
                2 => {
                    let p = 10f64.powi(a(1)? as i32);
                    (a(0)? * p).round() / p
                }
                _ => return None,
            },
            "floor" => one()?.floor(),
            "ceil" => one()?.ceil(),
            "fact" | "factorial" => factorial(one()?)?,
            "min" if !args.is_empty() => args.iter().copied().fold(f64::INFINITY, f64::min),
            "max" if !args.is_empty() => args.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            "sum" => args.iter().sum(),
            "avg" if !args.is_empty() => args.iter().sum::<f64>() / args.len() as f64,
            "pow" if args.len() == 2 => a(0)?.powf(a(1)?),
            "hypot" if args.len() == 2 => a(0)?.hypot(a(1)?),
            "rad" => one()?.to_radians(),
            "deg" => one()?.to_degrees(),
            _ => return None,
        })
    }
}

fn factorial(n: f64) -> Option<f64> {
    if n < 0.0 || n > 170.0 || n.fract() != 0.0 {
        return None;
    }
    Some((1..=n as u64).fold(1.0, |acc, k| acc * k as f64))
}

/// Evaluate an expression; None if it is not valid math.
pub fn evaluate(raw: &str) -> Option<f64> {
    let s = preprocess(raw);
    if s.is_empty() || s.len() > 300 {
        return None;
    }
    let toks = tokenize(&s)?;
    let mut p = Parser { toks, pos: 0, depth: 0 };
    let v = p.expr(0)?;
    if p.pos != p.toks.len() || !v.is_finite() {
        return None;
    }
    Some(v)
}

/// Heuristic: should this query be offered as a calculation (without "=")?
pub fn looks_like_math(raw: &str) -> bool {
    let t = raw.trim().to_lowercase();
    if t.is_empty() {
        return false;
    }
    let is_literal = t.starts_with("0x") || t.starts_with("0b") || t.starts_with("0o");
    let only_number = t.chars().all(|c| c.is_ascii_digit() || ".,- ".contains(c));
    if only_number && !is_literal {
        return false;
    }
    // dates like 2026-11-27 or 27/11/2026
    let parts: Vec<&str> = t.split(['-', '/', '.']).collect();
    if parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.len() <= 4 && p.chars().all(|c| c.is_ascii_digit())) {
        return false;
    }
    let has_op = t.chars().any(|c| "+-*/%^()!×÷√²³".contains(c));
    let has_word = t
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| FUNCS.contains(&w) || matches!(w, "pi" | "tau" | "phi" | "of" | "mod"));
    let has_digit = t.chars().any(|c| c.is_ascii_digit());
    is_literal || (has_digit && (has_op || has_word)) || (has_word && t != "e" && t != "of" && t != "mod")
}

fn group_thousands(int_part: &str) -> String {
    let bytes = int_part.as_bytes();
    let mut out = String::with_capacity(int_part.len() + int_part.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Pretty: thousands separators, up to 12 significant digits.
pub fn format_num(v: f64) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    let a = v.abs();
    if a >= 1e15 || (a != 0.0 && a < 1e-6) {
        return format!("{sign}{a:.6e}");
    }
    if a.fract() == 0.0 {
        return format!("{sign}{}", group_thousands(&format!("{a:.0}")));
    }
    let int_digits = if a < 1.0 { 1 } else { a.log10().floor() as i32 + 1 };
    let decimals = (12 - int_digits).clamp(0, 12) as usize;
    let s = format!("{a:.decimals$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let (ip, fp) = s.split_once('.').unwrap_or((s, ""));
    let mut out = format!("{sign}{}", group_thousands(ip));
    if !fp.is_empty() {
        out.push('.');
        out.push_str(fp);
    }
    out
}

/// Same as [`format_num`] without separators — what gets copied.
pub fn plain_num(v: f64) -> String {
    format_num(v).replace(',', "")
}

pub fn to_roman(mut n: u64) -> Option<String> {
    if n == 0 || n >= 4000 {
        return None;
    }
    let table = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
        (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut out = String::new();
    for (v, r) in table {
        while n >= v {
            out.push_str(r);
            n -= v;
        }
    }
    Some(out)
}

/// "255 in hex" / "0xff to dec" / "2024 in roman"
pub fn base_convert(raw: &str) -> Option<(String, String)> {
    let t = raw.trim().to_lowercase();
    for sep in [" in ", " to ", " as "] {
        if let Some((src, target)) = t.rsplit_once(sep) {
            let target = target.trim();
            let v = evaluate(src)?;
            if v.fract() != 0.0 || v.abs() > 9.0e15 {
                return None;
            }
            let n = v as i64;
            let s = match target {
                "hex" | "hexadecimal" => format!("{n:#x}"),
                "bin" | "binary" => format!("{n:#b}"),
                "oct" | "octal" => format!("{n:#o}"),
                "dec" | "decimal" => n.to_string(),
                "roman" => to_roman(n.unsigned_abs())?,
                _ => return None,
            };
            return Some((s, format!("{} in {}", src.trim(), target)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(s: &str) -> f64 {
        evaluate(s).unwrap_or_else(|| panic!("failed: {s}"))
    }

    #[test]
    fn arithmetic() {
        assert_eq!(ev("2+3*4"), 14.0);
        assert_eq!(ev("2^10"), 1024.0);
        assert_eq!(ev("2**3**2"), 512.0);
        assert_eq!(ev("-2^2"), -4.0);
        assert_eq!(ev("(1+2)(3+4)"), 21.0);
        assert_eq!(ev("2pi"), 2.0 * consts::PI);
        assert_eq!(ev("5!"), 120.0);
        assert_eq!(ev("10 mod 3"), 1.0);
        assert_eq!(ev("10 % 3"), 1.0);
        assert_eq!(ev("3 x 4"), 12.0);
        assert_eq!(ev("1,000,000 / 4"), 250000.0);
        assert_eq!(ev("0xff + 1"), 256.0);
        assert_eq!(ev("sqrt(16) + sqrt 9"), 7.0);
        assert_eq!(ev("max(1, 7, 3)"), 7.0);
        assert_eq!(ev("round(3.14159, 2)"), 3.14);
        assert_eq!(ev("1.5e3"), 1500.0);
    }

    #[test]
    fn percentages() {
        assert_eq!(ev("20% of 450"), 90.0);
        assert!((ev("2^10+15%") - 1177.6).abs() < 1e-9);
        assert_eq!(ev("200 - 10%"), 180.0);
        assert_eq!(ev("50%"), 0.5);
    }

    #[test]
    fn rejects() {
        assert!(evaluate("1/0").is_none());
        assert!(evaluate("hello").is_none());
        assert!(evaluate("2 +").is_none());
        assert!(!looks_like_math("2026-11-27"));
        assert!(!looks_like_math("42"));
        assert!(!looks_like_math("firefox"));
        assert!(looks_like_math("2+2"));
        assert!(looks_like_math("sqrt(2)"));
        assert!(looks_like_math("0xff"));
    }

    #[test]
    fn formatting() {
        assert_eq!(format_num(1177.6), "1,177.6");
        assert_eq!(format_num(1234567.0), "1,234,567");
        assert_eq!(format_num(-0.5), "-0.5");
        assert_eq!(format_num(2f64.sqrt()), "1.41421356237");
        assert_eq!(plain_num(1234567.25), "1234567.25");
        assert_eq!(base_convert("255 in hex").unwrap().0, "0xff");
        assert_eq!(base_convert("2024 in roman").unwrap().0, "MMXXIV");
    }
}
