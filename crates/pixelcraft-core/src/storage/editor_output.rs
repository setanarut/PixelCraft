//! Explicit GUI output planning and staged publication.
use super::file_io;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct EditorOutputPlan {
    output: PathBuf,
    files: Arc<Vec<PathBuf>>,
    directory: bool,
    existing: Vec<PathBuf>,
}

fn resolve_output(path: &Path, directory: bool) -> Result<PathBuf, String> {
    if directory && path.file_name().is_none() {
        return path.canonicalize().map_err(|e| e.to_string());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|e| e.to_string())?;
    Ok(parent.join(path.file_name().ok_or("Invalid output filename")?))
}

impl EditorOutputPlan {
    pub fn new(output: PathBuf, files: Vec<PathBuf>, directory: bool) -> Result<Self, String> {
        Self::with_cancel(output, files, directory, || false)
    }

    pub fn with_cancel(
        output: PathBuf,
        files: Vec<PathBuf>,
        directory: bool,
        cancelled: impl Fn() -> bool + Send + Sync,
    ) -> Result<Self, String> {
        if files.is_empty() {
            return Err("Export has no output files".into());
        }
        let original_parent = if directory {
            output.as_path()
        } else {
            output.parent().ok_or("Invalid output path")?
        };
        let output = resolve_output(&output, directory)?;
        let target_parent = if directory {
            output.as_path()
        } else {
            output.parent().unwrap()
        };
        let mut unique = HashSet::new();
        let mut rebased = Vec::new();
        for file in files {
            if file.parent() != Some(original_parent) || !unique.insert(file.clone()) {
                return Err("Invalid or duplicate export output".into());
            }
            rebased.push(target_parent.join(file.file_name().ok_or("Invalid output filename")?));
        }
        let mut existing = Vec::new();
        if directory {
            match file_io::metadata(&output) {
                Ok(meta) if !meta.is_dir() => {
                    return Err("Choose a regular output folder".into());
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        for file in &rebased {
            if cancelled() {
                return Err("Export cancelled".into());
            }
            match file_io::metadata(file) {
                Ok(meta) if meta.is_file() => existing.push(file.clone()),
                Ok(_) => {
                    return Err(format!("Output must be a regular file: {}", file.display()));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(Self {
            output,
            files: Arc::new(rebased),
            directory,
            existing,
        })
    }

    pub fn output(&self) -> &Path {
        &self.output
    }

    pub fn existing(&self) -> &[PathBuf] {
        &self.existing
    }

    pub fn paths(&self) -> &[PathBuf] {
        self.files.as_slice()
    }

    pub fn shared_paths(&self) -> Arc<Vec<PathBuf>> {
        self.files.clone()
    }

    pub fn write<T: Send>(
        self,
        confirmed: bool,
        encode: impl FnOnce(&Path) -> Result<T, String> + Send,
    ) -> Result<T, String> {
        if !confirmed && !self.existing.is_empty() {
            return Err("Existing export outputs require confirmation".into());
        }
        let approved = if confirmed {
            self.existing.into_iter().collect()
        } else {
            HashSet::new()
        };
        if self.directory {
            match file_io::metadata(&self.output) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    file_io::create_dir_all(&self.output).map_err(|e| e.to_string())?;
                }
                Ok(meta) if !meta.is_dir() => return Err("Choose a regular output folder".into()),
                Err(error) => return Err(error.to_string()),
                _ => {}
            }
        }
        write_files_authorized(&self.output, &self.files, self.directory, &approved, encode)
    }
}

fn stage_dir(parent: &Path) -> Result<PathBuf, String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    loop {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = parent.join(format!(".pixelcraft-output-{}-{n}", std::process::id()));
        match file_io::create_staging_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn write_files_authorized<T>(
    output: &Path,
    files: &[PathBuf],
    directory: bool,
    approved: &HashSet<PathBuf>,
    encode: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, String> {
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staging = stage_dir(parent)?;
    let temporary = if directory {
        let path = staging.join("files");
        file_io::create_dir_all(&path).map_err(|e| e.to_string())?;
        path
    } else {
        staging.join(output.file_name().ok_or("Invalid output filename")?)
    };
    let result = (|| {
        let encoded = encode(&temporary)?;
        let source_root = if directory { &temporary } else { &staging };
        let backup = if files.iter().any(|file| approved.contains(file)) {
            let path = staging.join("previous");
            file_io::create_staging_dir(&path).map_err(|e| e.to_string())?;
            Some(path)
        } else {
            None
        };
        let mut previous = vec![None; files.len()];
        if let Some(backup) = &backup {
            for (index, file) in files.iter().enumerate() {
                if !approved.contains(file) {
                    continue;
                }
                match file_io::metadata(file) {
                    Ok(meta) if meta.is_file() => {
                        let saved = backup.join(index.to_string());
                        file_io::hard_link(file, &saved)
                            .or_else(|_| file_io::copy(file, &saved))
                            .map_err(|e| format!("Could not back up {}: {e}", file.display()))?;
                        previous[index] = Some(saved);
                    }
                    Ok(_) => {
                        return Err(format!("Output must be a regular file: {}", file.display()));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(format!("Could not inspect {}: {e}", file.display())),
                }
            }
        }
        for (index, file) in files.iter().enumerate() {
            let staged = source_root.join(file.file_name().ok_or("Invalid output filename")?);
            let written = if approved.contains(file) {
                file_io::rename(&staged, file)
            } else {
                file_io::publish_new(&staged, file)
            };
            if let Err(e) = written {
                let mut error = format!("Could not publish {}: {e}", file.display());
                for (published, backup) in files[..index].iter().zip(&previous).rev() {
                    let restored = match backup {
                        Some(backup) => file_io::rename(backup, published),
                        None => file_io::remove_file(published),
                    };
                    if let Err(e) = restored {
                        error
                            .push_str(&format!("\nCould not restore {}: {e}", published.display()));
                    }
                }
                return Err(error);
            }
        }
        Ok(encoded)
    })();
    let _ = file_io::remove_dir_all(&staging);
    result
}

/// Encoders write under an anchored parent with exclusive staging.
pub fn write_editor_file<T: Send>(
    path: &Path,
    overwrite: bool,
    encode: impl FnOnce(&Path) -> Result<T, String> + Send,
) -> Result<T, String> {
    write_editor_file_authorized(path, overwrite, None, encode)
}

/// Confirmed Save As paths must retain the physical destination shown to the user.
pub fn write_editor_file_authorized<T: Send>(
    path: &Path,
    overwrite: bool,
    approved: Option<&Path>,
    encode: impl FnOnce(&Path) -> Result<T, String> + Send,
) -> Result<T, String> {
    let output = resolve_output(path, false)?;
    if approved.is_some_and(|approved| approved != output) {
        return Err("Save destination changed; choose the destination again".into());
    }
    let parent = output.parent().ok_or("Invalid output path")?;
    let staging = stage_dir(parent)?;
    let temporary = staging.join(output.file_name().ok_or("Invalid output filename")?);
    let result = (|| {
        let encoded = encode(&temporary)?;
        if overwrite {
            file_io::rename(&temporary, &output)
        } else {
            file_io::publish_new(&temporary, &output)
        }
        .map_err(|e| e.to_string())?;
        Ok(encoded)
    })();
    let _ = file_io::remove_dir_all(&staging);
    result
}

#[cfg(test)]
mod sequence_validation_tests {
    #[test]
    fn a_sequence_validates_its_document_once_not_once_per_frame() {
        let mut doc = crate::model::Document::new(1, 1);
        for _ in 0..63 {
            doc.add_frame(0, false);
        }
        let root = std::env::temp_dir().join(format!(
            "pixelcraft-sequence-validation-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        crate::model::DOCUMENT_VALIDATIONS.set(0);
        crate::formats::encode_editor_sequence(&root, &doc, 1).unwrap();
        let validations = crate::model::DOCUMENT_VALIDATIONS.get();
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(
            validations, 1,
            "sequence validation must scale linearly with the document"
        );
    }
}
