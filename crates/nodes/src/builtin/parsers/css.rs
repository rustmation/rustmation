use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, ParseErrorKind, Parser, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, SourceLocation, StyleSheetParser,
    Token,
};
use serde_json::{Value, json};

use super::{Entries, MAX_DEPTH, ParseResult, object};

type CssDiagnostic = (&'static str, SourceLocation);
type CssError = ParseError<CssDiagnostic>;

pub(super) fn parse(text: &str) -> ParseResult {
    let mut input = Parser::new(text);
    input.set_nested_block_limit(MAX_DEPTH as u8);
    // cssparser follows browser recovery rules, including implicit closing
    // delimiters at EOF. Check those delimiters before interpreting rules.
    validate_tokens(&mut input, text, None)
        .map_err(|error| diagnostic(error, input.current_source_location()))?;
    let mut input = Parser::new(text);
    input.set_nested_block_limit(MAX_DEPTH as u8);
    let mut rules = Rules {
        entries: Entries::default(),
        body: Body::Rules,
    };
    let rules = StyleSheetParser::new(&mut input, &mut rules)
        .map(|result| result.map_err(|(error, _, location)| diagnostic(error, location)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(object([("rules", Value::Array(rules))]))
}

fn diagnostic(error: CssError, location: SourceLocation) -> String {
    let (reason, location) = match error.kind {
        ParseErrorKind::Custom(details) => details,
        ParseErrorKind::Basic(cssparser::BasicParseErrorKind::TooManyNestedBlocks) => {
            (super::DEPTH_ERROR, location)
        }
        ParseErrorKind::Basic(_) => ("invalid CSS syntax", location),
    };
    format!(
        "{reason} at line {}, column {}",
        location.line + 1,
        location.column
    )
}

fn validate_tokens<'a>(
    input: &mut Parser<'a>,
    source: &'a str,
    closing: Option<u8>,
) -> Result<(), CssError> {
    loop {
        let start = input.position();
        let location = input.current_source_location();
        let Ok(token) = input.next_including_whitespace_and_comments().cloned() else {
            if let Some(closing) = closing
                && source.as_bytes().get(input.position().byte_index()) != Some(&closing)
            {
                return Err(ParseError::custom(("unclosed CSS block", location)));
            }
            return Ok(());
        };
        let end = input.position();
        let raw = input.slice(start..end).as_bytes();
        let end_byte = match token {
            Token::CurlyBracketBlock => Some(b'}'),
            Token::SquareBracketBlock => Some(b']'),
            Token::ParenthesisBlock | Token::Function(_) => Some(b')'),
            Token::QuotedString(_) if raw.len() < 2 || !ends_with_unescaped(raw, raw[0]) => {
                return Err(ParseError::custom(("unclosed CSS string", location)));
            }
            Token::UnquotedUrl(_) if !ends_with_unescaped(raw, b')') => {
                return Err(ParseError::custom(("unclosed CSS URL", location)));
            }
            Token::Comment(_) if raw.len() < 4 || !raw.ends_with(b"*/") => {
                return Err(ParseError::custom(("unclosed CSS comment", location)));
            }
            token if token.is_parse_error() => {
                return Err(ParseError::custom(("invalid CSS token", location)));
            }
            _ => None,
        };
        if let Some(end_byte) = end_byte {
            input.parse_nested_block(|input| validate_tokens(input, source, Some(end_byte)))?;
        }
    }
}

fn ends_with_unescaped(raw: &[u8], delimiter: u8) -> bool {
    let Some((&last, rest)) = raw.split_last() else {
        return false;
    };
    last == delimiter && rest.iter().rev().take_while(|&&byte| byte == b'\\').count() % 2 == 0
}

#[derive(Clone, Copy)]
enum Body {
    Rules,
    Mixed,
    Declarations,
}

struct Rules {
    entries: Entries,
    body: Body,
}

impl Rules {
    fn count(&mut self, input: &Parser<'_>) -> Result<(), CssError> {
        self.entries
            .add(1)
            .map_err(|error| ParseError::custom((error, input.current_source_location())))
    }

    fn body(&mut self, input: &mut Parser<'_>, body: Body) -> Result<Vec<Value>, CssError> {
        let previous = std::mem::replace(&mut self.body, body);
        let result = RuleBodyParser::new(input, self)
            .map(|result| {
                result.map_err(|(error, _, location)| match error.kind {
                    ParseErrorKind::Basic(_) => {
                        ParseError::custom(("invalid CSS syntax", location))
                    }
                    ParseErrorKind::Custom(_) => error,
                })
            })
            .collect();
        self.body = previous;
        result
    }
}

impl<'a> QualifiedRuleParser<'a> for Rules {
    type Prelude = &'a str;
    type QualifiedRule = Value;
    type Error = CssDiagnostic;

    fn parse_prelude(&mut self, input: &mut Parser<'a>) -> Result<Self::Prelude, CssError> {
        let selector = read_text(input).trim();
        if selector.is_empty() {
            return Err(ParseError::custom((
                "missing CSS selector",
                input.current_source_location(),
            )));
        }
        Ok(selector)
    }

    fn parse_block(
        &mut self,
        selector: Self::Prelude,
        _: &ParserState,
        input: &mut Parser<'a>,
    ) -> Result<Value, CssError> {
        self.count(input)?;
        let entries = self.body(input, Body::Mixed)?;
        Ok(object([
            ("type", "style".into()),
            ("selector", selector.into()),
            ("entries", Value::Array(entries)),
        ]))
    }
}

impl<'a> AtRuleParser<'a> for Rules {
    type Prelude = (CowRcStr<'a>, &'a str);
    type AtRule = Value;
    type Error = CssDiagnostic;

    fn parse_prelude(
        &mut self,
        name: CowRcStr<'a>,
        input: &mut Parser<'a>,
    ) -> Result<Self::Prelude, CssError> {
        self.count(input)?;
        Ok((name, read_text(input).trim()))
    }

    fn rule_without_block(
        &mut self,
        (name, prelude): Self::Prelude,
        _: &ParserState,
    ) -> Result<Value, ()> {
        Ok(at_rule(&name, prelude, Value::Null))
    }

    fn parse_block(
        &mut self,
        (name, prelude): Self::Prelude,
        _: &ParserState,
        input: &mut Parser<'a>,
    ) -> Result<Value, CssError> {
        let block = match name.to_ascii_lowercase().as_str() {
            "media" | "supports" | "layer" | "container" => {
                Value::Array(self.body(input, self.body)?)
            }
            "keyframes" => Value::Array(self.body(input, Body::Rules)?),
            "font-face" => Value::Array(self.body(input, Body::Declarations)?),
            _ => Value::from(read_text(input)),
        };
        Ok(at_rule(&name, prelude, block))
    }
}

fn at_rule(name: &str, prelude: &str, block: Value) -> Value {
    object([
        ("type", "atRule".into()),
        ("name", name.into()),
        ("prelude", prelude.into()),
        ("block", block),
    ])
}

impl<'a> DeclarationParser<'a> for Rules {
    type Declaration = Value;
    type Error = CssDiagnostic;

    fn parse_value(
        &mut self,
        name: CowRcStr<'a>,
        input: &mut Parser<'a>,
        _: &ParserState,
    ) -> Result<Value, CssError> {
        let start = input.position();
        let (end, important) = loop {
            if input.is_exhausted() {
                read_text(input);
                break (input.position(), false);
            }
            let before = input.position();
            match input.next()?.clone() {
                Token::CurlyBracketBlock if !name.starts_with("--") => {
                    // This is a nested selector such as `a:hover { ... }`;
                    // RuleBodyParser retries it as a qualified rule.
                    return Err(ParseError::custom((
                        "unexpected block in CSS declaration",
                        input.current_source_location(),
                    )));
                }
                Token::Function(_)
                | Token::ParenthesisBlock
                | Token::SquareBracketBlock
                | Token::CurlyBracketBlock => {
                    input.parse_nested_block(|input| {
                        read_text(input);
                        Ok::<_, CssError>(())
                    })?;
                }
                // Only a trailing `!important` sets the flag.
                Token::Delim('!')
                    if input
                        .try_parse(|input| {
                            input.expect_ident_matching("important")?;
                            input.expect_exhausted()
                        })
                        .is_ok() =>
                {
                    break (before, true);
                }
                _ => {}
            }
        };
        let value = input.slice(start..end).trim();
        self.count(input)?;
        Ok(json!({ "type": "declaration", "name": &*name, "value": value, "important": important }))
    }
}

impl<'a> RuleBodyItemParser<'a, Value, CssDiagnostic> for Rules {
    fn parse_declarations(&self) -> bool {
        !matches!(self.body, Body::Rules)
    }

    fn parse_qualified(&self) -> bool {
        !matches!(self.body, Body::Declarations)
    }
}

fn read_text<'a>(input: &mut Parser<'a>) -> &'a str {
    let start = input.position();
    while input.next_including_whitespace_and_comments().is_ok() {}
    input.slice_from(start)
}
