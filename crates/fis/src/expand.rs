//! Expand typed parameters without interpolating strings into source code.
use super::*;
use std::collections::BTreeSet;

const MAX_DEPTH: usize = 12;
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
                            bail!("only elements in component")
                        };
                        ensure!(ids.insert(id), "duplicate local id #{id}");
                        if is_component(kind) {
                            self.lookup(kind, props)?;
                        }
                    }
                    ensure!(
                        self.components.insert(name, (parameters, body)).is_none(),
                        "duplicate component {name}"
                    );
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
            .with_context(|| format!("undefined component {kind}"))?;
        ensure!(
            props.len() == params.len() && params.iter().all(|k| props.contains_key(k)),
            "{kind} expects {params:?}"
        );
        Ok(body)
    }
    // Charge each substitution before allocating. A single large argument
    // can be referenced many times by a comparatively small template.
    fn bind(&mut self, values: &Properties, args: Option<&Properties>) -> Result<Properties> {
        let mut bound = Properties::new();
        for (key, expr) in values {
            let value = if let Value::Parameter(p) = expr {
                args.and_then(|a| a.get(p)).context("missing parameter")?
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
            ensure!(self.bytes <= MAX_EXPANDED_BYTES, "expanded sheet too large");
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
        ensure!(depth <= MAX_DEPTH, "component expansion too deep");
        self.steps += 1;
        ensure!(
            self.steps <= MAX_STEPS,
            "component expansion limit exceeded"
        );
        self.bytes += id.len() + kind.len() + parent.as_ref().map_or(0, String::len);
        ensure!(self.bytes <= MAX_EXPANDED_BYTES, "expanded sheet too large");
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
