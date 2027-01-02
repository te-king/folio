//! A manifest describes one explicitly selected sidecar, never an auto-start rule.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub protocol: u32,
    command: PathBuf,
}
impl Manifest {
    pub fn read(path: &Path) -> Result<(Self, PathBuf)> {
        let mut data = Vec::new();
        File::open(path)?.take(4097).read_to_end(&mut data)?;
        ensure!(data.len() <= 4096, "Oversized plugin manifest");
        let spec: Self = serde_json::from_slice(&data)?;
        spec.validate()?;
        let dir = path
            .parent()
            .context("Missing manifest directory")?
            .canonicalize()?;
        let binary = dir.join(&spec.command).canonicalize()?;
        ensure!(
            binary.parent() == Some(dir.as_path()) && binary.is_file(),
            "Plugin executable must be beside its manifest"
        );
        Ok((spec, binary))
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            self.protocol == folio_interaction::VERSION,
            "Unsupported plugin protocol"
        );
        ensure!(
            self.id.len() <= 64
                && self.id.split('.').all(|part| !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')),
            "Invalid plugin ID"
        );
        let mut parts = self.command.components();
        ensure!(
            matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none(),
            "Expected an executable filename"
        );
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_is_local_and_versioned() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("calc.json");
        std::fs::write(&path, r#"{"id":"test.calc","protocol":1,"command":"calc"}"#)?;
        let program = folder.path().join("calc");
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/folio-calc"),
            &program,
        )?;
        let (mut spec, target) = Manifest::read(&path)?;
        assert_eq!(target, program.canonicalize()?);
        for name in ["../bin", "/bin/sh", "a/b", "..", ""] {
            spec.command = name.into();
            assert!(spec.validate().is_err());
        }
        spec.command = "provider".into();
        spec.protocol += 1;
        assert!(spec.validate().is_err());
        Ok(())
    }
}
