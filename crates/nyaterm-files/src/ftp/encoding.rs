use std::io;

use nyaterm_core::character_encoding::CharacterEncoding;
use suppaftp::Encoding as SuppaEncoding;

/// Bridges NyaTerm's shared character catalog to suppaftp's command/list encoding hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FtpEncoding(pub CharacterEncoding);

impl SuppaEncoding for FtpEncoding {
    fn decode(&self, bytes: &[u8]) -> String {
        let (text, _, _) = self.0.codec().decode(bytes);
        text.into_owned()
    }

    fn encode(&self, text: &str) -> io::Result<Vec<u8>> {
        self.0.encode(text).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "text is not representable in the FTP filename encoding",
            )
        })
    }
}

/// Encodings a listing is retried with when the configured one cannot explain it.
///
/// UTF-8 leads because a byte sequence that decodes cleanly as multi-byte UTF-8
/// is very unlikely to be some legacy code page by accident. Windows-1252 is
/// deliberately absent: it maps nearly every byte, so it would win against a
/// real CJK code page and turn a listing into mojibake. A server that genuinely
/// sends Windows-1252 is already covered, because that is the host code page the
/// auto guess falls back to.
pub const LISTING_ENCODING_FALLBACKS: [CharacterEncoding; 6] = [
    CharacterEncoding::Utf8,
    CharacterEncoding::Gbk,
    CharacterEncoding::Gb18030,
    CharacterEncoding::Big5,
    CharacterEncoding::ShiftJis,
    CharacterEncoding::EucKr,
];

fn decode_strict(bytes: &[u8], encoding: CharacterEncoding) -> Option<String> {
    let (text, _, invalid) = encoding.codec().decode(bytes);
    (!invalid).then(|| text.into_owned())
}

/// Decodes one listing body and reports the encoding that explained it.
///
/// `FEAT` and the host code page are only guesses: servers advertise UTF-8 and
/// still emit the legacy code page of their host, and servers that never
/// advertise it often send UTF-8 anyway. The bytes decide instead. A whole body
/// must be covered by a single encoding so a listing stays consistent; when no
/// encoding covers all of it, lines are decoded one at a time and the ones no
/// encoding can explain are dropped, because one odd name must not hide every
/// other entry.
///
/// `allow_fallback` is false for a forced encoding, where the user's explicit
/// choice has to keep failing loudly instead of being second-guessed. Returns
/// `None` when nothing at all decodes.
pub fn decode_listing(
    bytes: &[u8],
    configured: CharacterEncoding,
    allow_fallback: bool,
) -> Option<(String, CharacterEncoding)> {
    // The configured guess keeps the first word: it already covers the host code
    // page case, and only when it cannot read the bytes at all does the listing
    // overrule it. Deciding between two decodings that both succeed would need a
    // plausibility heuristic, and guessing there is how a working setup turns
    // into mojibake.
    if let Some(text) = decode_strict(bytes, configured) {
        return Some((text, configured));
    }
    if !allow_fallback {
        return None;
    }
    for candidate in LISTING_ENCODING_FALLBACKS {
        if candidate == configured {
            continue;
        }
        if let Some(text) = decode_strict(bytes, candidate) {
            return Some((text, candidate));
        }
    }
    // Salvage: keep the lines at least one encoding can explain.
    let ladder = std::iter::once(configured).chain(LISTING_ENCODING_FALLBACKS);
    let mut lines = Vec::new();
    let mut adopted = configured;
    let mut kept = 0usize;
    for line in bytes.split(|byte| *byte == b'\n') {
        if line.is_empty() {
            lines.push(String::new());
            continue;
        }
        let decoded = ladder
            .clone()
            .find_map(|candidate| decode_strict(line, candidate).map(|text| (text, candidate)));
        if let Some((text, candidate)) = decoded {
            if kept == 0 {
                adopted = candidate;
            }
            kept += 1;
            lines.push(text);
        }
    }
    (!lines.is_empty()).then(|| (lines.join("\n"), adopted))
}

/// Returns the host's native filename encoding.
///
/// Windows uses the ANSI code page. Unix-like systems use the locale encoding and
/// fall back to UTF-8 when no usable locale is configured.
pub fn system_filename_encoding() -> CharacterEncoding {
    #[cfg(windows)]
    {
        // SAFETY: GetACP has no preconditions and does not retain pointers.
        let code_page = unsafe { windows_sys::Win32::Globalization::GetACP() };
        encoding_for_windows_code_page(code_page).unwrap_or(CharacterEncoding::Utf8)
    }
    #[cfg(unix)]
    {
        locale_filename_encoding().unwrap_or(CharacterEncoding::Utf8)
    }
    #[cfg(not(any(windows, unix)))]
    {
        CharacterEncoding::Utf8
    }
}

/// Maps a Windows ANSI code page to the supported filename encodings.
pub fn encoding_for_windows_code_page(code_page: u32) -> Option<CharacterEncoding> {
    match code_page {
        65001 => Some(CharacterEncoding::Utf8),
        1252 => Some(CharacterEncoding::Windows1252),
        936 => Some(CharacterEncoding::Gbk),
        54936 => Some(CharacterEncoding::Gb18030),
        950 => Some(CharacterEncoding::Big5),
        932 => Some(CharacterEncoding::ShiftJis),
        949 => Some(CharacterEncoding::EucKr),
        _ => None,
    }
}

/// Reads the locale encoding on Unix-like systems.
pub fn locale_filename_encoding() -> Option<CharacterEncoding> {
    for key in ["LC_ALL", "LC_CTYPE", "LANG"] {
        let Ok(value) = std::env::var(key) else {
            continue;
        };
        if value.trim().is_empty() {
            continue;
        }
        if let Some(encoding) = encoding_from_locale(&value) {
            return Some(encoding);
        }
    }
    None
}

/// Parses `ll_CC.encoding@modifier` into a supported encoding.
pub fn encoding_from_locale(locale: &str) -> Option<CharacterEncoding> {
    let locale = locale.split('@').next().unwrap_or(locale).trim();
    if locale.is_empty() || locale.eq_ignore_ascii_case("C") || locale.eq_ignore_ascii_case("POSIX")
    {
        return None;
    }
    let encoding = locale
        .rsplit_once('.')
        .map(|(_, encoding)| encoding)
        .unwrap_or(locale)
        .trim()
        .replace('_', "-")
        .to_ascii_uppercase();
    match encoding.as_str() {
        "UTF-8" | "UTF8" => Some(CharacterEncoding::Utf8),
        "WINDOWS-1252" | "WINDOWS1252" | "CP1252" | "ISO-8859-1" | "ISO8859-1" | "LATIN1" => {
            Some(CharacterEncoding::Windows1252)
        }
        "GBK" | "GB2312" | "CP936" => Some(CharacterEncoding::Gbk),
        "GB18030" => Some(CharacterEncoding::Gb18030),
        "BIG5" | "BIG5-HKSCS" => Some(CharacterEncoding::Big5),
        "SHIFT-JIS" | "SHIFTJIS" | "SJIS" => Some(CharacterEncoding::ShiftJis),
        "EUC-KR" | "EUCKR" => Some(CharacterEncoding::EucKr),
        "US-ASCII" | "ASCII" | "ANSI-X3.4-1968" => Some(CharacterEncoding::Utf8),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FtpEncoding, decode_listing, encoding_for_windows_code_page, encoding_from_locale,
        system_filename_encoding,
    };
    use nyaterm_core::character_encoding::CharacterEncoding;
    use suppaftp::Encoding as SuppaEncoding;

    #[test]
    fn windows_code_pages_map_to_supported_encodings() {
        assert_eq!(
            encoding_for_windows_code_page(936),
            Some(CharacterEncoding::Gbk)
        );
        assert_eq!(
            encoding_for_windows_code_page(932),
            Some(CharacterEncoding::ShiftJis)
        );
        assert_eq!(
            encoding_for_windows_code_page(949),
            Some(CharacterEncoding::EucKr)
        );
        assert_eq!(
            encoding_for_windows_code_page(950),
            Some(CharacterEncoding::Big5)
        );
        assert_eq!(
            encoding_for_windows_code_page(65001),
            Some(CharacterEncoding::Utf8)
        );
        assert_eq!(
            encoding_for_windows_code_page(1252),
            Some(CharacterEncoding::Windows1252)
        );
        assert_eq!(encoding_for_windows_code_page(437), None);
    }

    #[test]
    fn locales_map_to_supported_encodings() {
        assert_eq!(
            encoding_from_locale("zh_CN.GBK"),
            Some(CharacterEncoding::Gbk)
        );
        assert_eq!(
            encoding_from_locale("en_US.UTF-8"),
            Some(CharacterEncoding::Utf8)
        );
        assert_eq!(
            encoding_from_locale("en_US.ISO-8859-1"),
            Some(CharacterEncoding::Windows1252)
        );
        assert_eq!(
            encoding_from_locale("ja_JP.SJIS@modifier"),
            Some(CharacterEncoding::ShiftJis)
        );
        assert_eq!(
            encoding_from_locale("ko_KR.EUC-KR"),
            Some(CharacterEncoding::EucKr)
        );
        assert_eq!(encoding_from_locale("C"), None);
        assert_eq!(encoding_from_locale("POSIX"), None);
        assert_eq!(encoding_from_locale(""), None);
    }

    #[test]
    fn ftp_encoding_round_trips_and_rejects_unrepresentable_commands() {
        let encoding = FtpEncoding(CharacterEncoding::Windows1252);
        assert_eq!(encoding.decode(b"caf\xe9.txt"), "café.txt");
        assert_eq!(encoding.encode("café.txt").unwrap(), b"caf\xe9.txt");
        assert!(encoding.encode("中").is_err());
    }

    #[test]
    fn system_encoding_is_always_supported() {
        assert!(CharacterEncoding::ALL.contains(&system_filename_encoding()));
    }

    #[test]
    fn a_listing_is_decoded_by_its_bytes_not_by_the_guess() {
        let gbk = CharacterEncoding::Gbk.encode("文档.txt").unwrap();
        assert_eq!(
            decode_listing(&gbk, CharacterEncoding::Utf8, true),
            Some(("文档.txt".to_string(), CharacterEncoding::Gbk))
        );
        assert_eq!(
            decode_listing(&gbk, CharacterEncoding::Gbk, true),
            Some(("文档.txt".to_string(), CharacterEncoding::Gbk))
        );
        assert_eq!(
            decode_listing(&gbk, CharacterEncoding::Utf8, false),
            None,
            "a forced encoding is reported instead of second-guessed"
        );
    }

    #[test]
    fn an_unexplainable_line_is_dropped_instead_of_failing_the_directory() {
        let mut bytes = CharacterEncoding::Gbk
            .encode("-rw-r--r-- 1 u g 4 Jan 1 2026 文档.txt")
            .unwrap();
        bytes.push(b'\n');
        bytes.extend_from_slice(b"-rw-r--r-- 1 u g 4 Jan 1 2026 \xff\xff\xff\n");
        bytes.extend_from_slice(b"-rw-r--r-- 1 u g 4 Jan 1 2026 two.txt\n");
        let (text, adopted) = decode_listing(&bytes, CharacterEncoding::Utf8, true)
            .expect("the readable lines still decode");
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            vec![
                "-rw-r--r-- 1 u g 4 Jan 1 2026 文档.txt",
                "-rw-r--r-- 1 u g 4 Jan 1 2026 two.txt"
            ]
        );
        assert_eq!(adopted, CharacterEncoding::Gbk);
    }

    #[test]
    fn a_guess_that_cannot_read_the_body_falls_back_both_ways() {
        // UTF-8 judged as GBK: the legacy page cannot represent these bytes.
        let utf8 = CharacterEncoding::Utf8.encode("新建文件夹").unwrap();
        assert_eq!(
            decode_listing(&utf8, CharacterEncoding::Gbk, true),
            Some(("新建文件夹".to_string(), CharacterEncoding::Utf8))
        );
        // A guess that does decode the body keeps its own reading instead of
        // being overruled by a second opinion.
        let gbk = CharacterEncoding::Gbk.encode("文档").unwrap();
        let (configured_reading, _, _) = CharacterEncoding::Gbk.codec().decode(&gbk);
        assert_eq!(
            decode_listing(&gbk, CharacterEncoding::Gbk, true),
            Some((configured_reading.into_owned(), CharacterEncoding::Gbk))
        );
    }

    #[test]
    fn an_empty_listing_is_a_valid_empty_result() {
        assert_eq!(
            decode_listing(&[], CharacterEncoding::Utf8, true),
            Some((String::new(), CharacterEncoding::Utf8))
        );
    }

    #[test]
    fn a_body_no_supported_encoding_can_explain_is_rejected() {
        assert_eq!(
            decode_listing(&[0xff, 0xff, 0xff], CharacterEncoding::Utf8, true),
            None
        );
    }
}
