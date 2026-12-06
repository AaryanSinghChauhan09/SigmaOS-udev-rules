// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-udev-rules — SigmaOS udev-rules component SigmaOS-native component
//!
//! udev/sysctl/sysusers/tmpfiles-style rule file: match+action tokens, fail-fast validation, deterministic render.
//! Principles: single responsibility, fail-fast, defensive programming,
//! component isolation, stable API, deterministic tests.
#![forbid(unsafe_code)]

use std::fmt;
/// Errors for `RuleError` operations. Fail-fast: invalid input is rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleError {
    /// Rule token (key/operator/value) must not be empty
    EmptyToken,
    /// Operator is not in the allowed set
    BadOperator(String),
    /// Rule must contain at least one match or action
    EmptyRule,
    /// Rule value must not be empty
    EmptyValue(String),
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyToken => write!(f, "rule token (key/operator/value) must not be empty"),
            Self::BadOperator(x) => write!(f, "operator is not in the allowed set: {x}"),
            Self::EmptyRule => write!(f, "rule must contain at least one match or action"),
            Self::EmptyValue(x) => write!(f, "rule value must not be empty: {x}"),
        }
    }
}

impl std::error::Error for RuleError {}

/// Allowed match/action operators (udev `==`, sysctl `=`, tmpfiles `d`-style args).
pub const OPERATORS: &[&str] = &[
    "==", "!=", ">=", "<=", ">", "<", "=", "+=", ":=", "!*=", "?=", "=~", "!~", "!",
];

/// Operators that assign or mutate a value; every other allowed operator
/// is treated as a match condition.
const ACTION_OPS: &[&str] = &["=", "+=", ":=", "!"];

/// Parse one `KEY OP VALUE` token. The value keeps any interior spaces;
/// surrounding double quotes are stripped.
fn parse_token(text: &str) -> Result<(String, String, String), RuleError> {
    let text = text.trim();
    // Find the earliest operator occurrence; break ties by longest op so
    // `==` beats `=` and `>=` beats `>`.
    let mut best: Option<(usize, &&str)> = None;
    for op in OPERATORS {
        if let Some(pos) = text.find(op) {
            let better = match best {
                None => true,
                Some((p, o)) => pos < p || (pos == p && op.len() > o.len()),
            };
            if better {
                best = Some((pos, op));
            }
        }
    }
    let Some((pos, op)) = best else {
        return Err(RuleError::BadOperator(text.to_string()));
    };
    let key = text[..pos].trim();
    if key.is_empty() {
        return Err(RuleError::EmptyToken);
    }
    let raw_value = text[pos + op.len()..].trim();
    // `""` is a legitimate empty value in udev rules; validate the raw
    // token, then strip surrounding quotes for storage.
    RuleFile::check(key, op, raw_value)?;
    let value = raw_value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(raw_value);
    Ok((key.to_string(), (*op).to_string(), value.to_string()))
}

/// Join physical lines ending in `\` into logical lines.
fn logical_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for raw in text.lines() {
        let line = raw.trim_end();
        if let Some(rest) = line.strip_suffix('\\') {
            cur.push_str(rest.trim_end());
            cur.push(' ');
        } else {
            cur.push_str(line);
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// Split a rule line on commas that are not inside double quotes.
fn split_tokens(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut in_quote = false;
    let mut start = 0;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quote = !in_quote,
            ',' if !in_quote => {
                out.push(&line[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&line[start..]);
    out
}

/// Errors produced while parsing a rule file.
#[derive(Debug)]
pub enum ParseError {
    /// A rule-level error (bad token/operator/value).
    Rule(RuleError),
    /// The offending source line (1-based).
    Line(usize, RuleError),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rule(e) => write!(f, "{e}"),
            Self::Line(n, e) => write!(f, "line {n}: {e}"),
        }
    }
}

impl std::error::Error for ParseError {}

impl From<RuleError> for ParseError {
    fn from(e: RuleError) -> Self {
        Self::Rule(e)
    }
}

/// A single `KEY OP VALUE` token inside a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// Left-hand key, e.g. `SUBSYSTEM`, `kernel.printk`.
    pub key: String,
    /// Operator, e.g. `==`, `=`.
    pub op: String,
    /// Right-hand value.
    pub value: String,
}

/// One rule line: comma-separated match tokens then action tokens.
#[derive(Debug, Default)]
pub struct Rule {
    /// Conditions that must hold (udev-style `,`-separated matches).
    pub matches: Vec<Token>,
    /// Actions applied when matches hold.
    pub actions: Vec<Token>,
}

/// An ordered rule file (e.g. `/etc/udev/rules.d/99-sigmaos.rules`).
#[derive(Debug, Default)]
pub struct RuleFile {
    rules: Vec<Rule>,
    /// Whether the last rule is still accepting tokens.
    open: bool,
}

impl RuleFile {
    /// Empty rule file.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ensure a rule is open to receive tokens.
    fn ensure_open(&mut self) {
        if !self.open {
            self.rules.push(Rule::default());
            self.open = true;
        }
    }

    /// Validate a token triple.
    fn check(key: &str, op: &str, value: &str) -> Result<(), RuleError> {
        if key.trim().is_empty() || op.trim().is_empty() {
            return Err(RuleError::EmptyToken);
        }
        if !OPERATORS.contains(&op) {
            return Err(RuleError::BadOperator(op.to_string()));
        }
        if value.trim().is_empty() {
            return Err(RuleError::EmptyValue(key.to_string()));
        }
        Ok(())
    }

    /// Add a match token to the last rule (or start one).
    pub fn on_match(
        &mut self,
        key: &str,
        op: &str,
        value: impl Into<String>,
    ) -> Result<(), RuleError> {
        let v = value.into();
        Self::check(key, op, &v)?;
        self.ensure_open();
        self.rules.last_mut().unwrap().matches.push(Token {
            key: key.to_string(),
            op: op.to_string(),
            value: v,
        });
        Ok(())
    }

    /// Add an action token to the last rule.
    pub fn do_action(
        &mut self,
        key: &str,
        op: &str,
        value: impl Into<String>,
    ) -> Result<(), RuleError> {
        let v = value.into();
        Self::check(key, op, &v)?;
        self.ensure_open();
        self.rules.last_mut().unwrap().actions.push(Token {
            key: key.to_string(),
            op: op.to_string(),
            value: v,
        });
        Ok(())
    }

    /// Finish the current rule; fails if it has no tokens.
    pub fn end_rule(&mut self) -> Result<(), RuleError> {
        if !self.open {
            return Err(RuleError::EmptyRule);
        }
        self.open = false;
        match self.rules.last() {
            Some(r) if r.matches.is_empty() && r.actions.is_empty() => {
                self.rules.pop();
                Err(RuleError::EmptyRule)
            }
            Some(_) => Ok(()),
            None => Err(RuleError::EmptyRule),
        }
    }

    /// Number of rules.
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Borrow the parsed rules.
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// Parse udev/sysctl-style rule text: one rule per line, tokens
    /// separated by commas, `#` comments and blank lines skipped.
    /// Match operators (`==`, `!=`, `?=`, `=~`, `!~`, comparisons) go to
    /// [`Rule::matches`]; assignment operators (`=`, `+=`, `:=`, `!`)
    /// go to [`Rule::actions`].
    ///
    /// Handles real udev syntax: `\`-continued lines, commas inside
    /// double-quoted values, and empty quoted values (`""`).
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut file = RuleFile::new();
        for (idx, raw) in logical_lines(text).iter().enumerate() {
            let line_no = idx + 1;
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            for token in split_tokens(line) {
                let token = token.trim();
                if token.is_empty() {
                    continue;
                }
                let (key, op, value) =
                    parse_token(token).map_err(|e| ParseError::Line(line_no, e))?;
                // Tokens were validated against the raw (quoted) value in
                // parse_token; insert directly so legitimate empty values
                // like "" survive.
                file.ensure_open();
                let tok = Token { key, op, value };
                if ACTION_OPS.contains(&tok.op.as_str()) {
                    file.rules.last_mut().unwrap().actions.push(tok);
                } else {
                    file.rules.last_mut().unwrap().matches.push(tok);
                }
            }
            file.end_rule().map_err(|e| ParseError::Line(line_no, e))?;
        }
        Ok(file)
    }

    /// Whether empty.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Render deterministic rule text, one rule per line.
    pub fn render(&self) -> String {
        let mut out = String::new();
        for r in &self.rules {
            let mut parts: Vec<String> = Vec::new();
            for t in &r.matches {
                parts.push(format!("{} {} {}", t.key, t.op, t.value));
            }
            for t in &r.actions {
                parts.push(format!("{} {} {}", t.key, t.op, t.value));
            }
            out.push_str(&parts.join(", "));
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn udev_style_rule() {
        let mut f = RuleFile::new();
        f.on_match("SUBSYSTEM", "==", "usb").unwrap();
        f.on_match("ATTR{idVendor}", "==", "0781").unwrap();
        f.do_action("MODE", "=", "0660").unwrap();
        f.do_action("GROUP", "=", "disk").unwrap();
        f.end_rule().unwrap();
        let text = f.render();
        assert!(text.contains("SUBSYSTEM == usb"));
        assert!(text.contains("MODE = 0660"));
        assert!(text.contains("GROUP = disk"));
        assert_eq!(f.len(), 1);
    }

    #[test]
    fn bad_operator_fails() {
        let mut f = RuleFile::new();
        assert!(matches!(
            f.on_match("K", "~~", "v"),
            Err(RuleError::BadOperator(_))
        ));
    }

    #[test]
    fn empty_value_fails() {
        let mut f = RuleFile::new();
        assert!(matches!(
            f.do_action("K", "=", " "),
            Err(RuleError::EmptyValue(_))
        ));
    }

    #[test]
    fn empty_rule_fails() {
        let mut f = RuleFile::new();
        assert!(matches!(f.end_rule(), Err(RuleError::EmptyRule)));
    }

    #[test]
    fn parse_udev_rule_line() {
        // Arrange
        let text = "# comment\nSUBSYSTEM==\"usb\", ATTR{idVendor}==\"0781\", MODE=\"0660\"\nKERNEL!=\"loop*\", NAME=\"sigma-%k\"\n";
        // Act
        let f = RuleFile::parse(text).unwrap();
        // Assert
        assert_eq!(f.len(), 2);
        let r = &f.rules()[0];
        assert_eq!(r.matches.len(), 2);
        assert_eq!(r.actions.len(), 1);
        assert_eq!(r.matches[0].key, "SUBSYSTEM");
        assert_eq!(r.matches[0].value, "usb");
        assert_eq!(r.actions[0].key, "MODE");
        assert_eq!(r.actions[0].value, "0660");
    }

    #[test]
    fn parse_rejects_bad_operator_with_line() {
        // Arrange
        let text = "A == 1\nB ~~ 2\n";
        // Act
        let err = RuleFile::parse(text).unwrap_err();
        // Assert
        assert!(err.to_string().starts_with("line 2:"));
    }

    #[test]
    fn parse_render_roundtrip() {
        // Arrange
        let text = "SUBSYSTEM == usb, MODE = 0660\n";
        let f = RuleFile::parse(text).unwrap();
        // Act
        let rendered = f.render();
        // Assert — render uses spaced ops; re-parse must succeed
        let f2 = RuleFile::parse(&rendered).unwrap();
        assert_eq!(f2.len(), 1);
        assert_eq!(f2.rules()[0].matches.len(), 1);
        assert_eq!(f2.rules()[0].actions.len(), 1);
    }

    #[test]
    fn multiple_rules_render_lines() {
        let mut f = RuleFile::new();
        f.on_match("A", "==", "1").unwrap();
        f.end_rule().unwrap();
        f.do_action("B", "=", "2").unwrap();
        f.end_rule().unwrap();
        assert_eq!(f.render().lines().count(), 2);
    }
}

/// Backwards-compatible component handle (kept for existing callers/tests).
#[derive(Debug, Default)]
pub struct Component {
    name: &'static str,
}

impl Component {
    /// Create the component handle.
    pub fn new() -> Self {
        Self {
            name: "SigmaOS Component",
        }
    }

    /// Component name.
    pub fn name(&self) -> &'static str {
        self.name
    }
}
