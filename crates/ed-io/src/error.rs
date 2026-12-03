use std::fmt;
use std::io;
use std::path::PathBuf;

#[derive(Debug)]
pub enum IoError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    IsDirectory(PathBuf),
    /// UTF-8 として不正（M3 で他の文字コードに対応するまでは開けない）。
    NotUtf8 {
        path: PathBuf,
        byte_offset: usize,
    },
}

impl IoError {
    pub fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        IoError::Io { path: path.into(), source }
    }
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IoError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            IoError::IsDirectory(path) => write!(f, "{} はフォルダです", path.display()),
            IoError::NotUtf8 { path, byte_offset } => write!(
                f,
                "{} は UTF-8 ではありません（{byte_offset} バイト目）。他の文字コードは今後対応します",
                path.display()
            ),
        }
    }
}

impl std::error::Error for IoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            IoError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
