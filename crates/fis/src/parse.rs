use super::*;

/// Recursive descent over a non-recursive grammar. No user expressions run.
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
        self.name()
    }
    fn value(&mut self) -> Result<Value> {
        if self.eat("\"") {
            let tail = &self.text[self.pos..];
            let end = tail.find('"').context("unterminated text")?;
            let s = &tail[..end];
            ensure!(
                !s.chars().any(char::is_control),
                "control character in text"
            );
            self.pos += end + 1;
            return Ok(Value::Text(s.into()));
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
    fn props(&mut self) -> Result<Properties> {
        self.need("{")?;
        let mut props = Properties::new();
        while !self.eat("}") {
            let k = self.name()?;
            self.need(":")?;
            ensure!(
                props.insert(k, self.value()?).is_none(),
                "duplicate property"
            );
            self.need(";")?;
        }
        Ok(props)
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
                    "create" => {
                        let kind = self.name()?;
                        let id = self.id()?;
                        let parent = if self.eat("in") {
                            Some(self.id()?)
                        } else {
                            None
                        };
                        rules.push(Rule::Create {
                            kind,
                            id,
                            parent,
                            props: self.props()?,
                        });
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
