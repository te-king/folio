//! Chumsky tokenisation. Keep keywords contextual so "count", "in" and
//! directive names are still available as identifiers.
use chumsky::{
    error::{EmptyErr, Error, LabelError},
    prelude::*,
    text::TextExpected,
};
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Token<'s> {
    Word(&'s str),
    Number(&'s str),
    Text(String),
    Symbol(char),
}

impl fmt::Display for Token<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Word(s) => f.write_str(s),
            Self::Symbol(c) => write!(f, "{c}"),
            Self::Number(n) => f.write_str(n),
            Self::Text(_) => f.write_str("quoted text"),
        }
    }
}

type Tokens<'s> = Vec<(Token<'s>, SimpleSpan)>;

pub(super) fn tokenize(text: &str) -> Result<Tokens<'_>, Vec<Rich<'_, char>>> {
    // Avoid building expected-token sets while recognising each valid word.
    // Only a lexical failure needs the diagnostic form of the same parser.
    lexer::<EmptyErr>()
        .parse(text)
        .into_result()
        .or_else(|_| lexer::<Rich<char>>().parse(text).into_result())
}

fn lexer<'s, E>() -> impl Parser<'s, &'s str, Tokens<'s>, extra::Err<E>>
where
    E: Error<'s, &'s str>
        + LabelError<'s, &'s str, &'static str>
        + LabelError<'s, &'s str, TextExpected<()>>,
{
    let word = any()
        .filter(|c: &char| c.is_ascii_alphabetic())
        .then(
            any()
                .filter(|c: &char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .repeated(),
        )
        .to_slice()
        .map(Token::Word)
        .labelled("identifier");
    let number = text::digits(10).to_slice().map(Token::Number);
    let escape = just('\\').ignore_then(one_of("\\\"").labelled("escaped quote or backslash"));
    let string = none_of("\\\"")
        .filter(|c: &char| !c.is_control())
        .or(escape)
        .repeated()
        .collect::<String>()
        .delimited_by(just('"'), just('"'))
        .map(Token::Text)
        .labelled("quoted text");
    let symbol = one_of("@#{}[]().,:;$%")
        .map(Token::Symbol)
        .labelled("punctuation");
    choice((word, symbol, string, number))
        .map_with(|token, e| (token, e.span()))
        .padded()
        .repeated()
        .collect()
}
