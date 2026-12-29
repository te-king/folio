//! Expand typed parameters without interpolating strings into source code.
use super::{MAX_DEPTH, Patch, Properties, Rule, Value};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

/// Component definitions can originate in a different layer from the call.
/// Report semantic names directly, without guessing positions in the input.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ExpansionError {
    #[error("only elements in component {0}")]
    InvalidBody(String),
    #[error("duplicate local id #{id} in {component}")]
    DuplicateLocal { component: String, id: String },
    #[error("duplicate component {0}")]
    DuplicateComponent(String),
    #[error("undefined component {0}")]
    Undefined(String),
    #[error("{component} expects {expected:?}")]
    Arguments {
        component: String,
        expected: Vec<String>,
    },
    #[error("missing parameter {0}")]
    MissingParameter(String),
    #[error("expanded sheet too large")]
    Bytes,
    #[error("component expansion too deep")]
    Depth,
    #[error("component expansion limit exceeded")]
    Steps,
}
type Result<T> = std::result::Result<T, ExpansionError>;

const MAX_STEPS: usize = 2048;
const MAX_EXPANDED_BYTES: usize = 1024 * 1024;

#[derive(Default)]
pub(crate) struct Definitions<'a> {
    components: BTreeMap<&'a str, (&'a [String], &'a [Rule])>,
    steps: usize,
    bytes: usize,
}
impl Patch {
    /// An isolated expansion for untrusted producers. It cannot call
    /// components from the host or another layer.
    pub fn expanded(self) -> Result<Self> {
        match self {
            Patch::Layer(name, rules) => {
                Ok(Self::Layer(name, Definitions::default().expand(&rules)?))
            }
            drop => Ok(drop),
        }
    }
}

impl<'a> Definitions<'a> {
    pub fn expand(&mut self, rules: &'a [Rule]) -> Result<Vec<Rule>> {
        let mut result = Vec::new();
        for rule in rules {
            match rule {
                Rule::Define {
                    name,
                    parameters,
                    body,
                } => {
                    // Only earlier definitions are visible. Reject cycles, bad
                    // calls and conflicting local names even for unused bodies.
                    let mut ids = BTreeSet::new();
                    for child in body {
                        let Rule::Create {
                            kind, id, props, ..
                        } = child
                        else {
                            return Err(ExpansionError::InvalidBody(name.clone()));
                        };
                        if !ids.insert(id) {
                            return Err(ExpansionError::DuplicateLocal {
                                component: name.clone(),
                                id: id.clone(),
                            });
                        }
                        if is_component(kind) {
                            self.lookup(kind, props)?;
                        }
                    }
                    if self.components.insert(name, (parameters, body)).is_some() {
                        return Err(ExpansionError::DuplicateComponent(name.clone()));
                    }
                }
                Rule::Create {
                    kind,
                    id,
                    parent,
                    props,
                } => {
                    let values = self.bind(props, None)?;
                    self.emit(kind, id.clone(), parent.clone(), values, 0, &mut result)?;
                }
                other => result.push(other.clone()),
            }
        }
        Ok(result)
    }
    fn lookup(&self, kind: &str, props: &Properties) -> Result<&'a [Rule]> {
        let &(params, body) = self
            .components
            .get(kind)
            .ok_or_else(|| ExpansionError::Undefined(kind.into()))?;
        if props.len() != params.len() || params.iter().any(|k| !props.contains_key(k)) {
            return Err(ExpansionError::Arguments {
                component: kind.into(),
                expected: params.to_vec(),
            });
        }
        Ok(body)
    }
    // Charge each substitution before allocating. A single large argument
    // can be referenced many times by a comparatively small template.
    fn bind(&mut self, values: &Properties, args: Option<&Properties>) -> Result<Properties> {
        let mut bound = Properties::new();
        for (key, expr) in values {
            let value = if let Value::Parameter(p) = expr {
                args.and_then(|a| a.get(p))
                    .ok_or_else(|| ExpansionError::MissingParameter(p.clone()))?
            } else {
                expr
            };
            self.bytes += key.len()
                + match value {
                    Value::Text(s)
                    | Value::Binding(s)
                    | Value::Count(s)
                    | Value::Name(s)
                    | Value::Parameter(s) => s.len(),
                    Value::Number(_) => 4,
                    Value::Names(names) => names.iter().map(String::len).sum(),
                };
            if self.bytes > MAX_EXPANDED_BYTES {
                return Err(ExpansionError::Bytes);
            }
            bound.insert(key.clone(), value.clone());
        }
        Ok(bound)
    }
    fn emit(
        &mut self,
        kind: &str,
        id: String,
        parent: Option<String>,
        props: Properties,
        depth: usize,
        out: &mut Vec<Rule>,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(ExpansionError::Depth);
        }
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err(ExpansionError::Steps);
        }
        self.bytes += id.len() + kind.len() + parent.as_ref().map_or(0, String::len);
        if self.bytes > MAX_EXPANDED_BYTES {
            return Err(ExpansionError::Bytes);
        }
        if !is_component(kind) {
            out.push(Rule::Create {
                kind: kind.into(),
                id,
                parent,
                props,
            });
            return Ok(());
        }
        let scoped = |local: &str| {
            if local.is_empty() {
                id.clone()
            } else {
                format!("{id}.{local}")
            }
        };
        for item in self.lookup(kind, &props)? {
            let Rule::Create {
                kind,
                id: local,
                parent: ancestor,
                props: values,
            } = item
            else {
                unreachable!()
            };
            let bound = self.bind(values, Some(&props))?;
            let p = ancestor.as_deref().map(scoped).or_else(|| parent.clone());
            self.emit(kind, scoped(local), p, bound, depth + 1, out)?;
        }
        Ok(())
    }
}
fn is_component(kind: &str) -> bool {
    kind.starts_with(|c: char| c.is_ascii_uppercase())
}
