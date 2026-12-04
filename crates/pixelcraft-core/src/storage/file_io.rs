//! Small filesystem helpers shared by codecs and export staging.
use std::{
    fs::{self, File, Metadata},
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
};

pub fn open(path: impl AsRef<Path>) -> io::Result<File> {
    File::open(path)
}

pub fn create(path: impl AsRef<Path>) -> io::Result<File> {
    File::create(path)
}

pub fn create_new(path: impl AsRef<Path>) -> io::Result<File> {
    File::create_new(path)
}

pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let mut result = vec![];
    open(path)?.read_to_end(&mut result)?;
    Ok(result)
}

pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    create(path)?.write_all(bytes.as_ref())
}

pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    fs::symlink_metadata(path)
}

pub fn children(path: &Path) -> io::Result<Vec<PathBuf>> {
    fs::read_dir(path)?.map(|entry| Ok(entry?.path())).collect()
}

pub fn create_dir(path: &Path) -> io::Result<()> {
    fs::create_dir(path)
}

pub fn create_staging_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    fs::create_dir(path)
}

pub fn create_dir_all(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

pub fn remove_dir_all(path: &Path) -> io::Result<()> {
    fs::remove_dir_all(path)
}

pub fn remove_dir(path: &Path) -> io::Result<()> {
    fs::remove_dir(path)
}

pub fn remove_file(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

pub fn rename(source: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(source, destination)
}

/// Publish a staged file without replacing an existing destination.
pub fn publish_new(source: &Path, destination: &Path) -> io::Result<()> {
    match fs::hard_link(source, destination) {
        Ok(()) => Ok(()),
        Err(link_error) => {
            if fs::symlink_metadata(destination).is_ok() {
                return Err(link_error);
            }
            let mut input = File::open(source)?;
            let mut output = File::create_new(destination)?;
            if let Err(error) = io::copy(&mut input, &mut output).and_then(|_| output.flush()) {
                let _ = fs::remove_file(destination);
                return Err(error);
            }
            Ok(())
        }
    }
}

pub fn hard_link(source: &Path, destination: &Path) -> io::Result<()> {
    fs::hard_link(source, destination)
}

pub fn exists(path: &Path) -> io::Result<bool> {
    match metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub fn copy(source: &Path, destination: &Path) -> io::Result<()> {
    io::copy(&mut open(source)?, &mut create_new(destination)?).map(|_| ())
}

pub fn open_image(path: impl AsRef<Path>) -> image::ImageResult<image::DynamicImage> {
    let path = path.as_ref();
    image_reader(path)?.decode()
}

pub fn image_reader(path: &Path) -> io::Result<image::ImageReader<BufReader<File>>> {
    let mut reader = image::ImageReader::new(BufReader::new(open(path)?));
    if let Some(format) = path
        .extension()
        .and_then(image::ImageFormat::from_extension)
    {
        reader.set_format(format);
    }
    Ok(reader)
}

pub fn write_image(path: impl AsRef<Path>, image: &image::RgbaImage) -> image::ImageResult<()> {
    let path = path.as_ref();
    write_image_as(path, image, image::ImageFormat::from_path(path)?)
}

pub fn write_image_as(
    path: impl AsRef<Path>,
    pixels: &image::RgbaImage,
    format: image::ImageFormat,
) -> image::ImageResult<()> {
    let mut writer = io::BufWriter::new(create(path)?);
    pixels.write_to(&mut writer, format)?;
    writer.flush()?;
    Ok(())
}
