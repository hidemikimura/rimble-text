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
    /// 保存先の文字コードで表現できない文字がある（`offset` は文書内のバイト位置）。
    Unmappable {
        path: PathBuf,
        encoding: &'static str,
        offset: usize,
        ch: char,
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
            IoError::Unmappable { path, encoding, ch, .. } => {
                write!(f, "{}: 「{ch}」は {encoding} で表現できません", path.display())
            }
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
