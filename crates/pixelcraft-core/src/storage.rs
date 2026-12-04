//! Staged file publication for exports.
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

mod editor_output;
pub mod file_io;
pub use editor_output::{EditorOutputPlan, write_editor_file, write_editor_file_authorized};

pub struct PreparedExport {
    pub output: PathBuf,
    staging: PathBuf,
    temporary: PathBuf,
    metadata: Value,
    replace: bool,
    sequence: Vec<String>,
}

impl Drop for PreparedExport {
    fn drop(&mut self) {
        let _ = file_io::remove_dir_all(&self.staging);
    }
}

pub fn prepare_output(
    output: PathBuf,
    replace: bool,
    encode: impl FnOnce(&Path) -> Result<Value, String>,
) -> Result<PreparedExport, String> {
    prepare_output_under(output, replace, false, encode)
}

pub fn prepare_output_under(
    output: PathBuf,
    replace: bool,
    directory: bool,
    encode: impl FnOnce(&Path) -> Result<Value, String>,
) -> Result<PreparedExport, String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if !replace && file_io::exists(&output).map_err(|e| e.to_string())? {
        return Err("Output already exists. Choose a new path.".into());
    }
    let parent = output.parent().ok_or("Invalid output path")?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let filename = output.file_name().ok_or("Invalid output filename")?;
    let (staging, temporary) = loop {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = parent.join(format!(".pixelcraft-output-{}-{n}", std::process::id()));
        match file_io::create_staging_dir(&dir) {
            Ok(()) => break (dir.clone(), dir.join(filename)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    };
    if directory {
        file_io::create_dir_all(&temporary).map_err(|error| error.to_string())?;
    }
    let mut prepared = PreparedExport {
        output,
        staging,
        temporary,
        metadata: Value::Null,
        replace,
        sequence: vec![],
    };
    prepared.metadata = encode(&prepared.temporary)?;
    Ok(prepared)
}

pub fn check_sequence_outputs(output: &Path, names: &[String]) -> Result<Vec<PathBuf>, String> {
    match file_io::metadata(output) {
        Ok(metadata) if !metadata.is_dir() => {
            return Err(format!(
                "Sequence output must be a directory: {}",
                output.display()
            ));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    Ok(names.iter().map(|name| output.join(name)).collect())
}

impl PreparedExport {
    pub fn with_sequence(mut self, output: PathBuf, names: Vec<String>) -> Self {
        self.output = output;
        self.sequence = names;
        self
    }

    pub fn write(self) -> Result<Value, String> {
        self.write_inner()
    }

    fn write_inner(mut self) -> Result<Value, String> {
        if !self.sequence.is_empty() {
            if self.replace {
                file_io::create_dir_all(&self.output).map_err(|e| e.to_string())?;
            } else {
                file_io::create_dir(&self.output).map_err(|e| e.to_string())?;
            }
            for (index, name) in self.sequence.iter().enumerate() {
                let staged = self.temporary.join(name);
                let destination = self.output.join(name);
                let result = if self.replace {
                    file_io::rename(&staged, &destination)
                } else {
                    file_io::publish_new(&staged, &destination)
                };
                if let Err(error) = result {
                    for written in &self.sequence[..index] {
                        let _ = file_io::remove_file(&self.output.join(written));
                    }
                    if !self.replace {
                        let _ = file_io::remove_dir(&self.output);
                    }
                    return Err(error.to_string());
                }
            }
        } else if self.replace {
            file_io::rename(&self.temporary, &self.output).map_err(|e| e.to_string())?;
        } else {
            file_io::publish_new(&self.temporary, &self.output).map_err(|e| e.to_string())?;
        }
        self.metadata["output"] = json!(self.output);
        Ok(std::mem::take(&mut self.metadata))
    }
}
