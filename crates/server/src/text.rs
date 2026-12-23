//! Small text helpers shared by the server and `botctl` (which includes this file by path).

/// Percent-encodes everything except unreserved characters (RFC 3986), byte by byte.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Standard base64. Whitespace (line wraps) and padding are skipped; any other byte fails.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut buffer, mut bits) = (Vec::new(), 0u32, 0);
    for byte in text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
    {
        buffer = (buffer << 6) | TABLE.iter().position(|x| *x == byte)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// The media type by file extension, so the chat can show images, videos, audio and PDFs.
pub fn media_type_for(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        // Text a person reads in the chat: a diff or patch, source code and settings files.
        "diff" | "patch" => "text/x-diff",
        "rs" | "py" | "js" | "mjs" | "ts" | "tsx" | "jsx" | "sh" | "bash" | "zsh" | "swift"
        | "go" | "java" | "kt" | "c" | "h" | "cpp" | "hpp" | "rb" | "php" | "sql" | "css"
        | "xml" | "toml" | "yaml" | "yml" | "ini" | "conf" | "env" | "lock" => "text/plain",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rtf" => "application/rtf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encoding_keeps_only_unreserved_bytes() {
        assert_eq!(
            percent_encode("~/a b&c/ü.txt"),
            "~%2Fa%20b%26c%2F%C3%BC.txt"
        );
    }

    #[test]
    fn a_diff_source_and_office_files_get_their_own_types() {
        assert_eq!(media_type_for("fix.diff"), "text/x-diff");
        assert_eq!(media_type_for("a/b/fix.PATCH"), "text/x-diff");
        assert_eq!(media_type_for("main.rs"), "text/plain");
        assert_eq!(media_type_for("zahlen.tsv"), "text/tab-separated-values");
        assert!(media_type_for("kosten.xlsx").ends_with("spreadsheetml.sheet"));
        assert_eq!(media_type_for("ohne-endung"), "application/octet-stream");
        assert_eq!(media_type_for("x.bin"), "application/octet-stream");
    }

    #[test]
    fn base64_skips_whitespace_and_padding() {
        assert_eq!(base64_decode("dTpzZWNyZXQ=").unwrap(), b"u:secret");
        assert_eq!(base64_decode(" dTpz\nZWNy\r\nZXQ= ").unwrap(), b"u:secret");
        assert!(base64_decode("not base64!").is_none());
    }
}
