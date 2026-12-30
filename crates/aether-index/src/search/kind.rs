//! What kind of file a name stands for, told from its ending.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CatFilter {
    All,
    Folders,
    Apps,
    Docs,
    Media,
    Pictures,
    Videos,
    Audio,
    Archives,
    Code,
}

impl CatFilter {
    pub const ALL: [CatFilter; 10] = [
        Self::All,
        Self::Folders,
        Self::Apps,
        Self::Docs,
        Self::Media,
        Self::Pictures,
        Self::Videos,
        Self::Audio,
        Self::Archives,
        Self::Code,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CatFilter::All => "All",
            CatFilter::Folders => "Folders",
            CatFilter::Apps => "Apps",
            CatFilter::Docs => "Docs",
            CatFilter::Media => "Media",
            CatFilter::Pictures => "Pictures",
            CatFilter::Videos => "Videos",
            CatFilter::Audio => "Audio",
            CatFilter::Archives => "Archives",
            CatFilter::Code => "Code",
        }
    }

    pub fn matches(self, name: &str, is_dir: bool) -> bool {
        match self {
            CatFilter::All => true,
            CatFilter::Folders => is_dir,
            CatFilter::Apps => !is_dir && has_ext(name, &["exe", "msi", "lnk", "bat", "cmd", "ps1"]),
            CatFilter::Docs => !is_dir && has_ext(name, &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rtf", "odt", "ods", "odp", "csv"]),
            CatFilter::Media => !is_dir && has_ext(name, &["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "heic", "tif", "tiff", "mp3", "wav", "flac", "aac", "ogg", "m4a", "mp4", "mkv", "mov", "avi", "webm"]),
            CatFilter::Pictures => !is_dir && has_ext(name, &["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "ico", "heic", "heif", "tif", "tiff", "psd", "ai", "eps", "cdr"]),
            CatFilter::Videos => !is_dir && has_ext(name, &["mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v", "mpg", "mpeg", "ts", "flv"]),
            CatFilter::Audio => !is_dir && has_ext(name, &["mp3", "wav", "flac", "aac", "ogg", "m4a", "opus", "wma"]),
            CatFilter::Archives => !is_dir && has_ext(name, &["zip", "7z", "rar", "tar", "gz", "xz", "bz2", "zst", "iso", "cab"]),
            CatFilter::Code => !is_dir && has_ext(name, &["rs", "py", "ts", "tsx", "js", "jsx", "c", "cpp", "h", "hpp", "cs", "go", "java", "json", "toml", "yaml", "yml", "xml", "html", "css", "sql", "sh", "ps1"]),
        }
    }
}

pub fn has_ext(name: &str, exts: &[&str]) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    exts.iter().any(|e| ext.eq_ignore_ascii_case(e))
}
