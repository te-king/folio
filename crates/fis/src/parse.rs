//! One complete directive goes through two Chumsky passes. Recovery only
//! collects diagnostics. A recovered tree is never returned to the host.
mod error;
mod lexer;

use crate::{MAX_BYTES, Patch, Properties, Rule, Value};
use chumsky::{
    input::{Emitter, ValueInput},
    prelude::*,
    span::Spanned,
};
pub use error::{Diagnostic, ParseError};
use lexer::{
    Token::{self, Symbol, Word},
    tokenize,
};
use std::collections::BTreeSet;

/// Parse exactly one complete layer or drop. Locations in the returned
/// diagnostics are relative to this directive, including any leading space.
pub fn parse(text: &str) -> Result<Patch, ParseError> {
    if text.len() > MAX_BYTES {
        return Err(ParseError::too_large(text));
    }
    let tokens = tokenize(text).map_err(|errors| ParseError::from_errors(text, errors))?;
    let input = tokens
        .as_slice()
        .map((text.len()..text.len()).into(), |(t, s)| (t, s));
    grammar()
        .parse(input)
        .into_result()
        .map_err(|errors| ParseError::from_errors(text, errors))
}

type Block = Vec<Spanned<Member>>;
enum Member {
    Property(String, Option<Value>),
    Child(Element),
}
struct Element {
    kind: String,
    id: String,
    body: Block,
}
type Issues<'t, 's> = Emitter<Rich<'t, Token<'s>>>;

fn split(
    body: Block,
    params: Option<&[String]>,
    issues: &mut Issues<'_, '_>,
) -> (Properties, Vec<Element>) {
    let mut props = Properties::new();
    let mut children = Vec::new();
    for Spanned { inner, span } in body {
        match inner {
            Member::Child(child) => children.push(child),
            Member::Property(_, None) => {} // already reported by recovery
            Member::Property(key, Some(value)) => {
                if let Value::Parameter(p) = &value {
                    match params {
                        None => issues.emit(Rich::custom(span, "parameter outside component")),
                        Some(args) if !args.contains(p) => {
                            issues.emit(Rich::custom(span, format!("undeclared parameter %{p}")))
                        }
                        _ => {}
                    }
                }
                if props.insert(key.clone(), value).is_some() {
                    issues.emit(Rich::custom(span, format!("duplicate property {key}")));
                }
            }
        }
    }
    (props, children)
}

impl Element {
    // Inline children and "in #parent" have identical ordered layer semantics.
    fn lower(
        self,
        parent: Option<String>,
        params: Option<&[String]>,
        rules: &mut Vec<Rule>,
        issues: &mut Issues<'_, '_>,
    ) {
        let (props, children) = split(self.body, params, issues);
        rules.push(Rule::Create {
            kind: self.kind,
            id: self.id.clone(),
            parent,
            props,
        });
        for child in children {
            child.lower(Some(self.id.clone()), params, rules, issues);
        }
    }
}

fn grammar<'t, 's: 't, I>() -> impl Parser<'t, I, Patch, extra::Err<Rich<'t, Token<'s>>>>
where
    I: ValueInput<'t, Token = Token<'s>, Span = SimpleSpan>,
{
    let name = select! { Word(s) => s.to_owned() }.labelled("identifier");
    let hash_id = just(Symbol('#')).ignore_then(name);
    let selector = hash_id.clone().foldl(
        just(Symbol('.')).ignore_then(name).repeated(),
        |mut path, part| {
            path.push('.');
            path.push_str(&part);
            path
        },
    );
    let binding = just(Symbol('$')).ignore_then(name);
    let count = just(Word("count"))
        .ignore_then(
            binding
                .clone()
                .delimited_by(just(Symbol('(')), just(Symbol(')'))),
        )
        .map(Value::Count);
    let names = name
        .separated_by(just(Symbol(',')))
        .at_least(1)
        .collect()
        .delimited_by(just(Symbol('[')), just(Symbol(']')))
        .map(Value::Names);
    let number = select! {Token::Number(n) => n}.try_map(|n: &str, span| {
        n.parse()
            .map(Value::Number)
            .map_err(|_| Rich::custom(span, "expected an unsigned 32-bit integer"))
    });
    let value = choice((
        select! {Token::Text(s) => Value::Text(s)},
        count,
        name.map(Value::Name),
        number,
        binding.map(Value::Binding),
        just(Symbol('%')).ignore_then(name).map(Value::Parameter),
        names,
    ))
    .labelled("property value");

    // Only recover after a property colon and never skip a block boundary.
    let field = name
        .then_ignore(just(Symbol(':')))
        .then(
            value
                .then_ignore(just(Symbol(';')))
                .map(Some)
                .recover_with(skip_until(
                    none_of([Symbol('{'), Symbol('}')]).ignored(),
                    just(Symbol(';')).ignored(),
                    || None,
                )),
        )
        .map(|(key, v)| Member::Property(key, v))
        .spanned()
        .boxed();
    let properties = field
        .clone()
        .repeated()
        .collect::<Block>()
        .delimited_by(just(Symbol('{')), just(Symbol('}')));

    // Build a finite recursive grammar. Even unbalanced input cannot recurse
    // beyond the FIS limit, so parsing needs no dynamic stack growth.
    let mut block = empty()
        .try_map(|_, span| -> Result<Block, _> {
            Err(Rich::custom(span, "nesting limit exceeded"))
        })
        .boxed();
    for _ in 0..crate::MAX_DEPTH {
        let child = name
            .then(hash_id.clone())
            .then(block)
            .map(|((kind, id), body)| Member::Child(Element { kind, id, body }))
            .spanned();
        block = field
            .clone()
            .or(child)
            .repeated()
            .collect::<Block>()
            .delimited_by(just(Symbol('{')), just(Symbol('}')))
            .boxed();
    }

    let create = just(Word("create"))
        .ignore_then(name)
        .then(hash_id)
        .then(just(Word("in")).ignore_then(selector.clone()).or_not())
        .then(block.clone())
        .validate(|(((kind, id), parent), body), _, issues| {
            let mut rules = vec![];
            Element { kind, id, body }.lower(parent, None, &mut rules, issues);
            rules
        });
    let remove = just(Word("remove"))
        .ignore_then(selector.clone())
        .then_ignore(just(Symbol(';')))
        .map(|id| vec![Rule::Remove(id)]);
    let set = selector.then(properties).validate(|(id, body), _, issues| {
        let (props, _) = split(body, None, issues);
        vec![Rule::Set(id, props)]
    });
    let component_name = name.try_map(|name: String, span| {
        if name.starts_with(|c: char| c.is_ascii_uppercase()) {
            Ok(name)
        } else {
            Err(Rich::custom(
                span,
                "component names start with an uppercase letter",
            ))
        }
    });
    let params = name
        .spanned()
        .separated_by(just(Symbol(',')))
        .collect::<Vec<_>>()
        .delimited_by(just(Symbol('(')), just(Symbol(')')))
        .validate(|params: Vec<Spanned<String>>, _, issues| {
            let mut seen = BTreeSet::new();
            for p in &params {
                if !seen.insert(&p.inner) {
                    issues.emit(Rich::custom(
                        p.span,
                        format!("duplicate parameter {}", p.inner),
                    ));
                }
            }
            params.into_iter().map(|p| p.inner).collect::<Vec<_>>()
        });
    let definition = just(Word("component"))
        .ignore_then(component_name)
        .then(params)
        .then(
            name.then(block)
                .delimited_by(just(Symbol('{')), just(Symbol('}'))),
        )
        .validate(|((name, parameters), (kind, members)), _, issues| {
            let mut body = vec![];
            Element {
                kind,
                id: String::new(),
                body: members,
            }
            .lower(None, Some(&parameters), &mut body, issues);
            vec![Rule::Define {
                name,
                parameters,
                body,
            }]
        });
    let directive = just(Symbol('@')).ignore_then(choice((definition, create, remove)));
    let layer = just(Word("layer"))
        .ignore_then(name)
        .then(
            directive
                .or(set)
                .repeated()
                .at_least(1)
                .collect::<Vec<_>>()
                .delimited_by(just(Symbol('{')), just(Symbol('}'))),
        )
        .map(|(name, rules)| Patch::Layer(name, rules.into_iter().flatten().collect()));
    let drop = just(Word("drop"))
        .ignore_then(name)
        .then_ignore(just(Symbol(';')))
        .map(Patch::Drop);
    just(Symbol('@')).ignore_then(drop.or(layer))
}
