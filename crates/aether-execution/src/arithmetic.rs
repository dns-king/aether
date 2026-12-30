//! Bounded recursive descent. Compilation and evaluation are deliberately separate.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug)]
struct Rational(i128, i128);
impl Rational {
    fn reduce(mut n: i128, mut d: i128) -> Result<Self> {
        ensure!(d != 0, "division by zero");
        if d < 0 {
            n = n.checked_neg().context("overflow")?;
            d = d.checked_neg().context("overflow")?;
        }
        let (mut a, mut b) = (n.checked_abs().context("overflow")?, d);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let v = Self(n / a, d / a);
        ensure!(v.1 != 1 || i64::try_from(v.0).is_ok(), "integer overflow");
        Ok(v)
    }
    fn apply(self, op: u8, r: Self) -> Result<Self> {
        let Self(a, b) = self;
        let Self(c, d) = r;
        let mul = |x: i128, y: i128| x.checked_mul(y).context("overflow");
        match op {
            b'+' => Self::reduce(
                mul(a, d)?.checked_add(mul(c, b)?).context("overflow")?,
                mul(b, d)?,
            ),
            b'-' => Self::reduce(
                mul(a, d)?.checked_sub(mul(c, b)?).context("overflow")?,
                mul(b, d)?,
            ),
            b'*' => Self::reduce(mul(a, c)?, mul(b, d)?),
            b'/' => Self::reduce(mul(a, d)?, mul(b, c)?),
            _ => bail!("unsupported operator"),
        }
    }
}
#[derive(Clone, Debug)]
enum Token {
    Number(Rational),
    Op(u8),
}
#[derive(Clone, Debug)]
pub struct Expression(Vec<Token>);
impl Expression {
    pub fn parse(input: &str) -> Result<Self> {
        ensure!(
            input.len() <= 8192 && input.is_ascii(),
            "invalid expression size or alphabet"
        );
        let mut p = Parser {
            rest: input,
            code: Vec::new(),
        };
        p.expr(0, 0)?;
        ensure!(p.code.len() <= 2048, "expression complexity limit");
        ensure!(p.rest.trim().is_empty(), "trailing expression input");
        Ok(Self(p.code))
    }
    pub fn cost(&self) -> usize {
        self.0.len()
    }
    pub fn evaluate(&self) -> Result<Value> {
        let mut stack = Vec::new();
        for t in &self.0 {
            match t {
                Token::Number(v) => stack.push(*v),
                Token::Op(op) => {
                    let rhs = stack.pop().context("missing operand")?;
                    let lhs = stack.pop().context("missing operand")?;
                    stack.push(lhs.apply(*op, rhs)?);
                }
            }
        }
        let Rational(n, d) = stack.pop().context("empty expression")?;
        Ok(if d == 1 {
            json!(i64::try_from(n)?)
        } else {
            json!(n as f64 / d as f64)
        })
    }
}
struct Parser<'a> {
    rest: &'a str,
    code: Vec<Token>,
}
impl Parser<'_> {
    fn peek(&mut self) -> Option<u8> {
        self.rest = self.rest.trim_start();
        self.rest.as_bytes().first().copied()
    }
    fn expr(&mut self, min: u8, depth: u8) -> Result<()> {
        ensure!(
            depth <= 48 && self.code.len() < 2048,
            "expression complexity limit"
        );
        match self.peek() {
            Some(b'(') => {
                self.rest = &self.rest[1..];
                self.expr(0, depth + 1)?;
                ensure!(self.peek() == Some(b')'), "missing closing parenthesis");
                self.rest = &self.rest[1..];
            }
            Some(b'-') => {
                self.rest = &self.rest[1..];
                self.code.push(Token::Number(Rational(0, 1)));
                self.expr(3, depth + 1)?;
                self.code.push(Token::Op(b'-'));
            }
            Some(b'0'..=b'9') => {
                let end = self
                    .rest
                    .find(|c: char| !c.is_ascii_digit() && c != '.')
                    .unwrap_or(self.rest.len());
                let literal = &self.rest[..end];
                self.rest = &self.rest[end..];
                let (n, d) = if let Some((whole, frac)) = literal.split_once('.') {
                    ensure!(
                        (1..=9).contains(&frac.len()) && frac.bytes().all(|b| b.is_ascii_digit()),
                        "invalid decimal"
                    );
                    (
                        format!("{whole}{frac}").parse::<i128>()?,
                        10i128.pow(frac.len() as u32),
                    )
                } else {
                    (literal.parse::<i128>()?, 1)
                };
                self.code.push(Token::Number(Rational::reduce(n, d)?));
            }
            _ => bail!("expected number or parenthesis"),
        }
        while let Some(op) = self.peek() {
            let prec = match op {
                b'+' | b'-' => 1,
                b'*' | b'/' => 2,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.rest = &self.rest[1..];
            self.expr(prec + 1, depth + 1)?;
            self.code.push(Token::Op(op));
        }
        Ok(())
    }
}

// Independent integer replay of the validated postfix program. Refuse lossy division.
impl Expression {
    pub(crate) fn reference(&self, value: &Value) -> Option<bool> {
        let mut s: Vec<i128> = Vec::new();
        for t in &self.0 {
            match *t {
                Token::Number(Rational(n, 1)) => s.push(n),
                Token::Number(_) => return None,
                Token::Op(op) => {
                    let b = s.pop()?;
                    let a = s.pop()?;
                    s.push(match op {
                        b'+' => a.checked_add(b)?,
                        b'-' => a.checked_sub(b)?,
                        b'*' => a.checked_mul(b)?,
                        b'/' if a.checked_rem(b)? == 0 => a.checked_div(b)?,
                        _ => return None,
                    });
                }
            }
        }
        Some(s.as_slice() == [i128::from(value.as_i64()?)])
    }
}
