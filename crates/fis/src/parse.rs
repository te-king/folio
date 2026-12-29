use super::*;

/// Bounded recursive descent. No user expressions run.
struct Parser<'a> {
    text: &'a str,
    pos: usize,
}
pub fn parse(text: &str) -> Result<Patch> {
    ensure!(text.len() <= MAX_BYTES, "sheet exceeds {MAX_BYTES} bytes");
    let mut p = Parser { text, pos: 0 };
    let result = p.patch().and_then(|patch| {
        ensure!(p.rest().is_empty(), "trailing input");
        Ok(patch)
    });
    result.with_context(|| format!("FIS byte {}", p.pos))
}
impl Parser<'_> {
    fn rest(&mut self) -> &str {
        let s = self.text[self.pos..].trim_start();
        self.pos = self.text.len() - s.len();
        s
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.rest().starts_with(s) {
            self.pos += s.len();
            true
        } else {
            false
        }
    }
    fn need(&mut self, s: &str) -> Result<()> {
        ensure!(self.eat(s), "expected {s}");
        Ok(())
    }
    fn name(&mut self) -> Result<String> {
        let s = self.rest();
        ensure!(
            s.starts_with(|c: char| c.is_ascii_alphabetic()),
            "expected identifier"
        );
        let len = s
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            .count();
        let v = s[..len].to_owned();
        self.pos += len;
        Ok(v)
    }
    fn id(&mut self) -> Result<String> {
        self.need("#")?;
        let mut id = self.name()?;
        while self.eat(".") {
            id.push('.');
            id.push_str(&self.name()?);
        }
        Ok(id)
    }
    fn value(&mut self) -> Result<Value> {
        if self.eat("\"") {
            let mut text = String::new();
            let mut escape = false;
            for c in self.text[self.pos..].chars() {
                self.pos += c.len_utf8();
                ensure!(!c.is_control(), "control character in text");
                if escape {
                    ensure!(matches!(c, '"' | '\\'), "unsupported escape");
                    escape = false;
                } else if c == '\\' {
                    escape = true;
                    continue;
                } else if c == '"' {
                    return Ok(Value::Text(text));
                }
                text.push(c);
            }
            bail!("unterminated text")
        }
        if self.eat("%") {
            return Ok(Value::Parameter(self.name()?));
        }
        if self.eat("$") {
            return Ok(Value::Binding(self.name()?));
        }
        if self.eat("[") {
            let mut v = vec![self.name()?];
            while self.eat(",") {
                v.push(self.name()?);
            }
            self.need("]")?;
            return Ok(Value::Names(v));
        }
        let n = self.rest().bytes().take_while(u8::is_ascii_digit).count();
        if n > 0 {
            let v = self.text[self.pos..self.pos + n].parse()?;
            self.pos += n;
            return Ok(Value::Number(v));
        }
        let name = self.name()?;
        if name == "count" && self.eat("(") {
            self.need("$")?;
            let binding = self.name()?;
            self.need(")")?;
            return Ok(Value::Count(binding));
        }
        Ok(Value::Name(name))
    }
    fn property(&mut self, k: String, props: &mut Properties, template: bool) -> Result<()> {
        let value = self.value()?;
        ensure!(
            template || !matches!(value, Value::Parameter(_)),
            "parameter outside component"
        );
        ensure!(props.insert(k, value).is_none(), "duplicate property");
        self.need(";")
    }
    fn props(&mut self) -> Result<Properties> {
        self.need("{")?;
        let mut props = Properties::new();
        while !self.eat("}") {
            let k = self.name()?;
            self.need(":")?;
            self.property(k, &mut props, false)?;
        }
        Ok(props)
    }
    // Inline children and the original "in #parent" syntax lower to the
    // same ordered operations, so overrides and masks share one resolver.
    fn element(
        &mut self,
        kind: String,
        id: String,
        parent: Option<String>,
        template: bool,
        depth: usize,
    ) -> Result<Vec<Rule>> {
        ensure!(depth <= 12, "nesting limit exceeded");
        self.need("{")?;
        let mut props = Properties::new();
        let mut children = vec![];
        while !self.eat("}") {
            let key = self.name()?;
            if self.eat(":") {
                self.property(key, &mut props, template)?;
            } else {
                self.need("#")?;
                let child = self.name()?;
                children.extend(self.element(key, child, Some(id.clone()), template, depth + 1)?);
            }
        }
        let mut rules = vec![Rule::Create {
            kind,
            id,
            parent,
            props,
        }];
        rules.extend(children);
        Ok(rules)
    }
    fn definition(&mut self) -> Result<Rule> {
        let name = self.name()?;
        ensure!(
            name.starts_with(|c: char| c.is_ascii_uppercase()),
            "component names start with an uppercase letter"
        );
        self.need("(")?;
        let mut parameters = vec![];
        if !self.eat(")") {
            loop {
                let p = self.name()?;
                ensure!(!parameters.contains(&p), "duplicate parameter {p}");
                parameters.push(p);
                if self.eat(")") {
                    break;
                }
                self.need(",")?;
            }
        }
        self.need("{")?;
        let root = self.name()?;
        let body = self.element(root, String::new(), None, true, 1)?;
        self.need("}")?;
        for rule in &body {
            if let Rule::Create { props, .. } = rule {
                for value in props.values() {
                    if let Value::Parameter(p) = value {
                        ensure!(parameters.contains(p), "undeclared parameter %{p}")
                    }
                }
            }
        }
        Ok(Rule::Define {
            name,
            parameters,
            body,
        })
    }
    fn patch(&mut self) -> Result<Patch> {
        self.need("@")?;
        let directive = self.name()?;
        let name = self.name()?;
        if directive == "drop" {
            self.need(";")?;
            return Ok(Patch::Drop(name));
        }
        ensure!(directive == "layer", "expected @layer or @drop");
        self.need("{")?;
        let mut rules = Vec::new();
        while !self.eat("}") {
            if self.eat("@") {
                match self.name()?.as_str() {
                    "component" => rules.push(self.definition()?),
                    "create" => {
                        let kind = self.name()?;
                        let id = self.id()?;
                        let parent = if self.eat("in") {
                            Some(self.id()?)
                        } else {
                            None
                        };
                        ensure!(
                            !id.contains('.'),
                            "qualified ids are reserved for components"
                        );
                        rules.extend(self.element(kind, id, parent, false, 1)?);
                    }
                    "remove" => {
                        rules.push(Rule::Remove(self.id()?));
                        self.need(";")?;
                    }
                    _ => bail!("expected @create or @remove"),
                }
            } else {
                rules.push(Rule::Set(self.id()?, self.props()?));
            }
        }
        ensure!(!rules.is_empty(), "empty layer");
        Ok(Patch::Layer(name, rules))
    }
}
