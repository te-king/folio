//! Read one `.desktop` file, as far as starting a program needs it. See the
//! freedesktop.org Desktop Entry Specification.
use super::Program;
use std::{collections::HashMap, ffi::OsString, path::Path, path::PathBuf};

/// The name that `OnlyShowIn` and `NotShowIn` use for this desktop.
const DESKTOP: &str = "Folio";

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub comment: String,
    /// Lowercase words to search besides the name.
    pub words: String,
    argv: Vec<String>,
    dir: Option<PathBuf>,
    terminal: bool,
}

/// Names for the user's language, most specific first.
pub struct Locale(Vec<String>);
impl Locale {
    pub fn from_env() -> Self {
        let name = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()));
        Self::new(&name.unwrap_or_default())
    }
    /// `language_COUNTRY.encoding@modifier`. Everything after the language is
    /// optional.
    pub fn new(name: &str) -> Self {
        let (rest, modifier) = match name.split_once('@') {
            Some((rest, modifier)) => (rest, format!("@{modifier}")),
            None => (name, String::new()),
        };
        let region = rest.split('.').next().unwrap_or_default();
        let language = region.split('_').next().unwrap_or_default();
        let mut names = vec![
            format!("{region}{modifier}"),
            region.to_owned(),
            format!("{language}{modifier}"),
            language.to_owned(),
        ];
        names.dedup();
        Self(names)
    }
}

/// The keys of the `[Desktop Entry]` group.
struct Group<'a>(HashMap<&'a str, &'a str>);
impl<'a> Group<'a> {
    fn parse(text: &'a str) -> Self {
        let keys = text
            .lines()
            .map(str::trim)
            .skip_while(|line| *line != "[Desktop Entry]")
            .skip(1)
            .take_while(|line| !line.starts_with('['))
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (key.trim(), value.trim()))
            .collect();
        Self(keys)
    }
    fn text(&self, key: &str) -> Option<String> {
        self.0.get(key).map(|v| unescape(v))
    }
    fn localized(&self, key: &str, locale: &Locale) -> Option<String> {
        locale
            .0
            .iter()
            .find_map(|name| self.text(&format!("{key}[{name}]")))
            .or_else(|| self.text(key))
    }
    fn is(&self, key: &str) -> bool {
        self.0.get(key) == Some(&"true")
    }
    fn lists(&self, key: &str, name: &str) -> Option<bool> {
        let list = self.0.get(key)?;
        Some(list.split(';').any(|item| item == name))
    }
}

fn unescape(value: &str) -> String {
    let mut text = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => text.push(' '),
            Some('n') => text.push('\n'),
            Some('t') => text.push('\t'),
            Some('r') => text.push('\r'),
            Some('\\') => text.push('\\'),
            // Leave other sequences for the reader of the value.
            Some(other) => text.extend(['\\', other]),
            None => text.push('\\'),
        }
    }
    text
}

/// Split `Exec` into arguments without a shell. Returns nothing if it is
/// malformed.
fn arguments(exec: &str, name: &str, icon: Option<&str>, path: &Path) -> Option<Vec<String>> {
    let mut args = vec![];
    let mut chars = exec.chars().peekable();
    loop {
        while chars.next_if(|c| *c == ' ').is_some() {}
        if chars.peek().is_none() {
            break;
        }
        let mut arg = String::new();
        // A file or URL code that stands alone takes its argument with it.
        let mut keep = false;
        while let Some(c) = chars.next_if(|c| *c != ' ') {
            match c {
                '"' => {
                    keep = true;
                    loop {
                        match chars.next()? {
                            '"' => break,
                            '\\' => arg.push(chars.next()?),
                            c => arg.push(c),
                        }
                    }
                }
                '%' => match chars.next()? {
                    '%' => arg.push('%'),
                    'c' => arg.push_str(name),
                    'k' => arg.push_str(&path.to_string_lossy()),
                    'i' => {
                        if let Some(icon) = icon {
                            args.extend(["--icon".to_owned(), icon.to_owned()]);
                        }
                    }
                    // Folio never passes files. The last six are deprecated.
                    'f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm' => {}
                    _ => return None,
                },
                c => arg.push(c),
            }
        }
        if keep || !arg.is_empty() {
            args.push(arg);
        }
    }
    args.first().is_some_and(|p| !p.is_empty()).then_some(args)
}

/// Whether a program can be found, by path or in `PATH`.
pub fn installed(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let runs = |path: &Path| {
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        return runs(Path::new(program));
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| runs(&dir.join(program))))
}

impl Entry {
    /// Returns nothing for entries that should not be offered.
    pub fn parse(id: String, text: &str, path: &Path, locale: &Locale) -> Option<Self> {
        let group = Group::parse(text);
        if group.0.get("Type") != Some(&"Application")
            || group.is("Hidden")
            || group.is("NoDisplay")
            || group.lists("OnlyShowIn", DESKTOP) == Some(false)
            || group.lists("NotShowIn", DESKTOP) == Some(true)
            || group.text("TryExec").is_some_and(|p| !installed(&p))
        {
            return None;
        }
        let name = group.localized("Name", locale)?;
        let icon = group.text("Icon");
        let argv = arguments(&group.text("Exec")?, &name, icon.as_deref(), path)?;
        let other = ["GenericName", "Keywords"].map(|key| group.localized(key, locale));
        let words = other.into_iter().flatten().chain([id.clone()]);
        Some(Self {
            words: words.collect::<Vec<_>>().join(" ").to_lowercase(),
            id,
            name,
            comment: group.localized("Comment", locale).unwrap_or_default(),
            argv,
            dir: group.text("Path").filter(|p| !p.is_empty()).map(Into::into),
            terminal: group.is("Terminal"),
        })
    }

    pub fn needs_terminal(&self) -> bool {
        self.terminal
    }

    /// `terminal` is the command that runs another one in a terminal window.
    pub fn program(&self, terminal: &[String]) -> Program {
        let terminal = terminal.iter().filter(|_| self.terminal);
        Program {
            id: self.id.clone(),
            title: self.name.clone(),
            argv: terminal.chain(&self.argv).map(OsString::from).collect(),
            dir: self.dir.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str, locale: &str) -> Option<Entry> {
        let path = Path::new("/apps/test.desktop");
        Entry::parse("test".into(), text, path, &Locale::new(locale))
    }
    fn args(exec: &str) -> Option<Vec<String>> {
        arguments(exec, "My App", Some("logo"), Path::new("/a b.desktop"))
    }

    #[test]
    fn exec_lines_are_split_without_a_shell() {
        for (exec, expected) in [
            ("app", &["app"][..]),
            ("app  --new   %U", &["app", "--new"]),
            (
                r#"sh -c "echo \"\$HOME\" \\\\ ; ls""#,
                &["sh", "-c", r#"echo "$HOME" \\ ; ls"#],
            ),
            (r#"app "" --x=%f"#, &["app", "", "--x="]),
            (
                "app %i %c %k 100%%",
                &["app", "--icon", "logo", "My App", "/a b.desktop", "100%"],
            ),
            ("app; $HOME", &["app;", "$HOME"]),
        ] {
            assert_eq!(args(exec).unwrap(), expected, "{exec}");
        }
        for exec in ["", "  ", "%U", "\"\"", "app \"open", "app %", "app %z"] {
            assert_eq!(args(exec), None, "{exec}");
        }
    }

    #[test]
    fn names_follow_the_language_and_other_groups_are_ignored() {
        let text = "# A comment\n[Desktop Entry]\nType=Application\nName=Editor\n\
            Name[de]=Bearbeiter\nName[pt_BR]=Editor de texto\nKeywords=Text;Write;\n\
            Comment=Line\\none\nExec=edit %F\nTerminal=true\n\
            [Desktop Action new]\nName=New window\nExec=edit --new\n";
        let entry = parse(text, "de_AT.UTF-8").unwrap();
        assert_eq!(entry.name, "Bearbeiter");
        assert_eq!(entry.comment, "Line\none");
        assert!(entry.words.contains("text;write"));
        assert_eq!(parse(text, "pt_BR.UTF-8").unwrap().name, "Editor de texto");
        for locale in ["pt_PT", "C", ""] {
            assert_eq!(parse(text, locale).unwrap().name, "Editor");
        }
        let terminal = ["term".to_owned(), "-e".to_owned()];
        assert_eq!(entry.program(&terminal).argv, ["term", "-e", "edit"]);
    }

    #[test]
    fn hidden_foreign_and_missing_programs_are_left_out() {
        let base = "[Desktop Entry]\nType=Application\nName=App\nExec=app\n";
        for line in [
            "",
            "OnlyShowIn=GNOME;Folio;",
            "NotShowIn=KDE;",
            "TryExec=sh",
            "TryExec=/bin/sh",
            "NoDisplay=false",
        ] {
            assert!(parse(&format!("{base}{line}\n"), "").is_some(), "{line}");
        }
        for line in [
            "Hidden=true",
            "NoDisplay=true",
            "OnlyShowIn=GNOME;",
            "NotShowIn=Folio;",
            "TryExec=folio-no-such-program",
            "TryExec=/etc/passwd",
            "Type=Link",
        ] {
            assert!(parse(&format!("{base}{line}\n"), "").is_none(), "{line}");
        }
        assert!(parse("[Desktop Entry]\nType=Application\nName=App\n", "").is_none());
    }
}
