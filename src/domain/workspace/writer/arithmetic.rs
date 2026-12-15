use std::collections::BTreeSet;

type Checked<T> = Result<T, &'static str>;

// Exact rational arithmetic: a non-terminating quotient stays a fraction.
#[derive(Clone, Copy)]
struct Ratio(i128, i128);

impl Ratio {
    fn reduce(n: i128, d: i128) -> Checked<Self> {
        if d == 0 {
            return Err("division-by-zero");
        }
        let mut a = n.checked_abs().ok_or("overflow")?;
        let mut b = d.checked_abs().ok_or("overflow")?;
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let gcd = if d < 0 { -a } else { a };
        Ok(Self(n / gcd, d / gcd))
    }

    fn parse(text: &str) -> Checked<Self> {
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        if whole.is_empty() || text.ends_with('.') || text.len() > 28 || fraction.len() > 12 {
            return Err("invalid-number");
        }
        let n = text
            .replace('.', "")
            .parse()
            .map_err(|_| "invalid-number")?;
        Self::reduce(n, 10i128.pow(fraction.len() as u32))
    }

    fn combine(self, op: u8, rhs: Self) -> Checked<Self> {
        let mul = |a: i128, b: i128| a.checked_mul(b).ok_or("overflow");
        match op {
            b'*' => Self::reduce(mul(self.0, rhs.0)?, mul(self.1, rhs.1)?),
            b'/' => Self::reduce(mul(self.0, rhs.1)?, mul(self.1, rhs.0)?),
            b'+' | b'-' => {
                let a = mul(self.0, rhs.1)?;
                let b = mul(rhs.0, self.1)?;
                let n = if op == b'+' {
                    a.checked_add(b)
                } else {
                    a.checked_sub(b)
                };
                Self::reduce(n.ok_or("overflow")?, mul(self.1, rhs.1)?)
            }
            _ => Err("unknown-operator"),
        }
    }

    fn render(self) -> String {
        let mut remainder = self.0.abs() % self.1;
        let mut rendered = format!(
            "{}{}",
            if self.0 < 0 { "-" } else { "" },
            self.0.abs() / self.1
        );
        if remainder == 0 {
            return rendered;
        }
        rendered.push('.');
        for _ in 0..12 {
            let Some(step) = remainder.checked_mul(10) else {
                break;
            };
            rendered.push_str(&(step / self.1).to_string());
            remainder = step % self.1;
            if remainder == 0 {
                return rendered;
            }
        }
        format!("{}/{}", self.0, self.1)
    }
}

struct Parser<'a> {
    rest: &'a str,
    operands: BTreeSet<&'a str>,
    operations: usize,
}

impl<'a> Parser<'a> {
    fn next(&mut self) -> Option<u8> {
        self.rest = self.rest.trim_start();
        self.rest.as_bytes().first().copied()
    }

    fn expression(&mut self, level: u8, depth: u8) -> Checked<Ratio> {
        if depth > 16 {
            return Err("expression-depth");
        }
        let mut value = if self.next() == Some(b'(') {
            self.rest = &self.rest[1..];
            let value = self.expression(0, depth + 1)?;
            if self.next() != Some(b')') {
                return Err("unbalanced-parentheses");
            }
            self.rest = &self.rest[1..];
            value
        } else {
            let start = self.rest;
            let unsigned = start.strip_prefix('-').unwrap_or(start);
            let rest = unsigned.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
            let token = &start[..start.len() - rest.len()];
            if token.matches('.').count() > 1 || unsigned.starts_with('.') {
                return Err("invalid-number");
            }
            let value = Ratio::parse(token)?;
            self.operands.insert(token);
            self.rest = rest;
            value
        };
        while let Some(op) = self.next() {
            let precedence = match op {
                b'+' | b'-' => 1,
                b'*' | b'/' => 2,
                _ => break,
            };
            if precedence <= level {
                break;
            }
            self.operations += 1;
            self.rest = &self.rest[1..];
            value = value.combine(op, self.expression(precedence, depth + 1)?)?;
        }
        Ok(value)
    }
}

pub(super) fn calculate(expression: &str) -> Checked<(String, BTreeSet<&str>)> {
    if expression.len() > 512 || !expression.is_ascii() || expression.chars().any(char::is_control)
    {
        return Err("expression-format");
    }
    let mut parser = Parser {
        rest: expression,
        operations: 0,
        operands: BTreeSet::new(),
    };
    let value = parser.expression(0, 0)?;
    if !parser.rest.is_empty() || parser.operations == 0 {
        return Err("incomplete-expression");
    }
    Ok((value.render(), parser.operands))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_arithmetic_with_precedence_and_no_implicit_rounding() {
        for (expression, answer) in [
            ("(3*9 + 1*5) / (3+1)", "8"),
            ("1 + 2 * 3 - 4 / 2", "5"),
            ("8/4/2", "1"),
            ("-1.2 + 0.2", "-1"),
            ("0.1+0.2", "0.3"),
            ("-2/3", "-2/3"),
            ("1/(-5)", "-0.2"),
        ] {
            assert_eq!(calculate(expression).unwrap().0, answer);
        }
    }

    #[test]
    fn reject_malformed_overflow_and_unsafe_expressions() {
        for bad in [
            "",
            "42",
            "1=1",
            "1/0",
            "(3+4",
            "1-2)",
            "1..2+4",
            ".4+5",
            "1 2+3",
            "1+()",
            "1e2+3",
            "12+🧮",
            "eval(1)",
            "2**10",
            "1+2\n",
            "1+2 = 3",
            "999999999999999999999*999999999999999999999",
        ] {
            assert!(calculate(bad).is_err(), "accepted {bad}");
        }
        assert!(calculate(&format!("{}1+2{}", "(".repeat(18), ")".repeat(18))).is_err());
    }
}
